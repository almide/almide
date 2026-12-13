//! IR Walker: traverses typed IR and renders using templates.
//!
//! This is the shared engine for all targets. It walks each IrExprKind,
//! recursively renders sub-expressions, and uses TemplateSet for output.
//!
//! The walker does NOT make semantic decisions — those are handled by
//! Nanopass passes (Layer 2) which annotate the IR before the walker runs.

mod declarations;
pub(crate) mod key_encode;
mod expressions;
pub mod helpers;
mod loop_appender;
pub(crate) mod runtime_owned;
mod statements;
mod types;

// Re-exports for external consumers
pub use helpers::ty_contains_name;
pub use helpers::ty_contains_any_recursive;
pub use types::render_type;
pub use expressions::render_expr;
pub use statements::{render_stmt, render_pattern};

use almide_ir::*;
use almide_lang::types::Ty;
use super::annotations::CodegenAnnotations;
use super::pass::Target;
use super::template::TemplateSet;

use types::render_type as render_type_fn;
use expressions::render_expr as render_expr_fn;
use statements::render_stmt as render_stmt_fn;
use helpers::{terminate_stmt, indent_lines};
use declarations::{render_type_decl, collect_named_records, collect_anon_records, collect_record_field_counts};

/// Is `name` a Rust keyword (strict, reserved, or weak) that must be raw-escaped
/// (`r#name`) when used as an identifier? Single source of truth for every
/// emission site — a var name, a fn parameter, a fn DEFINITION, and a fn CALL
/// site — so a user fn named `box`/`move`/`dyn`/… escapes identically on both
/// sides of the call (#659). An incomplete per-site list previously let the
/// definition or the call slip through unescaped, producing invalid Rust.
pub(crate) fn is_rust_keyword(name: &str) -> bool {
    matches!(name,
        "as" | "async" | "await" | "break" | "const" | "continue" | "crate"
        | "dyn" | "else" | "enum" | "extern" | "false" | "fn" | "for" | "if"
        | "impl" | "in" | "let" | "loop" | "match" | "mod" | "move" | "mut"
        | "pub" | "ref" | "return" | "self" | "Self" | "static" | "struct"
        | "super" | "trait" | "true" | "type" | "unsafe" | "use" | "where" | "while"
        | "abstract" | "become" | "box" | "do" | "final" | "macro" | "override"
        | "priv" | "try" | "typeof" | "unsized" | "virtual" | "yield"
    )
}

/// Is a record literal (or destructure) whose bare name is `name` and whose
/// type is `ty` a literal of the STRUCT the program declares under that
/// name, rather than a variant case of the same spelling? `ctor_to_enum` is
/// keyed by the bare case name program-wide, so an entry program's own
/// `type Stop = { .. }` shares its key with a dependency's `| Stop` (#2636).
/// It is the struct when the program declares one under that name and the
/// value's type does not name an enum (a case's value has its enum's type).
pub(crate) fn literal_is_declared_struct(ctx: &RenderContext, name: &str, ty: &Ty) -> bool {
    ctx.ann.record_field_counts.contains_key(name) && !names_enum(ctx, ty)
}

/// Does `ty` name an enum the program renders?
pub(crate) fn names_enum(ctx: &RenderContext, ty: &Ty) -> bool {
    matches!(ty, Ty::Named(n, _) if ctx.ann.enum_cases.contains_key(n.as_str()))
}

/// Is payload position `field` (a tuple index or a record field name) of case
/// `ctor` boxed, for a value typed `ty` (#3176)? `boxed_fields` keys a case by
/// its bare name, so a recursive enum's `| Node { .. }` boxed the same-named
/// fields of another module's flat `| Node { .. }`; the value's own enum
/// answers first.
pub(crate) fn case_field_is_boxed(ctx: &RenderContext, ty: Option<&Ty>, ctor: &str, field: &str) -> bool {
    match ty {
        Some(Ty::Named(n, _)) if ctx.ann.enum_cases.get(n.as_str()).is_some_and(|cs| cs.contains(ctor)) =>
            ctx.ann.boxed_case_fields.contains(&(n.to_string(), ctor.to_string(), field.to_string())),
        _ => ctx.ann.boxed_fields.contains(&(ctor.to_string(), field.to_string())),
    }
}

/// Is field `field` of a record typed `ty` an `AlmideBox` — a field closing a
/// cycle of a recursive record (#4251)? (`CodegenAnnotations::record_field_is_boxed`)
pub(crate) fn record_field_is_boxed(ctx: &RenderContext, ty: &Ty, field: &str) -> bool {
    ctx.ann.record_field_is_boxed(ty, field)
}

/// The enum the variant case `ctor` of a value typed `ty` belongs to (#3176).
/// The value's own type answers first when it is an enum with that case:
/// `ctor_to_enum` is keyed by the bare case name program-wide, so of two
/// modules' `| Pair` it holds only the last registered, and a construction of
/// the other one — typed by the checker with its own enum — was spelled
/// against the wrong enum (rustc E0061/E0308).
///
/// A value typed by an opaque NEWTYPE whose constructor is `ctor` is that
/// newtype's own tuple struct, never an enum case: the bare-name fallback
/// handed the stdlib's `Path(steps)` (`value.Path`) to a user's `| Path(..)`
/// case, and the stdlib's own match was spelled `Arg::Path(steps)` (#4275).
pub(crate) fn ctor_enum_for(ctx: &RenderContext, ctor: &str, ty: Option<&Ty>) -> Option<String> {
    match ty {
        Some(Ty::Named(n, _)) if ctx.ann.enum_cases.get(n.as_str()).is_some_and(|cs| cs.contains(ctor)) => Some(n.to_string()),
        Some(Ty::Named(n, _)) if is_newtype_ctor_of(ctx, ctor, n.as_str()) => None,
        _ => ctx.ann.ctor_to_enum.get(ctor).cloned(),
    }
}

/// Is `ctor` the constructor of the opaque newtype `ty_name` — the type the
/// program declares as a tuple struct under that name?
pub(crate) fn is_newtype_ctor_of(ctx: &RenderContext, ctor: &str, ty_name: &str) -> bool {
    ctor == ty_name && ctx.newtype_ctors.contains_key(&almide_base::intern::sym(ty_name))
}

/// Is a value typed `ty` a case `ctor` of an enum the program renders — the
/// checker's own answer for a construction, which no same-spelled newtype or
/// other enum's case overrides (#3176, #4275)?
pub(crate) fn is_enum_case_of(ctx: &RenderContext, ctor: &str, ty: &Ty) -> bool {
    matches!(ty, Ty::Named(n, _) if ctx.ann.enum_cases.get(n.as_str()).is_some_and(|cs| cs.contains(ctor)))
}

