use almide_ir::*;
use almide_ir::annotations::VarStorage;
use almide_lang::types::Ty;
use super::RenderContext;
use super::types::render_type;
use super::expressions::render_expr;
use super::helpers::{template_or, terminate_stmt, ty_has_named_typevar, erase_named_typevars, erase_fn_types};

/// Check if an expression references a specific variable (any depth).
pub fn render_stmt(ctx: &RenderContext, stmt: &IrStmt) -> String {
    match &stmt.kind {
        IrStmtKind::Bind { .. } => render_stmt_bind(ctx, stmt),
        IrStmtKind::Assign { .. } => render_stmt_assign(ctx, stmt),
        IrStmtKind::Expr { expr } => {
            let rendered = render_expr(ctx, expr);
            terminate_stmt(ctx, rendered)
        }
        IrStmtKind::Guard { .. } => render_stmt_guard(ctx, stmt),
        IrStmtKind::IndexAssign { .. } => render_stmt_index_assign(ctx, stmt),
        IrStmtKind::MapInsert { .. } => render_stmt_map_insert(ctx, stmt),
        IrStmtKind::FieldAssign { .. } => render_stmt_field_assign(ctx, stmt),
        IrStmtKind::BindDestructure { .. } => render_stmt_bind_destructure(ctx, stmt),
        IrStmtKind::ListSwap { target, a, b } => render_stmt_list_swap(ctx, *target, a, b),
        IrStmtKind::ListReverse { target, end } => render_stmt_list_reverse(ctx, *target, end),
        IrStmtKind::ListRotateLeft { target, end } => render_stmt_list_rotate_left(ctx, *target, end),
        IrStmtKind::ListCopySlice { dst, src, len } => render_stmt_list_copy_slice(ctx, *dst, *src, len),
        IrStmtKind::Comment { text } => text
            .lines()
            .map(|l| format!("// {}", l))
            .collect::<Vec<_>>()
            .join("\n"),
        IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => String::new(),
    }
}

fn render_stmt_list_swap(ctx: &RenderContext, target: VarId, a: &IrExpr, b: &IrExpr) -> String {
    let t = ctx.var_name(target).to_string();
    let a_s = render_expr(ctx, a);
    let b_s = render_expr(ctx, b);
    if let Some(info) = ctx.ann.global(target) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        return match info.storage {
            Tls::RcRefCell => format!("{}.with(|__almide_cell| std::rc::Rc::make_mut(&mut *__almide_cell.borrow_mut()).swap({} as usize, {} as usize));", info.static_name, a_s, b_s),
            other => unreachable!("[COMPILER BUG] list-swap on {:?} global `{}`", other, info.static_name),
        };
    }
    match ctx.ann.get_var_storage(&target) {
        VarStorage::RcCow => format!("{}.make_mut().swap({} as usize, {} as usize);", t, a_s, b_s),
        _ => ctx.templates.render_with("peep_swap", None, &[], &[("target", &t), ("a", &a_s), ("b", &b_s)])
            .unwrap_or_else(|| format!("{}.swap({}, {});", t, a_s, b_s)),
    }
}

fn render_stmt_list_reverse(ctx: &RenderContext, target: VarId, end: &IrExpr) -> String {
    let t = ctx.var_name(target).to_string();
    let e = render_expr(ctx, end);
    if let Some(info) = ctx.ann.global(target) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        return match info.storage {
            Tls::RcRefCell => format!("{}.with(|__almide_cell| std::rc::Rc::make_mut(&mut *__almide_cell.borrow_mut())[..={} as usize].reverse());", info.static_name, e),
            other => unreachable!("[COMPILER BUG] list-reverse on {:?} global `{}`", other, info.static_name),
        };
    }
    match ctx.ann.get_var_storage(&target) {
        VarStorage::RcCow => format!("{}.make_mut()[..={} as usize].reverse();", t, e),
        _ => ctx.templates.render_with("peep_reverse", None, &[], &[("target", &t), ("end", &e)])
            .unwrap_or_else(|| format!("{}[..={} as usize].reverse();", t, e)),
    }
}

