pub(crate) fn wrap_fallible_value_tail(body: IrExpr, err_ty: &Ty) -> IrExpr {
    let ty = body.ty.clone();
    let span = body.span.clone();
    match body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let stmts = stmts
                .into_iter()
                .map(|stmt| {
                    let sspan = stmt.span.clone();
                    match stmt.kind {
                        IrStmtKind::Guard { cond, else_ } if !else_.ty.is_result() => IrStmt {
                            kind: IrStmtKind::Guard { cond, else_: wrap_fallible_value_tail(else_, err_ty) },
                            span: sspan,
                        },
                        other => IrStmt { kind: other, span: sspan },
                    }
                })
                .collect();
            let wrapped = wrap_fallible_value_tail(*tail, err_ty);
            let wty = wrapped.ty.clone();
            IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(wrapped)) }, ty: wty, span, def_id: None }
        }
        IrExprKind::If { cond, then, else_ } => {
            let then = Box::new(wrap_fallible_value_tail(*then, err_ty));
            let else_ = Box::new(wrap_fallible_value_tail(*else_, err_ty));
            let diverges = |e: &IrExpr| matches!(e.ty, Ty::Never) || is_panic_call(e);
            let wty = if diverges(&then) { else_.ty.clone() } else { then.ty.clone() };
            IrExpr { kind: IrExprKind::If { cond, then, else_ }, ty: wty, span, def_id: None }
        }
        IrExprKind::Match { subject, arms } => {
            let arms: Vec<IrMatchArm> = arms
                .into_iter()
                .map(|arm| IrMatchArm {
                    pattern: arm.pattern,
                    guard: arm.guard,
                    body: wrap_fallible_value_tail(arm.body, err_ty),
                })
                .collect();
            let wty = arms
                .iter()
                .find(|a| !matches!(a.body.ty, Ty::Never) && !is_panic_call(&a.body))
                .or(arms.first())
                .map(|a| a.body.ty.clone())
                .unwrap_or_else(|| Ty::result(ty, err_ty.clone()));
            IrExpr { kind: IrExprKind::Match { subject, arms }, ty: wty, span, def_id: None }
        }
        IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. } => body,
        _ if ty.is_result() => body,
        _ if matches!(ty, Ty::Never) || is_panic_call(&body) => body,
        _ => {
            let result_ty = Ty::result(ty.clone(), err_ty.clone());
            IrExpr {
                kind: IrExprKind::ResultOk { expr: Box::new(IrExpr { kind: body.kind, ty, span: span.clone(), def_id: None }) },
                ty: result_ty,
                span,
                def_id: None,
            }
        }
    }
}

fn is_panic_call(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Call { target: almide_ir::CallTarget::Named { name }, .. } => name.as_str() == "panic",
        IrExprKind::Block { expr: Some(tail), .. } => is_panic_call(tail),
        _ => false,
    }
}

pub(crate) fn unit_tail_for_tailless_blocks(body: &mut IrExpr) {
    if !matches!(body.ty, Ty::Unit) {
        return;
    }
    let span = body.span.clone();
    match &mut body.kind {
        IrExprKind::Block { expr: expr @ None, .. } => {
            *expr = Some(Box::new(IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span, def_id: None }));
        }
        IrExprKind::Block { expr: Some(tail), .. } => unit_tail_for_tailless_blocks(tail),
        IrExprKind::If { then, else_, .. } => {
            unit_tail_for_tailless_blocks(then);
            unit_tail_for_tailless_blocks(else_);
        }
        IrExprKind::Match { arms, .. } => arms.iter_mut().for_each(|a| unit_tail_for_tailless_blocks(&mut a.body)),
        _ => {}
    }
}