/// Prefix that renames the four keywords rustc refuses to raw-escape.
const UNRAWABLE_KEYWORD_PREFIX: &str = "almide_kw_";

/// The prefix every Rust binder the walker and the templates GENERATE around
/// user code carries (`X.with(|__almide_cell| …)`, `__almide_rs`, the fan's
/// `__almide_s` / `__almide_fan_g`, …). A user identifier with this prefix is
/// escaped by [`escape_rust_ident`], so no user binding can share a spelling
/// with a generated one and be captured by it (#3304 — `X.with(|c| … c * 2.0)`
/// read the `RefCell` where the user's `c` was meant).
pub(crate) const HYGIENE_PREFIX: &str = "__almide_";

/// Escape `name` for use as a Rust identifier (definition or reference).
/// Single source of truth for every emission site (`var_name`, fn param, fn
/// DEFINITION, fn call site, and every record / variant-payload FIELD name:
/// struct decl, construction, access, pattern, spread, field assign, derived
/// `AlmideRepr` — #2652) — see `is_rust_keyword`.
///
/// `self`/`Self`/`super`/`crate` are Rust keywords rustc explicitly refuses
/// to raw-escape ("`self` cannot be a raw identifier") — they're rejected as
/// `r#self` too, unlike every other keyword here. Since every convention
/// method (`fn Type.method(...)`) compiles to a plain free function, not a
/// real Rust method, a literal `self`/bare-self-sugar param can't be a raw
/// identifier; it's renamed outright instead, to `almide_kw_<name>`.
///
/// The mapping is INJECTIVE over Almide identifiers: an identifier that
/// already starts with `almide_kw_` is prefixed once more, so a record that
/// declares both `self` and `almide_kw_self` (both legal Almide field names)
/// still gets two distinct Rust fields (`almide_kw_self` and
/// `almide_kw_almide_kw_self`). An identifier in the generated-binder space
/// ([`HYGIENE_PREFIX`], `__almide_…`) is prefixed the same way, so it never
/// spells a generated binder (#3304); `almide_kw___almide_…` cannot collide
/// with the other two prefixed forms. Every output that starts with the
/// prefix came from exactly one prefixed input; every other output is `name`
/// or `r#name`, which never starts with it or with the hygiene prefix.
///
/// Only the Rust SPELLING changes: user-visible text that names a field (the
/// derived `AlmideRepr` format string, Codec's JSON keys) keeps the original
/// Almide name.
pub(crate) fn escape_rust_ident(name: &str, templates: &TemplateSet) -> String {
    match name {
        "self" | "Self" | "super" | "crate" => format!("{}{}", UNRAWABLE_KEYWORD_PREFIX, name),
        _ if name.starts_with(UNRAWABLE_KEYWORD_PREFIX) || name.starts_with(HYGIENE_PREFIX) => {
            format!("{}{}", UNRAWABLE_KEYWORD_PREFIX, name)
        }
        _ if is_rust_keyword(name) => templates
            .render_with("keyword_escape", None, &[], &[("name", name)])
            .unwrap_or_else(|| name.to_string()),
        _ => name.to_string(),
    }
}

/// Render context: carries the variable table, target, and annotations.
/// The walker NEVER checks types — all codegen decisions come from annotations.
pub struct RenderContext<'a> {
    pub templates: &'a TemplateSet,
    pub var_table: &'a VarTable,
    pub indent: usize,
    pub target: Target,
    pub auto_unwrap: bool,
    pub is_test: bool,
    /// A `!` here ends the test (`.unwrap()`) instead of propagating: true in
    /// a test body and in a closure of one that has no failure channel (L9),
    /// false in a closure whose body is a `Result` / `Option` (#5210).
    pub bang_unwraps: bool,
    /// Shared, read-only during function rendering. `Rc` so the
    /// per-function context in `render_function` clones a pointer, not the
    /// program-wide annotation tables — the deep clone made codegen
    /// quadratic in the number of functions. Mutate only during program
    /// setup (`render_program`), via `Rc::make_mut` while the Rc is still
    /// unshared.
    pub ann: std::rc::Rc<CodegenAnnotations>,
    pub type_aliases: std::rc::Rc<std::collections::HashMap<almide_base::intern::Sym, almide_lang::types::Ty>>,
    /// Type names that have generic parameters (for erasing to `_` when args are missing)
    pub generic_types: std::rc::Rc<std::collections::HashSet<almide_base::intern::Sym>>,
    /// Use minimal generic bounds (Clone only) for bundled .almd module functions.
    pub minimal_generic_bounds: bool,
    /// Emit `#[repr(C)]` on structs/enums for stable C ABI layout.
    pub repr_c: bool,
    /// #572: emit `// almd:` anchor comments on every rendered fn.
    pub trace: bool,
    /// Names of user-defined record/variant types that have a generated
    /// `AlmideRepr` impl (see `render_repr_impl`). A `Ty::Named` in a compound
    /// interpolation part routes through `almide_repr` only when it is in this
    /// set, so a value with the impl renders to its literal form while opaque
    /// `Named` references (e.g. runtime newtypes) stay on the Display path.
    pub repr_named_types: std::rc::Rc<std::collections::HashSet<almide_base::intern::Sym>>,
    /// Names of the opaque-newtype structs (`mod`/`local` aliases, rendered
    /// as `pub struct N(T)`), post-flatten. A `Named` call to one is the
    /// tuple-struct construction, spelled by the struct's name — which after
    /// the #433 mangle is `almide_rt_self_Value` / `almide_rt_m_Token`
    /// (#1835), a spelling the reserved-prefix invariant on runtime calls
    /// must not mistake for a helper. Keyed to the WRAPPED type, which is the
    /// newtype's string form in `${…}` (#2860).
    pub newtype_ctors: std::rc::Rc<std::collections::HashMap<almide_base::intern::Sym, almide_lang::types::Ty>>,
    /// Error type `E` of the enclosing fn's declared return `Result[_, E]`,
    /// or `None` if the fn does not return a `Result`. The `!` (Unwrap)
    /// renderer compares a propagated source error against this: when they
    /// match, `?` propagates directly with no `map_err` coercion (so a custom
    /// variant error type is preserved rather than stringified via Debug).
    pub fn_err_ty: Option<almide_lang::types::Ty>,
    /// The numbers the enclosing fn's numbered compiler temps render with
    /// (#4441). A temp is named for the program-wide var count when its pass
    /// made it (`__licm_43224`), so one added binding anywhere renumbered the
    /// temps of every fn after it, and a rebuild after a one-line edit
    /// recompiled the whole crate. Numbered per fn instead — the k-th temp a
    /// fn renders is `_k` — a fn's Rust changes only when the fn does. Fresh
    /// per fn ([`fn_render_context`]); a closure body shares its fn's.
    pub temps: TempNumbers,
}

