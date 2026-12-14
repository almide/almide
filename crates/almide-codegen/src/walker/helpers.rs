use almide_ir::*;
use almide_lang::types::Ty;
use super::RenderContext;

pub(crate) const SYNTHETIC_VAR_PREFIX: &str = "__almide_ir";

pub(crate) fn synthetic_ident(name: &str) -> String {
    let rest = name.trim_start_matches('_');
    format!("{SYNTHETIC_VAR_PREFIX}{}_{rest}", name.len() - rest.len())
}

impl RenderContext<'_> {
    pub(crate) fn param_ident(&self, p: &IrParam) -> String {
        if self.var_table.get(p.var).synthetic { self.var_name(p.var) } else { super::escape_rust_ident(p.name.as_str(), self.templates) }
    }

    pub(crate) fn is_temp_named(&self, id: VarId, prefix: &str) -> bool {
        let info = self.var_table.get(id);
        info.synthetic && info.name.as_str().starts_with(prefix)
    }
}

/// Try to render via template, fallback to default string.
pub fn template_or(ctx: &RenderContext, construct: &str, attrs: &[&str], fallback: &str) -> String {
    ctx.templates.render_with(construct, None, attrs, &[])
        .unwrap_or_else(|| fallback.to_string())
}

/// Escape user text so it can be spliced verbatim into a Rust `"…"` literal.
/// The one rule lives in `almide_base::rust_lit` (#3438: it also escapes the
/// bidi controls rustc refuses raw), shared with the v1 native renderer.
pub use almide_base::rust_lit::{escape_rust_fmt_str, escape_rust_str};

/// Add statement terminator (`;` in Rust, `;` in TS) if the rendered string doesn't already end with one.
/// A statement that renders to nothing (a Perceus `RcInc`/`RcDec`, which only
/// the wasm leg executes) stays nothing: a lone `;` is rustc's
/// `redundant_semicolons` warning in every emitted program that reaches it.
pub fn terminate_stmt(ctx: &RenderContext, rendered: String) -> String {
    if rendered.trim().is_empty() {
        return String::new();
    }
    let term = template_or(ctx, "stmt_terminator", &[], ";");
    if !term.is_empty() && !rendered.ends_with(';') && !rendered.ends_with('}') {
        format!("{}{}", rendered, term)
    } else {
        rendered
    }
}

/// Check if a type contains a reference to a named type (for recursive Box detection).
/// Uses Ty::any_child_recursive for uniform traversal.
pub fn ty_contains_name(ty: &Ty, name: &str) -> bool {
    ty.any_child_recursive(&|t| match t {
        Ty::Named(n, _) => n == name,
        Ty::Variant { name: vn, .. } => vn == name,
        _ => false,
    })
}

/// Does `ty` reference ANY type in `recursive` (a set of names that participate
/// in a recursion cycle)? Generalizes `ty_contains_name` from direct
/// self-recursion to MUTUAL recursion (`type A = A(B); type B = B(A)`), where a
/// field references a *different* cycle member rather than the enclosing type's
/// own name — without an indirection there, native rustc rejects the pair as
/// infinitely sized (E0072) (#656). Over-inclusion only adds a harmless extra Box.
pub fn ty_contains_any_recursive(ty: &Ty, recursive: &std::collections::HashSet<String>) -> bool {
    ty.any_child_recursive(&|t| match t {
        Ty::Named(n, _) => recursive.contains(n.as_str()),
        Ty::Variant { name: vn, .. } => recursive.contains(vn.as_str()),
        _ => false,
    })
}

/// Check if an expression tree contains break or continue (for IIFE avoidance)
pub fn contains_loop_control(expr: &IrExpr) -> bool {
    match &expr.kind {
        IrExprKind::Break | IrExprKind::Continue => true,
        IrExprKind::Block { stmts, expr } => {
            stmts.iter().any(|s| match &s.kind {
                IrStmtKind::Expr { expr } => contains_loop_control(expr),
                IrStmtKind::Bind { value, .. } => contains_loop_control(value),
                IrStmtKind::Assign { value, .. } => contains_loop_control(value),
                _ => false,
            }) || expr.as_ref().map_or(false, |e| contains_loop_control(e))
        }
        IrExprKind::If { cond, then, else_ } =>
            contains_loop_control(cond) || contains_loop_control(then) || contains_loop_control(else_),
        _ => false,
    }
}

/// Check if a type tree contains any named TypeVars (non-? prefix).
/// Uses Ty::any_child_recursive for uniform traversal.
pub fn ty_has_named_typevar(ty: &Ty) -> bool {
    ty.any_child_recursive(&|t| matches!(t, Ty::TypeVar(n) if !n.starts_with('?')))
}

/// Replace named TypeVars with Ty::Unknown (rendered as _).
/// Uses Ty::map_children for uniform recursive traversal.
pub fn erase_named_typevars(ty: Ty) -> Ty {
    match &ty {
        Ty::TypeVar(n) if !n.starts_with('?') => Ty::Unknown,
        _ => ty.map_children(&|child| erase_named_typevars(child.clone())),
    }
}

