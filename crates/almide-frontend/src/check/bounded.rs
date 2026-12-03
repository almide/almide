use almide_base::span::Span as BSpan;
use almide_lang::types::constructor::TypeConstructorId;

// The @bounded profile checker — ALS §B (ADR-0017), diagnostics E070–E078.
//
// `@bounded` marks a fn as belonging to the BOUNDED PROFILE: statically
// bounded time and storage, a closed acyclic call graph, capability-bounded
// effects. The profile is a SUBSET, not a dialect (ALS-B2): the attribute
// changes nothing about types, values or observable behaviour — it only
// widens what the checker rejects, and only INSIDE attributed functions.
//
// Every rule below is normative in docs/specs/als/bounded.md (canonical copy
// in almide/als) and pinned by tests/diagnostics/e07x-bounded-*; the message
// shape is `<construct> is not admissible in a @bounded function` with the
// hint each section names.

impl Checker {
    pub(crate) fn check_bounded_profile(&mut self, program: &ast::Program) {
        use std::collections::HashMap;
        // #567 `--profile critical`: the same profile, applied to EVERY fn
        // (no attribute needed) with capabilities deny-all + `--allow` grants.
        // Critical only WIDENS what is rejected, so the subset property
        // (critical-valid ⇒ normal-valid) holds by construction.
        let critical = self.profile_critical;
        // the user fn index: name -> (is_bounded, body) — the call-graph nodes
        let mut fns: HashMap<&str, (bool, Option<&ast::Expr>)> = HashMap::new();
        for decl in &program.decls {
            if let ast::Decl::Fn { name, attrs, body, .. } = decl {
                let is_bounded =
                    critical || attrs.iter().any(|a| a.name.as_str() == "bounded");
                fns.insert(name.as_str(), (is_bounded, body.as_ref()));
            }
        }
        if !fns.values().any(|(b, _)| *b) {
            return;
        }
        let mut diags: Vec<Diagnostic> = Vec::new();
        // #4008: an `@extern` fn's body is foreign code — outside the
        // memory-safety guarantee, so critical refuses the declaration itself.
        if critical {
            for decl in &program.decls {
                if let ast::Decl::Fn { name, extern_attrs, span, .. } = decl
                    && !extern_attrs.is_empty()
                {
                    diags.push(memory_unsafe_err(
                        "an `@extern` function is outside the memory-safety guarantee and is not admissible under `--profile critical`",
                        name.as_str(),
                        *span,
                    ));
                }
            }
        }
        // #4871: each user fn's allocation summary, computed by reach and
        // shared by every fn's walk (`None` while it is being computed).
        let alloc_memo: std::cell::RefCell<HashMap<String, Option<bool>>> = Default::default();
        for decl in &program.decls {
            let ast::Decl::Fn { name, attrs, body: Some(body), span, .. } = decl else {
                continue;
            };
            if !critical && !attrs.iter().any(|a| a.name.as_str() == "bounded") {
                continue;
            }
            // ALS-B6 / E073: the reachable call graph must be a DAG — a DFS
            // from this fn over user-fn edges that revisits it is recursion
            if user_call_cycle(name.as_str(), &fns, self) {
                diags.push(bounded_err(
                    "recursion is not admissible in a @bounded function",
                    "the reachable call graph must be a DAG — replace the recursion with a counted loop",
                    "E073",
                    name.as_str(),
                    *span,
                ));
            }
            let mut cx = BoundedCx {
                checker: self,
                diags: &mut diags,
                fns: &fns,
                fn_name: name.as_str(),
                fn_span: *span,
                consts: Vec::new(),
                loop_depth: 0,
                alloc_memo: &alloc_memo,
            };
            cx.walk_expr(body);
        }
        for mut d in diags {
            if d.file.is_none() {
                d.file = self.source_file.clone();
            }
            // Under critical the author wrote NO attribute — a message telling
            // them about `@bounded` would name a construct they never used.
            // Same rules, same codes; only the addressing is rewritten.
            if critical {
                d.message = d
                    .message
                    .replace("in a @bounded function", "under `--profile critical`");
                d.context = d.context.replace("@bounded fn", "fn");
                d.hint = d
                    .hint
                    .replace("mark the callee @bounded, or use", "use")
                    .replace(
                        "the profile's declared capability is standard output only",
                        "capabilities start deny-all — grant one with --allow IO|Net|Env|Time|Rand|Process",
                    );
            }
            self.diagnostics.push(d);
        }
    }
}

/// Pure stdlib modules a @bounded fn may call FIRST-ORDER members of (ALS-B7).
/// `hash` reaches intrinsics, but the intrinsics are computations
/// (FNV/SHA over bytes) with no host effect; `path` is string
/// arithmetic on separators and never touches the filesystem.
const BOUNDED_PURE_MODULES: &[&str] = &[
    "int", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32", "uint64", "float",
    "float32", "float64", "bool", "string", "list", "map", "set", "math", "option", "result", "value",
    "json", "bytes", "regex", "matrix", "hex", "base64", "url", "html", "hash", "path",
];

/// Effect / host-reaching modules E076 rejects outright (ALS-B9); `io` is
/// special-cased to its print family, the bare `println` builtins are allowed.
/// `compute` / `duration` are the ADR-0001 clock constructors (compiler-known,
/// `time_units::TIME_MODULES`) and `fan` the scheduling primitive — none is a
/// registry module, so `bounded_tables_name_real_modules` admits them by name.
/// `prim` is the raw-memory floor; nothing bounded may reach it directly.
const BOUNDED_DENIED_MODULES: &[&str] = &[
    "env", "fs", "http", "net", "unix", "process", "random", "uuid", "zlib", "datetime", "args",
    "testing", "fan", "compute", "duration", "prim", "ffi",
];

/// #4008: is `m.f` outside the memory-safety guarantee? Declared once, at the
/// functions (`@memory_unsafe` in stdlib/ffi.almd and on the deprecated
/// `bytes` raw-pointer spellings). `--profile critical` refuses such a call
/// with E100, and no `--allow` grants it back.
pub fn is_memory_unsafe_call(m: &str, f: &str) -> bool {
    almide_lang::stdlib_info::is_memory_unsafe_stdlib_fn(m, f)
}

/// E100 (#4008): a construct outside the memory-safety guarantee under
/// `--profile critical`. Not an ALS §B rule (E070–E079): the plain `@bounded`
/// attribute does not raise it; the critical profile does.
fn memory_unsafe_err(msg: &str, fn_name: &str, span: Option<BSpan>) -> Diagnostic {
    let mut d = Diagnostic::error(
        msg.to_string(),
        "the critical profile admits only code inside the memory-safety guarantee — keep raw-address and foreign code in a module that is not checked with `--profile critical`".to_string(),
        format!("fn {}()", fn_name),
    )
    .with_code("E100");
    if let Some(s) = span {
        d.line = Some(s.line);
        d.col = Some(s.col);
        d.end_col = Some(s.end_col);
    }
    d
}