/// A fn's numbered compiler temps, by first rendering: see [`RenderContext::temps`].
pub type TempNumbers = std::rc::Rc<std::cell::RefCell<std::collections::HashMap<VarId, usize>>>;

impl<'a> RenderContext<'a> {
    pub fn new(templates: &'a TemplateSet, var_table: &'a VarTable) -> Self {
        Self { templates, var_table, indent: 0, target: Target::Rust, auto_unwrap: false, is_test: false, bang_unwraps: false, trace: false, ann: std::rc::Rc::new(CodegenAnnotations::default()), type_aliases: std::rc::Rc::new(std::collections::HashMap::new()), generic_types: std::rc::Rc::new(std::collections::HashSet::new()), minimal_generic_bounds: false, repr_c: false, repr_named_types: std::rc::Rc::new(std::collections::HashSet::new()), newtype_ctors: std::rc::Rc::new(std::collections::HashMap::new()), fn_err_ty: None, temps: TempNumbers::default() }
    }

    pub fn with_target(mut self, target: Target) -> Self {
        self.target = target;
        self
    }

    pub fn with_annotations(mut self, ann: CodegenAnnotations) -> Self {
        self.ann = std::rc::Rc::new(ann);
        self
    }



    pub(crate) fn var_name(&self, id: VarId) -> String {
        let info = self.var_table.get(id);
        if !info.synthetic {
            return escape_rust_ident(info.name.as_str(), self.templates);
        }
        let name = info.name.as_str();
        let stem = name.trim_end_matches(|c: char| c.is_ascii_digit());
        // A numbered temp (`__licm_43224`): its stem and the fn-local number.
        // Every numbered temp of a fn draws from one counter, so two never
        // meet; an unnumbered one (`__tco_tmp_a`) cannot end in a digit.
        if stem.len() < name.len() && stem.ends_with('_') {
            let mut temps = self.temps.borrow_mut();
            let next = temps.len();
            let k = *temps.entry(id).or_insert(next);
            return helpers::synthetic_ident(&format!("{stem}{k}"));
        }
        helpers::synthetic_ident(name)
    }

    /// The Rust spelling of a record / variant-payload field name (#2652).
    /// Every site that writes a field name into Rust source goes through
    /// here, so a declaration and each use escape identically.
    pub(crate) fn field_ident(&self, name: &str) -> String {
        escape_rust_ident(name, self.templates)
    }

}

// ── Function rendering ──

// ── `render_function` step extraction (cog>100 decomposition, pattern 2) ──
//
// Each of these is a 1:1 text-move of one independent step from the
// original `render_function` body, in the same order they used to run.
// The two `try_render_*` helpers replace an inline `return` with an
// `Option<String>` — `Some` means "an attr matched, this is the final
// rendering" (the caller still returns it immediately), `None` means "no
// attr matched, fall through" (the original's implicit no-op when the loop
// found nothing) — same control flow, just delegated construction.

/// `@extern` dispatch: the Rust host wrapper (`rust`, older spelling `rs`) or
/// the C FFI binding — the FIRST attr naming one, the same choice the borrow
/// pass read its parameter modes from (`native_extern`).
fn try_render_extern_fn(ctx: &RenderContext, func: &IrFunction) -> Option<String> {
    use almide_lang::types::extern_abi::NativeExtern;
    // A module fn's call sites all render the flatten prefix
    // (`almide_rt_<origin>_<name>`), so an extern binding must be emitted
    // under that same prefixed name — a bare `use bridge::f as f;` defines
    // a symbol nobody calls (porta wasm_rt: E0425 on almide_rt_wasm_rt_*).
    let emit_name = match &func.module_origin {
        Some(origin) => format!("almide_rt_{}_{}", origin,
            func.name.replace(' ', "_").replace('-', "_").replace('.', "_")),
        None => func.name.to_string(),
    };
    match ctx.target {
        Target::Rust => crate::pass_borrow_inference::native_extern(func).map(|(kind, attr)| match kind {
            NativeExtern::Rust => render_native_call(ctx, func, attr, &emit_name),
            // extern "C" block + safe wrapper
            NativeExtern::C => render_extern_c(ctx, func, attr, &emit_name),
        }),
        _ => func.extern_attrs.iter()
            .find(|a| a.target.as_str() == "wasm")
            .map(|attr| render_native_call(ctx, func, attr, &emit_name)),
    }
}

/// Export fn: render body normally, then wrap with #[no_mangle] pub extern "C".
fn try_render_export_fn(ctx: &RenderContext, func: &IrFunction) -> Option<String> {
    for attr in &func.export_attrs {
        if attr.target == "c" && matches!(ctx.target, Target::Rust) {
            return Some(render_export_c(ctx, func, attr));
        }
    }
    None
}

/// One `@extern(rust)` wrapper param type — a signature spelling, so it
/// lives beside `render_fn_params_str` (the gate
/// `scripts/check-walker-reads-annotations.sh` confines param-mode reads here).
///, from the mode the ABI assigned
/// (`extern_rust_borrow_mode`). A borrowed `Bytes` / `Matrix` is the raw
/// value behind the handle — `&AlmideRcCow<Vec<u8>>` at the call site
/// deref-coerces to `&[u8]` — so the host never sees `AlmideRcCow`.
fn extern_rust_param_type(ctx: &RenderContext, p: &IrParam) -> String {
    use types::render_type;
    use almide_lang::types::TypeConstructorId;
    match (p.borrow, &p.ty) {
        (ParamBorrow::Own, ty) => render_type(ctx, ty),
        (ParamBorrow::RefStr, _) => "&str".to_string(),
        (ParamBorrow::RefSlice, Ty::Applied(TypeConstructorId::List, args)) if args.len() == 1 => {
            format!("&[{}]", render_type(ctx, &args[0]))
        }
        (ParamBorrow::Ref, Ty::Bytes) => "&[u8]".to_string(),
        (ParamBorrow::Ref, ty) if extern_rust_is_rc_cow(ty) => "&AlmideMatrix".to_string(),
        (ParamBorrow::Ref, ty @ Ty::Fn { .. }) => format!("&{}", helpers::render_type_dyn_fn(ctx, ty)),
        (ParamBorrow::Ref | ParamBorrow::RefSlice, ty) => format!("&{}", render_type(ctx, ty)),
        // `&mut AlmideRcCow<T>` deref-coerces through `make_mut`: the host
        // writes the caller's binding copy-on-write, as a `mut` param means.
        (ParamBorrow::RefMut, Ty::Bytes) => "&mut AlmideList<u8>".to_string(),
        (ParamBorrow::RefMut, ty) if extern_rust_is_rc_cow(ty) => "&mut AlmideMatrix".to_string(),
        (ParamBorrow::RefMut, ty) => format!("&mut {}", render_type(ctx, ty)),
    }
}

