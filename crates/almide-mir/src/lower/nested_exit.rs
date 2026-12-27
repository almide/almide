use almide_ir::exit_anf::{flatten_bind, hoist_in, spine_exits, stmt_value, Written};
use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_lang::types::Ty;

struct GuardScan(bool);

impl almide_ir::visit::IrVisitor for GuardScan {
    fn visit_expr(&mut self, e: &IrExpr) {
        if !self.0 {
            almide_ir::visit::walk_expr(self, e);
        }
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        self.0 |= matches!(s.kind, IrStmtKind::Guard { .. });
        almide_ir::visit::walk_stmt(self, s);
    }
}

fn stmt_has_guard(s: &IrStmt) -> bool {
    use almide_ir::visit::IrVisitor;
    let mut scan = GuardScan(false);
    scan.visit_stmt(s);
    scan.0
}

fn has_guard(e: &IrExpr) -> bool {
    use almide_ir::visit::IrVisitor;
    let mut scan = GuardScan(false);
    scan.visit_expr(e);
    scan.0
}

fn flatten_bound_blocks(stmts: &[IrStmt]) -> Option<Vec<IrStmt>> {
    let at = stmts.iter().position(|s| {
        matches!(&s.kind, IrStmtKind::Bind { value, .. }
            if matches!(value.kind, IrExprKind::Block { expr: Some(_), .. }) && has_guard(value))
    })?;
    let IrStmtKind::Bind { var, ty, value, mutability } = &stmts[at].kind else { return None };
    let mut out = stmts[..at].to_vec();
    flatten_bind(*var, ty.clone(), value.clone(), &mut out);
    if let Some(IrStmt { kind: IrStmtKind::Bind { mutability: m, .. }, .. }) = out.last_mut() {
        *m = *mutability;
    }
    out.extend(stmts[at + 1..].iter().cloned());
    Some(out)
}

fn while_exit(s: &IrStmt, vt: &mut VarTable) -> Option<Vec<IrStmt>> {
    let IrStmtKind::Expr { expr } = &s.kind else { return None };
    let IrExprKind::While { cond, body } = &expr.kind else { return None };
    if !spine_exits(cond) {
        return None;
    }
    let span = cond.span;
    let var = |kind| IrExpr { kind, ty: Ty::Bool, span, def_id: None };
    let go = vt.alloc(almide_base::intern::sym("__while_go"), Ty::Bool, Mutability::Var, span);
    let c = vt.alloc(almide_base::intern::sym("__while_c"), Ty::Bool, Mutability::Let, span);
    let mut turn = Vec::new();
    flatten_bind(c, Ty::Bool, (**cond).clone(), &mut turn);
    let unit_block = |stmts| IrExpr { kind: IrExprKind::Block { stmts, expr: None }, ty: Ty::Unit, span, def_id: None };
    let stop = IrStmt { kind: IrStmtKind::Assign { var: go, value: var(IrExprKind::LitBool { value: false }) }, span };
    let step = IrExprKind::If {
        cond: Box::new(var(IrExprKind::Var { id: c })),
        then: Box::new(unit_block(body.clone())),
        else_: Box::new(unit_block(vec![stop])),
    };
    let step = IrStmt { kind: IrStmtKind::Expr { expr: IrExpr { kind: step, ty: Ty::Unit, span, def_id: None } }, span };
    let bind = turn.pop()?;
    let IrStmtKind::Bind { value, .. } = &bind.kind else { return None };
    if !super::arm_exit::bound_branch_exits(value) {
        return None;
    }
    let lifted = super::arm_exit::bound_branch_with_rest(value, &bind, &[step], None, &Ty::Unit)?;
    turn.push(IrStmt { kind: IrStmtKind::Expr { expr: lifted }, span });
    let looped = IrExprKind::While { cond: Box::new(var(IrExprKind::Var { id: go })), body: turn };
    let init = IrStmtKind::Bind { var: go, mutability: Mutability::Var, ty: Ty::Bool, value: var(IrExprKind::LitBool { value: true }) };
    Some(vec![
        IrStmt { kind: init, span },
        IrStmt { kind: IrStmtKind::Expr { expr: IrExpr { kind: looped, ty: expr.ty.clone(), span: expr.span, def_id: None } }, span: s.span },
    ])
}

pub(super) use almide_ir::exit_anf::holds_value_exit;

pub(super) fn hoist_nested_exit(stmts: &[IrStmt], tail: Option<&IrExpr>, vt: &mut VarTable, written: Written) -> Option<(Vec<IrStmt>, Option<IrExpr>)> {
    if !stmts.iter().any(|s| stmt_has_guard(s)) && !tail.is_some_and(has_guard) {
        return None;
    }
    if let Some(flat) = flatten_bound_blocks(stmts) {
        return Some((flat, tail.cloned()));
    }
    for (i, s) in stmts.iter().enumerate() {
        if let Some(rewritten) = while_exit(s, vt) {
            let mut all = stmts[..i].to_vec();
            all.extend(rewritten);
            all.extend(stmts[i + 1..].iter().cloned());
            return Some((all, tail.cloned()));
        }
        let mut s = s.clone();
        let mut out = Vec::new();
        if stmt_value(&mut s).is_some_and(|v| hoist_in(v, &mut out, vt, written, spine_exits)) {
            let mut all = stmts[..i].to_vec();
            all.extend(out);
            all.push(s);
            all.extend(stmts[i + 1..].iter().cloned());
            return Some((all, tail.cloned()));
        }
    }
    let mut t = tail?.clone();
    let mut out = Vec::new();
    if !hoist_in(&mut t, &mut out, vt, written, spine_exits) {
        return None;
    }
    let mut all = stmts.to_vec();
    all.extend(out);
    Some((all, Some(t)))
}
