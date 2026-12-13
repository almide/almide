use almide_lang::types::{Ty, VariantCase, substitute, ProtocolDef};
use almide_base::intern::{Sym, sym};
use crate::import_table::ImportTable;

pub struct EnvKeySnapshot {
    /// Bare convention aliases exist only while checking their owner module.
    /// Keeping them afterward creates a second apparent definition beside
    /// the canonical module-qualified key on the next registration pass.
    explicit_convention_fns: std::collections::HashSet<Sym>,
    functions: std::collections::HashSet<Sym>,
    types: std::collections::HashSet<Sym>,
    /// key → candidate count at snapshot time. Constructor registration
    /// PUSHES candidates onto a Vec (same name across variant types), so a
    /// key-set restore would leak candidates pushed under a pre-existing key
    /// — the temp unprefixed registration then double-counts an owner and
    /// `report_ambiguous_ctor` fires a false "declared in T and T" (#785
    /// exposed this: the top-let refresh registers BEFORE the entry is
    /// inferred, where the old infer_module leak was ordered after).
    constructors: std::collections::HashMap<Sym, usize>,
    top_lets: std::collections::HashSet<Sym>,
    /// A key set records PRESENCE, never CONTENT — so it can restore a
    /// binding the temporary unprefixed registration ADDED, and cannot
    /// restore one it OVERWROTE. The overwritten binding survived the
    /// bracket wearing the shadowing module's signature: an entry file's own
    /// `fn field(family)` answered with a dependency's `parser.field(name, x)`
    /// two arguments later, so `almide check` rejected a call that `build`
    /// and `test` accepted (#2375). The `constructors` field above already
    /// states this reasoning for its own map; it was never carried to the
    /// value maps beside it.
    ///
    /// So save the VALUE of every binding a bare registration of these decls
    /// can write, and put it back verbatim — present or absent.
    shadowed: ShadowedBindings,
}

/// The bindings a temporary unprefixed registration of one module's decls can
/// overwrite or add, saved by value. Keyed positionally: `keys[i]` owns index
/// `i` of every vector.
#[derive(Default)]
struct ShadowedBindings {
    keys: Vec<Sym>,
    functions: Vec<Option<almide_lang::types::FnSig>>,
    types: Vec<Option<Ty>>,
    top_lets: Vec<Option<Ty>>,
    fn_min_params: Vec<Option<usize>>,
    fn_defaults: Vec<Option<Vec<Option<almide_lang::ast::Expr>>>>,
    fn_visibility: Vec<Option<almide_lang::ast::Visibility>>,
    fn_decl_spans: Vec<Option<FnDeclSite>>,
    deprecations: Vec<Option<crate::deprecation::Deprecation>>,
    def_map: Vec<Option<almide_ir::DefId>>,
}

/// A fn declaration's position and the module whose file holds it (`None`
/// for the entry program) — the file the position is relative to (#4271).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FnDeclSite {
    pub line: usize,
    pub col: usize,
    pub module: Option<Sym>,
}

/// The keys a `register_decls(.., prefix = None)` over these decls can write.
/// A decl kind missing here keeps the pre-#2375 behaviour for that kind
/// rather than restoring something wrong, so the failure mode of an omission
/// is the old bug and never a new one.
fn bare_keys_written_by(decls: &[almide_lang::ast::Decl]) -> Vec<Sym> {
    use almide_lang::ast::Decl;
    let mut keys = Vec::new();
    for decl in decls {
        match decl {
            Decl::Fn { name, .. }
            | Decl::Type { name, .. }
            | Decl::TopLet { name, .. }
            | Decl::Protocol { name, .. } => keys.push(*name),
            _ => {}
        }
    }
    keys.sort_unstable();
    keys.dedup();
    keys
}

fn save_values<V: Clone>(map: &std::collections::HashMap<Sym, V>, keys: &[Sym]) -> Vec<Option<V>> {
    keys.iter().map(|k| map.get(k).cloned()).collect()
}

fn put_values_back<V>(
    map: &mut std::collections::HashMap<Sym, V>,
    keys: &[Sym],
    saved: Vec<Option<V>>,
) {
    for (k, v) in keys.iter().zip(saved) {
        match v {
            Some(v) => { map.insert(*k, v); }
            None => { map.remove(k); }
        }
    }
}

/// How a mutable binding was declared — what E011 decides from (#4859).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum MutableDecl {
    /// A `var` inside a fn body, declared at this lambda nesting depth.
    Local { lambda_depth: usize },
    /// A module-level `var`.
    TopLevel,
    /// A `mut` parameter.
    Param,
}

#[derive(Clone)]
pub struct TypeEnv {
    /// User-defined type declarations: name -> Ty
    pub types: std::collections::HashMap<Sym, Ty>,
    /// Function signatures: name -> FnSig
    pub functions: std::collections::HashMap<Sym, almide_lang::types::FnSig>,
    /// Deprecated functions: same key as `functions`. Populated at
    /// registration from `@deprecated`; read at every call site so the
    /// warning can name the replacement instead of leaving the caller to
    /// guess it.
    pub deprecations: std::collections::HashMap<Sym, crate::deprecation::Deprecation>,
    /// Diagnostics raised while reading declaration attributes (E053).
    /// Collected on the env because registration has no diagnostics sink of
    /// its own; drained by the canonicalizer.
    pub attr_diagnostics: Vec<almide_base::diagnostic::Diagnostic>,
    /// Local variable scopes (stack of scopes)
    pub scopes: Vec<std::collections::HashMap<Sym, Ty>>,
    /// #2097: parallel to `scopes` — the value span of each `let` bound in
    /// that scope, so an E005 on a bare identifier can look at the call that
    /// produced it. Popped with the scope; cleared by any non-`let` binding
    /// of the same name (`define_var`), so it never outlives its binding.
    pub let_origins: Vec<std::collections::HashMap<Sym, crate::ast::Span>>,
    /// #3274: parallel to `scopes` — a local bound to an EFFECT fn value
    /// (`let g = rd`), mapped to the effect fn it holds. A named effect fn's
    /// value type is its carrier with the effect bit off (`fn_value_ty`), so
    /// the bit rides the binding here: a call of `g` (or `g` passed to a plain
    /// slot) is the effect use a call of `rd` is. Same lifetime as
    /// `let_origins`.
    pub effect_aliases: Vec<std::collections::HashMap<Sym, Sym>>,
    /// #3274: the module-scope twin of `effect_aliases` — a top-level
    /// `let g = rd`, keyed by the bare name.
    pub top_effect_aliases: std::collections::HashMap<Sym, Sym>,
    /// Current function's return type
    pub current_ret: Option<Ty>,
    /// ADR-0006 D1 (#1108 Phase 2b): the INNERMOST lambda's provisional
    /// failure channel — `Result[fresh, String]`. A `!` in the lambda body
    /// propagates into THIS channel (never across the closure boundary,
    /// #489 unchanged); if the body uses it, the lambda infers fallible.
    pub lambda_ret: Option<Ty>,
    /// Whether the innermost lambda's channel was actually used — the
    /// usage-driven fallibility bit (L2).
    pub lambda_prop_used: bool,
    /// Whether the INNERMOST lambda is checked against an `effect (…) -> …`
    /// slot (#1055) — an effect-fn body, where `!` on a never-err effect
    /// call is the same no-op it is in an effect fn body (#2704).
    pub in_effect_slot_lambda: bool,
    /// Whether auto-unwrapping of Result is enabled (effect fn bodies)
    pub auto_unwrap: bool,
    /// Whether effect functions may be called from this context
    pub can_call_effect: bool,
    /// Set while checking a METERED pure region (`fan.bounded` body /
    /// `fan.race` arms) — names the surface so the effect-isolation
    /// diagnostic can say "move the effect out of the region" instead of
    /// the misleading "mark the caller as effect fn" (the caller already is).
    pub metered_region: Option<&'static str>,
    /// Variant constructor name -> candidate (variant type name, case info) list.
    /// Usually one entry; MORE than one when the same constructor name is declared
    /// in multiple variant types (e.g. a local type and a dependency's) — an
    /// ambiguous name. `lookup_ctor` returns the first; `ctor_candidate_count`
    /// detects ambiguity (#413).
    pub constructors: std::collections::HashMap<Sym, Vec<(Sym, Option<Sym>, VariantCase)>>,
    /// Set while `infer_module` temporarily registers a module's declarations
    /// UNPREFIXED for intra-module resolution: the real owning module of those
    /// alias registrations. Constructor-candidate bookkeeping uses it so the
    /// alias and the canonical prefixed entry collapse to ONE candidate —
    /// otherwise a module's own bare `Wrap(n)` saw two candidates that both
    /// answer `Wrapper` and reported a phantom E019 ("declared in Wrapper and
    /// Wrapper", #862's surfacing of the module-diagnostics path).
    pub alias_owner_module: Option<Sym>,
    /// Set when the ENTRY program is a bundled stdlib module compiled on its
    /// own (`almide compile bytes --json` stages the bundled source as the
    /// entry): that module's name. The entry program's unprefixed `type`
    /// declaration of a name the module OWNS (`STDLIB_OWNED_TYPES`) is then
    /// the stdlib's own registration and keeps the bare key — the identity
    /// every stdlib signature carries — instead of the entry program's
    /// shadow scope (#1828's `self.X`, which is for a USER program declaring
    /// the name). `None` for every other entry program.
    pub entry_bundled_module: Option<Sym>,
    /// User-defined module names (for distinguishing from stdlib in module calls)
    pub user_modules: std::collections::HashSet<Sym>,
    /// PACKAGE roots imported as external dependencies (`import snaidhm`,
    /// `import extlib` — any non-`self`, non-stdlib import root seen in the
    /// main program or ANY module). Visibility's project identity (#870):
    /// a DOTTED module name belongs to its first segment's package; a BARE
    /// name is a dep package iff it is in this set, else the SELF package
    /// (self submodules load under bare names, dep submodules under
    /// `dep.sub` dotted names).
    pub dep_root_modules: std::collections::HashSet<Sym>,
    /// E008 (ADR-0020 §3): each user module fn's inferred concurrent slots and
    /// whether its body reaches a `var` — computed over the resolved module
    /// set at canonicalization, read by every program's reach check.
    pub concurrent_summaries: crate::concurrent_reach::Summaries,
    /// No fn of the compilation carries `@pure`, so the call graph E092
    /// judges is never read and the checker does not record it (#3509).
    /// Set only by a canonicalization that saw every program it will check.
    pub pure_fns_absent: bool,
    /// The package's own module name (set when `register_module` is called with `is_self: true`).
    /// Used to resolve `import self` in the main file.
    pub self_module_name: Option<Sym>,
    /// Single source of truth for import resolution (aliases, accessible modules, stdlib, usage tracking).
    pub import_table: ImportTable,

