fn lower_requirement_operator(
    ctx: &mut LowerCtx, op: &str, left_ty: &Ty, (l, r): (IrExpr, IrExpr), ty: Ty, span: Option<crate::ast::Span>,
) -> Option<IrExpr> {
    use crate::canonicalize::protocols::{OPERATOR_REQUIREMENTS, ORDER_REQUIREMENT};
    if let Some((_, method)) = OPERATOR_REQUIREMENTS.iter().find(|(o, _)| *o == op) {
        let target = requirement_call_target(ctx, left_ty, method)?;
        return Some(ctx.mk(IrExprKind::Call { target, args: vec![l, r], type_args: vec![] }, ty, span));
    }
    if matches!(op, "<" | "<=" | ">" | ">=") {
        let target = requirement_call_target(ctx, left_ty, ORDER_REQUIREMENT)?;
        let cmp = ctx.mk(IrExprKind::Call { target, args: vec![l, r], type_args: vec![] }, Ty::Int, span);
        let zero = ctx.mk(IrExprKind::LitInt { value: 0 }, Ty::Int, span);
        let bin_op = binop_for(op, &Ty::Int, &Ty::Int);
        return Some(ctx.mk(IrExprKind::BinOp { op: bin_op, left: Box::new(cmp), right: Box::new(zero) }, ty, span));
    }
    None
}

pub(super) fn requirement_call_target(ctx: &mut LowerCtx, ty: &Ty, method: &str) -> Option<CallTarget> {
    let Ty::Named(name, _) = ty else { return None };
    if !crate::canonicalize::protocols::type_requires(ctx.env, name.as_str(), method) {
        return None;
    }
    if let Some(key) = ctx.find_convention_fn(ty, method) {
        return Some(CallTarget::Named { name: key });
    }
    let env = ctx.env;
    let module = ctx.declaring_modules.entry(*name).or_insert_with(|| crate::canonicalize::protocols::declaring_module(env, name.as_str())).clone()?;
    let key = almide_base::intern::sym(&format!("{}.{}", module, method));
    ctx.env.functions.contains_key(&key).then(|| CallTarget::Module {
        module: almide_base::intern::sym(&module),
        func: almide_base::intern::sym(method),
        def_id: None,
    })
}