/// `--allow` capability names → the modules a grant un-denies (#567). Kept
/// beside the denied set so a grant cannot name a module the profile never
/// denies. The vocabulary is the effect-inference capability set minus `Fan`:
/// `fan.*` scheduling stays outside the critical profile until the
/// component-model async mapping gives its arms a bounded-cost story (#1628).
pub const CAPABILITY_GRANTS: &[(&str, &[&str])] = &[
    ("IO", &["io", "fs"]),
    ("Net", &["http", "net", "unix"]),
    ("Env", &["env", "args"]),
    ("Time", &["datetime", "duration"]),
    ("Rand", &["random", "uuid"]),
    ("Process", &["process"]),
];

/// The effect categories a registry module is declared to reach when neither
/// table above decides it: the module's row of the effect table
/// (`almide_ir::effect`). A module added with an effect row is then denied by
/// that declaration, and granted by its category's name, with no row here
/// (`kv` is `KV`).
fn declared_effects(m: &str) -> &'static [almide_ir::effect::Effect] {
    use almide_ir::effect::ModuleEffects;
    if m == "io" || BOUNDED_PURE_MODULES.contains(&m) || BOUNDED_DENIED_MODULES.contains(&m) {
        return &[];
    }
    match almide_ir::effect::module_effects(m) {
        Some(ModuleEffects::All(es) | ModuleEffects::EffectFns(es)) => es,
        Some(ModuleEffects::Pure) | None => &[],
    }
}

/// Does the profile deny `m` outright (ALS-B9, E076): a listed module, or one
/// the effect table declares host-reaching?
fn is_denied_module(m: &str) -> bool {
    BOUNDED_DENIED_MODULES.contains(&m) || !declared_effects(m).is_empty()
}

/// The modules `--allow <cap>` un-denies: the table's row, or, for a name the
/// table does not list, every registry module whose declared effect
/// categories that name grants (ADR-0026's `[permissions].allow` names).
/// None when the name grants nothing.
pub fn granted_modules(cap: &str) -> Option<Vec<&'static str>> {
    if let Some((_, mods)) = CAPABILITY_GRANTS.iter().find(|(c, _)| *c == cap) {
        return Some(mods.to_vec());
    }
    let grants = almide_ir::effect::Effect::granted_by(cap)?;
    // A module may be in both registry lists; it is granted once.
    let mut mods: Vec<&'static str> = Vec::new();
    for m in almide_lang::stdlib_info::STDLIB_MODULES.iter().chain(almide_lang::stdlib_info::BUNDLED_MODULES).copied() {
        let es = declared_effects(m);
        if !es.is_empty() && es.iter().all(|e| grants.contains(e)) && !mods.contains(&m) {
            mods.push(m);
        }
    }
    (!mods.is_empty()).then_some(mods)
}

/// Every name `--allow` takes: the table's, then each effect category that
/// grants a module by declaration.
pub fn capability_names() -> Vec<&'static str> {
    let mut names: Vec<&'static str> = CAPABILITY_GRANTS.iter().map(|(c, _)| *c).collect();
    for e in almide_ir::effect::Effect::ALL {
        if !names.contains(&e.name()) && granted_modules(e.name()).is_some() {
            names.push(e.name());
        }
    }
    names
}

#[cfg(test)]
mod bounded_tables_tests {
    use super::{BOUNDED_DENIED_MODULES, BOUNDED_PURE_MODULES, CAPABILITY_GRANTS};
    use almide_lang::stdlib_info::{BUNDLED_MODULES, STDLIB_MODULES};
    use almide_lang::time_units::TIME_MODULES;

    /// Modules a program can actually name: the registry plus the
    /// compiler-known pseudo-modules the checker resolves by hand.
    fn is_nameable(m: &str) -> bool {
        STDLIB_MODULES.contains(&m)
            || BUNDLED_MODULES.contains(&m)
            || TIME_MODULES.iter().any(|(t, _)| *t == m)
            || m == "fan"
    }

    /// A row naming a module nothing resolves is dead text that reads as
    /// policy. The denied set carried `log` and `time`, the pure set `tuple`,
    /// `bool` and `char`, and `--allow IO` granted `log` — six names no program
    /// could ever spell, each looking like a decision someone had made.
    #[test]
    fn bounded_tables_name_real_modules() {
        let mut phantom = Vec::new();
        for m in BOUNDED_PURE_MODULES.iter().chain(BOUNDED_DENIED_MODULES) {
            if !is_nameable(m) {
                phantom.push(format!("profile table: {m}"));
            }
        }
        for (cap, mods) in CAPABILITY_GRANTS {
            for m in *mods {
                if !is_nameable(m) {
                    phantom.push(format!("--allow {cap}: {m}"));
                }
                if *m != "io" && !BOUNDED_DENIED_MODULES.contains(m) {
                    phantom.push(format!("--allow {cap}: {m} is never denied, so the grant is a no-op"));
                }
            }
        }
        assert!(phantom.is_empty(), "names that resolve to no module:\n{}", phantom.join("\n"));
    }

    /// Every registry module is classified pure or denied (or is `io`, the
    /// print-family special case), so a new host-reaching module cannot slip
    /// past the profile unclassified. A module the effect table declares
    /// `Pure` and the profile does not list (`deque`, `heap`) is decided, not
    /// fallen through: it reaches no host, and its calls are E074 until its
    /// functions are shown to fit the profile. The pure list only shrinks
    /// (proofs/name-keyed-sites.toml), so it is not where a new module goes.
    #[test]
    fn every_registry_module_is_classified() {
        let unclassified: Vec<&str> = STDLIB_MODULES
            .iter()
            .chain(BUNDLED_MODULES)
            .copied()
            .filter(|m| {
                *m != "io"
                    && !BOUNDED_PURE_MODULES.contains(m)
                    && !super::is_denied_module(m)
                    && almide_ir::effect::module_effects(m) != Some(almide_ir::effect::ModuleEffects::Pure)
            })
            .collect();
        assert!(unclassified.is_empty(), "registry modules the profile does not classify: {unclassified:?}");
        // A module denied by its effect row alone is granted by its
        // category's name, so denying it never strands a program that is
        // entitled to it.
        let ungrantable: Vec<&str> = STDLIB_MODULES
            .iter()
            .chain(BUNDLED_MODULES)
            .copied()
            .filter(|m| {
                let es = super::declared_effects(m);
                !es.is_empty() && !es.iter().any(|e| super::granted_modules(e.name()).is_some_and(|ms| ms.contains(m)))
            })
            .collect();
        assert!(ungrantable.is_empty(), "modules denied by declaration that no --allow name grants: {ungrantable:?}");
        assert_eq!(super::granted_modules("KV"), Some(vec!["kv"]));
        assert!(super::capability_names().contains(&"KV"));
        assert_eq!(super::granted_modules("NoSuchCapability"), None);
        let both: Vec<&&str> = BOUNDED_PURE_MODULES
            .iter()
            .filter(|m| BOUNDED_DENIED_MODULES.contains(m))
            .collect();
        assert!(both.is_empty(), "modules both pure and denied: {both:?}");
    }