    /// Visibility of user-defined functions keyed by fn key ("module.func" or bare "func").
    /// Absent entries default to `Public` (stdlib, derive-generated, builtins).
    /// Checked in `resolve_module_call` to reject cross-module access to `mod fn` / `local fn`.
    pub fn_visibility: std::collections::HashMap<Sym, almide_lang::ast::Visibility>,

    /// Track used variables (for unused variable warnings)
    pub used_vars: std::collections::HashSet<Sym>,
    /// Symbols that are local (file-private) in their module: "module.func" -> true
    pub local_symbols: std::collections::HashSet<Sym>,
    /// Temporarily suppress auto-unwrap of Result (for match on ok/err)
    pub skip_auto_unwrap: bool,
    /// Variable names whose `let` binding should NOT auto-unwrap Result
    /// because they're later used as the subject of a `match x { ok(_) =>
    /// ..., err(_) => ... }`. Pre-computed at block entry (see Block
    /// inference in check/infer.rs).
    pub skip_auto_unwrap_for: std::collections::HashSet<Sym>,
    /// Variables declared with `var` (mutable). Parameters and `let` are immutable.
    pub mutable_vars: std::collections::HashSet<Sym>,
    /// Escape analysis: current lambda nesting depth (0 = not in lambda).
    pub lambda_depth: usize,
    /// Escape analysis (E011): how each mutable binding was declared — a
    /// local `var` (with the lambda depth it was declared at), a module-level
    /// `var`, or a `mut` parameter.
    pub(crate) mutable_decl: std::collections::HashMap<Sym, MutableDecl>,
    shadowed_mutability: Vec<std::collections::HashMap<Sym, (bool, Option<MutableDecl>)>>,
    /// Variables that are function parameters (for better error messages).
    pub param_vars: std::collections::HashSet<Sym>,
    /// Declaration locations: variable name -> (line, col)
    pub var_decl_locs: std::collections::HashMap<Sym, (usize, usize)>,
    /// Top-level `let` constants: name -> type
    pub top_lets: std::collections::HashMap<Sym, Ty>,
    /// The `top_lets` keys declared `var` — what another module may write
    /// through `m.x = v`, `m.xs[i] = v` or `m.r.f = v` (#3312).
    pub mutable_top_lets: std::collections::HashSet<Sym>,
    /// Record type key (same keys as `types`) -> field names that carry a
    /// declared DEFAULT. Used by record-construction validation: a missing
    /// field is an error only when it has no default (#488).
    pub record_field_defaults: std::collections::HashMap<Sym, std::collections::HashSet<Sym>>,
    /// Record-payload variant CASE name -> field names with a declared
    /// default (`| Rect { color: String = "" }`). Keyed by bare ctor name;
    /// same-name ctors across types union their sets (#413 corner — the
    /// worst case is a suppressed missing-field error, never wrong code).
    pub ctor_field_defaults: std::collections::HashMap<Sym, std::collections::HashSet<Sym>>,
    /// Bare type names that are currently a dual-registration of a PREFIXED
    /// (dependency / submodule) type — i.e. `env.types["Persona"]` mirrors
    /// `env.types["fizz_persona.Persona"]` for unqualified access. A LOCAL type
    /// (main program, no prefix) with the same name is allowed to shadow this
    /// bare alias instead of colliding with it (#433): unqualified use resolves
    /// to the local type, the dependency's stays reachable via its qualified key.
    pub prefixed_bare_aliases: std::collections::HashSet<Sym>,
    /// `module.Type` keys written by the bundled-stdlib PRE-registration
    /// (`register_bundled_types`) and not yet re-declared by the module that
    /// holds that key in this program (#2843). A package's own `src/url.almd`
    /// is the module keyed `url` — the stdlib `url` module is then not
    /// loaded — so its `type Url` replaces the pre-registered `url.Url`
    /// instead of being a second declaration of it (E020).
    pub stdlib_preregistered_types: std::collections::HashSet<Sym>,
    /// Fns declared `@input_sink` (row 22, C-436), keyed like `functions`,
    /// with the type parameters whose bound includes `Decode`: each call must
    /// bind those to an input type (E110, `check/input_sink.rs`).
    pub input_sinks: std::collections::HashMap<Sym, Vec<Sym>>,
    /// Fns declared `@caller_package("<sibling>")` (ADR-0040 D2), keyed like
    /// `functions`, with the sibling a call is lowered to
    /// (`lower/calls_caller_package.rs`). Read off the declaration the call
    /// resolved to, so a user module that shares a stdlib module's name is
    /// judged by its own; the attribute is the stdlib's alone (E085).
    pub caller_package_fns: std::collections::HashMap<Sym, Sym>,
    /// Fns declared `@spread_record(<param>, "<sibling>")` (ADR-0020 §5.7),
    /// keyed like `functions`: the record param's position and the sibling a
    /// call is lowered to with that record's fields in its place
    /// (`lower/calls_spread_record.rs`). The stdlib's alone (E085).
    pub spread_record_fns: std::collections::HashMap<Sym, (usize, Sym)>,
    /// Some registered fn carries a store-rule attribute (`@store_name`,
    /// `@caller_package`, `@key_read`, `@key_overwrite`): `check/store_rules.rs`
    /// walks a program only then.
    pub has_store_rule_fns: bool,
    /// Types that implement the Eq protocol (via `deriving Eq`)
    pub eq_types: std::collections::HashSet<Sym>,
    /// Structural bounds for generic type parameters: TypeVar name → OpenRecord constraint
    pub structural_bounds: std::collections::HashMap<Sym, Ty>,
    /// Protocol bounds for generic type parameters in scope: TypeVar name → list of protocol names
    pub generic_protocol_bounds: std::collections::HashMap<Sym, Vec<Sym>>,
    /// Type arguments of the APPLIED protocol bounds in scope (#1589):
    /// `(TypeVar, protocol) → args` for `[R: Repository[K, V]]`.
    pub generic_protocol_bound_args: std::collections::HashMap<(Sym, Sym), Vec<Ty>>,
    /// Minimum required arguments for functions with default params: fn key -> min count
    pub fn_min_params: std::collections::HashMap<Sym, usize>,
    /// Default parameter expressions, keyed by the SAME prefixed fn key as
    /// `fn_min_params` (`lib.greet`, not `greet`). Lowering's own per-file map
    /// only ever sees the program being lowered, so a call into an imported
    /// module had no defaults to fill from (#1088).
    pub fn_defaults: std::collections::HashMap<Sym, Vec<Option<almide_lang::ast::Expr>>>,
    /// A module record field's default EXPRESSION, keyed `mod.Type` (a
    /// record) or `mod.Type.Case` (a record-payload case), with the module
    /// that declares it. A literal in ANOTHER module that omits the field
    /// gets it written in, qualified, before it is checked (#3165).
    pub field_default_exprs: std::collections::HashMap<Sym, (Sym, Vec<(Sym, almide_lang::ast::Expr)>)>,
    /// Each user module's own import aliases (`c` → `consts`), so a default
    /// written in that module can be re-qualified for a caller (#3165).
    pub module_import_aliases: std::collections::HashMap<Sym, std::collections::HashMap<Sym, Sym>>,
    /// Protocol definitions: protocol name → ProtocolDef
    pub protocols: std::collections::HashMap<Sym, ProtocolDef>,
    /// Explicit `fn Type.method` declarations that have a body, keyed by the
    /// prefixed fn key — the cross-module half of lowering's per-file set.
    pub explicit_convention_fns: std::collections::HashSet<Sym>,
    /// Every `@extern` fn, by the key its callers resolve it under. Recorded
    /// at registration — before any body is inferred — so the `@pure` check
    /// (E092, #3250) knows a foreign callee in a file inferred later.
    pub extern_fns: std::collections::HashSet<Sym>,
    /// #4824: every fn outside the stdlib carrying `@inline_rust` — foreign
    /// code like an `@extern` (#4100): the native build runs the Rust text,
    /// never the Almide body the checker reads. The `@pure` check judges
    /// it as the effect pass does (`declared_direct_effects`).
    pub inline_rust_fns: std::collections::HashSet<Sym>,
    /// #3504: every USER module fn whose source name falls in the compiler's
    /// fn-name space, by its qualified key (`util.__encode_list_int`). Its IR
    /// name is escaped ([`almide_ir::escape_user_fn_name`]) — at its
    /// definition by `lower_module`, at every cross-module call by lowering's
    /// `ir_call_target` — so it never shares an IR name with a helper the
    /// compiler synthesizes into the same module (a derived Codec's
    /// `__encode_list_int`). Recorded at registration, before any importer is
    /// lowered.
    pub escaped_module_fns: std::collections::HashSet<Sym>,
    /// Types' declared protocol conformances: type name → set of protocol names
    pub type_protocols: std::collections::HashMap<Sym, std::collections::HashSet<Sym>>,
    /// Type arguments of an explicit conformance to a GENERIC protocol
    /// (#1589): type name → protocol → args, keyed exactly like
    /// `type_protocols` (`type UserRepo: Repository[UserId, User]`). The one
    /// conformance a type declares per protocol is THE implementation — no
    /// other is searched for.
    pub type_protocol_args: std::collections::HashMap<Sym, std::collections::HashMap<Sym, Vec<Ty>>>,
    /// Function declaration locations: fn key -> (line, col, declaring
    /// module). A span is a position in the DECLARING file, so it is only
    /// drawn beside a diagnostic of that same file (#4271): see
    /// [`TypeEnv::fn_decl_span_in`].
    pub fn_decl_spans: std::collections::HashMap<Sym, FnDeclSite>,
    /// Whether we're inside a test block (effect fn calls return Result[T, String])
    pub in_test_block: bool,
    /// Fn names whose parse failed mid-body. Checker suppresses cascading
    /// "undefined function 'name'" diagnostics for calls to these — the real
    /// cause is the parse error already surfaced.
    pub failed_fn_names: std::collections::HashSet<String>,

