fn expose_short_circuit_tails(e: &mut IrExpr) {
    use almide_ir::BinOp;
    match &mut e.kind {
        IrExprKind::If { then, else_, .. } => {
            expose_short_circuit_tails(then);
            expose_short_circuit_tails(else_);
        }
        IrExprKind::Match { arms, .. } => {
            for arm in arms { expose_short_circuit_tails(&mut arm.body); }
        }
        IrExprKind::Block { expr: Some(tail), .. } => expose_short_circuit_tails(tail),
        IrExprKind::BinOp { op: BinOp::And | BinOp::Or, .. } => {
            let IrExprKind::BinOp { op, left, mut right } = e.kind.clone() else { unreachable!() };
            expose_short_circuit_tails(&mut right);
            let short = Box::new(tco_ir(IrExprKind::LitBool { value: op == BinOp::Or }, Ty::Bool));
            let (then, else_) = if op == BinOp::And { (right, short) } else { (short, right) };
            e.kind = IrExprKind::If { cond: left, then, else_ };
        }
        _ => {}
    }
}

fn expose_guard_tails(e: &mut IrExpr, ret: &Ty) {
    match &mut e.kind {
        IrExprKind::If { then, else_, .. } => {
            expose_guard_tails(then, ret);
            expose_guard_tails(else_, ret);
        }
        IrExprKind::Match { arms, .. } => {
            for arm in arms { expose_guard_tails(&mut arm.body, ret); }
        }
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let ty = tail.ty.clone();
            let fits = |else_: &IrExpr| {
                else_.ty == ty || else_.ty == *ret || (matches!(else_.kind, IrExprKind::ResultErr { .. }) && is_result_ty(ret))
            };
            let at = stmts.iter().position(|s| matches!(&s.kind, IrStmtKind::Guard { else_, .. } if fits(else_)));
            let Some(at) = at else { return expose_guard_tails(tail, ret) };
            let rest: Vec<IrStmt> = stmts.drain(at + 1..).collect();
            let Some(IrStmt { kind: IrStmtKind::Guard { cond, else_ }, .. }) = stmts.pop() else { unreachable!() };
            let old_tail = std::mem::replace(&mut **tail, tco_ir(IrExprKind::Unit, Ty::Unit));
            let mut then = if rest.is_empty() {
                old_tail
            } else {
                tco_ir(IrExprKind::Block { stmts: rest, expr: Some(Box::new(old_tail)) }, ty.clone())
            };
            expose_guard_tails(&mut then, ret);
            **tail = tco_ir(IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) }, ty);
        }
        _ => {}
    }
}