fn render_stmt_list_rotate_left(ctx: &RenderContext, target: VarId, end: &IrExpr) -> String {
    let t = ctx.var_name(target).to_string();
    let e = render_expr(ctx, end);
    if let Some(info) = ctx.ann.global(target) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        return match info.storage {
            Tls::RcRefCell => format!("{}.with(|__almide_cell| std::rc::Rc::make_mut(&mut *__almide_cell.borrow_mut())[..={} as usize].rotate_left(1));", info.static_name, e),
            other => unreachable!("[COMPILER BUG] list-rotate on {:?} global `{}`", other, info.static_name),
        };
    }
    match ctx.ann.get_var_storage(&target) {
        VarStorage::RcCow => format!("{}.make_mut()[..={} as usize].rotate_left(1);", t, e),
        _ => ctx.templates.render_with("peep_rotate_left", None, &[], &[("target", &t), ("end", &e)])
            .unwrap_or_else(|| format!("{}[..={} as usize].rotate_left(1);", t, e)),
    }
}

fn render_stmt_list_copy_slice(ctx: &RenderContext, dst: VarId, src: VarId, len: &IrExpr) -> String {
    let d = ctx.var_name(dst).to_string();
    let s = ctx.var_name(src).to_string();
    let n = render_expr(ctx, len);
    let src_read = match ctx.ann.global(src) {
        Some(si) if matches!(si.storage, almide_ir::top_let_storage::TopLetStorage::RcRefCell) =>
            format!("{}.with(|__almide_cell| __almide_cell.borrow().clone())", si.static_name),
        _ => s.clone(),
    };
    if let Some(info) = ctx.ann.global(dst) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        return match info.storage {
            Tls::RcRefCell => format!("{}.with(|__almide_cell| std::rc::Rc::make_mut(&mut *__almide_cell.borrow_mut())[..{n} as usize].copy_from_slice(&{src_read}[..{n} as usize]));", info.static_name, n=n, src_read=src_read),
            other => unreachable!("[COMPILER BUG] copy-slice into {:?} global `{}`", other, info.static_name),
        };
    }
    match ctx.ann.get_var_storage(&dst) {
        VarStorage::RcCow => format!("{}.make_mut()[..{} as usize].copy_from_slice(&{}[..{} as usize]);", d, n, src_read, n),
        _ => ctx.templates.render_with("peep_copy_slice", None, &[], &[("dst", &d), ("src", &src_read), ("n", &n)])
            .unwrap_or_else(|| format!("{}[..{} as usize].copy_from_slice(&{}[..{} as usize]);", d, n, src_read, n)),
    }
}

fn try_render_bind_shared_mut(ctx: &RenderContext, var: &VarId, ty: &Ty, value: &IrExpr) -> Option<String> {
    if !ctx.ann.is_shared_mut(var) { return None; }
    let name_s = ctx.var_name(*var).to_string();
    let is_copy = almide_ir::top_let_storage::capture_copy_cell(ty);
    if let Some(param) = ctx.ann.mut_param_cells.get(var) {
        return Some(render_mut_param_cell(&name_s, &ctx.var_name(*param), is_copy));
    }
    let fresh_cell = |ctx: &RenderContext| if is_copy {
        format!("std::rc::Rc::new(std::cell::Cell::new({}))", render_expr(ctx, value))
    } else {
        format!("AlmideSharedMut::new({})", render_expr(ctx, value))
    };
    let cap_orig = if ctx.is_temp_named(*var, "__cap_") {
        match &value.kind {
            IrExprKind::Var { id } => Some(*id),
            IrExprKind::Clone { expr: inner } => match &inner.kind {
                IrExprKind::Var { id } => Some(*id),
                _ => None,
            },
            _ => None,
        }
    } else { None };
    let val_s = match cap_orig {
        Some(id) => format!("{}.clone()", ctx.var_name(id)),
        None => fresh_cell(ctx),
    };
    Some(format!("let {} = {};", name_s, val_s))
}