    /// Maps canonical module name → versioned module name for dependencies.
    /// e.g. "snaidhm.web.gpu" → "snaidhm_v0.web.gpu"
    /// Used by expression lowering to generate correct cross-module constant names.
    pub module_versioned_names: std::collections::HashMap<Sym, Sym>,

    /// DefTable: canonical definitions for all symbols (functions, types, top-lets).
    /// Populated during register_decls, used for cross-package name resolution.
    pub def_table: almide_ir::DefTable,
    /// Qualified name → DefId lookup: "list.push" → DefId(42), "SafeHtml" → DefId(99)
    pub def_map: std::collections::HashMap<Sym, almide_ir::DefId>,

    /// Opaque type aliases: `mod type SafeHtml = String` → stores inner target type.
    pub opaque_alias_targets: std::collections::HashMap<Sym, Ty>,
    /// Opaque type alias constructor visibility.
    pub opaque_alias_visibility: std::collections::HashMap<Sym, crate::ast::Visibility>,
    /// Which module defined each opaque alias (None = main file).
    pub opaque_alias_module: std::collections::HashMap<Sym, Option<Sym>>,
    /// A bundled module's `mod type` RECORD (`secret.Secret`, #4107): outside
    /// its module the type is opaque — its fields cannot be read and its
    /// literal cannot be written (E033). Bare type name → owning module.
    pub opaque_records: std::collections::HashMap<Sym, Sym>,
    /// A user module's `mod type` / `local type` RECORD (#4241): opaque
    /// outside its visibility (another package for `mod`, another file for
    /// `local`) exactly as a bundled one is outside its module. Qualified
    /// type key → (defining module, visibility).
    pub opaque_user_records: std::collections::HashMap<Sym, (Sym, crate::ast::Visibility)>,
}