/// The argument a C export wrapper hands its Almide fn for a lent `Region`
/// param — a signature spelling (owned param: a clone of the lent view;
/// borrowed: a reference to it), so it lives beside the param types.
fn c_export_region_arg(p: &IrParam, lent: &str) -> String {
    match p.borrow {
        ParamBorrow::Own => format!("{lent}.clone()"),
        _ => format!("&{lent}"),
    }
}

/// One `@extern(rust)` wrapper argument, spelled from the param's mode like
/// its type above (ADR-0013): a value holding a String in a structural
/// position is copied into its host shape, and a `mut` one is copied back
/// after the call through `after`.
///
/// A `Region` (ADR-0031) is two host arguments, its base and the length the
/// runtime holds for it — `(*mut u8, usize)`, the pair `@extern(c)` hands a C
/// callee (D3) and `@extern(wasm)` hands its host as `(base, len)` (#4353).
/// A dual binding has one parameter shape on every host, and the host never
/// names the runtime's `Region` record nor gets a length the caller typed.
/// The base is the view's own start, `base + off`: an `ffi.slice` is handed
/// as its sub-range, the same address the C glue computes.
fn extern_rust_arg(p: &IrParam, before: &mut String, after: &mut String) -> String {
    let name = p.name.to_string();
    if almide_lang::types::extern_abi::is_region(&p.ty) {
        return format!("{name}.base.wrapping_add({name}.off.max(0) as usize), {name}.len.max(0) as usize");
    }
    // A borrowed value is copied into its host shape only when it holds a
    // String; a borrowed List / Bytes is a slice on both sides. An owned or
    // `mut` one is copied whenever its shapes differ (ADR-0037 ruling (A)).
    let differs = extern_rust_host_differs(&p.ty);
    let converts = match p.borrow {
        ParamBorrow::RefStr => false,
        ParamBorrow::Own | ParamBorrow::RefMut => differs,
        _ => extern_rust_has_str(&p.ty),
    };
    if !converts {
        return name;
    }
    match p.borrow {
        ParamBorrow::Own => extern_rust_str_conv(&format!("&{name}"), &p.ty, true, 0),
        ParamBorrow::RefMut => {
            let h = format!("__host_{name}");
            before.push_str(&format!("    let mut {h} = {};\n", extern_rust_str_conv(&format!("&*{name}"), &p.ty, true, 0)));
            // A `mut` Bytes param is the list block itself (`&mut AlmideList<u8>`), not its handle.
            let back = if matches!(p.ty, Ty::Bytes) { format!("AlmideList::<u8>::from({h})") } else { extern_rust_str_conv(&format!("&{h}"), &p.ty, false, 0) };
            after.push_str(&format!("    *{name} = {back};\n"));
            format!("&mut {h}")
        }
        _ => format!("&{}", extern_rust_str_conv(&name, &p.ty, true, 0)),
    }
}

fn render_fn_params_str(fn_ctx: &RenderContext, func: &IrFunction) -> String {
    func.params.iter()
        .map(|p| {
            // Escape Rust keywords in param names — same helper as every
            // other emission site (var_name, fn call, fn definition), so a
            // param named e.g. `self`/`box`/`move` matches at its binding and
            // every use within the body (#659's rule, applied here too).
            let mut param_name = fn_ctx.param_ident(p);
            // Mutable params (e.g. from TCO pass) — let the template decide
            // whether to emit a `mut` prefix via the {mut_prefix} variable.
            let mut_prefix = if fn_ctx.var_table.get(p.var).mutability == Mutability::Var {
                fn_ctx.templates.render_with("mut_param_prefix", None, &[], &[])
                    .unwrap_or_default()
            } else {
                String::new()
            };
            if !mut_prefix.is_empty() {
                param_name = format!("{}{}", mut_prefix, param_name);
            }
            let type_s = fn_param_type_str(fn_ctx, p);
            fn_ctx.templates.render_with("fn_param", None, &[], &[("name", param_name.as_str()), ("type", type_s.as_str())])
                .unwrap_or_else(|| format!("{}: {}", param_name, type_s))
        })
        .collect::<Vec<_>>()
        .join(", ")
}

/// The Rust type a fn definition spells for the param `p`, from its borrow mode.
fn fn_param_type_str(fn_ctx: &RenderContext, p: &IrParam) -> String {
    match p.borrow {
        ParamBorrow::Own => render_type_fn(fn_ctx, &p.ty),
        // A fn-typed param the body only calls is a borrowed callable
        // (#2288): `&dyn Fn(A) -> B`, no handle, no refcount.
        ParamBorrow::Ref if matches!(p.ty, almide_lang::types::Ty::Fn { .. }) => {
            format!("&{}", helpers::render_type_dyn_fn(fn_ctx, &p.ty))
        }
        ParamBorrow::Ref => format!("&{}", render_type_fn(fn_ctx, &p.ty)),
        ParamBorrow::RefMut => format!("&mut {}", render_type_fn(fn_ctx, &p.ty)),
        ParamBorrow::RefStr => "&str".to_string(),
        ParamBorrow::RefSlice => {
            if let almide_lang::types::Ty::Applied(_, args) = &p.ty {
                if let Some(inner) = args.first() {
                    format!("&[{}]", render_type_fn(fn_ctx, inner))
                } else { format!("&{}", render_type_fn(fn_ctx, &p.ty)) }
            } else { format!("&{}", render_type_fn(fn_ctx, &p.ty)) }
        }
    }
}

/// Function body: render Block contents directly (no IIFE wrapper).
/// Unwrap a Val-wrapped Var at a Block's tail expression: `.into_inner()`,
/// including through a `ResultOk { Var }` wrapper (`Ok(var.into_inner())`).
/// Only the Block-tail path gets the `ResultOk` case — the non-Block body
/// path in `render_fn_body_str` does not check for it (pre-existing
/// asymmetry in the original code, preserved verbatim here rather than
/// "fixed" by sharing).
fn unwrap_block_tail_var(fn_ctx: &RenderContext, e: &IrExpr, expr_str: &mut String) {
    if let IrExprKind::Var { id } = &e.kind {
        if fn_ctx.ann.is_rc_cow(id) {
            *expr_str = format!("{}.into_inner()", expr_str);
        }
    } else if let IrExprKind::ResultOk { expr: inner } = &e.kind {
        if let IrExprKind::Var { id } = &inner.kind {
            if fn_ctx.ann.is_rc_cow(id) {
                // Re-render with unwrap: Ok(var.into_inner())
                let var_name = fn_ctx.var_name(*id);
                *expr_str = format!("Ok({}.into_inner())", var_name);
            }
        }
    }
}

