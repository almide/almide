use almide_ir::*;
use almide_ir::annotations::VarStorage;
use almide_base::Sym;
use almide_lang::types::{Ty, TypeConstructorId};
use super::RenderContext;
use super::types::render_type;
use super::statements::{render_stmt, render_match_arm};
use super::helpers::{template_or, terminate_stmt, indent_lines, render_body_content, contains_loop_control, ty_has_named_typevar, erase_named_typevars, ty_contains_name, escape_rust_str};

fn render_stmts(ctx: &RenderContext, stmts: &[IrStmt]) -> Vec<String> {
    stmts.iter().map(|s| render_stmt(ctx, s)).filter(|s| !s.trim().is_empty()).collect()
}

pub(crate) fn render_expr_owned(ctx: &RenderContext, expr: &IrExpr) -> String {
    if let IrExprKind::Var { id } = &expr.kind {
        if ctx.ann.is_rc_cow(id) {
            return format!("(*{}).clone()", ctx.var_name(*id));
        }
    }
    render_expr(ctx, expr)
}

fn render_lambda(ctx: &RenderContext, params: &[(VarId, Ty)], body: &IrExpr, annotate: bool) -> String {
    let borrowed = params.first().is_some_and(|(id, _)| ctx.ann.borrowed_lambda_params.contains(id));
    render_lambda_with(ctx, params, body, annotate, borrowed)
}

fn names_a_case(callee: &str) -> bool {
    callee.rsplit('.').next().and_then(|name| name.chars().next()).is_some_and(char::is_uppercase)
}

fn leaves_type_open(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. } | IrExprKind::OptionNone => true,
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
            (args.is_empty() || names_a_case(name.as_str())) && matches!(&e.ty, Ty::Named(_, params) if !params.is_empty())
        }
        IrExprKind::OptionSome { expr } => leaves_type_open(expr),
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => elements.iter().any(leaves_type_open),
        IrExprKind::Block { expr: Some(tail), .. } => leaves_type_open(tail),
        IrExprKind::If { then, else_, .. } => leaves_type_open(then) && leaves_type_open(else_),
        IrExprKind::Match { arms, .. } => arms.iter().all(|arm| leaves_type_open(&arm.body)),
        _ => false,
    }
}

pub(super) fn typed_open_body(ctx: &RenderContext, body: &IrExpr, rendered: String) -> String {
    if !leaves_type_open(body) || body.ty.has_unresolved_deep() {
        return rendered;
    }
    format!("{{ let __almide_ret: {} = {rendered}; __almide_ret }}", render_type(ctx, &body.ty))
}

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
    let fn_err_ty = match &body.ty {
        Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => Some(args[1].clone()),
        _ => ctx.fn_err_ty.clone(),
    };
    let no_failure_channel = !body.ty.is_result() && !body.ty.is_option();
    let bang_unwraps = ctx.is_test && no_failure_channel;
    let bang_aborts = ctx.in_abort_site && no_failure_channel;
    let lambda_ctx = (fn_err_ty != ctx.fn_err_ty || bang_unwraps != ctx.bang_unwraps || bang_aborts != ctx.bang_aborts)
        .then(|| super::RenderContext { bang_unwraps, bang_aborts, ..super::with_fn_err_ty(ctx, fn_err_ty) });
    let ctx = lambda_ctx.as_ref().unwrap_or(ctx);
    let mut body_str = if let IrExprKind::Var { id } = &body.kind {
        if ctx.ann.is_rc_cow(id) {
            format!("(*{}).clone()", ctx.var_name(*id))
        } else { render_expr(ctx, body) }
    } else { render_expr(ctx, body) };
    if matches!(&body.kind, IrExprKind::Lambda { .. }) {
        let wrapped = ctx.templates.render_with("box_wrap", None, &[], &[("inner", body_str.as_str())])
            .unwrap_or_else(|| format!("std::rc::Rc::new({})", body_str));
        let cast = super::helpers::render_type_rc_fn(ctx, &body.ty);
        body_str = format!("{} as {}", wrapped, cast);
    }
    if annotate {
        body_str = typed_open_body(ctx, body, body_str);
    }
    let template = if borrowed { "lambda_borrowed" } else { "lambda_single" };
    ctx.templates.render_with(template, None, &[], &[("params", params_str.as_str()), ("body", body_str.as_str())])
        .unwrap_or_else(|| "|_| { }".to_string())
}

