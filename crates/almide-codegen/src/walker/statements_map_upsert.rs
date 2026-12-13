fn try_render_map_upsert(ctx: &RenderContext, target: VarId, key: &IrExpr, value: &IrExpr) -> Option<String> {
    let key_id = upsert_key_var(key)?;
    let receiver = upsert_receiver(ctx, target)?;
    let mut default: Option<IrExpr> = None;
    let body = upsert_body(value, target, key_id, &mut default)?;
    let default = default?;
    let key_str = render_expr(ctx, key);
    let default_str = render_expr(ctx, &default);
    let body_str = render_expr(ctx, &body);
    ctx.templates.render_with("map_upsert", None, &[], &[
        ("target", receiver.as_str()),
        ("key", key_str.as_str()),
        ("default", default_str.as_str()),
        ("old", UPSERT_OLD),
        ("value", body_str.as_str()),
    ])
}

const UPSERT_OLD: &str = "__almide_old";

fn upsert_key_var(key: &IrExpr) -> Option<VarId> {
    let inner = match &key.kind {
        IrExprKind::Clone { expr } => expr.as_ref(),
        IrExprKind::Call { target: CallTarget::Method { object, method }, args, .. }
            if args.is_empty() && method.as_str() == "to_string" => object.as_ref(),
        _ => key,
    };
    match &inner.kind {
        IrExprKind::Var { id } => Some(*id),
        _ => None,
    }
}

fn upsert_receiver(ctx: &RenderContext, target: VarId) -> Option<String> {
    if ctx.ann.is_shared_mut(&target) || ctx.ann.global(target).is_some() {
        return None;
    }
    let name = ctx.var_name(target).to_string();
    Some(match ctx.ann.get_var_storage(&target) {
        VarStorage::RcCow => format!("{name}.make_mut()"),
        _ => name,
    })
}

fn reads_var(e: &IrExpr, id: VarId) -> bool {
    match &e.kind {
        IrExprKind::Var { id: v } => *v == id,
        IrExprKind::Borrow { expr, .. } | IrExprKind::Clone { expr } => reads_var(expr, id),
        _ => false,
    }
}

fn upsert_body(value: &IrExpr, target: VarId, key: VarId, default: &mut Option<IrExpr>) -> Option<IrExpr> {
    let kind = match &value.kind {
        IrExprKind::UnwrapOr { expr: inner, fallback } => {
            let IrExprKind::RuntimeCall { symbol, args } = &inner.kind else { return None };
            let [m, k] = args.as_slice() else { return None };
            if symbol.as_str() != "almide_rt_map_get"
                || default.is_some()
                || !reads_var(m, target)
                || !reads_var(k, key)
            {
                return None;
            }
            *default = Some(upsert_operand(fallback, target, key)?);
            IrExprKind::InlineRust { template: UPSERT_OLD.to_string(), args: Vec::new() }
        }
        IrExprKind::BinOp { op, left, right } => IrExprKind::BinOp {
            op: *op,
            left: Box::new(upsert_body(left, target, key, default)?),
            right: Box::new(upsert_body(right, target, key, default)?),
        },
        IrExprKind::UnOp { op, operand } => IrExprKind::UnOp {
            op: *op,
            operand: Box::new(upsert_body(operand, target, key, default)?),
        },
        _ => return upsert_operand(value, target, key),
    };
    Some(IrExpr { kind, ty: value.ty.clone(), span: value.span, def_id: value.def_id })
}

fn upsert_operand(e: &IrExpr, target: VarId, key: VarId) -> Option<IrExpr> {
    match &e.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. } => Some(e.clone()),
        IrExprKind::Var { id } if *id != target && *id != key => Some(e.clone()),
        _ => None,
    }
}
