//! Expression rendering: converts IrExpr nodes to target-specific code strings.

use almide_ir::*;
use almide_ir::annotations::VarStorage;
use almide_base::Sym;
use almide_lang::types::{Ty, TypeConstructorId};
use super::RenderContext;
use super::types::render_type;
use super::statements::{render_stmt, render_match_arm};
use super::helpers::{template_or, terminate_stmt, indent_lines, render_body_content, contains_loop_control, ty_has_named_typevar, erase_named_typevars, ty_contains_name, escape_rust_str};

/// Render a statement list. Peephole patterns are detected at IR level
/// by PeepholePass; this just renders the resulting IR nodes.
fn render_stmts(ctx: &RenderContext, stmts: &[IrStmt]) -> Vec<String> {
    stmts.iter().map(|s| render_stmt(ctx, s)).filter(|s| !s.trim().is_empty()).collect()
}

/// Render an expression ensuring an owned value (not AlmideRcCow wrapper).
/// For AlmideRcCow vars, produces `(*var).clone()` to yield the unwrapped T.
/// Used at sites that need owned T: function args, record fields, concat operands.
pub(crate) fn render_expr_owned(ctx: &RenderContext, expr: &IrExpr) -> String {
    if let IrExprKind::Var { id } = &expr.kind {
        if ctx.ann.is_rc_cow(id) {
            return format!("(*{}).clone()", ctx.var_name(*id));
        }
    }
    render_expr(ctx, expr)
}

/// Render a closure literal (`move |params| body`). `annotate` adds explicit
/// param types: a BOXED closure (`Rc::new(move |k| …) as Rc<dyn Fn(String)>`)
/// needs them because the `as` cast does NOT back-infer the closure's param type
/// (`|k|` alone is E0282). A bare combinator-consumed lambda passes
/// `annotate = false` — a fused iterator adapter infers `&T` and an explicit `T`
/// would mismatch.
fn render_lambda(ctx: &RenderContext, params: &[(VarId, Ty)], body: &IrExpr, annotate: bool) -> String {
    let borrowed = params.first().is_some_and(|(id, _)| ctx.ann.borrowed_lambda_params.contains(id));
    render_lambda_with(ctx, params, body, annotate, borrowed)
}

