pub(super) fn adapt_fn_value_to_effect_slot(ctx: &mut LowerCtx, val: IrExpr, slot: &Ty) -> IrExpr {
    let slot = ctx.env.resolve_named(slot);
    if !matches!(slot, Ty::Fn { is_effect: true, .. }) {
        return val;
    }
    adapt_arms_to_effect_slot(ctx, val)
}

fn needs_carrier(ty: &Ty) -> bool {
    matches!(ty, Ty::Fn { ret, is_effect: false, .. } if !ret.is_result())
}

fn adapt_arms_to_effect_slot(ctx: &mut LowerCtx, mut val: IrExpr) -> IrExpr {
    let reached = match &mut val.kind {
        IrExprKind::If { then, else_, .. } => {
            adapt_boxed(ctx, then);
            adapt_boxed(ctx, else_);
            true
        }
        IrExprKind::Match { arms, .. } => {
            for arm in arms.iter_mut() {
                arm.body = adapt_arms_to_effect_slot(ctx, arm.body.clone());
            }
            true
        }
        IrExprKind::Block { expr: Some(tail), .. } => {
            adapt_boxed(ctx, tail);
            true
        }
        _ => false,
    };
    if !reached {
        return wrap_in_carrier(ctx, val);
    }
    if let Ty::Fn { params, ret, is_effect: false } = &val.ty
        && !ret.is_result()
    {
        val.ty = Ty::Fn { params: params.clone(), ret: Box::new(Ty::result(ret.as_ref().clone(), Ty::String)), is_effect: false };
    }
    val
}

fn adapt_boxed(ctx: &mut LowerCtx, slot: &mut Box<IrExpr>) {
    **slot = adapt_arms_to_effect_slot(ctx, slot.as_ref().clone());
}

fn wrap_in_carrier(ctx: &mut LowerCtx, val: IrExpr) -> IrExpr {
    if !needs_carrier(&val.ty) {
        return val;
    }
    let Ty::Fn { params: vparams, ret: vret, .. } = &val.ty else { return val };
    let span = val.span;
    let vparams = vparams.clone();
    let inner_ret = vret.as_ref().clone();
    let params: Vec<(VarId, Ty)> = vparams.iter().enumerate().map(|(i, pt)| {
        let vid = ctx.var_table.alloc(sym(&format!("__eff_wrap{}", i)), pt.clone(), Mutability::Let, None);
        (vid, pt.clone())
    }).collect();
    let args: Vec<IrExpr> = params.iter()
        .map(|(vid, pt)| ctx.mk(IrExprKind::Var { id: *vid }, pt.clone(), span))
        .collect();
    let call = ctx.mk(IrExprKind::Call {
        target: CallTarget::Computed { callee: Box::new(val) },
        args, type_args: vec![],
    }, inner_ret.clone(), span);
    let carrier = Ty::result(inner_ret, Ty::String);
    let body = ctx.mk(IrExprKind::ResultOk { expr: Box::new(call) }, carrier.clone(), span);
    let lambda_ty = Ty::Fn { params: vparams, ret: Box::new(carrier), is_effect: false };
    let lambda_id = Some(ctx.next_lambda_id());
    ctx.mk(IrExprKind::Lambda { params, body: Box::new(body), lambda_id }, lambda_ty, span)
}
