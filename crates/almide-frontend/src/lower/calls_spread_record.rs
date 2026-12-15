fn spread_record_param(ctx: &mut LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>, span: Option<ast::Span>) -> Option<Vec<IrStmt>> {
    if ctx.env.spread_record_fns.is_empty() {
        return None;
    }
    let CallTarget::Module { module, func, def_id } = target else { return None };
    let (at, sibling) = ctx.env.spread_record_fns.get(&sym(&format!("{module}.{func}"))).copied()?;
    let record_ty = ir_args.get(at).map(|a| ctx.env.resolve_named(&a.ty))?;
    let Ty::Record { fields } = record_ty else { return None };
    let record = ir_args.remove(at);
    let mut bound = Vec::new();
    let read = if matches!(record.kind, IrExprKind::Var { .. }) {
        record
    } else {
        let ty = record.ty.clone();
        let var = ctx.var_table.alloc_fresh("__spread", ty.clone(), Mutability::Let, span);
        bound.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value: record }, span });
        IrExpr { kind: IrExprKind::Var { id: var }, ty, span, def_id: None }
    };
    for (i, (name, field_ty)) in fields.into_iter().enumerate() {
        let field = ctx.mk(IrExprKind::Member { object: Box::new(read.clone()), field: name }, field_ty, span);
        ir_args.insert(at + i, field);
    }
    *def_id = ctx.def_map.get(&sym(&format!("{module}.{sibling}"))).copied();
    *func = sibling;
    Some(bound)
}

fn spread_call(ctx: &mut LowerCtx, call: IrExprKind, bound: Vec<IrStmt>, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let fails = matches!(&call, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        if ctx.env.functions.get(&sym(&format!("{module}.{func}"))).is_some_and(|sig| sig.ret.is_result()));
    let value = match ty.result_ok_ty() {
        Some(leaf) if !fails => {
            let leaf = leaf.clone();
            let call = ctx.mk(call, leaf, span);
            ctx.mk(IrExprKind::ResultOk { expr: Box::new(call) }, ty.clone(), span)
        }
        _ => ctx.mk(call, ty.clone(), span),
    };
    if bound.is_empty() {
        return value;
    }
    ctx.mk(IrExprKind::Block { stmts: bound, expr: Some(Box::new(value)) }, ty, span)
}
