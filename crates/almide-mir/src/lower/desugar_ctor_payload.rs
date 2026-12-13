pub(crate) fn desugar_returned_ctor_call_payload(
    body: &IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let mut out = body.clone();
    ctor_payload_rewrite_returned(&mut out, next_var, layouts).then_some(out)
}

fn ctor_payload_rewrite_returned(
    e: &mut IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> bool {
    use almide_ir::{IrExprKind, IrStmt};
    match &mut e.kind {
        IrExprKind::Block { stmts, expr: Some(t) } => {
            if let Some((bind, span)) = take_ctor_call_payload(t, next_var, layouts) {
                stmts.push(IrStmt { kind: bind, span });
                return true;
            }
            ctor_payload_rewrite_returned(t, next_var, layouts)
        }
        IrExprKind::If { then, else_, .. } => {
            ctor_payload_rewrite_returned(then, next_var, layouts)
                || ctor_payload_rewrite_returned(else_, next_var, layouts)
        }
        IrExprKind::Match { arms, .. } => {
            for a in arms.iter_mut() {
                if ctor_payload_rewrite_returned(&mut a.body, next_var, layouts) {
                    return true;
                }
            }
            false
        }
        _ => {
            let Some((bind, span)) = take_ctor_call_payload(e, next_var, layouts) else {
                return false;
            };
            let ty = e.ty.clone();
            let espan = e.span.clone();
            let ctor = std::mem::replace(
                e,
                IrExpr {
                    kind: IrExprKind::OptionNone,
                    ty: ty.clone(),
                    span: espan.clone(),
                    def_id: None,
                },
            );
            e.kind = IrExprKind::Block {
                stmts: vec![IrStmt { kind: bind, span }],
                expr: Some(Box::new(ctor)),
            };
            true
        }
    }
}

fn take_ctor_call_payload(
    e: &mut IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<(almide_ir::IrStmtKind, Option<almide_ir::Span>)> {
    use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStmtKind, Mutability, VarId};
    let inner = match &mut e.kind {
        IrExprKind::ResultOk { expr }
        | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } => expr,
        _ => return None,
    };
    match &inner.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, .. }
            if layouts.is_ctor_for(name.as_str(), &inner.ty) =>
        {
            return None;
        }
        IrExprKind::Call { .. } => {}
        _ => return None,
    }
    if !crate::lower::is_heap_ty(&inner.ty) || matches!(inner.ty, almide_lang::types::Ty::String) {
        return None;
    }
    let ty = inner.ty.clone();
    let span = inner.span.clone();
    let var = VarId(*next_var);
    *next_var += 1;
    let call = std::mem::replace(
        inner.as_mut(),
        IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span: span.clone(), def_id: None },
    );
    Some((IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: call }, span))
}