impl TypeEnv {
    pub fn new() -> Self {
        TypeEnv {
            deprecations: std::collections::HashMap::new(),
            attr_diagnostics: Vec::new(),
            types: std::collections::HashMap::new(),
            functions: std::collections::HashMap::new(),
            scopes: vec![std::collections::HashMap::new()],
            let_origins: vec![std::collections::HashMap::new()],
            effect_aliases: vec![std::collections::HashMap::new()],
            top_effect_aliases: std::collections::HashMap::new(),
            current_ret: None,
            lambda_ret: None,
            lambda_prop_used: false,
            in_effect_slot_lambda: false,
            auto_unwrap: false,
            can_call_effect: false,
            metered_region: None,
            constructors: std::collections::HashMap::new(),
            user_modules: std::collections::HashSet::new(),
            dep_root_modules: std::collections::HashSet::new(),
            concurrent_summaries: std::collections::HashMap::new(),
            pure_fns_absent: false,
            self_module_name: None,
            import_table: ImportTable::new(),
            fn_visibility: std::collections::HashMap::new(),
            record_field_defaults: std::collections::HashMap::new(),
            ctor_field_defaults: std::collections::HashMap::new(),

            used_vars: std::collections::HashSet::new(),
            local_symbols: std::collections::HashSet::new(),
            skip_auto_unwrap: false,
            skip_auto_unwrap_for: std::collections::HashSet::new(),
            mutable_vars: std::collections::HashSet::new(),
            mutable_top_lets: std::collections::HashSet::new(),
            lambda_depth: 0,
            mutable_decl: std::collections::HashMap::new(),
            shadowed_mutability: vec![std::collections::HashMap::new()],
            param_vars: std::collections::HashSet::new(),
            var_decl_locs: std::collections::HashMap::new(),
            top_lets: std::collections::HashMap::new(),
            prefixed_bare_aliases: std::collections::HashSet::new(),
            stdlib_preregistered_types: std::collections::HashSet::new(),
            input_sinks: std::collections::HashMap::new(),
            caller_package_fns: std::collections::HashMap::new(),
            spread_record_fns: std::collections::HashMap::new(),
            has_store_rule_fns: false,
            eq_types: std::collections::HashSet::new(),
            structural_bounds: std::collections::HashMap::new(),
            generic_protocol_bounds: std::collections::HashMap::new(),
            generic_protocol_bound_args: std::collections::HashMap::new(),
            fn_min_params: std::collections::HashMap::new(),
            fn_defaults: std::collections::HashMap::new(),
            field_default_exprs: std::collections::HashMap::new(),
            module_import_aliases: std::collections::HashMap::new(),
            explicit_convention_fns: std::collections::HashSet::new(),
            extern_fns: std::collections::HashSet::new(),
            inline_rust_fns: std::collections::HashSet::new(),
            escaped_module_fns: std::collections::HashSet::new(),
            protocols: std::collections::HashMap::new(),
            type_protocols: std::collections::HashMap::new(),
            type_protocol_args: std::collections::HashMap::new(),
            fn_decl_spans: std::collections::HashMap::new(),
            in_test_block: false,
            failed_fn_names: std::collections::HashSet::new(),
            module_versioned_names: std::collections::HashMap::new(),
            def_table: almide_ir::DefTable::new(),
            def_map: std::collections::HashMap::new(),
            opaque_alias_targets: std::collections::HashMap::new(),
            opaque_alias_visibility: std::collections::HashMap::new(),
            opaque_records: std::collections::HashMap::new(),
            opaque_user_records: std::collections::HashMap::new(),
            opaque_alias_module: std::collections::HashMap::new(),
            alias_owner_module: None,
            entry_bundled_module: None,
        }
    }

    /// Is an UNPREFIXED declaration of `name` the stdlib's own — the entry
    /// program being the bundled module that owns the name
    /// (`entry_bundled_module`)? Such a declaration keeps the bare key; a
    /// user program's declaration of the same name takes its shadow scope
    /// (#1828).
    pub fn entry_owns_stdlib_type(&self, name: &str) -> bool {
        self.entry_bundled_module.is_some_and(|m| {
            almide_lang::stdlib_info::stdlib_owned_type_owner(name) == Some(m.as_str())
        })
    }

    /// The `opaque_alias_targets` key a constructor call or pattern spelled
    /// `name` names from `cur_mod` (#1835) — the newtype's identity
    /// (`registration::opaque_alias_identity`): the module's own `m.name`;
    /// the entry program's shadow of a stdlib-owned name (`self.name`); the
    /// bare name (a bundled module's newtype, or the entry program's plain
    /// one); else the unique OTHER module's `x.name` — a foreign constructor,
    /// which the checker reports as E033 rather than as an unknown name.
    pub fn opaque_alias_key(&self, name: &str, cur_mod: Option<&str>) -> Option<Sym> {
        let has = |k: &str| self.opaque_alias_targets.contains_key(&sym(k));
        if name.contains('.') {
            return has(name).then(|| sym(name));
        }
        if let Some(m) = cur_mod {
            let own = format!("{}.{}", m, name);
            if has(&own) {
                return Some(sym(&own));
            }
        }
        if let Some(shadow) = crate::canonicalize::resolve::stdlib_shadow_key(name, cur_mod)
            && has(&shadow)
        {
            return Some(sym(&shadow));
        }
        if has(name) {
            return Some(sym(name));
        }
        let mut foreign = self.opaque_alias_targets.keys()
            .filter(|k| k.as_str().rsplit_once('.').is_some_and(|(_, base)| base == name));
        let first = *foreign.next()?;
        foreign.next().is_none().then_some(first)
    }

    /// Snapshot the current keys in functions/types/constructors/top_lets.
    /// Used by module body checking to temporarily register unprefixed declarations
    /// and clean them up afterwards.
    /// Snapshot the env before `decls` are registered UNPREFIXED, so
    /// [`Self::restore_keys`] can undo the whole bracket: the keys that
    /// registration adds are dropped, and the bindings it shadows are put
    /// back with the values they had (#2375).
    pub fn snapshot_keys(&self, shadowed_by: &[almide_lang::ast::Decl]) -> EnvKeySnapshot {
        let keys = bare_keys_written_by(shadowed_by);
        let shadowed = ShadowedBindings {
            functions: save_values(&self.functions, &keys),
            types: save_values(&self.types, &keys),
            top_lets: save_values(&self.top_lets, &keys),
            fn_min_params: save_values(&self.fn_min_params, &keys),
            fn_defaults: save_values(&self.fn_defaults, &keys),
            fn_visibility: save_values(&self.fn_visibility, &keys),
            fn_decl_spans: save_values(&self.fn_decl_spans, &keys),
            deprecations: save_values(&self.deprecations, &keys),
            def_map: save_values(&self.def_map, &keys),
            keys,
        };
        EnvKeySnapshot {
            explicit_convention_fns: self.explicit_convention_fns.clone(),
            functions: self.functions.keys().cloned().collect(),
            types: self.types.keys().cloned().collect(),
            constructors: self.constructors.iter().map(|(k, v)| (*k, v.len())).collect(),
            top_lets: self.top_lets.keys().cloned().collect(),
            shadowed,
        }
    }

    /// Remove any keys — and any constructor CANDIDATES — added since the
    /// snapshot was taken. Registration pushes candidates in order, so
    /// truncating to the snapshot count drops exactly the temp additions.
    pub fn restore_keys(&mut self, snapshot: EnvKeySnapshot) {
        self.explicit_convention_fns = snapshot.explicit_convention_fns;
        self.functions.retain(|k, _| snapshot.functions.contains(k));
        self.types.retain(|k, _| snapshot.types.contains(k));
        self.constructors.retain(|k, _| snapshot.constructors.contains_key(k));
        for (k, v) in self.constructors.iter_mut() {
            if let Some(&n) = snapshot.constructors.get(k) {
                v.truncate(n);
            }
        }
        self.top_lets.retain(|k, _| snapshot.top_lets.contains(k));
        // The retains above restore PRESENCE; these restore CONTENT for the
        // keys the bare registration could write, and remove the ones it
        // added to the side tables no retain covers (#2375).
        let s = snapshot.shadowed;
        put_values_back(&mut self.functions, &s.keys, s.functions);
        put_values_back(&mut self.types, &s.keys, s.types);
        put_values_back(&mut self.top_lets, &s.keys, s.top_lets);
        put_values_back(&mut self.fn_min_params, &s.keys, s.fn_min_params);
        put_values_back(&mut self.fn_defaults, &s.keys, s.fn_defaults);
        put_values_back(&mut self.fn_visibility, &s.keys, s.fn_visibility);
        put_values_back(&mut self.fn_decl_spans, &s.keys, s.fn_decl_spans);
        put_values_back(&mut self.deprecations, &s.keys, s.deprecations);
        put_values_back(&mut self.def_map, &s.keys, s.def_map);
    }