fn render_mut_param_cell(cell: &str, param: &str, is_copy: bool) -> String {
    let copied_in = format!("(*{param}).clone()");
    let new_cell = if is_copy { format!("std::rc::Rc::new(std::cell::Cell::new({copied_in}))") } else { format!("AlmideSharedMut::new({copied_in})") };
    format!(
        "let ({cell}, __almide_wb_{cell}) = {{ let __almide_wb_cell = {new_cell}; \
         let __almide_wb = AlmideWriteBack({param}, {{ let __almide_wb_c = __almide_wb_cell.clone(); move || __almide_wb_c.get() }}); (__almide_wb_cell, __almide_wb) }};"
    )
}

pub(super) fn bind_tail_past_cells(ctx: &RenderContext, stmts: &[IrStmt], tail: &IrExpr, rendered: String) -> String {
    let diverges = matches!(tail.ty, Ty::Never) || matches!(tail.kind, IrExprKind::Break | IrExprKind::Continue);
    let binds_cell = stmts.iter().any(|s| matches!(&s.kind, IrStmtKind::Bind { var, .. } if ctx.ann.mut_param_cells.contains_key(var)));
    if diverges || !binds_cell {
        return rendered;
    }
    format!("let __almide_tail = {rendered};\n__almide_tail")
}

fn erase_bind_ty(ctx: &RenderContext, ty: &Ty) -> Ty {
    let ty: Ty = if matches!(ty, Ty::Fn { .. }) {
        Ty::Unknown
    } else if let Ty::Named(name, args) = ty {
        if args.is_empty() {
            if let Some(target) = ctx.type_aliases.get(name) {
                if matches!(target, Ty::Fn { .. }) {
                    Ty::Unknown
                } else {
                    target.clone()
                }
            } else {
                ty.clone()
            }
        } else {
            ty.clone()
        }
    } else {
        ty.clone()
    };
    let ty = if ty_has_named_typevar(&ty) {
        erase_named_typevars(ty)
    } else {
        ty
    };
    if matches!(&ty, Ty::Tuple(_) | Ty::Applied(..) | Ty::Named(_, _) | Ty::Record { .. } | Ty::OpenRecord { .. })
        && ty.any_child_recursive(&|t| matches!(t, Ty::Fn { .. }))
    {
        erase_fn_types(ty)
    } else {
        ty
    }
}