/// Replace every Fn type (at any depth) with Ty::Unknown (rendered as `_`).
///
/// Rust forbids `impl Trait` in the type of a variable binding (E0562), so a
/// `let`/`var` whose type *contains* a closure type — e.g. a tuple element
/// `(impl Fn() -> () + Clone, i64)`, a map value `HashMap<String, impl Fn..>`,
/// or a record field — cannot be written literally. Erasing the Fn subtree to
/// `_` lets Rust infer the concrete (unnameable) closure type from the RHS,
/// while preserving the surrounding container shape (`(_, i64)`,
/// `HashMap<String, _>`). The closure value itself is emitted unchanged and is
/// `Clone` (captures are `Rc`/`Copy` clones), so later `g.clone()()` call sites
/// keep working.
///
/// A top-level Fn is already mapped to `Ty::Unknown` by the binding code before
/// this runs, so this only rewrites Fn types nested inside containers.
pub fn erase_fn_types(ty: Ty) -> Ty {
    match &ty {
        Ty::Fn { .. } => Ty::Unknown,
        _ => ty.map_children(&|child| erase_fn_types(child.clone())),
    }
}

/// Indent each non-empty line by the given number of spaces.
pub fn indent_lines(s: &str, spaces: usize) -> String {
    let prefix = " ".repeat(spaces);
    s.lines()
        .map(|line| if line.is_empty() { String::new() } else { format!("{}{}", prefix, line) })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn paren_head(s: String) -> String {
    if head_has_struct_literal(&s) { format!("({s})") } else { s }
}

fn head_has_struct_literal(s: &str) -> bool {
    let b = s.as_bytes();
    let mut depth = 0usize;
    let mut i = 0;
    while i < b.len() {
        match b[i] {
            b'"' => {
                i += 1;
                while i < b.len() && b[i] != b'"' {
                    if b[i] == b'\\' { i += 1; }
                    i += 1;
                }
            }
            b'\'' if i + 2 < b.len() && b[i + 2] == b'\'' => i += 2,
            b'\'' if i + 3 < b.len() && b[i + 1] == b'\\' && b[i + 3] == b'\'' => i += 3,
            b'(' | b'[' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'{' => {
                if depth == 0 {
                    let prev = s[..i].trim_end();
                    let word: String = prev.chars().rev().take_while(|c| c.is_alphanumeric() || *c == '_').collect::<Vec<_>>().into_iter().rev().collect();
                    let ends_path = prev.ends_with('>') || !word.is_empty();
                    if ends_path && !matches!(word.as_str(), "else" | "loop" | "unsafe" | "move" | "async" | "const") {
                        return true;
                    }
                }
                depth += 1;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

/// Render the body of an expression as flat lines (unwrapping Block if present).
/// Used by if/else branches and other contexts that provide their own `{ }` wrapping.
pub fn render_body_content(ctx: &RenderContext, expr: &almide_ir::IrExpr) -> String {
    match &expr.kind {
        IrExprKind::Block { stmts, expr: tail } => {
            let mut parts: Vec<String> = stmts.iter()
                .map(|s| terminate_stmt(ctx, super::statements::render_stmt(ctx, s)))
                .filter(|s| !s.is_empty())
                .collect();
            if let Some(e) = tail {
                let expr_str = super::expressions::render_expr_owned(ctx, e);
                let is_control = matches!(&e.kind, IrExprKind::Break | IrExprKind::Continue);
                if is_control {
                    parts.push(expr_str);
                } else {
                    parts.push(ctx.templates.render_with("block_result_expr", None, &[], &[("expr", expr_str.as_str())])
                        .unwrap_or_else(|| expr_str.clone()));
                }
            }
            parts.join("\n")
        }
        _ => super::expressions::render_expr_owned(ctx, expr),
    }
}

/// Render a Fn type as Rc<dyn Fn(...) -> T> (for Fn types inside collections — cloneable)
pub fn render_type_rc_fn(ctx: &RenderContext, ty: &Ty) -> String {
    render_type_field_fn(ctx, ty)
}

/// Render a Fn type as the bare trait object `dyn Fn(...) -> T` — the type
/// behind a borrowed callable param (`f: &dyn Fn(i64) -> i64`, #2288). Fn
/// types NESTED in its params / return stay `Rc<dyn Fn>` (values that flow
/// through the call).
pub fn render_type_dyn_fn(ctx: &RenderContext, ty: &Ty) -> String {
    match ty {
        Ty::Fn { is_effect: _, params, ret } => {
            let params_str = params.iter().map(|p| render_type_field_fn(ctx, p)).collect::<Vec<_>>().join(", ");
            let ret_str = render_type_field_fn(ctx, ret);
            format!("dyn Fn({}) -> {}", params_str, ret_str)
        }
        _ => super::types::render_type(ctx, ty),
    }
}

/// Render a `fan.*` thread-thunk's boxed trait-object type:
/// `Box<dyn Fn(params) -> ret + {bounds}>` (`bounds` = `"Send + Sync"`).
///
/// `Box<dyn Fn + Send + Sync>` *itself* implements `Fn + Send + Sync`, so a boxed
/// thunk slots into the runtime's `Vec<impl Fn() -> _ + Send + Sync>` parameter
/// with no signature change — while distinct CAPTURING closures, which cannot
/// share one `impl Fn` type (E0308), unify as one trait-object element type.
pub fn render_type_box_fn(ctx: &RenderContext, ty: &Ty, bounds: &str) -> String {
    match ty {
        Ty::Fn { is_effect: _, params, ret } => {
            let params_str = params.iter().map(|p| super::types::render_type(ctx, p)).collect::<Vec<_>>().join(", ");
            let ret_str = super::types::render_type(ctx, ret);
            format!("std::boxed::Box<dyn Fn({}) -> {} + {}>", params_str, ret_str, bounds)
        }
        _ => super::types::render_type(ctx, ty),
    }
}

pub(crate) fn tuple_elems_join<S: AsRef<str>>(parts: &[S]) -> String {
    match parts {
        [single] => format!("{},", single.as_ref()),
        _ => parts.iter().map(|s| s.as_ref()).collect::<Vec<_>>().join(", "),
    }
}

pub(super) fn ty_mentions_fn(ty: &Ty) -> bool {
    match ty {
        Ty::Fn { .. } => true,
        Ty::Tuple(ts) => ts.iter().any(ty_mentions_fn),
        Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| ty_mentions_fn(t)),
        Ty::Applied(_, args) | Ty::Named(_, args) => args.iter().any(ty_mentions_fn),
        _ => false,
    }
}

pub(crate) fn render_type_field_fn(ctx: &RenderContext, ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    if !ty_mentions_fn(ty) {
        return super::types::render_type(ctx, ty);
    }
    let rf = |t: &Ty| render_type_field_fn(ctx, t);
    let tmpl = |name: &str, kv: &[(&str, &str)], fb: String| {
        ctx.templates.render_with(name, None, &[], kv).unwrap_or(fb)
    };
    match ty {
        Ty::Fn { is_effect: _, params, ret } => {
            let params_str = params.iter().map(&rf).collect::<Vec<_>>().join(", ");
            let ret_str = rf(ret);
            tmpl("type_fn_field", &[("params", params_str.as_str()), ("return", ret_str.as_str())],
                format!("std::rc::Rc<dyn Fn({}) -> {}>", params_str, ret_str))
        }
        Ty::Tuple(elems) => {
            let parts = tuple_elems_join(&elems.iter().map(&rf).collect::<Vec<_>>());
            tmpl("type_tuple", &[("elements", parts.as_str())], format!("({})", parts))
        }
        Ty::Applied(TCI::List, args) if args.len() == 1 => {
            let inner = rf(&args[0]);
            tmpl("type_list", &[("inner", inner.as_str())], format!("AlmideList<{}>", inner))
        }
        Ty::Applied(TCI::Map, args) if args.len() == 2 => {
            let (k, v) = (rf(&args[0]), rf(&args[1]));
            tmpl("type_map", &[("key", k.as_str()), ("value", v.as_str())], format!("std::collections::HashMap<{}, {}>", k, v))
        }
        Ty::Applied(TCI::Option, args) if args.len() == 1 => {
            let inner = rf(&args[0]);
            tmpl("type_option", &[("inner", inner.as_str())], format!("Option<{}>", inner))
        }
        Ty::Applied(TCI::Result, args) if args.len() == 2 => {
            let (ok, err) = (rf(&args[0]), rf(&args[1]));
            tmpl("type_result", &[("ok", ok.as_str()), ("err", err.as_str())], format!("Result<{}, {}>", ok, err))
        }
        _ => super::types::render_type(ctx, ty),
    }
}

#[cfg(test)]
mod tests {
    use super::{synthetic_ident, SYNTHETIC_VAR_PREFIX};

    #[test]
    fn synthetic_idents_are_injective_and_snake_case() {
        let names = ["x", "_x", "__x", "x_", "__tco_tmp_a", "_fn_arg0", "v0", "__cap_12"];
        let rendered: std::collections::HashSet<String> = names.iter().map(|n| synthetic_ident(n)).collect();
        assert_eq!(rendered.len(), names.len());
        assert_eq!(synthetic_ident("__tco_tmp_a"), "__almide_ir2_tco_tmp_a");
        assert!(rendered.iter().all(|r| !r.trim_start_matches('_').contains("__")));
    }

    #[test]
    fn no_spelled_binder_enters_the_temp_space() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut stack = vec![root.join("src"), root.join("templates")];
        while let Some(dir) = stack.pop() {
            for entry in std::fs::read_dir(&dir).expect("read_dir") {
                let path = entry.expect("entry").path();
                if path.is_dir() { stack.push(path); continue; }
                if path.ends_with("walker/helpers.rs") { continue; }
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                assert!(!text.contains(SYNTHETIC_VAR_PREFIX), "{} spells the temp space", path.display());
            }
        }
    }
}