    /// The `types` key a type spelled through module `module` is declared
    /// under — what a module-qualified constructor (`m.Ctor(..)`, `m.Ctor`
    /// as a value, `m.Ctor { .. }`) and a named-record literal
    /// (`m.Rec { .. }`) result carries. A user module's type keeps its #433
    /// qualified `m.Type`; a stdlib-owned type is its BARE name (#1828), the identity
    /// its signatures and annotations already spell — `net.V4(..)` is the
    /// same `IpAddr` that `net.parse_ip` returns, so `==` on them compares
    /// one type on every target, also inside `Option`/`Result`/`List`
    /// (#4383). `None` when no such declaration exists.
    pub(crate) fn module_type_key(&self, module: &str, type_name: &str) -> Option<String> {
        let qualified = format!("{module}.{type_name}");
        let canonical = almide_lang::stdlib_info::stdlib_owned_type_key(&qualified);
        if canonical != qualified && self.types.contains_key(&sym(canonical)) {
            return Some(canonical.to_string());
        }
        self.types.contains_key(&sym(&qualified)).then_some(qualified)
    }

    /// The `types` key a `Named` type is declared under. A stdlib-owned type
    /// is keyed by its BARE name (#1828), but an alias target written
    /// `url.Url` (`local type W = url.Url`) keeps the qualified spelling,
    /// which is no key at all. Without this the capability walks below
    /// found no declaration and said yes for every such type (#3755).
    fn canonical_named(&self, name: Sym) -> Sym {
        if self.types.contains_key(&name) {
            return name;
        }
        match name.as_str().rsplit_once('.') {
            Some((module, bare))
                if almide_lang::stdlib_info::stdlib_owned_type_owner(bare) == Some(module) =>
            {
                sym(bare)
            }
            _ => name,
        }
    }

    /// What a `Named` type IS, for the capability walks (eq / hash / ord).
    /// An opaque newtype (`mod type SafeHtml = String`) is registered in
    /// `types` as itself — `Named(SafeHtml)` — so the walk read the name as a
    /// cycle and said yes for any target; its target is what decides (#3755).
    /// The wasm leg erases the newtype and compares the target, and native's
    /// derive follows the same answer (`lower_type_decl`).
    fn named_def(&self, name: Sym) -> Option<&Ty> {
        self.opaque_alias_targets.get(&name).or_else(|| self.types.get(&name))
    }