    /// Decision row bounded.member-module-gate (#4827): a member the profile
    /// admits as pure is one the effect classification charges nothing, and
    /// a fn charged nothing reaches no host op (almide-ir effect.rs
    /// `a_fn_charged_no_category_reaches_no_declared_host_op`). So a
    /// pure-listed module is one the classification calls `Pure`: a plain fn
    /// of it reaching a prim host op cannot be admitted, whatever its name.
    #[test]
    fn every_bounded_pure_module_is_classified_pure() {
        let not_pure: Vec<&&str> = BOUNDED_PURE_MODULES
            .iter()
            .filter(|m| almide_ir::effect::module_effects(m) != Some(almide_ir::effect::ModuleEffects::Pure))
            .collect();
        assert!(not_pure.is_empty(), "the @bounded pure list names modules the effect classification does not call Pure: {not_pure:?}");
    }
}

/// #4855: does a value of this type hold a block of its own? An `Option` /
/// `Result` of scalars is a tag and a scalar (`list.get(xs, i) ?? 0`); every
/// other non-scalar shape, and any type not yet known, is read as allocating.
fn ty_allocates(t: &Ty) -> bool {
    match t {
        Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, args) => args.iter().any(ty_allocates),
        other => almide_lang::types::is_heap_ty(other),
    }
}

/// ADR-0038: does a value of this type have a DIRECT SINK WRITER — can an
/// output line write it to the stream as it is, without first building a
/// String, on every target? A closed predicate over the type constructors,
/// admitting only what both lowerings write with no allocation per line
/// (measured: the native ALMIDE_ALLOC_COUNT and wasm ALMIDE_WASM_ALLOC_COUNT
/// counters): the signed ints, the unsigned ints up to 32 bits, and `Bool`.
/// Every other type answers false (fail closed): a record, a variant, a
/// container, an `Option`, a type variable, an unknown type, and — until
/// their sink writers exist — `String` (the gathered write), `UInt64` (its
/// native text is still built as a String) and the Floats (the wasm float
/// printer still returns a String block).
pub(crate) fn ty_has_sink_writer(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int
            | Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::Bool
    )
}

/// ALS-B8 / E075: what each bundled stdlib fn's `@sized_by(p, …)` declares —
/// module -> fn -> the indices of the parameters its result's size is bounded
/// by. A named Int parameter is an amplifier (`string.repeat(s, n)`: the
/// result grows with `n`), refused under @bounded when its argument is not a
/// compile-time constant; named heap parameters bound the result by an input
/// the caller already holds (`string.slice(s, a, b)`). Only the stdlib's own
/// declarations are read (owner ruling 2026-11-22). The second map holds every
/// name a declaration gives that is not one of its fn's parameters — kept so a
/// test can refuse a misspelt declaration instead of reading it as "none".
type SizedByTable = (HashMap<&'static str, HashMap<String, Vec<usize>>>, Vec<String>);

fn stdlib_sized_by() -> &'static SizedByTable {
    use std::sync::OnceLock;
    static TABLE: OnceLock<SizedByTable> = OnceLock::new();
    TABLE.get_or_init(|| {
        let mut out = HashMap::new();
        let mut unknown = Vec::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(src) = crate::stdlib::get_bundled_source(module) else { continue };
            if !src.contains("@sized_by") {
                continue;
            }
            let Some(prog) = almide_lang::parse_cached(src) else { continue };
            let mut t = HashMap::new();
            for d in &prog.decls {
                let ast::Decl::Fn { name, attrs, params, .. } = d else { continue };
                for a in attrs.iter().filter(|a| a.name.as_str() == "sized_by") {
                    let slots: &mut Vec<usize> = t.entry(name.to_string()).or_default();
                    for arg in &a.args {
                        let p = match &arg.value {
                            ast::AttrValue::Ident { name } => name.to_string(),
                            ast::AttrValue::String { value } => value.clone(),
                            _ => String::new(),
                        };
                        match params.iter().position(|q| q.name.as_str() == p) {
                            Some(i) if !slots.contains(&i) => slots.push(i),
                            Some(_) => {}
                            None => unknown.push(format!("{module}.{name}: `{p}`")),
                        }
                    }
                }
            }
            if !t.is_empty() {
                out.insert(module, t);
            }
        }
        (out, unknown)
    })
}

/// In-loop allocating calls (ALS-B4).
const BOUNDED_ALLOC_CALLS: &[&str] = &[
    "list.push", "string.push", "bytes.push", "list.concat", "string.concat", "list.append",
    "map.set", "set.insert", "bytes.append",
];

/// The `float.*` members that COMPUTE on Floats (ALS-B10 / E077): the
/// former `math.fpow` / `fmin` / `fmax` computations moved here (R-math-01). The
/// rest of `float.*` observes a Float (`to_string`, `sign`, ...).
const BOUNDED_FLOAT_COMPUTE_CALLS: &[&str] = &["float.pow", "float.min", "float.max"];

fn bounded_err(
    msg: &str,
    hint: &str,
    code: &'static str,
    fn_name: &str,
    span: Option<BSpan>,
) -> Diagnostic {
    let d = Diagnostic::error(
        msg.to_string(),
        hint.to_string(),
        format!("@bounded fn {}()", fn_name),
    );
    // spelled as literals so the diagnostic-coverage scanner sees each code
    let mut d = match code {
        "E070" => d.with_code("E070"),
        "E071" => d.with_code("E071"),
        "E072" => d.with_code("E072"),
        "E073" => d.with_code("E073"),
        "E074" => d.with_code("E074"),
        "E075" => d.with_code("E075"),
        "E076" => d.with_code("E076"),
        "E077" => d.with_code("E077"),
        _ => d.with_code("E078"),
    };
    if let Some(s) = span {
        d.line = Some(s.line);
        d.col = Some(s.col);
        d.end_col = Some(s.end_col);
    }
    d
}

/// DFS over USER-fn call edges: does any path from `start` revisit `start`?
fn user_call_cycle<'a>(
    start: &str,
    fns: &std::collections::HashMap<&'a str, (bool, Option<&'a ast::Expr>)>,
    ck: &Checker,
) -> bool {
    // The edges are the calls BoundedCx::check_call judges as direct calls of
    // a user fn, in every form it judges them: a call, a pipe stage (`x |> f`
    // is `f(x)`; `x |> f(a)` is itself a Call node) and UFCS through a value
    // receiver (`p.f()` is `f(p)`, check_call_member).
    fn edges<'a>(
        body: &'a ast::Expr,
        fns: &std::collections::HashMap<&'a str, (bool, Option<&'a ast::Expr>)>,
        ck: &Checker,
        out: &mut Vec<&'a str>,
    ) {
        ast::visit_expr(body, &mut |e| {
            let mut callee = match &e.kind {
                ast::ExprKind::Call { callee, .. } => &**callee,
                ast::ExprKind::Pipe { right, .. } => &**right,
                _ => return,
            };
            while let ast::ExprKind::Unwrap { expr } | ast::ExprKind::Try { expr } = &callee.kind {
                callee = &**expr;
            }
            // #4878: an edge is a callee the checker bound to a top-level
            // fn; one bound to a local value is an indirect call (E074).
            if ck.value_callees.contains(&callee.id) {
                return;
            }
            let name = match &callee.kind {
                ast::ExprKind::Ident { name } => name.as_str(),
                ast::ExprKind::Member { object, field }
                    if matches!(object.kind, ast::ExprKind::Ident { .. })
                        && ck.type_map.contains_key(&object.id) =>
                {
                    field.as_str()
                }
                _ => return,
            };
            if let Some((k, _)) = fns.get_key_value(name) {
                out.push(k);
            }
        });
    }
    let mut stack = vec![start];
    let mut seen: Vec<&str> = Vec::new();
    let mut first = true;
    while let Some(f) = stack.pop() {
        if !first && f == start {
            return true;
        }
        first = false;
        if seen.contains(&f) {
            continue;
        }
        seen.push(f);
        if let Some((_, Some(body))) = fns.get(f) {
            let mut es = Vec::new();
            edges(body, fns, ck, &mut es);
            for e in es {
                if e == start {
                    return true;
                }
                stack.push(e);
            }
        }
    }
    false
}

