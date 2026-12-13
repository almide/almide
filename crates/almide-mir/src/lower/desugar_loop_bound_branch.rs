fn loop_uw_bound_branch_continuation(
    stmts: &[IrStmt],
    i: usize,
    tail: &Option<Box<IrExpr>>,
) -> Option<Vec<IrStmt>> {
    let IrStmtKind::Bind { var, ty, value, mutability } = &stmts[i].kind else { return None };
    if !matches!(value.kind, IrExprKind::If { .. } | IrExprKind::Match { .. }) || !expr_has_unwrap(value) {
        return None;
    }
    let rest = &stmts[i + 1..];
    let arm = |a: &IrExpr| {
        let (mut body, val) = match &a.kind {
            IrExprKind::Block { stmts, expr: Some(t) } => (stmts.clone(), (**t).clone()),
            _ => (Vec::new(), a.clone()),
        };
        body.push(IrStmt {
            kind: IrStmtKind::Bind { var: *var, ty: ty.clone(), value: val, mutability: *mutability },
            span: stmts[i].span,
        });
        body.extend_from_slice(rest);
        loop_uw_node(IrExprKind::Block { stmts: body, expr: tail.clone() }, Ty::Unit)
    };
    let branch = match &value.kind {
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: cond.clone(),
            then: Box::new(arm(then)),
            else_: Box::new(arm(else_)),
        },
        IrExprKind::Match { subject, arms } => IrExprKind::Match {
            subject: subject.clone(),
            arms: arms
                .iter()
                .map(|a| almide_ir::IrMatchArm { pattern: a.pattern.clone(), guard: a.guard.clone(), body: arm(&a.body) })
                .collect(),
        },
        _ => return None,
    };
    let mut out = stmts[..i].to_vec();
    out.push(IrStmt {
        kind: IrStmtKind::Expr { expr: loop_uw_node(branch, Ty::Unit) },
        span: stmts[i].span,
    });
    Some(out)
}