/// A `break`/`continue` control-flow expr renders bare; anything else goes
/// through the `block_result_expr` template. Shared verbatim by both
/// `render_fn_body_str` branches — this part WAS identical between them.
fn render_control_or_wrapped(fn_ctx: &RenderContext, kind: &IrExprKind, rendered: String) -> String {
    let is_control = matches!(kind, IrExprKind::Break | IrExprKind::Continue);
    if is_control {
        rendered
    } else {
        fn_ctx.templates.render_with("block_result_expr", None, &[], &[("expr", rendered.as_str())])
            .unwrap_or_else(|| rendered.clone())
    }
}

fn render_fn_body_str(fn_ctx: &RenderContext, func: &IrFunction) -> String {
    let body_raw = match &func.body.kind {
        IrExprKind::Block { stmts, expr } => {
            let mut parts: Vec<String> = stmts.iter()
                .map(|s| terminate_stmt(fn_ctx, render_stmt_fn(fn_ctx, s)))
                .filter(|s| !s.is_empty())
                .collect();
            if let Some(e) = expr {
                let mut expr_str = render_expr_fn(fn_ctx, e);
                unwrap_block_tail_var(fn_ctx, e, &mut expr_str);
                let expr_str = statements::bind_tail_past_cells(fn_ctx, stmts, e, expr_str);
                parts.push(render_control_or_wrapped(fn_ctx, &e.kind, expr_str));
            }
            parts.join("\n")
        }
        _ => {
            let mut raw = render_expr_fn(fn_ctx, &func.body);
            if let IrExprKind::Var { id } = &func.body.kind {
                if fn_ctx.ann.is_rc_cow(id) {
                    raw = format!("{}.into_inner()", raw);
                }
            }
            render_control_or_wrapped(fn_ctx, &func.body.kind, raw)
        }
    };
    indent_lines(&body_raw, 4)
}

/// Build the `<T, U, ...>` generics string for the fn signature.
fn render_fn_generics_str(ctx: &RenderContext, fn_ctx: &RenderContext, func: &IrFunction) -> String {
    let Some(generics) = &func.generics else { return String::new(); };
    if generics.is_empty() {
        return String::new();
    }
    let bound_template = if fn_ctx.minimal_generic_bounds { "generic_bound_minimal" } else { "generic_bound_full" };
    let params = generics.iter().map(|g| {
        ctx.templates.render_with(bound_template, None, &[], &[("name", g.name.as_str())])
            .unwrap_or_else(|| g.name.to_string())
    }).collect::<Vec<_>>().join(", ");
    format!("<{}>", params)
}

/// Sanitize the function name: spaces/dots/hyphens → underscores, mangle
/// Rust-illegal characters, escape Rust keywords, add the module-origin
/// A Rust-identifier-safe spelling of `raw`, shared by the walker and the
/// test-report name recovery (src/cli/test_report.rs mangles FORWARD with
/// this same fn — a private copy there drifted once already).
///
/// #1721: the final non-ASCII sweep replaces every non-ASCII char with `_`,
/// which is LOSSY — two Japanese test names with the same ASCII skeleton and
/// length collapsed into one Rust fn (E0428). When `raw` contains any
/// non-ASCII character, an 8-hex FNV-1a of its UTF-8 bytes is appended so
/// the mapping is injective per distinct original. ASCII-only names keep
/// their exact historical spelling (zero churn for the existing corpus).
///
/// The body now lives in `almide_base::names` (#2085): the wasm test-runner
/// synthesis in almide-mir has to select the SAME tests `--run` selects here,
/// and almide-mir cannot see this crate. Re-exported so every caller — the
/// walker below and the test-report name recovery — keeps its spelling.
pub use almide_base::names::rust_safe_fn_name;

/// The Rust symbol of a module fn (`module_origin` set): `almide_rt_<origin>_<name>`.
/// The IR name stays clean; the prefix is a rendering concern, and the
/// passes that must know a call's callee read it from here.
pub fn module_fn_symbol(raw_name: &str, origin: &str) -> String {
    // A qualified-method fn (e.g. a Codec `Type.encode` whose type is now the
    // namespaced `mod.Type`) flattens to `mod_Type_method`; the emit prefix
    // already adds `almide_rt_<origin>_`, so strip a leading `<origin>_` to
    // avoid doubling the module (#433 × #411-B). Mirrors the call-site strip;
    // gated on a dotted IR name so plain module fns are unaffected.
    let base: String = if raw_name.contains('.') {
        almide_base::names::strip_module_path(raw_name, origin).map_or_else(|| rust_safe_fn_name(raw_name), rust_safe_fn_name)
    } else {
        rust_safe_fn_name(raw_name)
    };
    // No keyword escape on this branch: a prefixed symbol is never a Rust
    // keyword, and the call-emitting paths (render_expr_call,
    // prefix_intra_module_calls, ...) mangle without escaping — escaping
    // before prefixing produced `almide_rt_util_r#move` (#1494).
    format!("almide_rt_{}_{}", origin, base)
}

#[cfg(test)]
mod rust_safe_fn_name_tests {
    use super::rust_safe_fn_name;

    /// #1721: same ASCII skeleton + same non-ASCII count must NOT collide.
    #[test]
    fn same_skeleton_nonascii_names_stay_distinct() {
        let a = rust_safe_fn_name("__test_almd_a: 値を取る旗に値が無ければ断る");
        let b = rust_safe_fn_name("__test_almd_a: 旗の値は位置引数に混ざらない");
        assert_ne!(a, b, "lossy mangle collided: {a}");
    }

    /// ASCII names keep their exact historical spelling — zero churn for the
    /// existing corpus, and the test-report recovery keeps matching.
    #[test]
    fn ascii_names_are_untouched_by_the_hash_rule() {
        assert_eq!(rust_safe_fn_name("__test_almd_a + b (fast)"), "__test_almd_a__plus__b_fast");
        assert_eq!(rust_safe_fn_name("string mismatch"), "string_mismatch");
    }

    /// The suffix is a pure function of the original spelling (stable across
    /// runs and platforms), so a reordered file keeps its names.
    #[test]
    fn hash_suffix_is_stable() {
        let once = rust_safe_fn_name("日本語のテスト、一");
        assert_eq!(once, rust_safe_fn_name("日本語のテスト、一"));
        assert!(once.ends_with(|c: char| c.is_ascii_hexdigit()));
    }
}

