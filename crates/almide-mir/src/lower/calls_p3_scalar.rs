impl LowerCtx {
    pub(crate) fn lower_scalar_value(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        match self.lower_scalar_value_inner(expr) {
            Some(v) => Some(v),
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                None
            }
        }
    }

    fn lower_scalar_operand(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let ops_mark = self.ops.len();
        let frame = self.live_heap_handles.len();
        match self.lower_scalar_value_inner(expr) {
            Some(v) => {
                let kept = self.frame_handles_of_outer_assigns(expr, frame);
                if !kept.is_empty() {
                    let tail = self.live_heap_handles.split_off(frame.min(self.live_heap_handles.len()));
                    self.live_heap_handles.extend(tail.into_iter().filter(|h| !kept.contains(h)));
                }
                self.drop_arm_locals(frame);
                self.live_heap_handles.extend(kept);
                Some(v)
            }
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(frame);
                None
            }
        }
    }

    fn frame_handles_of_outer_assigns(&self, expr: &IrExpr, frame: usize) -> Vec<ValueId> {
        let IrExprKind::Block { stmts, .. } = &expr.kind else { return Vec::new() };
        let declared: Vec<almide_ir::VarId> = stmts
            .iter()
            .filter_map(|s| match &s.kind {
                IrStmtKind::Bind { var, .. } => Some(*var),
                _ => None,
            })
            .collect();
        let frame_handles = &self.live_heap_handles[frame.min(self.live_heap_handles.len())..];
        let mut kept = Vec::new();
        for s in stmts {
            let IrStmtKind::Assign { var, .. } = &s.kind else { continue };
            if declared.contains(var) {
                continue;
            }
            if let Some(&h) = self.value_of.get(var) {
                if frame_handles.contains(&h) && !kept.contains(&h) {
                    kept.push(h);
                }
            }
        }
        kept
    }
}