fn annotate_bind_lambda(ctx: &RenderContext, params: &[(VarId, Ty)], body: &IrExpr) -> String {
    let params_str = params.iter()
        .map(|(id, pty)| {
            let name = ctx.var_name(*id).to_string();
            if matches!(pty, Ty::Unknown) {
                name
            } else if matches!(pty, Ty::Fn { .. }) {
                format!("{}: {}", name, super::helpers::render_type_field_fn(ctx, pty))
            } else {
                format!("{}: {}", name, super::types::render_type(ctx, pty))
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let body_str = render_expr(ctx, body);
    ctx.templates.render_with("lambda_single", None, &[], &[("params", params_str.as_str()), ("body", body_str.as_str())])
        .unwrap_or_else(|| format!("move |{}| {}", params_str, body_str))
}

fn render_bind_value_str(ctx: &RenderContext, ty: &Ty, value: &IrExpr) -> String {
    let has_typed = |params: &[(VarId, Ty)]| params.iter().any(|(_, t)| !matches!(t, Ty::Unknown));
    if !matches!(ty, Ty::Unknown) {
        return render_expr(ctx, value);
    }
    match &value.kind {
        IrExprKind::Lambda { params, body, .. } if has_typed(params) => annotate_bind_lambda(ctx, params, body),
        IrExprKind::Borrow { expr: inner, mutable: false, .. } => match &inner.kind {
            IrExprKind::Lambda { params, body, .. } => format!("&{}", super::expressions::render_lambda_with(ctx, params, body, true, true)),
            _ => render_expr(ctx, value),
        },
        IrExprKind::Block { stmts, expr: Some(tail) }
            if matches!(&tail.kind, IrExprKind::Lambda { params, .. } if has_typed(params)) =>
        {
            if let IrExprKind::Lambda { params, body, .. } = &tail.kind {
                let stmts_s = stmts.iter().map(|s| render_stmt(ctx, s)).collect::<Vec<_>>().join("\n");
                format!("{{\n{}\n{}\n}}", stmts_s, annotate_bind_lambda(ctx, params, body))
            } else {
                render_expr(ctx, value)
            }
        }
        _ => render_expr(ctx, value),
    }
}

fn try_render_bind_rc_cow(ctx: &RenderContext, var: &VarId, name_s: &str, type_s: &str, value_s: &str) -> Option<String> {
    if !ctx.ann.is_rc_cow(var) { return None; }
    let val_type = format!("AlmideRcCow<{}>", type_s);
    let val_value = format!("AlmideRcCow::new({})", value_s);
    Some(ctx.templates.render_with("var_binding", None, &[], &[("name", name_s), ("type", val_type.as_str()), ("value", val_value.as_str())])
        .unwrap_or_else(|| if name_s == "_" { format!("let {}: {} = {};", name_s, val_type, val_value) } else { format!("let mut {}: {} = {};", name_s, val_type, val_value) }))
}

fn rc_cow_clone_bind_type_value(ctx: &RenderContext, value: &IrExpr, type_s: String, value_s: String) -> (String, String) {
    let is_val_clone = match &value.kind {
        IrExprKind::Clone { expr: inner } => {
            if let IrExprKind::Var { id } = &inner.kind {
                ctx.ann.is_rc_cow(id)
            } else { false }
        }
        IrExprKind::Var { id } => ctx.ann.is_rc_cow(id),
        _ => false,
    };
    if !is_val_clone {
        return (type_s, value_s);
    }
    match &value.kind {
        IrExprKind::Var { .. } => {
            let val_type = format!("AlmideRcCow<{}>", type_s);
            let val_value = format!("{}.clone()", value_s);
            (val_type, val_value)
        }
        _ => {
            let val_type = format!("AlmideRcCow<{}>", type_s);
            let val_value = format!("AlmideRcCow::new({})", value_s);
            (val_type, val_value)
        }
    }
}

fn render_stmt_bind(ctx: &RenderContext, stmt: &IrStmt) -> String {
    let IrStmtKind::Bind { var, ty, value, mutability } = &stmt.kind else { unreachable!() };
    if ctx.ann.is_deferred_init(var) {
        return format!("let mut {}: {};", ctx.var_name(*var), render_type(ctx, &erase_bind_ty(ctx, ty)));
    }
    if let Some(rendered) = try_render_bind_shared_mut(ctx, var, ty, value) {
        return rendered;
    }
    if let Some(rendered) = try_render_bind_counting_range(ctx, var, value) {
        return rendered;
    }
    let name_s = ctx.var_name(*var).to_string();
    let ty_owned = if ctx.ann.is_infer_binding(var) { Ty::Unknown } else { erase_bind_ty(ctx, ty) };
    let ty = &ty_owned;
    let type_s = render_type(ctx, ty);
    let value_s = render_bind_value_str(ctx, ty, value);
    let (type_s, value_s) = rc_cow_clone_bind_type_value(ctx, value, type_s, value_s);
    let needs_mut = matches!(mutability, Mutability::Let) && {
        let ty_str = type_s.as_str();
        ty_str == "Vec<u8>" || ty_str == "AlmideList<u8>"
            || ty_str.starts_with("Vec<")
            || ty_str.starts_with("AlmideList<")
            || ty_str.starts_with("std::collections::HashMap<")
            || ty_str.starts_with("AlmideRcCow<")
    };
    if let Some(rendered) = try_render_bind_rc_cow(ctx, var, &name_s, &type_s, &value_s) {
        return rendered;
    }
    let is_wildcard = name_s == "_";
    let construct = match mutability {
        _ if is_wildcard => "let_binding",
        Mutability::Let if needs_mut => "var_binding",
        Mutability::Let => "let_binding",
        Mutability::Var => "var_binding",
    };
    ctx.templates.render_with(construct, None, &[], &[("name", name_s.as_str()), ("type", type_s.as_str()), ("value", value_s.as_str())])
        .unwrap_or_else(|| format!("let _ = _;"))
}

fn try_render_bind_counting_range(ctx: &RenderContext, var: &VarId, value: &IrExpr) -> Option<String> {
    if !ctx.ann.range_counting_vars.contains(var) {
        return None;
    }
    let IrExprKind::Range { start, end, inclusive } = &value.kind else { return None };
    let (ty, op) = if *inclusive { ("std::ops::RangeInclusive<i64>", "..=") } else { ("std::ops::Range<i64>", "..") };
    Some(format!(
        "let {}: {} = {}{}{};",
        ctx.var_name(*var), ty, render_expr(ctx, start), op, render_expr(ctx, end)
    ))
}

fn render_stmt_assign(ctx: &RenderContext, stmt: &IrStmt) -> String {
    let IrStmtKind::Assign { var, value } = &stmt.kind else { unreachable!() };
    let target_s = ctx.var_name(*var).to_string();
    let value_s = render_expr(ctx, value);
    if ctx.ann.is_shared_mut(var) {
        return format!("{}.set({});", target_s, value_s);
    }
    if let Some(info) = ctx.ann.global(*var) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        let value_s = super::expressions::rc_cow_unglue(value_s.clone(), &value.ty);
        return match info.storage {
            Tls::Cell => format!("{{ let __almide_assigned = {}; {}.with(|__almide_cell| __almide_cell.set(__almide_assigned)); }}", value_s, info.static_name),
            Tls::RcRefCell => format!("{{ let __almide_assigned = {}; {}.with(|__almide_cell| *__almide_cell.borrow_mut() = std::rc::Rc::new((__almide_assigned).into())); }}", value_s, info.static_name),
            Tls::Const | Tls::Lazy { .. } => unreachable!(
                "[COMPILER BUG] assignment to immutable global `{}` reached codegen",
                info.static_name
            ),
        };
    }
    if ctx.ann.param_borrows.get(var) == Some(&almide_ir::ParamBorrow::RefMut) {
        let is_tco_rotation = matches!(&value.kind, IrExprKind::Var { id }
            if ctx.is_temp_named(*id, "__tco_tmp_"));
        if !is_tco_rotation {
            return format!("*{} = {};", target_s, value_s);
        }
        return format!("{} = {};", target_s, value_s);
    }
    match ctx.ann.get_var_storage(var) {
        VarStorage::RcCow => format!("{} = AlmideRcCow::new({});", target_s, value_s),
        _ => ctx.templates.render_with("assignment", None, &[], &[("target", target_s.as_str()), ("value", value_s.as_str())])
            .unwrap_or_else(|| format!("_ = _;")),
    }
}

fn stmt_guard_is_loop_control(else_: &IrExpr) -> bool {
    matches!(&else_.kind, IrExprKind::Break | IrExprKind::Continue)
        || (matches!(&else_.kind, IrExprKind::Block { .. }) && {
            if let IrExprKind::Block { stmts, expr: None } = &else_.kind {
                stmts.len() == 1 && matches!(&stmts[0].kind, IrStmtKind::Expr { expr } if matches!(&expr.kind, IrExprKind::Continue | IrExprKind::Break))
            } else { false }
        })
}

fn stmt_guard_has_continue(else_: &IrExpr) -> bool {
    matches!(&else_.kind, IrExprKind::Continue)
        || matches!(&else_.kind, IrExprKind::Block { stmts, expr: None }
            if stmts.len() == 1 && matches!(&stmts[0].kind, IrStmtKind::Expr { expr } if matches!(&expr.kind, IrExprKind::Continue)))
}

fn render_stmt_guard(ctx: &RenderContext, stmt: &IrStmt) -> String {
    let IrStmtKind::Guard { cond, else_ } = &stmt.kind else { unreachable!() };
    let cond_str = render_expr(ctx, cond);
    let else_val: &IrExpr = match &else_.kind {
        IrExprKind::Unwrap { expr: inner } if matches!(inner.kind, IrExprKind::ResultErr { .. }) => inner,
        _ => else_,
    };
    let else_str = render_expr(ctx, else_val);
    let action = if stmt_guard_is_loop_control(else_) {
        if stmt_guard_has_continue(else_) { "continue" } else { "break" }
    } else { "return" };
    let neg = ctx.templates.render_with("guard_negate", None, &[], &[("cond", cond_str.as_str())])
        .unwrap_or_else(|| format!("!cond"));
    if action == "break" || action == "continue" {
        format!("if {} {{ {} }}", neg, action)
    } else if matches!(else_.ty, Ty::Never) {
        format!("if {} {{ {}; unreachable!() }}", neg, else_str)
    } else {
        format!("if {} {{ return {} }}", neg, else_str)
    }
}

fn render_stmt_index_assign(ctx: &RenderContext, stmt: &IrStmt) -> String {
    let IrStmtKind::IndexAssign { target, index, value } = &stmt.kind else { unreachable!() };
    let target_str = ctx.var_name(*target).to_string();
    let idx_str = render_expr(ctx, index);
    let val_str = render_expr(ctx, value);
    let var_ty = &ctx.var_table.get(*target).ty;
    let is_bytes = matches!(var_ty, Ty::Bytes);
    let cast_val = if is_bytes { format!("{} as u8", val_str) } else { val_str };
    if ctx.ann.is_shared_mut(target) {
        return format!("almide_index_set!({}.borrow_mut(), {}, {});", target_str, idx_str, cast_val);
    }
    if let Some(info) = ctx.ann.global(*target) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        return match info.storage {
            Tls::RcRefCell => format!("{}.with(|__almide_cell| almide_index_set!(std::rc::Rc::make_mut(&mut *__almide_cell.borrow_mut()), {}, {}));", info.static_name, idx_str, cast_val),
            other => unreachable!(
                "[COMPILER BUG] index-assign to {:?} global `{}`",
                other, info.static_name
            ),
        };
    }
    match ctx.ann.get_var_storage(target) {
        VarStorage::RcCow => format!("almide_index_set!({}.make_mut(), {}, {});", target_str, idx_str, cast_val),
        _ => format!("almide_index_set!({}, {}, {});", target_str, idx_str, cast_val),
    }
}

fn render_stmt_map_insert(ctx: &RenderContext, stmt: &IrStmt) -> String {
    let IrStmtKind::MapInsert { target, key, value } = &stmt.kind else { unreachable!() };
    if let Some(fused) = try_render_map_upsert(ctx, *target, key, value) {
        return fused;
    }
    let key_str = render_expr(ctx, key);
    let val_str = render_expr(ctx, value);
    if crate::pass_clone_places::map_insert_value_first(key, value) {
        let insert = render_map_insert_form(ctx, *target, &key_str, "__almide_mv");
        return format!("{{ let __almide_mv = {val_str}; {insert} }}");
    }
    render_map_insert_form(ctx, *target, &key_str, &val_str)
}

fn render_map_insert_form(ctx: &RenderContext, target: VarId, key_str: &str, val_str: &str) -> String {
    let target_str = ctx.var_name(target).to_string();
    if ctx.ann.is_shared_mut(&target) {
        return format!("{}.borrow_mut().insert({}, {});", target_str, key_str, val_str);
    }
    if let Some(info) = ctx.ann.global(target) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        return match info.storage {
            Tls::RcRefCell => format!("{}.with(|__almide_cell| std::rc::Rc::make_mut(&mut *__almide_cell.borrow_mut()).insert({}, {}));", info.static_name, key_str, val_str),
            other => unreachable!(
                "[COMPILER BUG] map-insert into {:?} global `{}`",
                other, info.static_name
            ),
        };
    }
    match ctx.ann.get_var_storage(&target) {
        VarStorage::RcCow => format!("{}.make_mut().insert({}, {});", target_str, key_str, val_str),
        _ => ctx.templates.render_with("map_insert", None, &[], &[("target", target_str.as_str()), ("key", key_str), ("value", val_str)])
            .unwrap_or_else(|| "map_set(...)".into()),
    }
}