/// runtime prefix, and append the generics suffix.
fn render_fn_safe_name(
    ctx: &RenderContext,
    func: &IrFunction,
    fn_generics: &str,
    is_rust_effect_main: bool,
    is_rust_plain_main_with_forces: bool,
) -> String {
    // Sanitize function name: spaces/dots/hyphens → underscores.
    // Test blocks already carry `TEST_NAME_PREFIX` and their ordinal from
    // lowering (`almide_ir::test_fn_name`), so they cannot collide with user
    // fns or with each other here, however their labels fold (#3488).
    let raw_name = if is_rust_effect_main || is_rust_plain_main_with_forces {
        "__almide_main".to_string()
    } else {
        func.name.to_string()
    };
    let mut safe_name = rust_safe_fn_name(&raw_name);
    // Emit-time prefix: module_origin → "almide_rt_{origin}_{name}"
    // IR name stays clean; prefix is a rendering concern.
    if let Some(ref origin) = func.module_origin {
        safe_name = module_fn_symbol(&raw_name, origin);
    } else if !(is_rust_effect_main || is_rust_plain_main_with_forces) {
        // Escape a Rust-keyword fn name (`box` → `r#box`) so the DEFINITION
        // matches the CALL site exactly (#659). Only unprefixed names can
        // collide with a keyword, so the escape lives on this branch (#1494).
        // The generated `__almide_main` is the compiler's own spelling (the
        // `main` wrapper calls it verbatim), not a user name to keep hygienic.
        safe_name = escape_rust_ident(&safe_name, ctx.templates);
    }
    format!("{}{}", safe_name, fn_generics)
}

/// Wrap `effect fn main`: report an unhandled error via Display + exit 1.
/// Both wrapper shapes first FORCE the abortable lazy top-lets in
/// declaration order, so an aborting initializer (integer `/`/`%`) fires at
/// startup — byte-identical to wasm's eager top-let evaluation in
/// `_start`. Extracted from `render_function` (cog>25 decomposition).
/// The first statements of every native `main` (#1950): put SIGPIPE back to
/// its default disposition. Rust's std ignores SIGPIPE at startup, so a
/// reader closing early (`prog | head`) would turn the next `println` into
/// "failed printing to stdout: Broken pipe" and exit 101; with the default
/// disposition the process stops quietly the way `yes | head` does.
/// Self-contained (no runtime symbol) so it renders the same in the
/// single-file and module layouts. A no-op off unix, and under Miri, which
/// cannot call `signal` and runs the generated crate to find UB in the
/// runtime's `unsafe` (#4009).
// SAFETY: (of the emitted call) signal(2) is declared with its C prototype
// (an int and a pointer-sized handler, returning one), and called with
// SIGPIPE and SIG_DFL (0): no handler address of ours is handed over.
pub(crate) const MAIN_SIGPIPE_PRELUDE: &str = "    #[cfg(all(unix, not(miri)))]\n    {\n        extern \"C\" {\n            fn signal(sig: i32, handler: usize) -> usize;\n        }\n        // SIGPIPE = 13, SIG_DFL = 0\n        unsafe {\n            signal(13, 0);\n        }\n    }\n";

/// The allocator policy every native `main` sets first (#4620, owner ruling
/// 2026-11-20): glibc's malloc adapts its trim and mmap thresholds at run
/// time, so a program that frees and reallocates large blocks in a loop gave
/// the top of its heap back to the kernel and faulted it in again every
/// round (p13: 26 s native, 3.5 s with both thresholds fixed, at the same
/// peak RSS), and the instructions it ran varied by up to a fifth between
/// runs of the same program. M_TRIM_THRESHOLD (-1) is set to the largest
/// `int` and M_MMAP_THRESHOLD (-3) to 1 GiB, the values measured. Only glibc
/// has these knobs; elsewhere, and under Miri, it is a no-op.
// SAFETY: (of the emitted call) mallopt(3) is declared with its C prototype
// (two ints, returning an int) and called with two of its documented
// parameters, before the program allocates anything of its own.
pub(crate) const MAIN_ALLOC_PRELUDE: &str = "    #[cfg(all(target_os = \"linux\", target_env = \"gnu\", not(miri)))]\n    {\n        extern \"C\" {\n            fn mallopt(param: i32, value: i32) -> i32;\n        }\n        // M_TRIM_THRESHOLD = -1, M_MMAP_THRESHOLD = -3 (#4620)\n        unsafe {\n            mallopt(-1, i32::MAX);\n            mallopt(-3, 1 << 30);\n        }\n    }\n";

/// Call-stack exhaustion as the defined abort (C-196): replace std's
/// guard-page handler with the one that prints `Error: stack overflow` and
/// exits 1 (prelude_stack.rs), before anything else in `main` runs.
const MAIN_STACK_PRELUDE: &str = "    almide_stack_guard_install();\n";

/// The stdout buffer's flush on a panic (#2245): stdout is buffered (a
/// line written in fragments, `io.print`-less pieces), and a panic unwinding out of `main` never runs
/// the main thread's thread-local destructors, so the lines a program printed
/// before an `assert` failed would be lost. The hook flushes, then hands the
/// panic to the default hook — the message and exit code are unchanged.
const MAIN_STDOUT_PRELUDE: &str = "    {\n        let __almide_hook = std::panic::take_hook();\n        std::panic::set_hook(std::boxed::Box::new(move |info| { almide_stdout_flush(); __almide_hook(info); }));\n    }\n";

/// A lazy top-let whose stored value is not `Sync` renders as a per-thread
/// slot behind a `Deref` handle (`top_let_thread_lazy`), not a `static
/// LazyLock`: rustc refuses a non-`Sync` static. Decided by type — an
/// `Rc`-backed leaf (a closure, #2537; a `Bytes` / `Matrix`, #3287) anywhere
/// in the STORED shape, through user records and variants transitively
/// (`rc_blocked_types`). A `Bytes` / `Matrix` the glue stores raw (`Vec<u8>`,
/// through List / Option / Result / tuple, #617) is `Sync` and stays a
/// shared static. A public alias (`type Handler = (Int) -> Int`) is expanded
/// transparently by `render_type`, so it is looked through here too.
pub(crate) fn top_let_is_thread_local(ctx: &RenderContext, ty: &Ty) -> bool {
    fn stored_holds_rc(ctx: &RenderContext, ty: &Ty, raw: bool, depth: u32) -> bool {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        if depth > 32 {
            return false;
        }
        match ty {
            Ty::Bytes | Ty::Matrix | Ty::Applied(TC::Matrix, _) => !raw,
            Ty::Fn { .. } => true,
            Ty::Named(name, args) => {
                ctx.ann.rc_blocked_types.contains(name.as_str())
                    || args.iter().any(|t| stored_holds_rc(ctx, t, false, depth + 1))
                    || ctx.type_aliases.get(name).is_some_and(|t| stored_holds_rc(ctx, t, raw, depth + 1))
            }
            Ty::Applied(TC::List | TC::Option | TC::Result, args) | Ty::Tuple(args) => {
                args.iter().any(|t| stored_holds_rc(ctx, t, raw, depth + 1))
            }
            Ty::Applied(_, args) => args.iter().any(|t| stored_holds_rc(ctx, t, false, depth + 1)),
            Ty::Record { fields } | Ty::OpenRecord { fields } => {
                fields.iter().any(|(_, t)| stored_holds_rc(ctx, t, false, depth + 1))
            }
            _ => false,
        }
    }
    stored_holds_rc(ctx, ty, expressions::rc_cow_needs_glue(ty), 0)
}

