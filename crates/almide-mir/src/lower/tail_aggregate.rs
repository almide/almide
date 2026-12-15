impl LowerCtx {
    pub(crate) fn try_lower_heap_field_borrow(&mut self, expr: &IrExpr) -> Option<ValueId> {
        use crate::PrimKind;
        if !is_heap_ty(&expr.ty) {
            return None;
        }
        if let IrExprKind::IndexAccess { .. } = &expr.kind {
            return self.try_lower_heap_list_elem_borrow(expr);
        }
        let (container, offset) = match &expr.kind {
            IrExprKind::Member { object, field } => {
                (object, self.aggregate_field_offset_any(&object.ty, field.as_str())?)
            }
            IrExprKind::TupleIndex { object, index } => {
                (object, self.aggregate_index_offset_any(&object.ty, *index)?)
            }
            _ => return None,
        };
        let h = match &container.kind {
            IrExprKind::Var { id } if is_heap_ty(&container.ty) => {
                let src = self.value_or_global(*id).ok()?;
                let slot = crate::native_inout::is_lowering_inout_var(*id);
                if !slot && !self.materialized_aggregates.contains(&src) && !self.param_values.contains(&src) {
                    return None;
                }
                let h = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![src] });
                h
            }
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::IndexAccess { .. }
                if is_heap_ty(&container.ty) =>
            {
                let inner = self.try_lower_heap_field_borrow(container)?;
                let h = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![inner] });
                h
            }
            IrExprKind::Record { .. } | IrExprKind::Call { .. }
            | IrExprKind::UnwrapOr { .. } | IrExprKind::If { .. }
            | IrExprKind::Match { .. } | IrExprKind::Block { .. }
                if is_heap_ty(&container.ty) && (matches!(container.kind, IrExprKind::Record { .. })
                    || crate::lower::owned_tco_slots()) => {
                let tmp = self.fresh_synth_var();
                self.lower_bind(tmp, &container.ty, container).ok()?;
                let src = self.value_for(tmp).ok()?;
                if !self.materialized_aggregates.contains(&src) {
                    return None;
                }
                let h = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![src] });
                h
            }
            _ => return None,
        };
        let off = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: off, value: offset as i64 });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off });
        let dst = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(dst), args: vec![addr] });
        self.param_values.insert(dst);
        Some(dst)
    }

    pub(crate) fn heap_field_container_tracked(&self, container: &IrExpr) -> bool {
        match &container.kind {
            IrExprKind::Var { id } if is_heap_ty(&container.ty) => self
                .value_for(*id)
                .map(|src| {
                    self.materialized_aggregates.contains(&src) || self.param_values.contains(&src)
                })
                .unwrap_or(false),
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. }
                if is_heap_ty(&container.ty) =>
            {
                self.heap_field_container_tracked(object)
            }
            IrExprKind::Call { .. } | IrExprKind::UnwrapOr { .. } | IrExprKind::If { .. }
            | IrExprKind::Match { .. } | IrExprKind::Block { .. }
                if is_heap_ty(&container.ty) && crate::lower::owned_tco_slots() => true,
            _ => false,
        }
    }

}
