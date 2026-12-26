fn snapshot_matched_vars(ir: &mut IrProgram) {
    use almide_ir::{IrMatchArm, IrPattern, IrStmt, IrStmtKind, Mutability, VarId, VarTable};
    use almide_ir::call_writes::{CallWrites, mut_positions};
    use almide_lang::types::Ty;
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
    fn viewed_root(e: &IrExpr) -> Option<VarId> {
        match &e.kind {
            IrExprKind::Var { id } => Some(*id),
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } | IrExprKind::IndexAccess { object, .. } => {
                viewed_root(object)
            }
            _ => None,
        }
    }
    struct Named(HashSet<VarId>);
    impl IrVisitor for Named {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                self.0.insert(*id);
            }
            almide_ir::walk_expr(self, e);
        }
    }
    fn hold_parts(p: &mut IrPattern, named: &HashSet<VarId>, table: &mut VarTable, holds: &mut Vec<IrStmt>) {
        let mut hold = |var: &mut VarId, ty: &Ty| {
            if !named.contains(var) || !crate::lower::is_heap_ty(ty) { return; }
            let part = table.alloc_fresh("__native_matched_part", ty.clone(), Mutability::Let, None);
            let held = std::mem::replace(var, part);
            let value = IrExpr { kind: IrExprKind::Var { id: part }, ty: ty.clone(), span: None, def_id: None };
            holds.push(IrStmt { kind: IrStmtKind::Bind { var: held, mutability: Mutability::Let, ty: ty.clone(), value }, span: None });
        };
        match p {
            IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => {}
            IrPattern::Bind { var, ty } => hold(var, ty),
            IrPattern::As { var, ty, inner } => {
                hold(var, ty);
                hold_parts(inner, named, table, holds);
            }
            IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => hold_parts(inner, named, table, holds),
            IrPattern::Constructor { args: parts, .. } | IrPattern::Tuple { elements: parts } => {
                for q in parts { hold_parts(q, named, table, holds); }
            }
            IrPattern::RecordPattern { fields, .. } => {
                for q in fields.iter_mut().filter_map(|f| f.pattern.as_mut()) { hold_parts(q, named, table, holds); }
            }
            IrPattern::List { elements, rest } => {
                for q in elements.iter_mut().chain(rest.as_deref_mut()) { hold_parts(q, named, table, holds); }
            }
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
            let Some(root) = viewed_root(subject) else { return };
            for arm in arms.iter_mut().filter(|arm| self.writes.assigned_by(&arm.body).contains(&root.0)) {
                let mut named = Named(HashSet::new());
                named.visit_expr(&arm.body);
                let mut holds = Vec::new();
                hold_parts(&mut arm.pattern, &named.0, self.table, &mut holds);
                if holds.is_empty() { continue; }
                for hold in &holds {
                    let (IrStmtKind::Bind { var, value: part, .. }, Some(guard)) = (&hold.kind, &mut arm.guard) else { continue };
                    *guard = almide_ir::substitute::substitute_var_in_expr(guard, *var, part);
                }
                let body = std::mem::take(&mut arm.body);
                arm.body = IrExpr { ty: body.ty.clone(), span: body.span, def_id: body.def_id,
                    kind: IrExprKind::Block { stmts: holds, expr: Some(Box::new(body)) } };
            }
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