struct BoundedCx<'a, 'c> {
    checker: &'c Checker,
    diags: &'a mut Vec<Diagnostic>,
    fns: &'a std::collections::HashMap<&'a str, (bool, Option<&'a ast::Expr>)>,
    fn_name: &'a str,
    fn_span: Option<BSpan>,
    /// let-bound names currently known to be integer literals (ALS-B3's
    /// "constant-foldable from a literal"); shadowing/mutation removes them
    consts: Vec<String>,
    loop_depth: u32,
    /// #4871: user fn -> does a call to it allocate (by reach)?
    alloc_memo: &'a std::cell::RefCell<std::collections::HashMap<String, Option<bool>>>,
}

impl BoundedCx<'_, '_> {
    fn err(&mut self, msg: &str, hint: &str, code: &'static str, span: Option<BSpan>) {
        self.diags.push(bounded_err(
            msg,
            hint,
            code,
            self.fn_name,
            span.or(self.fn_span),
        ));
    }

    /// #567: is this effect module GRANTED under `--profile critical`?
    /// Always false in plain `@bounded` mode (its capability is fixed at
    /// standard output only — ALS-B9), so attribute-mode behaviour is
    /// untouched.
    fn module_granted(&self, m: &str) -> bool {
        self.checker.profile_critical
            && self.checker.critical_allow.iter().any(|g| g == m)
    }

    fn is_const_int(&self, e: &ast::Expr) -> bool {
        match &e.kind {
            ast::ExprKind::Int { .. } => true,
            ast::ExprKind::Unary { op, operand } if op.as_str() == "-" => self.is_const_int(operand),
            ast::ExprKind::Ident { name } => self.consts.iter().any(|c| c == name.as_str()),
            _ => false,
        }
    }

    fn expr_is_float(&self, e: &ast::Expr) -> bool {
        matches!(
            self.checker.type_map.get(&e.id),
            Some(Ty::Float | Ty::Float64 | Ty::Float32)
        )
    }

    fn expr_is_heap(&self, e: &ast::Expr) -> bool {
        matches!(
            self.checker.type_map.get(&e.id),
            Some(Ty::String)
                | Some(Ty::Applied(
                    TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Set,
                    _
                ))
        )
    }

    fn walk_stmts(&mut self, stmts: &[ast::Stmt]) {
        let const_mark = self.consts.len();
        for st in stmts {
            match st {
                ast::Stmt::Let { name, value, .. } => {
                    self.walk_expr(value);
                    self.consts.retain(|c| c != name.as_str());
                    if self.is_const_int(value) {
                        self.consts.push(name.as_str().to_string());
                    }
                }
                ast::Stmt::Var { name, value, .. } => {
                    self.walk_expr(value);
                    self.consts.retain(|c| c != name.as_str());
                }
                ast::Stmt::LetDestructure { value, .. } => self.walk_expr(value),
                ast::Stmt::Assign { name, value, span } => {
                    self.consts.retain(|c| c != name.as_str());
                    // ALS-B4: growing a heap binding inside the loop is a
                    // per-iteration allocation whichever way it is spelled
                    if self.loop_depth > 0 && self.expr_is_heap(value) {
                        if let ast::ExprKind::Binary { op, .. } = &value.kind {
                            if op.as_str() == "+" {
                                self.err(
                                    "allocation inside a counted loop is not admissible in a @bounded function",
                                    "allocate outside the loop and keep the loop body allocation-free",
                                    "E071",
                                    *span,
                                );
                            }
                        }
                    }
                    self.walk_expr(value);
                }
                ast::Stmt::IndexAssign { index, value, .. } => {
                    self.walk_expr(index);
                    self.walk_expr(value);
                }
                ast::Stmt::FieldAssign { value, .. } => self.walk_expr(value),
                ast::Stmt::Guard { cond, else_, span } => {
                    // ALS-B11 / E078: a guard inside a counted loop body is an
                    // early exit past the iteration bound
                    if self.loop_depth > 0 {
                        self.err(
                            "a guard inside a counted loop is not admissible in a @bounded function",
                            "move the guard outside the loop and keep each iteration total",
                            "E078",
                            *span,
                        );
                    }
                    self.walk_expr(cond);
                    self.walk_expr(else_);
                }
                ast::Stmt::GuardLet { scrutinee, else_, span, .. } => {
                    if self.loop_depth > 0 {
                        self.err(
                            "a guard inside a counted loop is not admissible in a @bounded function",
                            "move the guard outside the loop and keep each iteration total",
                            "E078",
                            *span,
                        );
                    }
                    self.walk_expr(scrutinee);
                    self.walk_expr(else_);
                }
                ast::Stmt::Expr { expr, .. } => self.walk_expr(expr),
                ast::Stmt::Comment { .. } | ast::Stmt::Error { .. } => {}
            }
        }
        self.consts.truncate(const_mark);
    }

