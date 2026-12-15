const MAX_SUNK_CONTINUE_NODES: i64 = 4096;

fn tail_loop_continues(body: Vec<almide_ir::IrStmt>, changed: &mut bool) -> Vec<almide_ir::IrStmt> {
    if !body.iter().any(stmt_has_loop_continue) {
        return body;
    }
    let mut budget = MAX_SUNK_CONTINUE_NODES;
    let mut moved = false;
    match continue_tail_loop_stmts(body.clone(), &mut budget, &mut moved) {
        Some(new_body) if moved => {
            *changed = true;
            new_body
        }
        _ => body,
    }
}

fn continue_tail_loop_stmts(
    mut stmts: Vec<almide_ir::IrStmt>,
    budget: &mut i64,
    moved: &mut bool,
) -> Option<Vec<almide_ir::IrStmt>> {
    let Some(i) = stmts.iter().position(stmt_has_loop_continue) else { return Some(stmts) };
    let almide_ir::IrStmtKind::Expr { expr } = &stmts[i].kind else { return Some(stmts) };
    let kept = match &expr.kind {
        almide_ir::IrExprKind::If { then, else_, .. } => is_bare_continue(then) && is_unit_arm(else_),
        _ => is_bare_continue(expr),
    };
    if !kept {
        return continue_tail_stmts(stmts, budget, moved);
    }
    let rest = stmts.split_off(i + 1);
    stmts.extend(continue_tail_loop_stmts(rest, budget, moved)?);
    Some(stmts)
}

fn is_bare_continue(e: &almide_ir::IrExpr) -> bool {
    use almide_ir::{IrExprKind, IrStmtKind};
    match &e.kind {
        IrExprKind::Continue => true,
        IrExprKind::Block { stmts, expr } => match (stmts.as_slice(), expr) {
            ([], Some(tail)) => is_bare_continue(tail),
            ([only], None) => matches!(&only.kind, IrStmtKind::Expr { expr } if is_bare_continue(expr)),
            _ => false,
        },
        _ => false,
    }
}

fn is_unit_arm(e: &almide_ir::IrExpr) -> bool {
    match &e.kind {
        almide_ir::IrExprKind::Unit => true,
        almide_ir::IrExprKind::Block { stmts, expr } => stmts.is_empty() && expr.as_deref().is_none_or(is_unit_arm),
        _ => false,
    }
}

fn continue_tail_stmts(
    mut stmts: Vec<almide_ir::IrStmt>,
    budget: &mut i64,
    moved: &mut bool,
) -> Option<Vec<almide_ir::IrStmt>> {
    use almide_ir::IrStmtKind;
    let stop = |s: &almide_ir::IrStmt| match &s.kind {
        IrStmtKind::Expr { expr } => expr_has_loop_continue(expr),
        _ => false,
    };
    let Some(i) = stmts.iter().position(stop) else { return Some(stmts) };
    let mut rest = stmts.split_off(i + 1);
    let IrStmtKind::Expr { expr } = stmts.pop()?.kind else { unreachable!("stop() matched an Expr statement") };
    if matches!(expr.kind, almide_ir::IrExprKind::Continue) {
        rest.clear();
    }
    charge(budget, &rest)?;
    let span = expr.span;
    let expr = continue_tail_expr(expr, rest, budget, moved)?;
    stmts.push(almide_ir::IrStmt { span, kind: IrStmtKind::Expr { expr } });
    Some(stmts)
}

fn continue_tail_expr(
    e: almide_ir::IrExpr,
    rest: Vec<almide_ir::IrStmt>,
    budget: &mut i64,
    moved: &mut bool,
) -> Option<almide_ir::IrExpr> {
    use almide_ir::{IrExpr, IrExprKind};
    let kind = match e.kind {
        IrExprKind::Continue => {
            *moved = true;
            return Some(arm_block(Vec::new(), e.span, e.def_id));
        }
        IrExprKind::If { cond, then, else_ } => {
            charge(budget, &rest)?;
            let then = continue_tail_arm(*then, rest.clone(), budget, moved)?;
            let else_ = continue_tail_arm(*else_, rest, budget, moved)?;
            IrExprKind::If { cond, then: Box::new(then), else_: Box::new(else_) }
        }
        IrExprKind::Match { subject, arms } => {
            let mut out = Vec::with_capacity(arms.len());
            for arm in arms {
                charge(budget, &rest)?;
                let body = continue_tail_arm(arm.body, rest.clone(), budget, moved)?;
                out.push(almide_ir::IrMatchArm { body, ..arm });
            }
            IrExprKind::Match { subject, arms: out }
        }
        IrExprKind::Block { .. } => return continue_tail_arm(e, rest, budget, moved),
        _ => return None,
    };
    *moved = true;
    Some(IrExpr { kind, ty: Ty::Unit, span: e.span, def_id: e.def_id })
}

fn continue_tail_arm(
    arm: almide_ir::IrExpr,
    rest: Vec<almide_ir::IrStmt>,
    budget: &mut i64,
    moved: &mut bool,
) -> Option<almide_ir::IrExpr> {
    use almide_ir::{IrExprKind, IrStmt, IrStmtKind};
    let (span, def_id) = (arm.span, arm.def_id);
    let mut stmts = match arm.kind {
        IrExprKind::Unit => Vec::new(),
        IrExprKind::Block { stmts, expr } => {
            let mut stmts = stmts;
            if let Some(tail) = expr {
                stmts.push(IrStmt { span: tail.span, kind: IrStmtKind::Expr { expr: *tail } });
            }
            stmts
        }
        kind => vec![IrStmt { span, kind: IrStmtKind::Expr { expr: almide_ir::IrExpr { kind, ty: arm.ty, span, def_id } } }],
    };
    stmts.extend(rest);
    Some(arm_block(continue_tail_stmts(stmts, budget, moved)?, span, def_id))
}

fn arm_block(stmts: Vec<almide_ir::IrStmt>, span: Option<almide_ir::Span>, def_id: Option<almide_ir::DefId>) -> almide_ir::IrExpr {
    almide_ir::IrExpr { kind: almide_ir::IrExprKind::Block { stmts, expr: None }, ty: Ty::Unit, span, def_id }
}

fn stmt_has_loop_continue(s: &almide_ir::IrStmt) -> bool {
    match &s.kind {
        almide_ir::IrStmtKind::Expr { expr } => expr_has_loop_continue(expr),
        _ => false,
    }
}

fn expr_has_loop_continue(e: &almide_ir::IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    use almide_ir::IrExprKind;
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            match &e.kind {
                IrExprKind::Continue => self.0 = true,
                IrExprKind::ForIn { .. } | IrExprKind::While { .. } | IrExprKind::Lambda { .. } => {}
                _ => walk_expr(self, e),
            }
        }
    }
    let mut s = Scan(false);
    s.visit_expr(e);
    s.0
}

fn charge(budget: &mut i64, rest: &[almide_ir::IrStmt]) -> Option<()> {
    *budget -= count_stmt_nodes(rest);
    (*budget >= 0).then_some(())
}

fn count_stmt_nodes(stmts: &[almide_ir::IrStmt]) -> i64 {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct C(i64);
    impl IrVisitor for C {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            self.0 += 1;
            walk_expr(self, e);
        }
    }
    let mut c = C(0);
    for s in stmts {
        c.visit_stmt(s);
    }
    c.0
}
