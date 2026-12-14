impl LowerCtx {
    pub(crate) fn precopy_native_while_condition(&mut self, cond: &IrExpr) {
        if crate::lower::owned_tco_slots() {
            self.precopy_borrowed_reassign_slots(&[IrStmt {
                kind: IrStmtKind::Expr { expr: cond.clone() }, span: cond.span,
            }]);
        }
    }

    pub(crate) fn lower_while_condition(&mut self, cond: &IrExpr) -> Option<ValueId> {
        if !crate::lower::owned_tco_slots() { return self.lower_scalar_value(cond); }
        let mark = self.live_heap_handles.len();
        self.scalar_loop_depth += 1;
        let value = self.lower_scalar_value(cond);
        self.scalar_loop_depth -= 1;
        if value.is_some() { self.drop_arm_locals(mark); }
        value
    }

    pub(crate) fn lower_while(&mut self, cond: &IrExpr, body: &[IrStmt]) -> Result<(), LowerError> {
        if self.try_lower_scalar_while(cond, body) {
            if almide_base::env::flag("ALMIDE_DBG_WHILE") {
                eprintln!("WHILE scalar-loop OK fn={} ({} body stmts)", self.fn_name, body.len());
            }
            return Ok(());
        }
        if almide_base::env::flag("ALMIDE_DBG_WHILE") {
            eprintln!("WHILE scalar-loop DECLINED fn={} ({} body stmts)", self.fn_name, body.len());
        }
        self.wall_break_over_heap_frame(body, "while", self.live_heap_handles.len())?;
        if body_reassigns_heap(body, |v| self.rebinds_as_while_body_local(v)) {
            return Err(LowerError::shaped(
                cond.span,
                WallShape::WhileHeapAccumulator,
                "while body with a heap-accumulator reassignment cannot be faithfully lowered \
                 (the model-one-iteration fallback defers the reassignment, dropping the \
                 accumulation) not in this brick",
            ));
        }
        self.record_elided_calls(cond);
        let mark = self.live_heap_handles.len();
        self.in_frame += 1;
        let outer_locals = self.while_body_locals.replace((self.in_frame, HashSet::new()));
        let lowered = self.lower_while_body(body);
        self.while_body_locals = outer_locals;
        self.in_frame -= 1;
        lowered?;
        self.drop_arm_locals(mark);
        Ok(())
    }

    fn rebinds_as_while_body_local(&self, var: VarId) -> bool {
        self.scalar_loop_depth == 0
            && !self.cell_vars.contains(&var)
            && !crate::native_inout::is_lowering_inout_var(var)
    }

    pub(crate) fn is_while_body_local(&self, var: VarId) -> bool {
        self.rebinds_as_while_body_local(var)
            && matches!(&self.while_body_locals, Some((depth, locals)) if *depth == self.in_frame && locals.contains(&var))
    }

    fn lower_while_body(&mut self, body: &[IrStmt]) -> Result<(), LowerError> {
        for stmt in body {
            self.lower_stmt(stmt)?;
            if let IrStmtKind::Bind { var, .. } = &stmt.kind {
                if let Some((_, locals)) = self.while_body_locals.as_mut() {
                    locals.insert(*var);
                }
            }
        }
        Ok(())
    }

    pub(crate) fn wall_break_over_heap_frame(
        &self,
        body: &[IrStmt],
        what: &str,
        _mark: usize,
    ) -> Result<(), LowerError> {
        if body_breaks_or_continues(body) {
            return Err(LowerError::Unsupported(format!(
                "{what} body with break/continue cannot be faithfully lowered (the model-one-iteration fallback runs the body once with no early-exit branch, losing the break/continue) not in this brick"
            )));
        }
        Ok(())
    }
}