fn render_expr_lit_int(ctx: &RenderContext, expr: &IrExpr, value: i64) -> String {
    let value_s = value.to_string();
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

fn render_expr_lit_float(ctx: &RenderContext, expr: &IrExpr, value: f64) -> String {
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

fn render_expr_match(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Match { subject, arms } = &expr.kind else { unreachable!() };
    let mut subj = match &subject.kind {
        IrExprKind::Borrow { expr, as_str: false, mutable: false }
            if matches!(&expr.kind, IrExprKind::Var { id } if ctx.ann.get_var_storage(id) == VarStorage::RcCow) =>
        {
            format!("&*{}", render_expr(ctx, expr))
        }
        _ => render_expr(ctx, subject),
    };
    if !matches!(subject.kind, IrExprKind::Tuple { .. }) {
        subj = typed_open_body(ctx, subject, subj);
    }
    let subj = super::helpers::paren_head(subj);
    let borrowed = super::statements::subject_is_borrowed(ctx, subject);
    let mut arms_raw = arms.iter()
        .map(|arm| render_match_arm(ctx, arm, &expr.ty, &subject.ty, borrowed))
        .collect::<Vec<_>>()
        .join("\n");
    if super::statements::match_needs_unreachable_backstop(ctx, arms, &subject.ty) {
        arms_raw.push_str("\n_ => unreachable!(\"checker-verified exhaustive match: box-pattern refinement fell through\"),");
    }
    let arms_str = indent_lines(&arms_raw, 4);
    let fallback = format!("match {} {{\n{}\n}}", subj, arms_str);
    ctx.templates.render_with("match_expr", None, &[], &[("subject", subj.as_str()), ("arms", arms_str.as_str())])
        .unwrap_or(fallback)
}

fn render_expr_lit_str(ctx: &RenderContext, value: &str) -> String {
    let escaped = escape_rust_str(value);
    ctx.templates.render_with("string_literal", None, &[], &[("value", escaped.as_str())])
        .unwrap_or_else(|| format!("\"{}\"", escaped))
}

fn render_expr_unop(ctx: &RenderContext, op: UnOp, operand: &IrExpr) -> String {
    let inner = render_expr(ctx, operand);
    match op {
        UnOp::NegInt | UnOp::NegFloat => format!("(-{})", inner),
        UnOp::Not => format!("(!{})", inner),
    }
}

fn render_expr_while(ctx: &RenderContext, cond: &IrExpr, body: &[IrStmt]) -> String {
    let cond_str = super::helpers::paren_head(render_expr(ctx, cond));
    let body_raw = render_stmts(ctx, body).join("\n");
    let body_str = indent_lines(&body_raw, 4);
    let rendered = if matches!(cond.kind, IrExprKind::LitBool { value: true }) {
        ctx.templates.render_with("loop_block", None, &[], &[("body", body_str.as_str())])
            .unwrap_or_else(|| format!("loop {{\n{body_str}\n}}"))
    } else {
        ctx.templates.render_with("while_loop", None, &[], &[("cond", cond_str.as_str()), ("body", body_str.as_str())])
            .unwrap_or_else(|| "while _ { }".to_string())
    };
    super::loop_appender::with_appender(ctx, cond, rendered)
}

fn render_member_access(ctx: &RenderContext, object: &IrExpr, field: &Sym) -> String {
    let expr_s = render_expr(ctx, object);
    let field_s = ctx.field_ident(field.as_str());
    ctx.templates.render_with("field_access", None, &[], &[("expr", expr_s.as_str()), ("field", field_s.as_str())])
        .unwrap_or_else(|| format!("{}.{}", expr_s, field_s))
}

fn render_expr_member(ctx: &RenderContext, object: &IrExpr, field: &Sym) -> String {
    let access = render_member_access(ctx, object, field);
    if super::record_field_is_boxed(ctx, &object.ty, field.as_str()) {
        format!("almide_box_take({})", access)
    } else {
        access
    }
}

fn render_expr_option_some(ctx: &RenderContext, inner: &IrExpr) -> String {
    let inner_s = render_expr_owned(ctx, inner);
    ctx.templates.render_with("some_expr", None, &[], &[("inner", inner_s.as_str())])
        .unwrap_or_else(|| format!("Some({})", inner_s))
}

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

fn render_expr_result_ok(ctx: &RenderContext, inner: &IrExpr, ty: &Ty) -> String {
    let inner_s = render_expr_owned(ctx, inner);
    if let Some((ok_s, err_s)) = result_turbofish_args(ctx, ty) {
        format!("Ok::<{}, {}>({})", ok_s, err_s, inner_s)
    } else {
        ctx.templates.render_with("ok_expr", None, &[], &[("inner", inner_s.as_str())])
            .unwrap_or_else(|| format!("Ok({})", inner_s))
    }
}

fn render_expr_result_err(ctx: &RenderContext, inner: &IrExpr, ty: &Ty) -> String {
    let inner_str = render_expr(ctx, inner);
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

fn render_expr_range(ctx: &RenderContext, start: &IrExpr, end: &IrExpr, inclusive: bool) -> String {
    let s = render_expr(ctx, start);
    let e = render_expr(ctx, end);
    let construct = if inclusive { "range_inclusive" } else { "range_expr" };
    ctx.templates.render_with(construct, None, &[], &[("start", s.as_str()), ("end", e.as_str())])
        .unwrap_or_else(|| "range(...)".into())
}

fn render_expr_tuple(ctx: &RenderContext, elements: &[IrExpr]) -> String {
    let parts = super::helpers::tuple_elems_join(
        &elements.iter().map(|e| render_expr_owned(ctx, e)).collect::<Vec<_>>(),
    );
    ctx.templates.render_with("tuple_literal", None, &[], &[("elements", parts.as_str())])
        .unwrap_or_else(|| "tuple(...)".into())
}

fn render_expr_tuple_index(ctx: &RenderContext, object: &IrExpr, index: usize) -> String {
    let object_s = render_expr(ctx, object);
    let index_s = format!("{}", index);
    ctx.templates.render_with("tuple_index", None, &[], &[("object", object_s.as_str()), ("index", index_s.as_str())])
        .unwrap_or_else(|| format!("{}.{}", render_expr(ctx, object), index))
}

fn render_expr_index_access(ctx: &RenderContext, object: &IrExpr, index: &IrExpr) -> String {
    let obj_str = render_expr(ctx, object);
    let idx = render_expr(ctx, index);
    let base = ctx.templates.render_with("index_access", None, &[], &[("object", obj_str.as_str()), ("index", idx.as_str())])
        .unwrap_or_else(|| "idx[...]".into());
    if matches!(object.ty, Ty::Bytes) {
        format!("({} as i64)", base)
    } else {
        base
    }
}

fn render_expr_map_access(ctx: &RenderContext, object: &IrExpr, key: &IrExpr) -> String {
    let obj_str = render_expr(ctx, object);
    let key_str = render_expr(ctx, key);
    ctx.templates.render_with("map_get", None, &[], &[("object", obj_str.as_str()), ("key", key_str.as_str())])
        .unwrap_or_else(|| "map_get(...)".into())
}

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

fn render_expr_try(ctx: &RenderContext, inner: &IrExpr) -> String {
    let s = render_expr(ctx, inner);
    ctx.templates.render_with("try_expr", None, &[], &[("inner", s.as_str())])
        .unwrap_or_else(|| "try(...)".into())
}

fn render_expr_unwrap_or(ctx: &RenderContext, inner: &IrExpr, fallback: &IrExpr) -> String {
    let s = super::helpers::paren_head(render_expr(ctx, inner));
    let f = render_expr(ctx, fallback);
    let when_type = if inner.ty.is_option() { Some("Option") } else { None };
    ctx.templates.render_with("unwrap_or_expr", when_type, &[], &[("inner", s.as_str()), ("fallback", f.as_str())])
        .unwrap_or_else(|| format!("{}.unwrap_or({})", s, f))
}

fn render_expr_to_option(ctx: &RenderContext, inner: &IrExpr) -> String {
    if inner.ty.is_option() {
        render_expr(ctx, inner)
    } else {
        let s = render_expr(ctx, inner);
        ctx.templates.render_with("to_option_expr", None, &[], &[("inner", s.as_str())])
            .unwrap_or_else(|| format!("({}).ok()", s))
    }
}

fn render_expr_optional_chain(ctx: &RenderContext, inner: &IrExpr, field: &Sym) -> String {
    let s = render_expr(ctx, inner);
    let field_s = ctx.field_ident(field.as_str());
    ctx.templates.render_with("optional_chain_expr", None, &[], &[("inner", s.as_str()), ("field", field_s.as_str())])
        .unwrap_or_else(|| format!("{}.as_ref().map(|__v| __v.{}.clone())", s, field_s))
}

fn render_expr_deref(ctx: &RenderContext, inner: &IrExpr) -> String {
    if let IrExprKind::Member { object, field } = &inner.kind
        && super::record_field_is_boxed(ctx, &object.ty, field.as_str())
    {
        return format!("(*{})", render_member_access(ctx, object, field));
    }
    let name_s = render_expr(ctx, inner);
    ctx.templates.render_with("deref_var", None, &[], &[("name", name_s.as_str())])
        .unwrap_or_else(|| format!("(*{})", name_s))
}

fn render_diverging_lambda(ctx: &RenderContext, params: &[(VarId, Ty)], body: &IrExpr, ret: &Ty) -> String {
    let rendered = render_lambda(ctx, params, body, true);
    let body_at = rendered.find('|').and_then(|open| rendered[open + 1..].find('|').map(|close| open + close + 2));
    match body_at {
        Some(at) => format!("{} -> {} {{ {} }}", &rendered[..at], render_type(ctx, ret), rendered[at..].trim_start()),
        None => rendered,
    }
}

fn render_expr_rc_wrap(ctx: &RenderContext, inner: &IrExpr, cast_ty: &Option<Box<Ty>>, wrap: almide_ir::FnBox) -> String {
    let s = if let IrExprKind::Lambda { params, body, .. } = &inner.kind {
        match cast_ty.as_deref() {
            Some(Ty::Fn { ret, .. }) if almide_ir::diverge::diverges(body) && !ret.has_unresolved_deep() => {
                render_diverging_lambda(ctx, params, body, ret)
            }
            _ => render_lambda(ctx, params, body, true),
        }
    } else {
        render_expr(ctx, inner)
    };
    match wrap {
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

fn render_expr_to_vec(ctx: &RenderContext, inner: &IrExpr) -> String {
    if matches!(&inner.kind, IrExprKind::Range { .. }) {
        format!("({}).collect::<AlmideList<_>>()", render_expr(ctx, inner))
    } else {
        let r = render_expr(ctx, inner);
        if r.chars().all(|c| c == '_' || c.is_ascii_alphanumeric()) {
            format!("{r}.to_list()")
        } else {
            format!("({r}).to_list()")
        }
    }
}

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
        IrExprKind::BinOp { op, left, right } => {
            render_binop(ctx, *op, left, right, &expr.ty)
        }
        IrExprKind::UnOp { op, operand } => render_expr_unop(ctx, *op, operand),

        IrExprKind::If { .. } => render_expr_if(ctx, expr),

        IrExprKind::Match { .. } => render_expr_match(ctx, expr),

        IrExprKind::Block { .. } => render_expr_block(ctx, expr),

        IrExprKind::ForIn { .. } => render_expr_for_in(ctx, expr),

        IrExprKind::While { cond, body } => render_expr_while(ctx, cond, body),

        IrExprKind::Break => template_or(ctx, "break_stmt", &[], "break"),
        IrExprKind::Continue => template_or(ctx, "continue_stmt", &[], "continue"),

        IrExprKind::RenderedCall { code } => code.clone(),

        IrExprKind::InlineRust { .. } => scope_cell_guard_of_call(ctx, expr, render_expr_inline_rust(ctx, expr)),

        IrExprKind::RuntimeCall { symbol, args } => {
            let call = render_expr_runtime_call(ctx, symbol, args, &expr.ty);
            scope_cell_guard_of_call(ctx, expr, call)
        }

        IrExprKind::Call { .. } | IrExprKind::TailCall { .. } => scope_cell_guard_of_call(ctx, expr, render_expr_call(ctx, expr)),

        _ => render_expr_data(ctx, expr),
    }
}

fn render_expr_data(ctx: &RenderContext, expr: &IrExpr) -> String {
    match &expr.kind {
        IrExprKind::List { .. } => render_expr_list(ctx, expr),

        IrExprKind::Record { .. } => render_expr_record(ctx, expr),

        IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } if let Some(owned) = global_part_owned(ctx, expr) => owned,
        IrExprKind::Member { object, field } => render_expr_member(ctx, object, field),

        IrExprKind::OptionSome { expr: inner } => render_expr_option_some(ctx, inner),
        IrExprKind::OptionNone => render_expr_option_none(ctx, &expr.ty),
        IrExprKind::ResultOk { expr: inner } => render_expr_result_ok(ctx, inner, &expr.ty),
        IrExprKind::ResultErr { expr: inner } => render_expr_result_err(ctx, inner, &expr.ty),

        IrExprKind::Lambda { params, body, .. } => render_lambda(ctx, params, body, false),

        IrExprKind::StringInterp { parts } => render_string_interp(ctx, parts),

        IrExprKind::Range { start, end, inclusive } => render_expr_range(ctx, start, end, *inclusive),

        IrExprKind::Tuple { elements } => render_expr_tuple(ctx, elements),
        IrExprKind::TupleIndex { object, index } => render_expr_tuple_index(ctx, object, *index),
        IrExprKind::IndexAccess { object, index } => render_expr_index_access(ctx, object, index),
        IrExprKind::MapAccess { object, key } => render_expr_map_access(ctx, object, key),

        IrExprKind::MapLiteral { entries } => render_expr_map_literal(ctx, entries),
        IrExprKind::EmptyMap => render_expr_empty_map(ctx, &expr.ty),

        IrExprKind::SpreadRecord { .. } => render_expr_spread_record(ctx, expr),

        _ => render_expr_wrappers(ctx, expr),
    }
}

fn render_expr_wrappers(ctx: &RenderContext, expr: &IrExpr) -> String {
    match &expr.kind {
        IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => render_expr_try_or_unwrap(ctx, expr),
        IrExprKind::UnwrapOr { expr: inner, fallback } => render_expr_unwrap_or(ctx, inner, fallback),
        IrExprKind::ToOption { expr: inner } => render_expr_to_option(ctx, inner),
        IrExprKind::OptionalChain { expr: inner, field } => render_expr_optional_chain(ctx, inner, field),
        IrExprKind::Clone { .. } => render_expr_clone(ctx, expr),
        IrExprKind::Deref { expr: inner } => render_expr_deref(ctx, inner),
        IrExprKind::Borrow { .. } => render_expr_borrow(ctx, expr),
        IrExprKind::BoxNew { expr: inner } => {
            format!("std::boxed::Box::new({})", render_expr(ctx, inner))
        }
        IrExprKind::RcWrap { expr: inner, cast_ty, wrap } => render_expr_rc_wrap(ctx, inner, cast_ty, *wrap),
        IrExprKind::RustMacro { name, args } => render_expr_rust_macro(ctx, name, args),
        IrExprKind::ToVec { expr: inner } => render_expr_to_vec(ctx, inner),

        IrExprKind::Hole => match expr.span {
            Some(span) => template_or(
                ctx, "hole", &[],
                &format!("todo!(\"hole at line {}\")", span.line),
            ),
            None => template_or(ctx, "hole", &[], "todo!()"),
        },
        IrExprKind::Todo { message } => {
            template_or(ctx, "todo", &[], &format!("todo!(\"{}\")", escape_rust_str(message)))
        }

        IrExprKind::Fan { exprs } => render_fan(ctx, expr.span, exprs),

        IrExprKind::IterChain { source, consume, steps, collector } => {
            render_iter_chain(ctx, source, *consume, steps, collector)
        }

        IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. } => {
            unreachable!("ClosureCreate/EnvLoad should only appear in WASM pipeline")
        }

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