/// [`render_lambda`] with the closure form decided by the caller: `borrowed`
/// renders the plain `|params| body` (a scope that borrows what it reads —
/// a chain step, or the lambda under a `Borrow` at a callee's `&dyn Fn` slot,
/// #2288), otherwise the `move` closure that owns its captures.
pub(super) fn render_lambda_with(ctx: &RenderContext, params: &[(VarId, Ty)], body: &IrExpr, annotate: bool, borrowed: bool) -> String {
    let params_str = params.iter()
        .map(|(id, ty)| {
            let name = ctx.var_name(*id).to_string();
            if annotate && !ty.has_unresolved_deep() {
                format!("{}: {}", name, render_type(ctx, ty))
            } else {
                name
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    // #2722: a `!` in the body propagates into the closure's own channel. A
    // fallible closure returns `Result[_, E]`; its `!`s coerce against THAT
    // `E`, not the enclosing fn's — `?` on a typed error inside a `String`
    // channel needs the Debug `map_err` even in a fn whose error is the same
    // typed `E` (the E0277 "`?` couldn't convert the error to `String`").
    let fn_err_ty = match &body.ty {
        Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => Some(args[1].clone()),
        _ => ctx.fn_err_ty.clone(),
    };
    // #5210: that holds in a test too — the test's `.unwrap()` form belongs to
    // the test body and to a closure with no channel to propagate into.
    let bang_unwraps = ctx.is_test && !body.ty.is_result() && !body.ty.is_option();
    let lambda_ctx = (fn_err_ty != ctx.fn_err_ty || bang_unwraps != ctx.bang_unwraps)
        .then(|| super::RenderContext { bang_unwraps, ..super::with_fn_err_ty(ctx, fn_err_ty) });
    let ctx = lambda_ctx.as_ref().unwrap_or(ctx);
    let mut body_str = if let IrExprKind::Var { id } = &body.kind {
        if ctx.ann.is_rc_cow(id) {
            format!("(*{}).clone()", ctx.var_name(*id))
        } else { render_expr(ctx, body) }
    } else { render_expr(ctx, body) };
    // Nested (curried) lambda: box the returned closure as `Rc<dyn Fn>` with an
    // explicit cast so `Rc<concrete-closure>` coerces to the trait object the
    // outer closure's return type demands (E0271 without the cast).
    if matches!(&body.kind, IrExprKind::Lambda { .. }) {
        let wrapped = ctx.templates.render_with("box_wrap", None, &[], &[("inner", body_str.as_str())])
            .unwrap_or_else(|| format!("std::rc::Rc::new({})", body_str));
        let cast = super::helpers::render_type_rc_fn(ctx, &body.ty);
        body_str = format!("{} as {}", wrapped, cast);
    }
    let template = if borrowed { "lambda_borrowed" } else { "lambda_single" };
    ctx.templates.render_with(template, None, &[], &[("params", params_str.as_str()), ("body", body_str.as_str())])
        .unwrap_or_else(|| "|_| { }".to_string())
}

/// `IrExprKind::LitInt` case of `render_expr`, extracted verbatim (cog>30
/// decomposition, second round on top of round 1's extraction). Pick the
/// Rust literal suffix from `expr.ty` so sized numeric types (Stage 1a/1b)
/// emit the right width: `Ty::Int32` → `i32`, `Ty::UInt8` → `u8`, and the
/// canonical `Ty::Int` keeps the legacy `i64`. Falls through to the
/// `int_literal` template for backward compatibility when ty is
/// Int / Unknown.
fn render_expr_lit_int(ctx: &RenderContext, expr: &IrExpr, value: i64) -> String {
    let value_s = value.to_string();
    // The IR slot is a 64-BIT PATTERN, not a signed number: a `UInt64`
    // magnitude in the upper half arrives here as a NEGATIVE i64 (#872), and
    // `-1u64` is not a Rust literal at all (E0600). Reinterpret at the
    // declared width — the narrower unsigned widths cannot reach the upper
    // half (their whole domain is below `i64::MAX`), so only `UInt64` needs it.
    let unsigned_s = (value as u64).to_string();
    match &expr.ty {
        Ty::Int8 => format!("{}i8", value_s),
        Ty::Int16 => format!("{}i16", value_s),
        Ty::Int32 => format!("{}i32", value_s),
        Ty::UInt8 => format!("{}u8", value_s),
        Ty::UInt16 => format!("{}u16", value_s),
        Ty::UInt32 => format!("{}u32", value_s),
        Ty::UInt64 => format!("{}u64", unsigned_s),
        _ => ctx.templates.render_with("int_literal", None, &[], &[("value", value_s.as_str())])
            .unwrap_or_else(|| value.to_string()),
    }
}

/// `IrExprKind::LitFloat` case of `render_expr`, extracted verbatim.
fn render_expr_lit_float(ctx: &RenderContext, expr: &IrExpr, value: f64) -> String {
    // Non-finite floats (a const-fold can produce inf/NaN, e.g.
    // `1e300 * 1e300`) have no Rust literal form: `format!("{}", inf)`
    // is the bare identifier `inf`, which the `{value}f64` template
    // turns into the undefined `inff64` (E0425). Emit the associated
    // constant directly — it needs no numeric suffix and is valid for
    // both f64 and f32.
    if !value.is_finite() {
        let f32_suffix = matches!(expr.ty, Ty::Float32);
        let assoc = if f32_suffix { "f32" } else { "f64" };
        return if value.is_nan() {
            format!("{}::NAN", assoc)
        } else if value > 0.0 {
            format!("{}::INFINITY", assoc)
        } else {
            format!("{}::NEG_INFINITY", assoc)
        };
    }
    let value_s = format!("{}", value);
    if matches!(expr.ty, Ty::Float32) {
        format!("{}f32", value_s)
    } else {
        ctx.templates.render_with("float_literal", None, &[], &[("value", value_s.as_str())])
            .unwrap_or_else(|| format!("{}", value))
    }
}

/// `IrExprKind::Match` case of `render_expr`, extracted verbatim.
fn render_expr_match(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Match { subject, arms } = &expr.kind else { unreachable!() };
    // Match subject transforms (.as_str(), .as_deref()) are handled by
    // MatchSubjectPass nanopass — walker just renders what's in the IR.
    let subj = render_expr(ctx, subject);
    // Rust's grammar forbids a bare struct literal in match-subject
    // position ("struct literals are not allowed here") — a record/
    // variant brace construction must be parenthesized (#490).
    let subj = if matches!(&subject.kind, IrExprKind::Record { name: Some(_), .. } | IrExprKind::SpreadRecord { .. }) {
        format!("({})", subj)
    } else {
        subj
    };
    let borrowed = super::statements::subject_is_borrowed(ctx, subject);
    let mut arms_raw = arms.iter()
        .map(|arm| render_match_arm(ctx, arm, &expr.ty, &subject.ty, borrowed))
        .collect::<Vec<_>>()
        .join("\n");
    // #610 refinement backstop: guard-lowered box patterns don't count toward
    // rustc's exhaustiveness, so a checker-verified-total match needs a dead
    // catch-all or the native build dies as E0004.
    if super::statements::match_needs_unreachable_backstop(ctx, arms, &subject.ty) {
        arms_raw.push_str("\n_ => unreachable!(\"checker-verified exhaustive match: box-pattern refinement fell through\"),");
    }
    let arms_str = indent_lines(&arms_raw, 4);
    let fallback = format!("match {} {{\n{}\n}}", subj, arms_str);
    ctx.templates.render_with("match_expr", None, &[], &[("subject", subj.as_str()), ("arms", arms_str.as_str())])
        .unwrap_or(fallback)
}

/// `LitStr { value }` case of `render_expr`.
fn render_expr_lit_str(ctx: &RenderContext, value: &str) -> String {
    let escaped = escape_rust_str(value);
    ctx.templates.render_with("string_literal", None, &[], &[("value", escaped.as_str())])
        .unwrap_or_else(|| format!("\"{}\"", escaped))
}

/// `UnOp { op, operand }` case of `render_expr`.
fn render_expr_unop(ctx: &RenderContext, op: UnOp, operand: &IrExpr) -> String {
    let inner = render_expr(ctx, operand);
    match op {
        UnOp::NegInt | UnOp::NegFloat => format!("(-{})", inner),
        UnOp::Not => format!("(!{})", inner),
    }
}

/// `While { cond, body }` case of `render_expr`.
fn render_expr_while(ctx: &RenderContext, cond: &IrExpr, body: &[IrStmt]) -> String {
    let cond_str = render_expr(ctx, cond);
    let body_raw = render_stmts(ctx, body).join("\n");
    let body_str = indent_lines(&body_raw, 4);
    // #3460: `while true` (the TCO loop, or a source `while true`) is `loop`,
    // which rustc's `while_true` lint asks for.
    let rendered = if matches!(cond.kind, IrExprKind::LitBool { value: true }) {
        ctx.templates.render_with("loop_block", None, &[], &[("body", body_str.as_str())])
            .unwrap_or_else(|| format!("loop {{\n{body_str}\n}}"))
    } else {
        ctx.templates.render_with("while_loop", None, &[], &[("cond", cond_str.as_str()), ("body", body_str.as_str())])
            .unwrap_or_else(|| "while _ { }".to_string())
    };
    // #4906: a loop that only appends to a list keeps its length in a local.
    super::loop_appender::with_appender(ctx, cond, rendered)
}

/// `Member { object, field }` case of `render_expr`.
fn render_member_access(ctx: &RenderContext, object: &IrExpr, field: &Sym) -> String {
    let expr_s = render_expr(ctx, object);
    let field_s = ctx.field_ident(field.as_str());
    ctx.templates.render_with("field_access", None, &[], &[("expr", expr_s.as_str()), ("field", field_s.as_str())])
        .unwrap_or_else(|| format!("{}.{}", expr_s, field_s))
}

fn render_expr_member(ctx: &RenderContext, object: &IrExpr, field: &Sym) -> String {
    let access = render_member_access(ctx, object, field);
    // A field closing a recursive record's cycle is an `AlmideBox` (#4251).
    // `BoxTakeLowering` wraps every read of it that only needs the place in a
    // `Deref` (`(*r.f)`, below); one left bare MOVES the value out.
    if super::record_field_is_boxed(ctx, &object.ty, field.as_str()) {
        format!("almide_box_take({})", access)
    } else {
        access
    }
}

/// `OptionSome { expr: inner }` case of `render_expr`.
fn render_expr_option_some(ctx: &RenderContext, inner: &IrExpr) -> String {
    let inner_s = render_expr_owned(ctx, inner);
    ctx.templates.render_with("some_expr", None, &[], &[("inner", inner_s.as_str())])
        .unwrap_or_else(|| format!("Some({})", inner_s))
}

/// `OptionNone` case of `render_expr`. Typed None: pass inner type via
/// bindings + attribute for template guard.
fn render_expr_option_none(ctx: &RenderContext, ty: &Ty) -> String {
    if let Ty::Applied(TypeConstructorId::Option, args) = ty {
        if args.len() == 1 && !args[0].is_unresolved() {
            let type_hint_s = render_type(ctx, &args[0]);
            return ctx.templates.render_with("none_expr", None, &["none_type_hint"], &[("type_hint", type_hint_s.as_str())])
                .unwrap_or_else(|| "None".into());
        }
    }
    template_or(ctx, "none_expr", &[], "None")
}

/// `ResultOk { expr: inner }` case of `render_expr`.
fn render_expr_result_ok(ctx: &RenderContext, inner: &IrExpr, ty: &Ty) -> String {
    let inner_s = render_expr_owned(ctx, inner);
    // A bare `Ok(x)` is `Result<TyOf(x), _>` — the error type stays open
    // for rustc to infer from context. That fails (E0282) when the
    // surrounding call leaves E unconstrained, e.g.
    // `result.unwrap_or(ok(10), -1)`: `unwrap_or<T, E>` names E only in its
    // `Result<T, E>` parameter, so nothing pins it. The checker already
    // resolved the full Result type (`expr.ty`), so emit a turbofish that
    // carries it — defaulting a still-unconstrained error to String
    // (Almide's conventional error type; mirrors the render_type fix).
    if let Some((ok_s, err_s)) = result_turbofish_args(ctx, ty) {
        format!("Ok::<{}, {}>({})", ok_s, err_s, inner_s)
    } else {
        ctx.templates.render_with("ok_expr", None, &[], &[("inner", inner_s.as_str())])
            .unwrap_or_else(|| format!("Ok({})", inner_s))
    }
}

/// `ResultErr { expr: inner }` case of `render_expr`. Mirrors
/// `render_expr_result_ok`'s turbofish: a bare `Err(e)` leaves the OK type
/// parameter open, and when nothing in the surrounding context pins it — a
/// bare `match err("boom") { .. }` subject — rustc fails with E0282 on
/// otherwise checker-accepted code (almide#1428). The checker resolved the
/// full Result type (Unit-defaulted ok side), so carry it.
fn render_expr_result_err(ctx: &RenderContext, inner: &IrExpr, ty: &Ty) -> String {
    let inner_str = render_expr(ctx, inner);
    // Fire ONLY for the #1428 class — an UNANCHORED ok side (Unknown / an
    // inference var / the checker's Unit default on a bare match subject).
    // A concretely-resolved ok type means the surrounding context already
    // pins the constructor, and pinning it AGAIN here regressed the two
    // shapes that depended on the parameter staying open (#1434, first-bad
    // b1ef4e70a): a guard's `return (Err(..))?` unifies the open ok side
    // with the fn's WHOLE Result (pinned, the `?` yields the scalar and
    // E0308s), and a tuple-payload fallible lambda's inferred return
    // conflicts with the node-local scalar pin.
    // The pin fires EXACTLY when the checker itself RESOLVED the ok side to
    // its Unit default (the bare-match subject, almide#1428 / C-281): the
    // checker only defaults in genuinely-unanchored positions — an anchored
    // Unit-default would have failed the check — so `()` is always correct
    // there. A still-OPEN ok side (`Unknown` / an inference var) must stay
    // open: rustc anchors it from the surrounding context (a container
    // literal of `Result<i64,_>` rows — map_higher_order, the fifth #1434
    // victim), and a concrete non-Unit ok side is already pinned by that
    // context (pinning it AGAIN node-locally broke the guard-`return (Err)?`
    // and tuple-payload fallible-lambda shapes — #1434, first-bad b1ef4e70a).
    let ok_is_checker_default = matches!(
        ty,
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 && matches!(&a[0], Ty::Unit)
    );
    if !ok_is_checker_default {
        let construct =
            if matches!(&inner.ty, Ty::String) { "err_inner_string" } else { "err_inner_other" };
        return ctx
            .templates
            .render_with(construct, None, &[], &[("inner", inner_str.as_str())])
            .or_else(|| {
                ctx.templates.render_with("err_expr", None, &[], &[("inner", inner_str.as_str())])
            })
            .unwrap_or_else(|| format!("Err({})", inner_str));
    }
    if let Some((ok_s, err_s)) = result_turbofish_args(ctx, ty) {
        // Payload conversion matches the template chain below: only a
        // String payload gets the `.to_string()`; a typed error payload
        // (`Result[T, Int]`, a user error enum) passes through raw —
        // converting those regressed match_container_literal and
        // to_result_custom_e when this fix first landed unconditional.
        let payload = if matches!(&inner.ty, Ty::String) {
            format!("{}.to_almide()", inner_str)
        } else {
            inner_str.clone()
        };
        return format!("Err::<{}, {}>({})", ok_s, err_s, payload);
    }
    let construct = if matches!(&inner.ty, Ty::String) { "err_inner_string" } else { "err_inner_other" };
    ctx.templates.render_with(construct, None, &[], &[("inner", inner_str.as_str())])
        .or_else(|| ctx.templates.render_with("err_expr", None, &[], &[("inner", inner_str.as_str())]))
        .unwrap_or_else(|| format!("Err({})", inner_str))
}

/// `Range { start, end, inclusive }` case of `render_expr`.
fn render_expr_range(ctx: &RenderContext, start: &IrExpr, end: &IrExpr, inclusive: bool) -> String {
    let s = render_expr(ctx, start);
    let e = render_expr(ctx, end);
    let construct = if inclusive { "range_inclusive" } else { "range_expr" };
    ctx.templates.render_with(construct, None, &[], &[("start", s.as_str()), ("end", e.as_str())])
        .unwrap_or_else(|| "range(...)".into())
}

/// `Tuple { elements }` case of `render_expr`.
fn render_expr_tuple(ctx: &RenderContext, elements: &[IrExpr]) -> String {
    let parts = super::helpers::tuple_elems_join(
        &elements.iter().map(|e| render_expr_owned(ctx, e)).collect::<Vec<_>>(),
    );
    ctx.templates.render_with("tuple_literal", None, &[], &[("elements", parts.as_str())])
        .unwrap_or_else(|| "tuple(...)".into())
}

/// `TupleIndex { object, index }` case of `render_expr`.
fn render_expr_tuple_index(ctx: &RenderContext, object: &IrExpr, index: usize) -> String {
    let object_s = render_expr(ctx, object);
    let index_s = format!("{}", index);
    ctx.templates.render_with("tuple_index", None, &[], &[("object", object_s.as_str()), ("index", index_s.as_str())])
        .unwrap_or_else(|| format!("{}.{}", render_expr(ctx, object), index))
}

/// `IndexAccess { object, index }` case of `render_expr`.
fn render_expr_index_access(ctx: &RenderContext, object: &IrExpr, index: &IrExpr) -> String {
    let obj_str = render_expr(ctx, object);
    let idx = render_expr(ctx, index);
    let base = ctx.templates.render_with("index_access", None, &[], &[("object", obj_str.as_str()), ("index", idx.as_str())])
        .unwrap_or_else(|| "idx[...]".into());
    if matches!(object.ty, Ty::Bytes) {
        format!("{} as i64", base)
    } else {
        base
    }
}

/// `MapAccess { object, key }` case of `render_expr`.
fn render_expr_map_access(ctx: &RenderContext, object: &IrExpr, key: &IrExpr) -> String {
    let obj_str = render_expr(ctx, object);
    // The `map_get` template borrows the key itself (`.get(&{key})`), so the
    // key renders as an OWNED `K` — a `&str` param arrives as the
    // `.to_string()` `BorrowLowering` spelled for it (#1874).
    let key_str = render_expr(ctx, key);
    ctx.templates.render_with("map_get", None, &[], &[("object", obj_str.as_str()), ("key", key_str.as_str())])
        .unwrap_or_else(|| "map_get(...)".into())
}

/// `MapLiteral { entries }` case of `render_expr`.
fn render_expr_map_literal(ctx: &RenderContext, entries: &[(IrExpr, IrExpr)]) -> String {
    let entry_template = ctx.templates.render_with("map_entry", None, &[], &[])
        .unwrap_or_else(|| "({key}, {value})".into());
    let parts: Vec<String> = entries.iter()
        .map(|(k, v)| {
            entry_template.replace("{key}", &render_expr(ctx, k))
                .replace("{value}", &render_expr(ctx, v))
        })
        .collect();
    let entries_s = parts.join(", ");
    ctx.templates.render_with("map_literal", None, &[], &[("entries", entries_s.as_str())])
        .unwrap_or_else(|| format!("map([{}])", parts.join(", ")))
}

/// `EmptyMap` case of `render_expr`. Renders `AlmideMap::<K, V>::new()` with
/// the key/value types from the literal's resolved type, so an annotated
/// empty map (`[:]: Map[K,V]`) routed through `almide_repr` infers (native
/// E0282 otherwise). When the types are unknown they erase to `_`
/// (inference fills them from the surrounding context, as before this
/// turbofish).
fn render_expr_empty_map(ctx: &RenderContext, ty: &Ty) -> String {
    let (key_ty, value_ty) = match ty {
        Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 => {
            (render_map_type_arg(ctx, &args[0]), render_map_type_arg(ctx, &args[1]))
        }
        _ => ("_".to_string(), "_".to_string()),
    };
    ctx.templates.render_with("empty_map", None, &[], &[("key_type", key_ty.as_str()), ("value_type", value_ty.as_str())])
        .unwrap_or_else(|| format!("AlmideMap::<{}, {}>::new()", key_ty, value_ty))
}

/// A runtime constructor whose generic appears in NO parameter type
/// (`map.new()` / `set.new()` / `list.with_capacity(n)`) reaching Rust as a
/// bare call can leave rustc with an uninferrable type parameter when nothing
/// downstream pins it: const-folding `if true then map.new() else <typed
/// literal>` collapses the typing context away, and an element-agnostic
/// consumer (`map.contains`, `list.is_empty`) leaves it free — E0282 after
/// `check` accepted (nightly-fuzz seed 1785045556318379299 index 867 for
/// `map.new`; #1416, seed 508666777783, for `with_capacity`). The checker
/// resolved the full container type on the node, so pin it with a turbofish —
/// the same recipe as the `[:]` EmptyMap literal. Only a fully concrete type
/// is pinned; anything unresolved falls back to plain rendering (inference
/// handles it exactly as before).
///
/// Family rule (C-277): an arm here for EVERY runtime fn with a return-only
/// generic — `runtime_ctor_turbofish_family_gate_test.rs` measures both sides
/// from source and fails on any mismatch.
fn render_runtime_ctor_turbofish(
    ctx: &RenderContext,
    symbol: &str,
    args: &[IrExpr],
    ty: &Ty,
) -> Option<String> {
    match (symbol, ty) {
        ("almide_rt_map_new", Ty::Applied(TypeConstructorId::Map, targs))
            if args.is_empty() && targs.len() == 2 && targs.iter().all(|t| !t.is_unresolved()) =>
        {
            Some(format!(
                "almide_rt_map_new::<{}, {}>()",
                render_map_type_arg(ctx, &targs[0]),
                render_map_type_arg(ctx, &targs[1])
            ))
        }
        ("almide_rt_set_new", Ty::Applied(TypeConstructorId::Set, targs))
            if args.is_empty() && targs.len() == 1 && !targs[0].is_unresolved() =>
        {
            Some(format!(
                "almide_rt_set_new::<{}>()",
                render_map_type_arg(ctx, &targs[0])
            ))
        }
        ("almide_rt_list_with_capacity", Ty::Applied(TypeConstructorId::List, targs))
            if args.len() == 1 && targs.len() == 1 && !targs[0].is_unresolved() =>
        {
            Some(format!(
                "almide_rt_list_with_capacity::<{}>({})",
                render_map_type_arg(ctx, &targs[0]),
                render_expr_owned(ctx, &args[0])
            ))
        }
        _ => None,
    }
}

/// `Try { expr: inner }` case of `render_expr`.
fn render_expr_try(ctx: &RenderContext, inner: &IrExpr) -> String {
    let s = render_expr(ctx, inner);
    ctx.templates.render_with("try_expr", None, &[], &[("inner", s.as_str())])
        .unwrap_or_else(|| "try(...)".into())
}

/// `UnwrapOr { expr: inner, fallback }` case of `render_expr`.
fn render_expr_unwrap_or(ctx: &RenderContext, inner: &IrExpr, fallback: &IrExpr) -> String {
    let s = render_expr(ctx, inner);
    let f = render_expr(ctx, fallback);
    // Rc wrapping for List[Fn] fallback is now handled by RustLoweringPass
    // which inserts RcWrap nodes into the IR.
    let when_type = if inner.ty.is_option() { Some("Option") } else { None };
    // When inner.ty is Unknown, defaults to Result template.
    // This is correct if type inference produced Unknown due to a bug;
    // the Rust compiler will catch any mismatch.
    ctx.templates.render_with("unwrap_or_expr", when_type, &[], &[("inner", s.as_str()), ("fallback", f.as_str())])
        .unwrap_or_else(|| format!("{}.unwrap_or({})", s, f))
}

/// `ToOption { expr: inner }` case of `render_expr`.
fn render_expr_to_option(ctx: &RenderContext, inner: &IrExpr) -> String {
    if inner.ty.is_option() {
        render_expr(ctx, inner)
    } else {
        let s = render_expr(ctx, inner);
        ctx.templates.render_with("to_option_expr", None, &[], &[("inner", s.as_str())])
            .unwrap_or_else(|| format!("({}).ok()", s))
    }
}

/// `OptionalChain { expr: inner, field }` case of `render_expr`.
fn render_expr_optional_chain(ctx: &RenderContext, inner: &IrExpr, field: &Sym) -> String {
    let s = render_expr(ctx, inner);
    let field_s = ctx.field_ident(field.as_str());
    ctx.templates.render_with("optional_chain_expr", None, &[], &[("inner", s.as_str()), ("field", field_s.as_str())])
        .unwrap_or_else(|| format!("{}.as_ref().map(|__v| __v.{}.clone())", s, field_s))
}


/// `Deref { expr: inner }` case of `render_expr`.
fn render_expr_deref(ctx: &RenderContext, inner: &IrExpr) -> String {
    // The place behind a recursive record's boxed field (#4251).
    if let IrExprKind::Member { object, field } = &inner.kind
        && super::record_field_is_boxed(ctx, &object.ty, field.as_str())
    {
        return format!("(*{})", render_member_access(ctx, object, field));
    }
    let name_s = render_expr(ctx, inner);
    ctx.templates.render_with("deref_var", None, &[], &[("name", name_s.as_str())])
        .unwrap_or_else(|| format!("(*{})", name_s))
}

/// `RcWrap { expr: inner, cast_ty, wrap }` case of `render_expr`. A BOXED
/// closure literal needs annotated params (the `as` cast does not
/// back-infer them). Wrap in parens so a boxed-then-CALLED closure
/// `(Rc::new(..) as T)(args)` parses (a cast can't be followed by `(`).
fn render_expr_rc_wrap(ctx: &RenderContext, inner: &IrExpr, cast_ty: &Option<Box<Ty>>, wrap: almide_ir::FnBox) -> String {
    let s = if let IrExprKind::Lambda { params, body, .. } = &inner.kind {
        render_lambda(ctx, params, body, true)
    } else {
        render_expr(ctx, inner)
    };
    match wrap {
        // fan.race/settle thunk: `Box<dyn Fn + Send + Sync>` is itself
        // `Fn + Send + Sync`, so heterogeneous capturing thunks unify in the
        // runtime's `Vec<impl Fn() -> _ + Send + Sync>` (fixes E0308). A
        // fan.any thunk is a plain `Box<dyn Fn>`: its runtime is sequential.
        almide_ir::FnBox::BoxSendSync | almide_ir::FnBox::Box => {
            let ty = cast_ty.as_deref().expect("fan thunk RcWrap always carries a Fn cast_ty");
            let bounds = if wrap == almide_ir::FnBox::Box { "'static" } else { "Send + Sync" };
            let box_type = super::helpers::render_type_box_fn(ctx, ty, bounds);
            format!("(std::boxed::Box::new({}) as {})", s, box_type)
        }
        almide_ir::FnBox::Rc => {
            if let Some(ty) = cast_ty {
                let rc_type = super::helpers::render_type_rc_fn(ctx, ty);
                format!("(std::rc::Rc::new({}) as {})", s, rc_type)
            } else {
                format!("std::rc::Rc::new({})", s)
            }
        }
    }
}

/// `RustMacro { name, args }` case of `render_expr`. Renders macro args —
/// `LitStr` rendered as bare `&str` (no `.to_string()`). Control chars must
/// be escaped here too, otherwise they land as real source newlines and the
/// Rust source formatter's continuation indent leaks into the string
/// literal at runtime (same failure mode as StringInterp's Lit parts).
fn render_expr_rust_macro(ctx: &RenderContext, name: &Sym, args: &[IrExpr]) -> String {
    let args_str = args.iter().map(|a| {
        match &a.kind {
            IrExprKind::LitStr { value } => {
                format!("\"{}\"", escape_rust_str(value))
            }
            _ => render_expr(ctx, a),
        }
    }).collect::<Vec<_>>().join(", ");
    format!("{}!({})", name, args_str)
}

/// `ToVec { expr: inner }` case of `render_expr`.
fn render_expr_to_vec(ctx: &RenderContext, inner: &IrExpr) -> String {
    if matches!(&inner.kind, IrExprKind::Range { .. }) {
        format!("({}).collect::<AlmideList<_>>()", render_expr(ctx, inner))
    } else {
        let r = render_expr(ctx, inner);
        // A plain name needs no parentheses (`xs.to_list()`).
        if r.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) {
            format!("{r}.to_list()")
        } else {
            format!("({r}).to_list()")
        }
    }
}

/// Literals and variable references — the leaves, which have no children to
/// render and so need no dispatch order. `None` means "not an atom".
fn render_expr_atom(ctx: &RenderContext, expr: &IrExpr) -> Option<String> {
    let out = match &expr.kind {
        IrExprKind::LitInt { value } => render_expr_lit_int(ctx, expr, *value),
        IrExprKind::LitFloat { value } => render_expr_lit_float(ctx, expr, *value),
        IrExprKind::LitStr { value } => render_expr_lit_str(ctx, value),
        IrExprKind::LitBool { value } => {
            let key = if *value { "bool_literal_true" } else { "bool_literal_false" };
            template_or(ctx, key, &[], &value.to_string())
        }
        IrExprKind::Unit => template_or(ctx, "unit_literal", &[], "()"),
        IrExprKind::Var { .. } => render_expr_var(ctx, expr),
        IrExprKind::FnRef { name } => name.to_string(),
        _ => return None,
    };
    Some(out)
}

/// Render one IR expression to Rust source.
///
/// The dispatch is split in two halves at the same seam the comment sections
/// already drew: this one takes literals, variables, operators, control flow,
/// loops and the call forms; [`render_expr_data`] takes the collections,
/// access, wrapper and codegen nodes. Both are wildcard-free, so a new
/// `IrExprKind` is a compile error in the second half.
pub fn render_expr(ctx: &RenderContext, expr: &IrExpr) -> String {
    if let Some(atom) = render_expr_atom(ctx, expr) {
        return atom;
    }
    match &expr.kind {
        // ── Operators ──
        IrExprKind::BinOp { op, left, right } => {
            render_binop(ctx, *op, left, right, &expr.ty)
        }
        IrExprKind::UnOp { op, operand } => render_expr_unop(ctx, *op, operand),

        // ── Control flow ──
        IrExprKind::If { .. } => render_expr_if(ctx, expr),

        IrExprKind::Match { .. } => render_expr_match(ctx, expr),

        IrExprKind::Block { .. } => render_expr_block(ctx, expr),

        // ── Loops ──
        IrExprKind::ForIn { .. } => render_expr_for_in(ctx, expr),

        IrExprKind::While { cond, body } => render_expr_while(ctx, cond, body),

        IrExprKind::Break => template_or(ctx, "break_stmt", &[], "break"),
        IrExprKind::Continue => template_or(ctx, "continue_stmt", &[], "continue"),

        // ── Codegen pre-rendered call ──
        IrExprKind::RenderedCall { code } => code.clone(),

        // ── @inline_rust template dispatch (Stdlib Unification Stage 1) ──
        // Produced by `pass_stdlib_lowering` for calls to bundled stdlib
        // fns whose IrFunction carries an `@inline_rust("...")` attribute.
        // Render each arg into the param-keyed placeholder.
        IrExprKind::InlineRust { .. } => scope_cell_guard_of_call(ctx, expr, render_expr_inline_rust(ctx, expr)),

        // ── Pre-resolved runtime call (from @intrinsic / NormalizeRuntimeCalls) ──
        // #617: a raw NATIVE-runtime result whose type reaches Bytes/Matrix
        // converts to the AlmideRcCow value shape at this boundary. A user-module fn
        // normalized into the same RuntimeCall spelling already returns the
        // mapped types — no glue (double-wrap otherwise).
        IrExprKind::RuntimeCall { symbol, args } => {
            let call = render_expr_runtime_call(ctx, symbol, args, &expr.ty);
            scope_cell_guard_of_call(ctx, expr, call)
        }

        // ── Calls ──
        IrExprKind::Call { .. } | IrExprKind::TailCall { .. } => scope_cell_guard_of_call(ctx, expr, render_expr_call(ctx, expr)),

        // ── Collections, access, wrappers and codegen nodes ──
        _ => render_expr_data(ctx, expr),
    }
}

/// The second half of [`render_expr`]'s dispatch. Exhaustive: the kinds the
/// first half claims are listed at the bottom as unreachable, so adding an
/// `IrExprKind` still fails to compile until it is given a rendering.
fn render_expr_data(ctx: &RenderContext, expr: &IrExpr) -> String {
    match &expr.kind {
        // ── Collections ──
        IrExprKind::List { .. } => render_expr_list(ctx, expr),

        IrExprKind::Record { .. } => render_expr_record(ctx, expr),

        // ── Access ──
        // A part of a heap global reads that part, not a copy of the whole
        // global (#4562).
        IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } if let Some(owned) = global_part_owned(ctx, expr) => owned,
        IrExprKind::Member { object, field } => render_expr_member(ctx, object, field),

        // ── Option / Result ──
        IrExprKind::OptionSome { expr: inner } => render_expr_option_some(ctx, inner),
        IrExprKind::OptionNone => render_expr_option_none(ctx, &expr.ty),
        IrExprKind::ResultOk { expr: inner } => render_expr_result_ok(ctx, inner, &expr.ty),
        IrExprKind::ResultErr { expr: inner } => render_expr_result_err(ctx, inner, &expr.ty),

        // ── Lambda ──
        // A bare (combinator-consumed) lambda leaves its params UNANNOTATED — a
        // fused iterator adapter infers `&T`, and annotating `T` would mismatch.
        IrExprKind::Lambda { params, body, .. } => render_lambda(ctx, params, body, false),

        // ── String interpolation ──
        IrExprKind::StringInterp { parts } => render_string_interp(ctx, parts),

        // ── Range ──
        IrExprKind::Range { start, end, inclusive } => render_expr_range(ctx, start, end, *inclusive),

        // ── Tuple ──
        IrExprKind::Tuple { elements } => render_expr_tuple(ctx, elements),
        IrExprKind::TupleIndex { object, index } => render_expr_tuple_index(ctx, object, *index),
        IrExprKind::IndexAccess { object, index } => render_expr_index_access(ctx, object, index),
        IrExprKind::MapAccess { object, key } => render_expr_map_access(ctx, object, key),

        // ── Map ──
        IrExprKind::MapLiteral { entries } => render_expr_map_literal(ctx, entries),
        IrExprKind::EmptyMap => render_expr_empty_map(ctx, &expr.ty),

        // ── SpreadRecord ──
        IrExprKind::SpreadRecord { .. } => render_expr_spread_record(ctx, expr),

        // ── Wrappers and the codegen-inserted nodes ──
        _ => render_expr_wrappers(ctx, expr),
    }
}

/// The third and last dispatch half: the Option/Result and ownership wrappers,
/// the concurrency and iterator nodes, and the placeholders. Exhaustive — the
/// kinds the earlier halves claim are listed at the bottom as unreachable, so
/// adding an `IrExprKind` still fails to compile until it is given a rendering.
fn render_expr_wrappers(ctx: &RenderContext, expr: &IrExpr) -> String {
    match &expr.kind {
        // ── Try / Await / Unwrap / ToOption ──
        IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => render_expr_try_or_unwrap(ctx, expr),
        IrExprKind::UnwrapOr { expr: inner, fallback } => render_expr_unwrap_or(ctx, inner, fallback),
        IrExprKind::ToOption { expr: inner } => render_expr_to_option(ctx, inner),
        IrExprKind::OptionalChain { expr: inner, field } => render_expr_optional_chain(ctx, inner, field),
        // ── Codegen nodes (inserted by passes — walker just renders) ──
        IrExprKind::Clone { .. } => render_expr_clone(ctx, expr),
        IrExprKind::Deref { expr: inner } => render_expr_deref(ctx, inner),
        IrExprKind::Borrow { .. } => render_expr_borrow(ctx, expr),
        IrExprKind::BoxNew { expr: inner } => {
            format!("std::boxed::Box::new({})", render_expr(ctx, inner))
        }
        IrExprKind::RcWrap { expr: inner, cast_ty, wrap } => render_expr_rc_wrap(ctx, inner, cast_ty, *wrap),
        IrExprKind::RustMacro { name, args } => render_expr_rust_macro(ctx, name, args),
        IrExprKind::ToVec { expr: inner } => render_expr_to_vec(ctx, inner),

        // ── Hole / Todo ──
        // Typed holes are a SANCTIONED workflow (#1325): `_` in expression
        // position and `todo("msg")` type-check against whatever the context
        // demands and panic if execution ever reaches them. The panic text is
        // the only thing the author gets back, so it names the ALMIDE source
        // line rather than only the generated `.rs` line rustc prints.
        IrExprKind::Hole => match expr.span {
            Some(span) => template_or(
                ctx, "hole", &[],
                &format!("todo!(\"hole at line {}\")", span.line),
            ),
            None => template_or(ctx, "hole", &[], "todo!()"),
        },
        // The message is user text: escape it before it becomes a Rust string
        // literal. `todo("say \"hi\"")` used to emit `todo!("say "hi"")` and
        // die at build behind the "codegen produced invalid Rust — this is an
        // Almide bug" banner (#1325).
        IrExprKind::Todo { message } => {
            template_or(ctx, "todo", &[], &format!("todo!(\"{}\")", escape_rust_str(message)))
        }

        // ── Fan (concurrency) — fully template-driven ──
        IrExprKind::Fan { exprs } => render_fan(ctx, expr.span, exprs),

        // ── Iterator chain (Rust-only) ──
        IrExprKind::IterChain { source, consume, steps, collector } => {
            render_iter_chain(ctx, source, *consume, steps, collector)
        }

        // ── Closure conversion nodes (WASM-only, never reached by Rust walker) ──
        IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. } => {
            unreachable!("ClosureCreate/EnvLoad should only appear in WASM pipeline")
        }

        // Rendered by an earlier dispatch half; never routed here.
        IrExprKind::List { .. } | IrExprKind::Record { .. } | IrExprKind::Member { .. }
        | IrExprKind::OptionSome { .. } | IrExprKind::OptionNone
        | IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
        | IrExprKind::Lambda { .. } | IrExprKind::StringInterp { .. }
        | IrExprKind::Range { .. } | IrExprKind::Tuple { .. }
        | IrExprKind::TupleIndex { .. } | IrExprKind::IndexAccess { .. }
        | IrExprKind::MapAccess { .. } | IrExprKind::MapLiteral { .. }
        | IrExprKind::EmptyMap | IrExprKind::SpreadRecord { .. }
        | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::Var { .. }
        | IrExprKind::FnRef { .. } | IrExprKind::BinOp { .. } | IrExprKind::UnOp { .. }
        | IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. }
        | IrExprKind::ForIn { .. } | IrExprKind::While { .. } | IrExprKind::Break
        | IrExprKind::Continue | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. } | IrExprKind::RuntimeCall { .. }
        | IrExprKind::Call { .. } | IrExprKind::TailCall { .. } => {
            unreachable!("render_expr_data reached a kind its caller already renders")
        }
    }
}

/// `RuntimeCall` rendering. A container-constructing runtime fn needs its
/// turbofish pinned; #617: a raw NATIVE-runtime result whose type reaches
/// Bytes/Matrix converts to the AlmideRcCow value shape at this boundary. A
/// user-module fn normalized into the same RuntimeCall spelling already returns
/// the mapped types — no glue (double-wrap otherwise).
fn render_expr_runtime_call(
    ctx: &RenderContext,
    symbol: &Sym,
    args: &[IrExpr],
    ty: &Ty,
) -> String {
    if let Some(pinned) = render_runtime_ctor_turbofish(ctx, symbol.as_str(), args, ty) {
        return pinned;
    }
    let call = render_runtime_call(ctx, symbol, args);
    if rc_cow_symbol_is_native_runtime(symbol.as_str()) {
        rc_cow_result_glue(call, ty)
    } else {
        call
    }
}

include!("expressions_calls_binops.rs");