fn render_stmt_field_assign(ctx: &RenderContext, stmt: &IrStmt) -> String {
    let IrStmtKind::FieldAssign { target, field, value } = &stmt.kind else { unreachable!() };
    let target_str = ctx.var_name(*target).to_string();
    let val_str = render_expr(ctx, value);
    let val_str = if super::record_field_is_boxed(ctx, &ctx.var_table.get(*target).ty, field.as_str()) {
        format!("AlmideBox::new({})", val_str)
    } else {
        val_str
    };
    let field = ctx.field_ident(field.as_str());
    if ctx.ann.is_shared_mut(target) {
        return format!("{}.borrow_mut().{} = {};", target_str, field, val_str);
    }
    if let Some(info) = ctx.ann.global(*target) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        return match info.storage {
            Tls::RcRefCell => format!("{}.with(|__almide_cell| std::rc::Rc::make_mut(&mut *__almide_cell.borrow_mut()).{} = {});", info.static_name, field, val_str),
            other => unreachable!(
                "[COMPILER BUG] field-assign to {:?} global `{}`",
                other, info.static_name
            ),
        };
    }
    match ctx.ann.get_var_storage(target) {
        VarStorage::RcCow => format!("{}.make_mut().{} = {};", target_str, field, val_str),
        _ => format!("{}.{} = {};", target_str, field, val_str),
    }
}

