impl LowerCtx {
    pub(crate) fn resolve_aggregate_container_handle(&mut self, container: &IrExpr) -> Option<ValueId> {
        use crate::PrimKind;
        let block = self.resolve_aggregate_container_block(container)?;
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![block] });
        Some(h)
    }

    pub(crate) fn resolve_aggregate_container_block(&mut self, container: &IrExpr) -> Option<ValueId> {
        let block = match &container.kind {
            IrExprKind::Var { id } if is_heap_ty(&container.ty) => self.value_or_global(*id).ok()?,
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                if is_heap_ty(&container.ty) =>
            {
                self.try_lower_heap_field_borrow(container)?
            }
            IrExprKind::IndexAccess { .. } if is_heap_ty(&container.ty) => {
                self.try_lower_heap_field_borrow(container)?
            }
            IrExprKind::Call { .. } | IrExprKind::Record { .. } if is_heap_ty(&container.ty) => {
                let tmp = self.fresh_synth_var();
                self.lower_bind(tmp, &container.ty, container).ok()?;
                self.value_for(tmp).ok()?
            }
            IrExprKind::UnwrapOr { .. } | IrExprKind::If { .. }
            | IrExprKind::Match { .. } | IrExprKind::Block { .. }
                if crate::lower::owned_tco_slots() && is_heap_ty(&container.ty) => {
                let tmp = self.fresh_synth_var();
                self.lower_bind(tmp, &container.ty, container).ok()?;
                self.value_for(tmp).ok()?
            }
            _ => return None,
        };
        Some(block)
    }

}
