fn snapshot_matched_vars(ir: &mut IrProgram) {
    use almide_ir::{IrMatchArm, IrPattern, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
    use almide_ir::call_writes::{CallWrites, mut_positions};
    struct Closures { binder: VarId, captured: bool }
    impl IrVisitor for Closures {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Lambda { params, body, .. } = &e.kind {
                let bound = params.iter().map(|(v, _)| *v).collect();
                self.captured |= almide_ir::free_vars::free_vars(body, &bound).contains(&self.binder);
            }
            almide_ir::walk_expr(self, e);
        }
    }
    fn whole_binder(arm: &IrMatchArm) -> Option<VarId> {
        match &arm.pattern {
            IrPattern::Bind { var, .. } | IrPattern::As { var, .. } => Some(*var),
            _ => None,
        }
    }
    struct Snapshot<'a, 'b> { table: &'a mut VarTable, writes: &'a CallWrites<'b>, globals: HashSet<u32>, body_writes: HashSet<u32> }
    impl Snapshot<'_, '_> {
        fn outlived(&self, arm: &IrMatchArm, matched: VarId) -> bool {
            let Some(binder) = whole_binder(arm) else { return false };
            if arm.guard.iter().chain([&arm.body]).any(|e| self.writes.assigned_by(e).contains(&matched.0)) {
                return true;
            }
            if !self.globals.contains(&matched.0) && !self.body_writes.contains(&matched.0) {
                return false;
            }
            let mut closures = Closures { binder, captured: false };
            closures.visit_expr(&arm.body);
            closures.captured
        }
    }
    impl IrMutVisitor for Snapshot<'_, '_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            almide_ir::walk_expr_mut(self, e);
            let IrExprKind::Match { subject, arms } = &mut e.kind else { return };
            let IrExprKind::Var { id } = subject.kind else { return };
            if !arms.iter().any(|arm| self.outlived(arm, id)) { return; }
            let (ty, span) = (subject.ty.clone(), subject.span);
            let var = self.table.alloc_fresh("__native_matched_value", ty.clone(), Mutability::Let, span);
            let value = std::mem::replace(&mut **subject, IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None });
            let bind = IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span };
            let old = std::mem::take(e);
            *e = IrExpr { ty: old.ty.clone(), span: old.span, def_id: old.def_id,
                kind: IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(old)) } };
        }
    }
    let positions = mut_positions(ir);
    let writes = CallWrites::new(None, &ir.functions, &ir.top_lets, &positions);
    let globals = ir.top_lets.iter().filter(|t| ir.var_table.get(t.var).mutability == Mutability::Var).map(|t| t.var.0).collect();
    let mut visitor = Snapshot { table: &mut ir.var_table, writes: &writes, globals, body_writes: HashSet::new() };
    for f in &mut ir.functions {
        visitor.body_writes = writes.assigned_by(&f.body);
        visitor.visit_expr_mut(&mut f.body);
    }
    visitor.body_writes.clear();
    for t in &mut ir.top_lets { visitor.visit_expr_mut(&mut t.value); }
}