fn render_stmt_bind_destructure(ctx: &RenderContext, stmt: &IrStmt) -> String {
    let IrStmtKind::BindDestructure { pattern, value } = &stmt.kind else { unreachable!() };
    if let Some(rendered) = render_global_destructure(ctx, pattern, value) {
        return rendered;
    }
    let pat_str = match pattern {
        IrPattern::RecordPattern { name, fields, rest } if name.is_empty() => {
            let total_fields: Option<usize> = match &value.ty {
                Ty::Named(n, _) => ctx.ann.record_field_counts.get(n.as_str()).copied(),
                Ty::Record { fields: ty_fields } | Ty::OpenRecord { fields: ty_fields } =>
                    Some(ty_fields.len()),
                _ => None,
            };
            let type_name = match &value.ty {
                Ty::Named(n, _) => n.to_string(),
                Ty::Record { fields: ty_fields } | Ty::OpenRecord { fields: ty_fields } => {
                    let mut names: Vec<String> = ty_fields.iter().map(|(n, _)| n.to_string()).collect();
                    names.sort();
                    ctx.ann.named_records.label_for(ty_fields)
                        .or_else(|| ctx.ann.anon_records.get(&names).cloned())
                        .unwrap_or_else(|| names.join("_"))
                }
                _ => "_".into(),
            };
            let qualified = if let Some(enum_name) = ctx.ann.ctor_to_enum.get(&type_name)
                .filter(|_| !super::literal_is_declared_struct(ctx, &type_name, &value.ty))
            {
                ctx.templates.render_with("ctor_qualify", None, &[], &[("enum_name", enum_name.as_str()), ("ctor_name", type_name.as_str())])
                    .unwrap_or_else(|| format!("{}::{}", enum_name, type_name))
            } else {
                type_name
            };
            let fields_str = fields.iter()
                .map(|f| match &f.pattern {
                    Some(p) => format!("{}: {}", ctx.field_ident(f.name.as_str()), render_pattern(ctx, p)),
                    None => ctx.field_ident(f.name.as_str()),
                })
                .collect::<Vec<_>>().join(", ");
            let needs_rest = *rest
                || total_fields.map_or(false, |n| fields.len() < n);
            if needs_rest {
                let construct = if fields_str.is_empty() { "record_pattern_rest_empty" } else { "record_pattern_rest" };
                ctx.templates.render_with(construct, None, &[], &[("name", qualified.as_str()), ("fields", fields_str.as_str())])
                    .unwrap_or_else(|| format!("{} {{ {} }}", qualified, fields_str))
            } else {
                ctx.templates.render_with("destructure_pattern", None, &[], &[("name", qualified.as_str()), ("fields", fields_str.as_str())])
                    .unwrap_or_else(|| format!("{} {{ {} }}", qualified, fields_str))
            }
        }
        _ => render_pattern(ctx, pattern),
    };
    let val_str = render_expr(ctx, value);
    ctx.templates.render_with("bind_destructure", None, &[], &[("pattern", pat_str.as_str()), ("value", val_str.as_str())])
        .unwrap_or_else(|| format!("let _ = _;"))
}

