impl LowerCtx {
    pub(crate) fn rebind_loop_slot(
        &mut self,
        var: VarId,
        slot_local: ValueId,
        new: ValueId,
    ) -> Result<bool, LowerError> {
        if self.live_heap_handles.contains(&slot_local) || !self.borrowed_slot(slot_local) {
            let drop_op = self.drop_op_for(slot_local);
            self.ops.push(drop_op);
            self.ops.push(Op::SetLocal { local: slot_local, src: new });
            return Ok(true);
        }
        if self.defined_in_current_loop(slot_local) {
            self.value_of.insert(var, new);
            if !self.live_heap_handles.contains(&new) {
                self.live_heap_handles.push(new);
            }
            return Ok(false);
        }
        Err(LowerError::Unsupported(
            "heap rebind in a loop of a slot the frame does not own (a borrowed param or \
             payload not copied before the loop)"
                .into(),
        ))
    }

    fn borrowed_slot(&self, v: ValueId) -> bool {
        if self.param_values.contains(&v) {
            return true;
        }
        self.ops.iter().rev().any(|op| {
            matches!(op, Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(d), .. } if *d == v)
        })
    }

    fn defined_in_current_loop(&self, v: ValueId) -> bool {
        let mut depth = 0usize;
        for op in self.ops.iter().rev() {
            match op {
                Op::LoopEnd => depth += 1,
                Op::LoopStart if depth == 0 => return false,
                Op::LoopStart => depth -= 1,
                _ => {
                    if crate::mir_ops::defined_value(op) == Some(v) {
                        return true;
                    }
                }
            }
        }
        false
    }
}

pub(crate) fn inplace_rebind_target(e: &IrExpr) -> Option<VarId> {
    match rewrite_inplace_mutation(e)?.kind {
        IrStmtKind::Assign { var, .. } => Some(var),
        _ => None,
    }
}

pub(crate) fn collect_heap_reassign_vars(stmts: &[IrStmt], out: &mut Vec<VarId>) {
    collect_heap_reassign_vars_from(stmts, None, out);
}

pub(crate) fn collect_heap_reassign_vars_in_expr(e: &IrExpr, out: &mut Vec<VarId>) {
    collect_heap_reassign_vars_from(&[], Some(e), out);
}

fn collect_heap_reassign_vars_from(stmts: &[IrStmt], tail: Option<&IrExpr>, out: &mut Vec<VarId>) {
    use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
    struct Scan<'a> {
        out: &'a mut Vec<VarId>,
    }
    impl Scan<'_> {
        fn push(&mut self, v: VarId) {
            if !self.out.contains(&v) {
                self.out.push(v);
            }
        }
        fn push_receiver(&mut self, recv: &IrExpr) {
            match &recv.kind {
                IrExprKind::Var { id } => self.push(*id),
                IrExprKind::Member { object, .. } => {
                    if let IrExprKind::Var { id } = &object.kind {
                        self.push(*id);
                    }
                }
                _ => {}
            }
        }
    }
    impl IrVisitor for Scan<'_> {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            match &stmt.kind {
                IrStmtKind::Assign { var, value } => {
                    if is_heap_ty(&value.ty) {
                        self.push(*var);
                    }
                }
                IrStmtKind::FieldAssign { target, value, .. } => {
                    if is_heap_ty(&value.ty) {
                        self.push(*target);
                    }
                }
                IrStmtKind::MapInsert { target, .. } => {
                    self.push(*target);
                }
                _ => {}
            }
            walk_stmt(self, stmt);
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                    if func.as_str() == "push"
                        && matches!(module.as_str(), "list" | "string" | "bytes")
                        && !args.is_empty() =>
                {
                    self.push_receiver(&args[0]);
                    walk_expr(self, e);
                }
                IrExprKind::Call { target: CallTarget::Module { .. }, .. } => {
                    match rewrite_inplace_mutation(e).map(|s| s.kind) {
                        Some(IrStmtKind::Assign { var, .. }) => self.push(var),
                        Some(IrStmtKind::FieldAssign { target, .. }) => self.push(target),
                        _ => {}
                    }
                    walk_expr(self, e);
                }
                IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                    for (k, a) in args.iter().enumerate() {
                        if crate::native_inout::is_inout_position(name.as_str(), k) {
                            self.push_receiver(a);
                        }
                    }
                    walk_expr(self, e);
                }
                IrExprKind::ForIn { .. } | IrExprKind::While { .. } => {}
                _ => walk_expr(self, e),
            }
        }
    }
    let mut s = Scan { out };
    for stmt in stmts {
        s.visit_stmt(stmt);
    }
    if let Some(e) = tail {
        s.visit_expr(e);
    }
}