    pub fn is_eq(&self, ty: &Ty) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.is_eq_inner(ty, &mut seen)
    }

    fn is_eq_inner(&self, ty: &Ty, seen: &mut std::collections::HashSet<Sym>) -> bool {
        match ty {
            // Fn types are never Eq
            Ty::Fn { .. } => false,
            // Named/Variant need cycle detection via `seen`
            Ty::Variant { name, .. } => {
                if !seen.insert(*name) {
                    return true; // Recursive type — assume Eq to break cycle
                }
                ty.children().iter().all(|child| self.is_eq_inner(child, seen))
            }
            Ty::Named(name, _) => {
                let name = &self.canonical_named(*name);
                if !seen.insert(*name) {
                    return true;
                }
                match self.named_def(*name) {
                    // A Named that resolves to its variant DEFINITION is one
                    // logical node: re-entering the Variant arm would read the
                    // name already in `seen` as a cycle and skip the payloads
                    // (#1773's class — a Float payload passed as hashable).
                    // Claim the variant's name and walk the payloads directly.
                    Some(resolved @ Ty::Variant { name: vn, .. }) => {
                        seen.insert(*vn);
                        resolved.children().iter().all(|child| self.is_eq_inner(child, seen))
                    }
                    Some(resolved) => self.is_eq_inner(resolved, seen),
                    None => true,
                }
            }
            // All other types: Eq if all children are Eq
            _ => ty.children().iter().all(|child| self.is_eq_inner(child, seen)),
        }
    }

    /// Check if a type is hashable (can be used as a Map key).
    /// All value types except Float and Fn are hashable.
    pub fn is_hash(&self, ty: &Ty) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.is_hash_inner(ty, &mut seen)
    }

    fn is_hash_inner(&self, ty: &Ty, seen: &mut std::collections::HashSet<Sym>) -> bool {
        match ty {
            // Float, Fn, Map are never hashable
            Ty::Float | Ty::Fn { .. } => false,
            Ty::Applied(almide_lang::types::TypeConstructorId::Map, _) => false,
            // Named/Variant need cycle detection via `seen`
            Ty::Variant { name, .. } => {
                if !seen.insert(*name) {
                    return true;
                }
                ty.children().iter().all(|child| self.is_hash_inner(child, seen))
            }
            Ty::Named(name, _) => {
                let name = &self.canonical_named(*name);
                if !seen.insert(*name) {
                    return true;
                }
                match self.named_def(*name) {
                    // One logical node with its variant definition — see
                    // is_eq_inner. Without the bypass the payload walk was
                    // skipped as a false cycle and `| Temp(Float)` keyed a
                    // Map (#1773: check passed, rustc refused Hash on f64).
                    Some(resolved @ Ty::Variant { name: vn, .. }) => {
                        seen.insert(*vn);
                        resolved.children().iter().all(|child| self.is_hash_inner(child, seen))
                    }
                    Some(resolved) => self.is_hash_inner(resolved, seen),
                    None => true,
                }
            }
            // All other types: hashable if all children are hashable
            _ => ty.children().iter().all(|child| self.is_hash_inner(child, seen)),
        }
    }

    /// Why [`Self::is_hash`] said no, for diagnostics: the first unhashable
    /// LEAF in the type ("a function", "a Float", "a Map"), or `None` when the
    /// type is hashable. Mirrors `is_hash_inner`'s traversal exactly, cycle
    /// detection included, so the two can never disagree on reachability
    /// (#1518: a fn-typed field inside a Named record key needs the E016
    /// closure wording, not the generic unhashable one).
    pub fn hash_blocker(&self, ty: &Ty) -> Option<&'static str> {
        let mut seen = std::collections::HashSet::new();
        self.hash_blocker_inner(ty, &mut seen)
    }

    fn hash_blocker_inner(&self, ty: &Ty, seen: &mut std::collections::HashSet<Sym>) -> Option<&'static str> {
        match ty {
            Ty::Float => Some("a Float"),
            Ty::Fn { .. } => Some("a function"),
            Ty::Applied(almide_lang::types::TypeConstructorId::Map, _) => Some("a Map"),
            Ty::Variant { name, .. } => {
                if !seen.insert(*name) {
                    return None;
                }
                ty.children().iter().find_map(|child| self.hash_blocker_inner(child, seen))
            }
            Ty::Named(name, _) => {
                let name = &self.canonical_named(*name);
                if !seen.insert(*name) {
                    return None;
                }
                match self.named_def(*name) {
                    // Mirror of is_hash_inner's variant-definition bypass —
                    // the two traversals must never disagree on reachability.
                    Some(resolved @ Ty::Variant { name: vn, .. }) => {
                        seen.insert(*vn);
                        resolved.children().iter().find_map(|child| self.hash_blocker_inner(child, seen))
                    }
                    Some(resolved) => self.hash_blocker_inner(resolved, seen),
                    None => None,
                }
            }
            _ => ty.children().iter().find_map(|child| self.hash_blocker_inner(child, seen)),
        }
    }

    /// Does a bound on protocol `proto` admit `ty` by STRUCTURE rather than by
    /// the conformance table? `None` when `proto` is a table protocol. The
    /// built-in `Ord` (#4758) is the order `list.sort` / `max` use: the
    /// `is_ord` predicate, plus a bare Float, which orders through the
    /// `_float` twins. The checker's bound check and the stdlib inspection
    /// gate (which conformers a bounded variable admits) both read this.
    /// The built-in `Eq` (#4796) is admitted the same way, by `is_eq`.
    pub fn structural_bound_admits(&self, proto: Sym, ty: &Ty) -> Option<bool> {
        if proto == sym("Eq") {
            // #4796: the equality `list.unique` / `list.contains` compare by
            // (`is_eq`: no function anywhere in the type), as `Ord` is order.
            return Some(self.is_eq(ty));
        }
        (proto == sym("Ord")).then(|| matches!(ty, Ty::Float) || self.is_ord(ty))
    }

    /// Can values of `ty` be ORDERED end-to-end (the native runtime's `T: Ord`
    /// bound on list.sort/min/max and sort_by keys)? Float is rejected HERE —
    /// f64 is not Ord — and the caller special-cases the BARE-Float element,
    /// which routes to the dedicated `_float` twins. Fn/Map/Set never order.
    pub fn is_ord(&self, ty: &Ty) -> bool {
        let mut seen = std::collections::HashSet::new();
        self.is_ord_inner(ty, &mut seen)
    }

    fn is_ord_inner(&self, ty: &Ty, seen: &mut std::collections::HashSet<Sym>) -> bool {
        match ty {
            Ty::Float | Ty::Float32 | Ty::Float64 | Ty::Fn { .. } => false,
            Ty::Applied(almide_lang::types::TypeConstructorId::Map, _) => false,
            Ty::Applied(almide_lang::types::TypeConstructorId::Set, _) => false,
            // #3588: a Matrix is a grid of f64 and a Value can hold one, so both
            // are a Float inside a compound — no order. Neither has children to
            // walk, so the structural default below said yes while rustc
            // rejected the monomorph (`AlmideMatrix: Ord`) and wasm walled.
            Ty::Matrix => false,
            Ty::Variant { name, .. } => {
                if !seen.insert(*name) {
                    return true;
                }
                self.declares_ord(*name)
                    && ty.children().iter().all(|child| self.is_ord_inner(child, seen))
            }
            Ty::Named(name, _) => {
                let name = &self.canonical_named(*name);
                if !seen.insert(*name) {
                    return true;
                }
                if let Some(resolved) = self.named_def(*name).cloned() {
                    // #1521: a user record/variant is Ord natively only when it
                    // DECLARES `: Ord` (the derive). Structural orderability of
                    // its fields is not enough — check said yes while rustc
                    // rejected the monomorph ("P: Ord is not satisfied") —
                    // list.max(List[record]) was the silent cell.
                    if matches!(resolved, Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. })
                        && !self.declares_ord(*name)
                    {
                        return false;
                    }
                    // Definition bypass (see is_eq_inner): the declares_ord
                    // gate above already admitted the derive; the fields and
                    // payloads must still order structurally. A record's
                    // definition is walked here, not re-entered as the
                    // structural record it is spelled with (that arm asks
                    // which DECLARED record it is).
                    if let Ty::Variant { name: vn, .. } = &resolved {
                        seen.insert(*vn);
                    }
                    if matches!(resolved, Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. }) {
                        return resolved.children().iter().all(|child| self.is_ord_inner(child, seen));
                    }
                    self.is_ord_inner(&resolved, seen)
                } else {
                    // A stdlib-owned type with no declaration is the builtin
                    // `Value` (it can hold a Float, #3588) or a runtime-backed
                    // handle (`HttpRequest`, `HttpCall`, …): native has no
                    // `Ord` for either. Wasm ordered the handle by whatever its
                    // representation happened to be, and native refused the
                    // build (#3755). An opaque handle has no order to give.
                    almide_lang::stdlib_info::stdlib_owned_type_owner(name.as_str()).is_none()
                }
            }
            Ty::Record { fields } | Ty::OpenRecord { fields } => self.structural_record_is_ord(fields, seen),
            _ => ty.children().iter().all(|child| self.is_ord_inner(child, seen)),
        }
    }

    /// A structural record (an un-annotated literal's type) IS the declared
    /// record with its field names and types (#3189, `RecordShapeIndex` —
    /// the answer native and wasm build it by), so it orders only when that
    /// record declares `: Ord`. One that is no declared record is an anonymous
    /// `AlmdRec_*` struct: nothing declares the derive for it, so it has no
    /// order — check accepted `list.min` over either while rustc refused the
    /// monomorph (stdlib inspection fuzz, `http.HttpLimits` literals).
    fn structural_record_is_ord(&self, fields: &[(Sym, Ty)], seen: &mut std::collections::HashSet<Sym>) -> bool {
        let index = almide_ir::record_shape::RecordShapeIndex::from_records(
            self.types.iter().filter_map(|(name, def)| match def {
                Ty::Record { fields } => Some((*name, fields.clone())),
                _ => None,
            }),
        );
        let declared: Vec<Sym> = index.matching(fields).map(|shape| shape.name).collect();
        !declared.is_empty()
            && declared.into_iter().all(|name| self.is_ord_inner(&Ty::Named(name, Default::default()), seen))
            && fields.iter().all(|(_, field)| self.is_ord_inner(field, seen))
    }

    /// Does the user type declare `: Ord`? Keyed leniently like the derive
    /// checks: `type_protocols` interns bare names, a cross-module type may
    /// carry the qualified `mod.Type` spelling — accept either.
    fn declares_ord(&self, name: Sym) -> bool {
        let bare = name.as_str().rsplit('.').next().unwrap_or(name.as_str());
        let declares = |n: &str| self.type_protocols.get(&sym(n))
            .is_some_and(|s| s.contains(&sym("Ord")));
        declares(name.as_str()) || declares(bare)
    }

    pub fn push_scope(&mut self) {
        self.scopes.push(std::collections::HashMap::new());
        self.let_origins.push(std::collections::HashMap::new());
        self.shadowed_mutability.push(std::collections::HashMap::new());
        self.effect_aliases.push(std::collections::HashMap::new());
    }

    pub fn pop_scope(&mut self) {
        self.scopes.pop();
        self.let_origins.pop();
        for (name, (mutable, decl)) in self.shadowed_mutability.pop().unwrap_or_default() {
            self.set_mutability(name, mutable, decl);
        }
        self.effect_aliases.pop();
    }

    fn set_mutability(&mut self, name: Sym, mutable: bool, decl: Option<MutableDecl>) {
        if mutable {
            self.mutable_vars.insert(name);
        } else {
            self.mutable_vars.remove(&name);
        }
        match decl {
            Some(d) => self.mutable_decl.insert(name, d),
            None => self.mutable_decl.remove(&name),
        };
    }

    pub fn define_var(&mut self, name: &str, ty: Ty) {
        if let Some(scope) = self.scopes.last_mut() {
            scope.insert(sym(name), ty);
        }
        let key = sym(name);
        let hidden = (self.mutable_vars.contains(&key), self.mutable_decl.get(&key).copied());
        if let Some(shadowed) = self.shadowed_mutability.last_mut() {
            shadowed.entry(key).or_insert(hidden);
        }
        self.set_mutability(key, false, None);
        // Any binding that is not a `let` (a parameter, a pattern, a loop
        // variable) shadows an earlier `let` of the same name in this
        // scope: it has no call origin, so the entry must not survive it.
        if let Some(origins) = self.let_origins.last_mut() {
            origins.remove(&sym(name));
        }
        if let Some(aliases) = self.effect_aliases.last_mut() {
            aliases.remove(&sym(name));
        }
        // A new binding also shadows a parameter of the same name; the fn
        // decl re-inserts its own parameters right after defining them.
        self.param_vars.remove(&sym(name));
    }

    /// #2097: remember the value expression a `let` bound in the CURRENT
    /// scope. Call after `define_var` for the same name.
    pub fn record_let_origin(&mut self, name: &str, value_span: crate::ast::Span) {
        if let Some(origins) = self.let_origins.last_mut() {
            origins.insert(sym(name), value_span);
        }
    }

    /// #2097: the value span of the `let` that `name` currently resolves to
    /// — `None` when the visible binding is not a `let` (a parameter, a
    /// pattern, a loop variable) or lives in another function. Scoped with
    /// the binding itself, so a `let` in one fn can never answer for a
    /// same-named binding in another.
    pub fn let_origin(&self, name: &str) -> Option<crate::ast::Span> {
        let key = sym(name);
        self.scopes.iter().zip(self.let_origins.iter()).rev()
            .find(|(scope, _)| scope.contains_key(&key))
            .and_then(|(_, origins)| origins.get(&key).copied())
    }

    /// #3274: record that the local `name` now holds the effect fn `target`,
    /// in the scope that binds `name` (a `var` reassigned in a nested block
    /// is marked where it lives). Never cleared by reassignment: a `var` that
    /// ever held an effect fn may still hold it.
    pub fn record_effect_alias(&mut self, name: &str, target: Sym) {
        let key = sym(name);
        let at = self.scopes.iter().rposition(|scope| scope.contains_key(&key));
        if let Some(aliases) = at.and_then(|i| self.effect_aliases.get_mut(i)) {
            aliases.insert(key, target);
        }
    }

    /// #3274: the effect fn the local `key` currently resolves to holding —
    /// `None` when no local is named `key`, `Some(None)` when the visible
    /// binding holds no effect fn value. One scope walk answers both.
    pub fn binding_effect_alias(&self, key: Sym) -> Option<Option<Sym>> {
        self.scopes.iter().zip(self.effect_aliases.iter()).rev()
            .find(|(scope, _)| scope.contains_key(&key))
            .map(|(_, aliases)| aliases.get(&key).copied())
    }

    pub fn define_var_at(&mut self, name: &str, ty: Ty, line: usize, col: usize) {
        self.define_var(name, ty);
        self.var_decl_locs.insert(sym(name), (line, col));
    }

    pub fn var_decl_loc(&self, name: &str) -> Option<(usize, usize)> {
        self.var_decl_locs.get(&sym(name)).copied()
    }

    /// The package `module` belongs to — visibility's project identity
    /// (#870) and the owner of a key-value store named there (ADR-0040 D2):
    /// a dotted module's first segment, a bare module that is a dependency's
    /// root (`dep_root_modules`), and the empty text for the program's own
    /// modules and its entry (None).
    pub fn package_of(&self, module: Option<&str>) -> String {
        let Some(m) = module else { return String::new() };
        if let Some((root, _)) = m.split_once('.') {
            return root.to_string();
        }
        if self.dep_root_modules.contains(&sym(m)) { m.to_string() } else { String::new() }
    }

    pub fn lookup_var(&self, name: &str) -> Option<&Ty> {
        // Interned once, not once per scope (#3509).
        let key = sym(name);
        self.scopes.iter().rev().find_map(|scope| scope.get(&key))
    }

    /// Collect all visible names (variables, top_lets, functions, builtins) for "did you mean?" suggestions.
    pub fn all_visible_names(&self) -> Vec<String> {
        let mut names = Vec::new();
        for scope in &self.scopes {
            for name in scope.keys() {
                names.push(name.to_string());
            }
        }
        for name in self.top_lets.keys() {
            names.push(name.to_string());
        }
        for name in self.functions.keys() {
            names.push(name.to_string());
        }
        // Builtins not in env.functions
        for b in crate::check::OUTPUT_ABORT_BUILTINS.iter().map(|(b, _)| *b).chain(["to_string"]) {
            names.push(b.to_string());
        }
        // Stdlib module-qualified function names (e.g. "string.trim", "list.map")
        for &module in crate::stdlib::STDLIB_MODULES {
            for func in crate::stdlib::module_functions(module) {
                names.push(format!("{}.{}", module, func));
            }
        }
        // Every caller feeds a did-you-mean: a `__`-prefixed fn is an internal
        // carrier (`int.__to_uint16`), never a name to suggest.
        names.retain(|n| !n.rsplit('.').next().is_some_and(|last| last.starts_with("__")));
        names
    }

    /// A selectively imported bare name that the module declares as a
    /// top-level `let` (`import self.k.{LIMIT}`, #3388): the module and the
    /// `module.NAME` key the let is registered under. The checker and the
    /// lowering both read the bare name through this one question, so the
    /// type check and the IR name the same let.
    pub fn selective_top_let(&self, name: &Sym) -> Option<(Sym, Sym)> {
        let module = *self.import_table.direct.get(name)?;
        let key = sym(&format!("{}.{}", module.as_str(), name.as_str()));
        self.top_lets.contains_key(&key).then_some((module, key))
    }

    pub(crate) fn admit_selected_vars(&mut self) {
        let selected: Vec<Sym> = self.import_table.direct.keys().copied().collect();
        for name in selected {
            let is_var = self.selective_top_let(&name).is_some_and(|(_, key)| self.mutable_top_lets.contains(&key));
            if is_var && !self.top_lets.contains_key(&name) {
                self.set_mutability(name, true, Some(MutableDecl::TopLevel));
            }
        }
    }

    /// The module a selectively imported bare CALL `name(..)` is a fn of
    /// (`import json.{parse}` → `json`). A name the module declares as a
    /// variant constructor (#3384) or a top-level `let` (#3388) and NOT as a
    /// fn is no module fn call: the checker resolves it as that constructor /
    /// let, and the lowering must too — routing it to `module.Name` named a
    /// function that does not exist (IR verify: unknown function). A name the
    /// module declares as none of these keeps the module call, so an unknown
    /// name is reported where it always was.
    pub fn selective_fn_module(&self, name: &Sym) -> Option<Sym> {
        let module = *self.import_table.direct.get(name)?;
        let names_fn = crate::stdlib::lookup_sig(module.as_str(), name.as_str()).is_some()
            || self.functions.contains_key(&sym(&format!("{}.{}", module.as_str(), name.as_str())));
        let names_other = self.lookup_ctor_owned(name, module.as_str()).is_some()
            || self.selective_top_let(name).is_some();
        (names_fn || !names_other).then_some(module)
    }

    /// Where `name` is declared, as a `(line, col)` of the file being checked
    /// (`cur_mod`, `None` for the entry program) — or `None` when it is
    /// declared in another file. The span is a position in the DECLARING
    /// file: a stdlib or imported module fn's line drawn as a secondary label
    /// over the caller's file underlined an unrelated line of it (#4271).
    pub fn fn_decl_span_in(&self, name: &Sym, cur_mod: Option<&str>) -> Option<(usize, usize)> {
        let site = self.fn_decl_spans.get(name)?;
        (site.module.as_ref().map(|m| m.as_str()) == cur_mod).then_some((site.line, site.col))
    }

    /// Resolve a bare variant-constructor name to its (type name, case). Returns
    /// the FIRST registered candidate (deterministic). When the name is ambiguous
    /// (`ctor_candidate_count > 1`) callers should report it; this fallback keeps
    /// type checking from cascading.
    pub fn lookup_ctor(&self, name: &Sym) -> Option<(Sym, VariantCase)> {
        self.constructors.get(name).and_then(|cands| cands.first().map(|(t, _m, c)| (*t, c.clone())))
    }

    /// Like `lookup_ctor`, but only among candidates OWNED by `module` — the
    /// qualified-access question: `mod.Ctor` must resolve inside `mod` alone,
    /// never to another module's same-named constructor that happened to
    /// register first (almide#1426, edit-locality hunt V3).
    pub fn lookup_ctor_owned(&self, name: &Sym, module: &str) -> Option<(Sym, VariantCase)> {
        let cands = self.constructors.get(name)?;
        cands.iter()
            .find(|(_, owner, _)| owner.map_or(false, |o| o.as_str() == module))
            .map(|(t, _m, c)| (*t, c.clone()))
    }

    /// Like `lookup_ctor`, but when the constructor name is ambiguous across
    /// packages, prefer the candidate declared in `cur_mod` (#413) and return its
    /// type name QUALIFIED with that owner (`mod.Type`) so the construction's `.ty`
    /// is the namespaced enum. A module's own bare `Active` means *its* `Active`.
    ///
    /// Only candidates VISIBLE from the current file take part (#2636): the
    /// file's own, a bundled module's, or one owned by a module this file
    /// imports. A case declared by a module the file never imports — a
    /// transitive dependency — does not resolve here, and a type the file
    /// declares itself under the same bare name is never overridden by
    /// another module's case (`type Stop = { .. }` beside a dependency's
    /// `| Stop`); that case stays reachable qualified, `finish.Stop`.
    pub fn lookup_ctor_in(&self, name: &Sym, cur_mod: Option<&str>) -> Option<(Sym, VariantCase)> {
        let cands = self.constructors.get(name)?;
        let owned = cands.iter().find(|(_, owner, _)| Self::ctor_owner_is_file(*owner, cur_mod));
        let pick = match owned {
            Some(p) => p,
            None if self.import_table.declared_types.contains(name) => return None,
            None => cands.iter().find(|(_, owner, _)| self.ctor_owner_visible(*owner, cur_mod))?,
        };
        let (t, owner, c) = pick;
        Some((Self::owner_qualified(*t, *owner), c.clone()))
    }

    /// Qualify a candidate's type with its owner so the resolved `.ty` carries
    /// the namespaced enum (`mod.Type`) — unless already qualified or owned by
    /// stdlib.
    fn owner_qualified(t: Sym, owner: Option<Sym>) -> Sym {
        match owner {
            Some(o) if !t.as_str().contains('.') && !almide_lang::stdlib_info::is_bundled_module(o.as_str())
                => sym(&format!("{}.{}", o.as_str(), t.as_str())),
            _ => t,
        }
    }

    /// Resolve a constructor name as the source WROTE it (#3176). `mod.Ctor`
    /// names a case of `mod` alone: the table is keyed by the bare name, so a
    /// bare-key lookup answered `draw.Pane { .. }` with `shapes.Pane` — another
    /// imported module's case — and a module's record type of that name was
    /// never reached. A bare name takes `lookup_ctor_in`'s visibility rules; a
    /// qualifier that names no module keeps that bare resolution.
    pub fn lookup_ctor_written(&self, written: &str, cur_mod: Option<&str>) -> Option<(Sym, VariantCase)> {
        let Some((m, bare)) = written.rsplit_once('.') else {
            return self.lookup_ctor_in(&sym(written), cur_mod);
        };
        match self.import_table.resolve(m) {
            Some(module) => {
                let cands = self.constructors.get(&sym(bare))?;
                let (t, owner, c) = cands.iter().find(|(_, owner, _)| *owner == Some(module))?;
                Some((Self::owner_qualified(*t, *owner), c.clone()))
            }
            None => self.lookup_ctor_in(&sym(bare), cur_mod),
        }
    }

    /// Can a bare constructor owned by `owner` be named from the file being
    /// checked or lowered (`cur_mod`, `None` for the entry program)? Its own
    /// module, a bundled module, or a module in the file's import table —
    /// never a module it reaches only through another import (#2636). An
    /// unowned candidate is the entry program's, visible only there.
    fn ctor_owner_visible(&self, owner: Option<Sym>, cur_mod: Option<&str>) -> bool {
        Self::ctor_owner_is_file(owner, cur_mod)
            || owner.is_some_and(|o| {
                almide_lang::stdlib_info::is_bundled_module(o.as_str())
                    || self.import_table.accessible.contains(&o)
            })
    }

    /// Is a constructor owned by `owner` the file's OWN (`cur_mod`, `None`
    /// for the entry program)? A module's cases register under its name. The
    /// entry program's register unowned — or under the root scope `self` when
    /// the type shadows a stdlib-owned name (#1828: `type HttpRequest = | ..`).
    fn ctor_owner_is_file(owner: Option<Sym>, cur_mod: Option<&str>) -> bool {
        match (owner, cur_mod) {
            (None, None) => true,
            (Some(o), None) => o.as_str() == crate::canonicalize::resolve::ROOT_TYPE_SCOPE,
            (Some(o), Some(m)) => o.as_str() == m,
            (None, Some(_)) => false,
        }
    }

    /// The candidates of a bare constructor name visible from `cur_mod`, as
    /// `(type, owner)` — the ones `lookup_ctor_in` chooses among, so an
    /// ambiguity is judged over the same set the resolution uses (#2636).
    pub fn visible_ctor_candidates(&self, name: &Sym, cur_mod: Option<&str>) -> Vec<(Sym, Option<Sym>)> {
        let visible: Vec<(Sym, Option<Sym>)> = self.constructors.get(name).map_or_else(Vec::new, |c| {
            c.iter().filter(|(_, owner, _)| self.ctor_owner_visible(*owner, cur_mod)).map(|(t, m, _c)| (*t, *m)).collect()
        });
        // The file's own candidates are the name's meaning here, as
        // `lookup_ctor_in` picks them: an import's same-named case competes
        // only when the file declares none (#3176 — the entry program's
        // `type Mine = | Pair(..)` beside an import's `| Pair`).
        let own: Vec<(Sym, Option<Sym>)> = visible.iter().copied()
            .filter(|(_, owner)| Self::ctor_owner_is_file(*owner, cur_mod)).collect();
        if own.is_empty() { visible } else { own }
    }

    /// Does `cur_mod` itself declare this constructor? When it does,
    /// `lookup_ctor_in` picks that candidate deterministically, so the bare
    /// name is unambiguous inside that module however many sibling packages
    /// reuse it (#413). `None` (the entry program) owns nothing.
    pub fn ctor_owned_by(&self, name: &Sym, cur_mod: Option<&str>) -> bool {
        let Some(m) = cur_mod else { return false };
        self.constructors.get(name).is_some_and(|cands| {
            cands.iter().any(|(_, owner, _)| owner.is_some_and(|o| o.as_str() == m))
        })
    }

    /// How many variant types declare this constructor name (1 = unambiguous,
    /// >1 = ambiguous, e.g. a local type and a dependency share the name).
    pub fn ctor_candidate_count(&self, name: &Sym) -> usize {
        self.constructors.get(name).map_or(0, |c| c.len())
    }

    /// The variant type names that declare this constructor, for an ambiguity
    /// diagnostic that lists `Type::Ctor` qualifications to disambiguate.
    pub fn ctor_candidate_types(&self, name: &Sym) -> Vec<Sym> {
        self.constructors.get(name).map_or_else(Vec::new, |c| c.iter().map(|(t, _m, _c)| *t).collect())
    }

    pub fn resolve_named(&self, ty: &Ty) -> Ty {
        self.resolve_named_with_seen(ty, &mut std::collections::HashSet::new())
    }

    fn resolve_named_with_seen(&self, ty: &Ty, seen: &mut std::collections::HashSet<Sym>) -> Ty {
        match ty {
            Ty::Named(name, args) => {
                // Cycle detection: prevent infinite recursion on recursive type aliases
                if !seen.insert(*name) {
                    return ty.clone();
                }
                if let Some(resolved) = self.types.get(name) {
                    if args.is_empty() {
                        resolved.clone()
                    } else {
                        // Build substitution from generic params to concrete args
                        // Extract generic param names from the resolved type's TypeVars
                        let mut param_names = Vec::new();
                        Self::collect_typevars(resolved, &mut param_names);
                        let bindings: std::collections::HashMap<_, _> = param_names.iter()
                            .zip(args.iter())
                            .map(|(name, arg)| (*name, arg.clone()))
                            .collect();
                        if bindings.is_empty() { resolved.clone() } else { substitute(resolved, &bindings) }
                    }
                } else {
                    ty.clone()
                }
            }
            _ => ty.clone(),
        }
    }

    /// Collect unique TypeVar names from a type in the order they first appear.
    /// Uses Ty::children() for uniform traversal.
    pub fn collect_typevars(ty: &Ty, out: &mut Vec<Sym>) {
        if let Ty::TypeVar(name) = ty {
            if !out.contains(name) {
                out.push(*name);
            }
            return;
        }
        for child in ty.children() {
            Self::collect_typevars(child, out);
        }
    }
}