/// Has a value of type `ty` room for a closure: a fn type anywhere in it,
/// through the program's type aliases and declared types, or a type variable?
pub(crate) fn may_hold_closure(ctx: &RenderContext, ty: &Ty) -> bool {
    fn holds(ctx: &RenderContext, ty: &Ty, depth: usize) -> bool {
        if depth > 32 {
            return true;
        }
        match ty {
            Ty::TypeVar(_) | Ty::Unknown => true,
            Ty::Named(name, args) => {
                ctx.ann.fn_blocked_types.contains(name.as_str())
                    || args.iter().any(|t| holds(ctx, t, depth + 1))
                    || ctx.type_aliases.get(name).is_some_and(|t| holds(ctx, t, depth + 1))
            }
            Ty::Applied(_, args) | Ty::Tuple(args) => args.iter().any(|t| holds(ctx, t, depth + 1)),
            _ => declarations::ty_has_fn_with(ty, &ctx.ann.fn_blocked_types),
        }
    }
    holds(ctx, ty, 0)
}

/// The text `effect fn main`'s wrapper prints after `Error: ` for main's own
/// error type `E` (#3474, C-035) — the rendering main's `!` abort gives an
/// error: a `String` as is (also the effect channel of a main not declared
/// `Result`), a `List[String]` joined with `", "` (`map_err_join`), any other
/// type its repr (`almide_repr`, the text `"${e}"` shows). A number or a
/// `Bool` keeps the `Display` it always printed, which its repr is.
fn main_err_message(ctx: &RenderContext, ret_ty: &Ty) -> &'static str {
    let Some((_, err)) = ret_ty.inner2() else { return "__almide_err" };
    let mut err = err;
    for _ in 0..32 {
        let Ty::Named(name, args) = err else { break };
        match ctx.type_aliases.get(name) {
            Some(t) if args.is_empty() => err = t,
            _ => break,
        }
    }
    match err {
        Ty::String | Ty::Bool | Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 | Ty::Float | Ty::Float32 | Ty::Float64 => "__almide_err",
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a) if matches!(a.as_slice(), [Ty::String]) => "__almide_err.join(\", \")",
        _ => "almide_repr(&__almide_err)",
    }
}

fn wrap_main_fn_code(fn_code: String, ctx: &RenderContext, ret_ty: &Ty, is_rust_effect_main: bool, is_rust_plain_main_with_forces: bool) -> String {
    let force_lines: String = ctx.ann.global_init_order.iter()
        .filter_map(|v| ctx.ann.globals.get(v).map(|i| (v, i)))
        .filter(|(_, i)| matches!(i.storage, almide_ir::top_let_storage::TopLetStorage::Lazy { eager_force: true }))
        .map(|(v, i)| if top_let_is_thread_local(ctx, &ctx.var_table.get(*v).ty) {
            format!("    let _ = &*{};\n", i.static_name)
        } else {
            format!("    std::sync::LazyLock::force(&{});\n", i.static_name)
        })
        .collect();
    if is_rust_effect_main {
        format!("{}\n\nfn main() {{\n{}{}{}{}{}{}    if let Err(__almide_err) = __almide_main() {{\n        almide_stdout_finish();\n        eprintln!(\"Error: {{}}\", {});\n        std::process::exit(1);\n    }}\n    almide_stdout_finish();\n}}", fn_code, MAIN_SIGPIPE_PRELUDE, MAIN_ALLOC_PRELUDE, key_encode::KEY_TYPES_MARKER, MAIN_STACK_PRELUDE, MAIN_STDOUT_PRELUDE, force_lines, main_err_message(ctx, ret_ty))
    } else if is_rust_plain_main_with_forces {
        format!("{}\n\nfn main() {{\n{}{}{}{}{}{}    __almide_main();\n    almide_stdout_finish();\n}}", fn_code, MAIN_SIGPIPE_PRELUDE, MAIN_ALLOC_PRELUDE, key_encode::KEY_TYPES_MARKER, MAIN_STACK_PRELUDE, MAIN_STDOUT_PRELUDE, force_lines)
    } else {
        fn_code
    }
}

pub fn render_function(ctx: &RenderContext, func: &IrFunction) -> String {
    let body = render_function_inner(ctx, func);
    // #572: the source-to-generated anchor — one comment per rendered fn,
    // keyed to the BODY's source line (IrFunction carries no decl span;
    // the body span is the correspondence unit the sidecar map scans).
    if ctx.trace && !body.is_empty() {
        if let Some(sp) = &func.body.span {
            return format!("// almd: fn {} @ line {}\n{}", func.name, sp.line, body);
        }
    }
    body
}

fn render_function_inner(ctx: &RenderContext, func: &IrFunction) -> String {
    let fn_ctx = fn_render_context(ctx, func);

    if let Some(rendered) = render_fn_by_attrs(ctx, func) {
        return rendered;
    }

    let params_str = render_fn_params_str(&fn_ctx, func);
    let body_str = render_fn_body_str(&fn_ctx, func);
    // A fn declared `-> Never` returns Rust's `!` (#3144): its call then fits
    // every value slot it is written in — an operand, an element, an arm —
    // where the `()` the bottom type renders as elsewhere fits none.
    let ret_str = if func.ret_ty == Ty::Never && !func.is_effect {
        "!".to_string()
    } else {
        render_type_fn(ctx, &func.ret_ty)
    };

    // Build generics string for functions
    let fn_generics = render_fn_generics_str(ctx, &fn_ctx, func);

    let (is_rust_effect_main, is_rust_plain_main_with_forces) = main_wrapper_kinds(ctx, func);

    let safe_name = render_fn_safe_name(ctx, func, &fn_generics, is_rust_effect_main, is_rust_plain_main_with_forces);

    let construct = if func.is_test {
        "test_block"
    } else if func.is_effect {
        "effect_fn_decl"
    } else {
        "fn_decl"
    };
    let fn_code = fn_ctx.templates.render_with(construct, None, &[], &[("name", safe_name.as_str()), ("params", params_str.as_str()), ("return_type", ret_str.as_str()), ("body", body_str.as_str())])
        .unwrap_or_else(|| format!("fn {}() {{ }}", func.name));

    let fn_code = wrap_main_fn_code(fn_code, ctx, &func.ret_ty, is_rust_effect_main, is_rust_plain_main_with_forces);

    prepend_doc_comment(func.doc.as_deref(), fn_code)
}