fn render_global_destructure(ctx: &RenderContext, pattern: &IrPattern, value: &IrExpr) -> Option<String> {
    let inner = super::expressions::strip_place_clone(value);
    let IrExprKind::Var { id } = &inner.kind else { return None };
    if super::expressions::rc_cow_needs_glue(&inner.ty) {
        return None;
    }
    let rc = super::expressions::global_rc_snapshot(ctx, *id)?;
    let part = |place: String, ty: Option<&Ty>| match ty {
        Some(t) if matches!(t, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit) => place,
        _ => format!("{place}.clone()"),
    };
    let mut binders: Vec<String> = Vec::new();
    let mut parts: Vec<String> = Vec::new();
    match pattern {
        IrPattern::Tuple { elements } => {
            for (i, p) in elements.iter().enumerate() {
                match p {
                    IrPattern::Wildcard => {}
                    IrPattern::Bind { ty, .. } => {
                        binders.push(render_pattern(ctx, p));
                        parts.push(part(format!("(*__almide_gs).{i}"), Some(ty)));
                    }
                    _ => return None,
                }
            }
        }
        IrPattern::RecordPattern { fields, .. } => {
            for f in fields {
                let field = ctx.field_ident(f.name.as_str());
                match &f.pattern {
                    Some(IrPattern::Wildcard) => {}
                    None => {
                        binders.push(field.clone());
                        parts.push(part(format!("(*__almide_gs).{field}"), None));
                    }
                    Some(p @ IrPattern::Bind { ty, .. }) => {
                        binders.push(render_pattern(ctx, p));
                        parts.push(part(format!("(*__almide_gs).{field}"), Some(ty)));
                    }
                    Some(_) => return None,
                }
            }
        }
        _ => return None,
    }
    Some(match binders.len() {
        0 => "let _ = ();".to_string(),
        1 => format!("let {} = {{ let __almide_gs = {rc}; {} }};", binders[0], parts[0]),
        _ => format!("let ({}) = {{ let __almide_gs = {rc}; ({}) }};", binders.join(", "), parts.join(", ")),
    })
}

include!("statements_box_patterns.rs");
include!("statements_map_upsert.rs");