    fn walk_expr(&mut self, e: &ast::Expr) {
        match &e.kind {
            ast::ExprKind::While { cond, body } => {
                // ALS-B3 / E070: `while` has no static trip count
                self.err(
                    "a `while` loop is not admissible in a @bounded function",
                    "use a counted range — `for i in a..<b` with compile-time-constant bounds (counted range)",
                    "E070",
                    e.span,
                );
                self.walk_expr(cond);
                self.loop_depth += 1;
                self.walk_stmts(body);
                self.loop_depth -= 1;
            }
            ast::ExprKind::ForIn { iterable, body, .. } => {
                let counted = match &iterable.kind {
                    ast::ExprKind::Range { start, end, .. } => {
                        self.is_const_int(start) && self.is_const_int(end)
                    }
                    _ => false,
                };
                if !counted {
                    self.err(
                        "a loop without a compile-time trip count is not admissible in a @bounded function",
                        "iterate a counted range with compile-time-constant bounds (counted range)",
                        "E070",
                        e.span,
                    );
                }
                self.walk_expr(iterable);
                self.loop_depth += 1;
                self.walk_stmts(body);
                self.loop_depth -= 1;
            }
            ast::ExprKind::Break | ast::ExprKind::Continue => {
                // ALS-B5 / E072
                self.err(
                    "`break`/`continue` is not admissible in a @bounded function",
                    "a counted loop has a single exit — restructure without early exits (single exit)",
                    "E072",
                    e.span,
                );
            }
            ast::ExprKind::Unwrap { expr } => {
                self.unwrap_rule(e.span);
                self.walk_expr(expr);
            }
            ast::ExprKind::Lambda { body, .. } => {
                // ALS-B7 / E074 (and B4 in a loop): a closure is an indirect
                // callee the profile's static call graph cannot follow
                let code: &'static str = if self.loop_depth > 0 { "E071" } else { "E074" };
                if code == "E071" {
                    self.err(
                        "creating a closure inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                } else {
                    self.err(
                        "creating a closure is not admissible in a @bounded function",
                        "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                        "E074",
                        e.span,
                    );
                }
                self.walk_expr(body);
            }
            ast::ExprKind::List { elements } => {
                if self.loop_depth > 0 {
                    self.err(
                        "constructing a list inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                for el in elements {
                    self.walk_expr(el);
                }
            }
            ast::ExprKind::MapLiteral { entries } => {
                if self.loop_depth > 0 {
                    self.err(
                        "constructing a map inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                for (k, v) in entries {
                    self.walk_expr(k);
                    self.walk_expr(v);
                }
            }
            ast::ExprKind::InterpolatedString { parts, .. } => {
                if self.loop_depth > 0 {
                    self.err(
                        "building a string inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                for part in parts {
                    if let ast::StringPart::Expr { expr } = part {
                        self.walk_expr(expr);
                    }
                }
            }
            ast::ExprKind::Pipe { left, right } => self.walk_pipe(e, left, right),
            // ALS-B7 / E074: `f >> g` builds a function value from two
            // function references — an indirect callee
            ast::ExprKind::Compose { left, right } => {
                self.err(
                    "composing functions is not admissible in a @bounded function",
                    "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                    "E074",
                    e.span,
                );
                self.walk_expr(left);
                self.walk_expr(right);
            }
            ast::ExprKind::Binary { op, left, right } => {
                let o = op.as_str();
                // ALS-B10 / E077: Float operators (arithmetic and comparison)
                let arith_or_cmp = matches!(
                    o,
                    "+" | "-" | "*" | "/" | "%" | "^" | "<" | "<=" | ">" | ">=" | "==" | "!="
                );
                if arith_or_cmp && (self.expr_is_float(left) || self.expr_is_float(right)) {
                    self.err(
                        "a Float operation is not admissible in a @bounded function",
                        "keep to Int arithmetic — Float values may be held and passed, not computed on",
                        "E077",
                        e.span,
                    );
                }
                // ALS-B4 / E071: heap concatenation inside a counted loop
                if self.loop_depth > 0
                    && o == "+"
                    && (self.expr_is_heap(left) || self.expr_is_heap(right))
                {
                    self.err(
                        "heap concatenation inside a counted loop is not admissible in a @bounded function",
                        "allocate outside the loop and keep the loop body allocation-free",
                        "E071",
                        e.span,
                    );
                }
                self.walk_expr(left);
                self.walk_expr(right);
            }
            ast::ExprKind::Unary { op, operand } => {
                if op.as_str() == "-" && self.expr_is_float(operand) {
                    self.err(
                        "a Float operation is not admissible in a @bounded function",
                        "keep to Int arithmetic — Float values may be held and passed, not computed on",
                        "E077",
                        e.span,
                    );
                }
                self.walk_expr(operand);
            }
            ast::ExprKind::Call { callee, args, .. } => {
                self.check_call(e, callee, args);
                match self.output_line_holes(callee, args) {
                    // ADR-0038: an output line writes its parts to the sink
                    // and builds no String, so the interpolation's own E071
                    // is not raised; every hole is still walked under every
                    // rule (a hole that computes or allocates is refused).
                    Some(holes) => {
                        for h in holes {
                            self.walk_expr(h);
                        }
                    }
                    None => {
                        for a in args {
                            self.walk_expr(a);
                        }
                    }
                }
                // walk the callee only when it is not a plain name (a lambda
                // callee must be flagged by its own arm)
                if !matches!(
                    &callee.kind,
                    ast::ExprKind::Ident { .. } | ast::ExprKind::Member { .. }
                ) {
                    self.walk_expr(callee);
                }
            }
            // fan.* forms never enter the profile (ALS-B9's scheduling clause)
            ast::ExprKind::Fan { .. }
            | ast::ExprKind::FanBounded { .. }
            | ast::ExprKind::FanRace { .. }
            | ast::ExprKind::FanRaceMap { .. }
            | ast::ExprKind::FanTimeout { .. }
            | ast::ExprKind::FanSettle { .. } => {
                self.err(
                    "`fan.*` scheduling is not admissible in a @bounded function",
                    "the profile's declared capability is standard output only",
                    "E076",
                    e.span,
                );
            }
            ast::ExprKind::Block { stmts, expr } => {
                self.walk_stmts(stmts);
                if let Some(x) = expr {
                    self.walk_expr(x);
                }
            }
            _ => self.walk_children(e),
        }
    }

    /// ALS-B11 / E078: `!` inside a counted loop body.
    fn unwrap_rule(&mut self, span: Option<BSpan>) {
        if self.loop_depth > 0 {
            self.err(
                "`!` propagation inside a counted loop is not admissible in a @bounded function",
                "propagate outside the loop; inside it, default with `??` instead",
                "E078",
                span,
            );
        }
    }

    /// `left |> right`, judged as the call it lowers to (`lower_pipe`):
    /// `a |> f(b)` is `f(a, b)` and `a |> f` is `f(a)`, so ALS-B7 checks the
    /// call the pipe spells with the piped value in the first slot. A trailing
    /// `!` / `?` on the stage is transparent — the pipe feeds the stage under
    /// it and the operator applies to the result. (`??` is an infix level
    /// below `|>` since dialect 16, #4531, so it is never a stage.) Any other
    /// stage, a lambda included, is an indirect callee, as its direct-call
    /// spelling (an immediately-applied lambda) already is.
    fn walk_pipe(&mut self, pipe: &ast::Expr, left: &ast::Expr, right: &ast::Expr) {
        match &right.kind {
            ast::ExprKind::Unwrap { expr: stage } => {
                self.unwrap_rule(right.span);
                self.walk_pipe(pipe, left, stage);
            }
            ast::ExprKind::Try { expr: stage } => self.walk_pipe(pipe, left, stage),
            ast::ExprKind::Call { callee, args, .. } => {
                let spelled: Vec<ast::Expr> =
                    std::iter::once(left.clone()).chain(args.iter().cloned()).collect();
                self.check_call(right, callee, &spelled);
                self.walk_expr(left);
                for a in args {
                    self.walk_expr(a);
                }
                if !matches!(
                    &callee.kind,
                    ast::ExprKind::Ident { .. } | ast::ExprKind::Member { .. }
                ) {
                    self.walk_expr(callee);
                }
            }
            ast::ExprKind::Ident { .. } | ast::ExprKind::Member { .. } => {
                self.check_call(pipe, right, std::slice::from_ref(left));
                self.walk_expr(left);
            }
            _ => {
                self.check_call(pipe, right, std::slice::from_ref(left));
                self.walk_expr(left);
                self.walk_expr(right);
            }
        }
    }

    /// Manual recursion for the container kinds with no bounded-specific rule
    /// (ast::visit_expr recurses whole subtrees, which would double-count).
    ///
    /// EXHAUSTIVE, with no wildcard: a kind this walk does not descend into
    /// is a place a violation can hide. A wildcard here once let a `while`
    /// loop through inside a pipe stage, an `ok(..)` / `some(..)` payload, a
    /// tuple index, an interpolation hole and six other kinds; a new
    /// `ExprKind` variant now fails to compile until someone decides how the
    /// profile walks it.
    fn walk_children(&mut self, e: &ast::Expr) {
        match &e.kind {
            ast::ExprKind::If { cond, then, else_ } => {
                self.walk_expr(cond);
                self.walk_expr(then);
                self.walk_expr(else_);
            }
            ast::ExprKind::IfLet { scrutinee, then, else_, .. } => {
                self.walk_expr(scrutinee);
                self.walk_expr(then);
                self.walk_expr(else_);
            }
            ast::ExprKind::Match { subject, arms } => {
                self.walk_expr(subject);
                for arm in arms {
                    if let Some(g) = &arm.guard {
                        self.walk_expr(g);
                    }
                    self.walk_expr(&arm.body);
                }
            }
            ast::ExprKind::Member { object, .. } | ast::ExprKind::TupleIndex { object, .. } => {
                self.walk_expr(object)
            }
            ast::ExprKind::IndexAccess { object, index } => {
                self.walk_expr(object);
                self.walk_expr(index);
            }
            ast::ExprKind::Try { expr }
            | ast::ExprKind::ToOption { expr }
            | ast::ExprKind::Paren { expr }
            | ast::ExprKind::OptionalChain { expr, .. }
            | ast::ExprKind::Some { expr }
            | ast::ExprKind::Ok { expr }
            | ast::ExprKind::Err { expr }
            | ast::ExprKind::Scoped { body: expr, .. }
            | ast::ExprKind::TypeAscription { expr, .. } => self.walk_expr(expr),
            ast::ExprKind::UnwrapOr { expr, fallback } => {
                self.walk_expr(expr);
                self.walk_expr(fallback);
            }
            ast::ExprKind::Range { start, end, .. } => {
                self.walk_expr(start);
                self.walk_expr(end);
            }
            ast::ExprKind::Tuple { elements } => {
                for el in elements {
                    self.walk_expr(el);
                }
            }
            ast::ExprKind::Record { fields, .. } => {
                for f in fields {
                    self.walk_expr(&f.value);
                }
            }
            ast::ExprKind::SpreadRecord { base, fields } => {
                self.walk_expr(base);
                for f in fields {
                    self.walk_expr(&f.value);
                }
            }
            // leaves: nothing below them to walk
            ast::ExprKind::Int { .. }
            | ast::ExprKind::Float { .. }
            | ast::ExprKind::String { .. }
            | ast::ExprKind::Bool { .. }
            | ast::ExprKind::Ident { .. }
            | ast::ExprKind::TypeName { .. }
            | ast::ExprKind::EmptyMap
            | ast::ExprKind::Hole
            | ast::ExprKind::Todo { .. }
            | ast::ExprKind::Placeholder
            | ast::ExprKind::Unit
            | ast::ExprKind::None
            | ast::ExprKind::Error => {}
            // `walk_expr` owns these kinds (each has a profile rule) and never
            // hands them here; listed so the match stays exhaustive
            ast::ExprKind::InterpolatedString { .. }
            | ast::ExprKind::List { .. }
            | ast::ExprKind::MapLiteral { .. }
            | ast::ExprKind::Call { .. }
            | ast::ExprKind::Pipe { .. }
            | ast::ExprKind::Compose { .. }
            | ast::ExprKind::Block { .. }
            | ast::ExprKind::Fan { .. }
            | ast::ExprKind::FanBounded { .. }
            | ast::ExprKind::FanRace { .. }
            | ast::ExprKind::FanRaceMap { .. }
            | ast::ExprKind::FanTimeout { .. }
            | ast::ExprKind::FanSettle { .. }
            | ast::ExprKind::ForIn { .. }
            | ast::ExprKind::While { .. }
            | ast::ExprKind::Lambda { .. }
            | ast::ExprKind::Unwrap { .. }
            | ast::ExprKind::Binary { .. }
            | ast::ExprKind::Unary { .. }
            | ast::ExprKind::Break
            | ast::ExprKind::Continue => {}
        }
    }

    fn check_call(&mut self, call: &ast::Expr, callee: &ast::Expr, args: &[ast::Expr]) {
        match &callee.kind {
            // #4878: decided by what the checker bound the callee to, never
            // by its spelling — a parameter, `let` or lambda parameter that
            // shares a profile fn's name is a function value, so the call is
            // an indirect call even though a top-level fn is spelled the same.
            // The text is the one a value callee with no same-named fn always
            // got (the unknown-bare-callee arm below), so only the shadowing
            // case changes verdict.
            ast::ExprKind::Ident { .. } if self.checker.value_callees.contains(&callee.id) => {
                self.err(
                    "calling a function outside the profile is not admissible in a @bounded function",
                    "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
                    "E074",
                    call.span,
                );
            }
            ast::ExprKind::Ident { name } => self.check_call_ident(call, name.as_str(), args),
            ast::ExprKind::Member { object, field } => self.check_call_member(call, object, field.as_str(), args),
            // ALS-B7 (#2297): a variant constructor application builds a
            // value, as a record literal or a tuple does. It is not a call,
            // and B4 does not list it; the caller walks its payload under
            // every rule.
            ast::ExprKind::TypeName { .. } => {}
            _ => {
                self.err(
                    "an indirect call is not admissible in a @bounded function",
                    "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                    "E074",
                    call.span,
                );
            }
        }
    }

    /// ADR-0038 §2: is this call an OUTPUT LINE? Decided from position and
    /// types only: the bare callee resolves to an output builtin (one the
    /// builtin table describes as writing to stdout or stderr, and no user fn
    /// of that name), its single argument is written directly as an
    /// interpolated string, and every hole's checked type has a direct sink
    /// writer ([`ty_has_sink_writer`]). Returns the hole expressions, which
    /// the caller still walks under every rule; `None` = not an output line.
    fn output_line_holes<'e>(&self, callee: &ast::Expr, args: &'e [ast::Expr]) -> Option<Vec<&'e ast::Expr>> {
        let ast::ExprKind::Ident { name } = &callee.kind else { return None };
        let n = name.as_str();
        if self.fns.contains_key(n) {
            return None;
        }
        let writes = crate::check::OUTPUT_ABORT_BUILTINS
            .iter()
            .any(|(b, does)| *b == n && matches!(*does, "writes to stdout" | "writes to stderr"));
        if !writes {
            return None;
        }
        let [arg] = args else { return None };
        let ast::ExprKind::InterpolatedString { parts, .. } = &arg.kind else { return None };
        let holes: Vec<&ast::Expr> = parts
            .iter()
            .filter_map(|p| match p {
                ast::StringPart::Expr { expr } => Some(expr.as_ref()),
                _ => None,
            })
            .collect();
        holes
            .iter()
            .all(|h| self.checker.type_map.get(&h.id).is_some_and(ty_has_sink_writer))
            .then_some(holes)
    }

    /// A bare callee: a @bounded fn, the print family, the assert macros, or
    /// nothing the profile admits.
    fn check_call_ident(&mut self, call: &ast::Expr, n: &str, args: &[ast::Expr]) {
        if let Some((is_bounded, _)) = self.fns.get(n) {
            // ALS-B4 / E071 (#4871): a call allocates when the callee's body
            // does, by reach — decided from what the callee's body contains,
            // under the same rules as a loop body, never from its name.
            if *is_bounded && self.loop_depth > 0 && self.callee_allocates(n) {
                self.err(
                    "calling a function that allocates inside a counted loop is not admissible in a @bounded function",
                    "allocate outside the loop and keep the loop body allocation-free",
                    "E071",
                    call.span,
                );
            }
            if !is_bounded {
                // ALS-B7 / E074
                self.err(
                    "calling a function outside the profile is not admissible in a @bounded function",
                    "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
                    "E074",
                    call.span,
                );
            }
            return;
        }
        // #4823: a bare callee is decided by what it resolves to, never by its
        // spelling. A builtin answers a bare call before any declaration
        // (builtin_calls.rs), so it is the builtin itself: the output builtins
        // (B9's one capability) and the assertions (test-position machinery)
        // are admitted, read off the builtin table's own description; an
        // unconditional abort is not.
        if let Some((_, does)) = crate::check::OUTPUT_ABORT_BUILTINS.iter().find(|(b, _)| *b == n) {
            if *does != "aborts the program" {
                return;
            }
        } else if let Some((m, f)) = self.checker.env.import_table.resolve_direct(n).as_deref().and_then(|q| q.rsplit_once('.')) {
            // A selectively imported fn is judged exactly as its
            // `module.member` spelling.
            if !self.member_module_decided(call, m, f) {
                self.check_member_call_shape(call, m, f, args);
            }
            return;
        }
        // unknown bare callee: not a @bounded fn, not admissible
        self.err(
            "calling a function outside the profile is not admissible in a @bounded function",
            "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
            "E074",
            call.span,
        );
    }

    /// A `module.member` callee: the capability gate on the module, then the
    /// shape rules on the call.
    fn check_call_member(&mut self, call: &ast::Expr, object: &ast::Expr, f: &str, args: &[ast::Expr]) {
        let ast::ExprKind::Ident { name: module } = &object.kind else {
            // a computed receiver is an indirect callee
            self.err(
                "an indirect call is not admissible in a @bounded function",
                "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                "E074",
                call.span,
            );
            return;
        };
        // #4840: a receiver the checker typed as a VALUE (a parameter or local,
        // whatever its spelling — `math`, `io`) makes `x.f(...)` a call
        // through that value: indirect, never a stdlib member.
        if self.checker.type_map.contains_key(&object.id) {
            // `p.norm()` on a value is UFCS for the user fn `norm(p)`: judged
            // as that direct call; anything else through a value is indirect.
            if self.fns.contains_key(f) {
                let mut all = Vec::with_capacity(args.len() + 1);
                all.push((*object).clone());
                all.extend(args.iter().cloned());
                self.check_call_ident(call, f, &all);
                return;
            }
            self.err(
                "an indirect call is not admissible in a @bounded function",
                "call @bounded functions or first-order pure stdlib members directly (@bounded callee)",
                "E074",
                call.span,
            );
            return;
        }
        let m0 = module.as_str();
        let resolved = self
            .checker
            .env
            .import_table
            .resolve(m0)
            .map(|s| s.as_str().to_string())
            .unwrap_or_else(|| m0.to_string());
        let m = resolved.as_str();
        if self.member_module_decided(call, m, f) {
            return;
        }
        self.check_member_call_shape(call, m, f, args);
    }

    /// The module half of a member call: `io` and the denied modules are
    /// capability questions, and a module outside the pure set is not a
    /// profile callee. `true` when that settles the call.
    fn member_module_decided(&mut self, call: &ast::Expr, m: &str, f: &str) -> bool {
        // #4008: outside the memory-safety guarantee — no grant reaches it.
        if self.checker.profile_critical && is_memory_unsafe_call(m, f) {
            self.diags.push(memory_unsafe_err(
                &format!(
                    "`{m}.{f}` is outside the memory-safety guarantee and is not admissible under `--profile critical`"
                ),
                self.fn_name,
                call.span.or(self.fn_span),
            ));
            return true;
        }
        if m == "io" {
            if self.module_granted("io") {
                return true;
            }
            // #4823: admitted by its declared category (standard output or
            // error), not by a `print` prefix.
            let streams = almide_ir::effect::stdlib_call_effect("io", f);
            let declared_output = !streams.is_empty() && streams.iter().all(|e| matches!(e, almide_ir::effect::Effect::IoStdout | almide_ir::effect::Effect::IoStderr));
            if !declared_output {
                self.err(
                    "an effect outside the declared capability is not admissible in a @bounded function",
                    "the profile's declared capability is standard output only",
                    "E076",
                    call.span,
                );
            }
            return true;
        }
        if is_denied_module(m) {
            // #567: a granted capability un-denies its module wholesale
            // (the module is not in the pure set, so return — its calls
            // are the capability's own surface, not profile callees)
            if self.module_granted(m) {
                return true;
            }
            // ALS-B9 / E076
            self.err(
                "an effect outside the declared capability is not admissible in a @bounded function",
                "the profile's declared capability is standard output only",
                "E076",
                call.span,
            );
            return true;
        }
        if !BOUNDED_PURE_MODULES.contains(&m) {
            self.err(
                "calling a function outside the profile is not admissible in a @bounded function",
                "mark the callee @bounded, or use a first-order pure stdlib member (@bounded callee)",
                "E074",
                call.span,
            );
            return true;
        }
        false
    }

    /// A pure stdlib member call: first-order (B7), constant-size
    /// construction (B8), no allocation in a counted loop (B4), no Float
    /// computation (B10) — the first rule broken is the one reported.
    fn check_member_call_shape(&mut self, call: &ast::Expr, m: &str, f: &str, args: &[ast::Expr]) {
        let full = format!("{m}.{f}");
        // ALS-B7 / E074: higher-order stdlib members take function
        // values — indirect callees the profile cannot follow
        let higher_order = crate::stdlib::lookup_sig(m, f)
            .map(|sig| sig.params.iter().any(|(_, t)| matches!(t, Ty::Fn { .. })))
            .unwrap_or(false)
            || args
                .iter()
                .any(|a| matches!(a.kind, ast::ExprKind::Lambda { .. }));
        if higher_order {
            self.err(
                "a higher-order call is not admissible in a @bounded function",
                "iterate with a counted loop and first-order calls (@bounded callee)",
                "E074",
                call.span,
            );
            return;
        }
        // ALS-B8 / E075: run-time-length heap construction
        if self.sizes_at_run_time(call, m, f, args) {
            self.err(
                "run-time-length heap construction is not admissible in a @bounded function",
                "give every constructed length a compile-time size",
                "E075",
                call.span,
            );
            return;
        }
        // ALS-B4 / E071: allocating calls inside a counted loop
        if self.loop_depth > 0 && (BOUNDED_ALLOC_CALLS.contains(&full.as_str()) || self.call_allocates(call, m, f)) {
            self.err(
                "an allocating call inside a counted loop is not admissible in a @bounded function",
                "allocate outside the loop and keep the loop body allocation-free",
                "E071",
                call.span,
            );
            return;
        }
        // ALS-B10 / E077: a stdlib call computing on Float arguments.
        // float.to_string / float.sign etc. OBSERVE a Float — computing
        // calls (math.*, BOUNDED_FLOAT_COMPUTE_CALLS) reject it
        let computes = m == "math" || BOUNDED_FLOAT_COMPUTE_CALLS.contains(&full.as_str()) || self.call_yields_float(call);
        if computes && args.iter().any(|a| self.expr_is_float(a)) {
            self.err(
                "a Float operation is not admissible in a @bounded function",
                "keep to Int arithmetic — Float values may be held and passed, not computed on",
                "E077",
                call.span,
            );
        }
    }

    /// #4871: does calling user fn `n` allocate? The callee's body is walked
    /// as a loop body under every profile rule into a scratch list: any
    /// allocation it makes (E071 / E075), and any callee the profile cannot
    /// follow (E074 indirect or outside the profile, E100 foreign code), makes
    /// the call allocating. A callee without a body (`@extern`) is foreign, so
    /// allocating. A callee already being summarised (recursion, itself E073)
    /// is read as allocating: fail closed.
    fn callee_allocates(&mut self, n: &str) -> bool {
        if let Some(known) = self.alloc_memo.borrow().get(n) {
            return known.unwrap_or(true);
        }
        let Some((_, body)) = self.fns.get(n) else { return true };
        let Some(body) = *body else {
            self.alloc_memo.borrow_mut().insert(n.to_string(), Some(true));
            return true;
        };
        self.alloc_memo.borrow_mut().insert(n.to_string(), None);
        let mut scratch: Vec<Diagnostic> = Vec::new();
        let mut probe = BoundedCx {
            checker: self.checker,
            diags: &mut scratch,
            fns: self.fns,
            fn_name: n,
            fn_span: self.fn_span,
            consts: Vec::new(),
            loop_depth: 1,
            alloc_memo: self.alloc_memo,
        };
        probe.walk_expr(body);
        let allocates = scratch
            .iter()
            .any(|d| matches!(d.code, Some("E071" | "E074" | "E075" | "E100")));
        self.alloc_memo.borrow_mut().insert(n.to_string(), Some(allocates));
        allocates
    }

    /// #4855: the call's own result type, as the checker instantiated it
    /// (`list.get` on a `List[Int]` is an `Option[Int]`); `None` when unknown.
    fn call_ty(&self, call: &ast::Expr) -> Option<&Ty> {
        self.checker.type_map.get(&call.id).filter(|t| !matches!(t, Ty::Unknown))
    }

    /// #4855 (E071, from the declaration): a member call allocates when the
    /// value it returns is a heap block, or when its declared signature takes a
    /// heap value `mut` (grows it in place). An unknown result type or an
    /// unknown signature is read as allocating.
    fn call_allocates(&self, call: &ast::Expr, m: &str, f: &str) -> bool {
        let returns_heap = self.call_ty(call).is_none_or(ty_allocates);
        let grows_heap = crate::stdlib::lookup_sig(m, f).is_none_or(|sig| {
            sig.mut_params.iter().any(|&i| sig.params.get(i).is_none_or(|(_, t)| almide_lang::types::is_heap_ty(t)))
        });
        returns_heap || grows_heap
    }

    /// #4855 (E075, from the types): a call that returns a collection (a
    /// List, Map, Set, Bytes or Matrix), takes no heap value its length could
    /// be bounded by, and is handed an Int that is not a compile-time constant
    /// builds a run-time-length block (`list.range(0, n)`, a fresh
    /// `fn f(n: Int) -> List[Int]`). Text is left to the table: an Int's
    /// digits are a bounded String.
    fn call_sizes_from_an_int(&self, call: &ast::Expr, args: &[ast::Expr]) -> bool {
        let returns_heap = self.call_ty(call).is_none_or(|t| {
            matches!(
                t,
                Ty::Bytes
                    | Ty::Matrix
                    | Ty::Applied(TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Set, _)
                    | Ty::TypeVar(_)
            )
        });
        let arg_ty = |a: &ast::Expr| self.checker.type_map.get(&a.id);
        let bounded_by_input = args.iter().any(|a| arg_ty(a).is_some_and(almide_lang::types::is_heap_ty));
        let runtime_int = args.iter().any(|a| matches!(arg_ty(a), Some(Ty::Int)) && !self.is_const_int(a));
        returns_heap && !bounded_by_input && runtime_int
    }

    /// #4855 (E077, from the types): a call whose result carries a Float
    /// computes one (`float.abs`, a fresh `fn f(x: Float) -> Float`); one that
    /// turns a Float into text or an Int observes it. Unknown is computing.
    fn call_yields_float(&self, call: &ast::Expr) -> bool {
        fn has_float(t: &Ty) -> bool {
            match t {
                Ty::Float | Ty::Float32 | Ty::Float64 => true,
                Ty::Applied(_, args) | Ty::Tuple(args) | Ty::Union(args) | Ty::Named(_, args) => args.iter().any(has_float),
                Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| has_float(t)),
                _ => false,
            }
        }
        self.call_ty(call).is_none_or(has_float)
    }

    /// ALS-B8 / E075: a call whose result's length is set at run time.
    ///
    /// A stdlib fn declaring `@sized_by` is judged by its declaration: it is
    /// refused when a named Int parameter gets an Int that is not a
    /// compile-time constant. An UNDECLARED stdlib fn returning a heap value,
    /// handed a heap input AND a run-time Int, is refused (fail closed): only
    /// its body could say whether the Int only indexes the input or multiplies
    /// it, and the checker does not read bodies. Every other call keeps the
    /// type rule (#4855): a collection built from a run-time Int with no heap
    /// input.
    fn sizes_at_run_time(&self, call: &ast::Expr, m: &str, f: &str, args: &[ast::Expr]) -> bool {
        let arg_ty = |a: &ast::Expr| self.checker.type_map.get(&a.id);
        // An Int the fn DECLARES as Int: an element of a generic (`set.insert(s, i)`
        // at `A = Int`) is a value, not a size.
        let sig = crate::stdlib::lookup_sig(m, f);
        let declared_int = |i: usize| sig.as_ref().is_some_and(|s| s.params.get(i).is_some_and(|(_, t)| matches!(t, Ty::Int)));
        let runtime_int = |i: usize| {
            declared_int(i) && args.get(i).is_some_and(|a| matches!(arg_ty(a), Some(Ty::Int)) && !self.is_const_int(a))
        };
        if let Some(named) = stdlib_sized_by().0.get(m).and_then(|t| t.get(f)) {
            return named.iter().any(|&i| runtime_int(i));
        }
        if sig.is_some()
            && self.call_ty(call).is_none_or(almide_lang::types::is_heap_ty)
            && args.iter().any(|a| arg_ty(a).is_some_and(almide_lang::types::is_heap_ty))
            && (0..args.len()).any(runtime_int)
        {
            return true;
        }
        self.call_sizes_from_an_int(call, args)
    }
}

#[cfg(test)]
mod sized_by_tests {
    /// A `@sized_by` name that is not a parameter of its fn would read as
    /// "bounded by nothing named" — refuse the misspelling here instead.
    #[test]
    fn every_sized_by_declaration_names_parameters_of_its_fn() {
        let (table, unknown) = super::stdlib_sized_by();
        assert!(unknown.is_empty(), "@sized_by names that are not parameters: {unknown:?}");
        assert!(!table.is_empty(), "the stdlib declares @sized_by; the table must not be empty");
    }
}