/// The per-function [`RenderContext`]: the parent's, plus this fn's auto-`?`
/// mode, its reference-param sets and the error type its `?` propagates into.
///
/// A fn declared `Result[_, E]` propagates into `E`; an effect fn declared with
/// a non-Result type is auto-wrapped to `Result<_, String>`, so it propagates
/// into `String`. A plain fn with no Result return propagates into nothing. The
/// Unwrap renderer uses this to skip the Debug `map_err` coercion when the
/// source error type already matches.
fn fn_render_context<'a>(ctx: &RenderContext<'a>, func: &IrFunction) -> RenderContext<'a> {
    let fn_err_ty = match func.ret_ty.inner2() {
        Some((_, err_ty)) => Some(err_ty.clone()),
        None if func.is_effect && !func.is_test => Some(almide_lang::types::Ty::String),
        None => None,
    };
    RenderContext {
        templates: ctx.templates,
        var_table: ctx.var_table,
        indent: ctx.indent,
        target: ctx.target,
        auto_unwrap: func.is_effect && !func.is_test,
        is_test: func.is_test,
        bang_unwraps: func.is_test,
        ann: ctx.ann.clone(),
        type_aliases: ctx.type_aliases.clone(),
        generic_types: ctx.generic_types.clone(),
        minimal_generic_bounds: ctx.minimal_generic_bounds,
        repr_c: ctx.repr_c,
        trace: ctx.trace,
        repr_named_types: ctx.repr_named_types.clone(),
        newtype_ctors: ctx.newtype_ctors.clone(),
        fn_err_ty,
        temps: TempNumbers::default(),
    }
}

/// The same context with `fn_err_ty` replaced — a closure body propagates its
/// `!` into the CLOSURE's own error channel, not the enclosing fn's (#2722).
pub(crate) fn with_fn_err_ty<'a>(ctx: &RenderContext<'a>, fn_err_ty: Option<almide_lang::types::Ty>) -> RenderContext<'a> {
    RenderContext {
        templates: ctx.templates,
        var_table: ctx.var_table,
        indent: ctx.indent,
        target: ctx.target,
        auto_unwrap: ctx.auto_unwrap,
        is_test: ctx.is_test,
        bang_unwraps: ctx.bang_unwraps,
        ann: ctx.ann.clone(),
        type_aliases: ctx.type_aliases.clone(),
        generic_types: ctx.generic_types.clone(),
        minimal_generic_bounds: ctx.minimal_generic_bounds,
        repr_c: ctx.repr_c,
        trace: ctx.trace,
        repr_named_types: ctx.repr_named_types.clone(),
        newtype_ctors: ctx.newtype_ctors.clone(),
        fn_err_ty,
        temps: ctx.temps.clone(),
    }
}

/// The renderings an ATTRIBUTE decides outright, before any body is walked:
///
/// * Dispatch-only fns (body is Hole): `@inline_rust` / `@intrinsic` templates
///   are inlined at call sites, so no Rust fn is emitted. A package fn with
///   `@inline_rust` AND a real fallback body still renders normally, so
///   same-module calls (tests, internal) have a callable function.
/// * `@extern(rust, "mod", "fn")` → native module call (`render_native_call`);
///   `@extern(wasm, "env", "fn")` → WASM host import (future);
///   `@extern(rs, …)` → the same as `rust` (the older spelling);
///   `@extern(c, "lib", "fn")` → C FFI with an `extern "C"` block.
/// * `@export` → render the body normally, then wrap with
///   `#[no_mangle] pub extern "C"`.
///
/// `None` leaves the fn to the ordinary rendering path.
fn render_fn_by_attrs(ctx: &RenderContext, func: &IrFunction) -> Option<String> {
    let has_codegen_attr =
        func.attrs.iter().any(|a| matches!(a.name.as_str(), "inline_rust" | "intrinsic"));
    let body_is_dispatch_only = matches!(func.body.kind, IrExprKind::Hole | IrExprKind::Todo { .. })
        || matches!(&func.body.kind, IrExprKind::ResultOk { expr }
            if matches!(expr.kind, IrExprKind::Hole | IrExprKind::Todo { .. }));
    if matches!(ctx.target, Target::Rust) && has_codegen_attr && body_is_dispatch_only {
        return Some(String::new());
    }
    if !func.extern_attrs.is_empty() {
        if let Some(rendered) = try_render_extern_fn(ctx, func) {
            return Some(rendered);
        }
    }
    if !func.export_attrs.is_empty() {
        return try_render_export_fn(ctx, func);
    }
    None
}

/// `(is_rust_effect_main, is_rust_plain_main_with_forces)` — whether this fn
/// needs one of the two `fn main` wrappers.
///
/// `effect fn main` is renamed to `__almide_main` and given a thin `fn main`
/// wrapper that reports an unhandled `Err` via Display (`Error: <msg>`) and
/// exits 1 — instead of Rust's default `Termination`, which prints the Debug
/// form (`Error: "<msg>"`, with quotes). This keeps the error format an
/// intentional Almide decision and lets the WASM target match it byte-for-byte.
///
/// A plain (non-effect) `fn main` also needs the wrapper when there are
/// abortable lazy top-lets to force at startup (wasm-eager parity).
fn main_wrapper_kinds(ctx: &RenderContext, func: &IrFunction) -> (bool, bool) {
    let is_rust_main = matches!(ctx.target, Target::Rust)
        && func.name.as_str() == "main"
        && !func.is_test;
    // A plain `main` is wrapped as well since #1950: the wrapper is where
    // the process-level setup (SIGPIPE back to its default disposition, the
    // eager top-let forces) runs before the user's body.
    (
        is_rust_main && func.is_effect,
        is_rust_main && !func.is_effect,
    )
}

/// Prefix `code` with `doc` rendered as `///` lines, if there is one.
fn prepend_doc_comment(doc: Option<&str>, code: String) -> String {
    let Some(doc) = doc else { return code };
    let doc_lines: String = doc
        .lines()
        .map(|line| if line.is_empty() { "///".to_string() } else { format!("/// {}", line) })
        .collect::<Vec<_>>()
        .join("\n");
    format!("{}\n{}", doc_lines, code)
}

include!("program_render.rs");
include!("extern_c.rs");
