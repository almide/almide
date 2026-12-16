impl LowerCtx {
    fn materialize_eq_operand(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        if let IrExprKind::Var { id } = &expr.kind {
            let v = if self.is_unmaterialized_global_var(*id) {
                self.value_or_global(*id).ok()?
            } else {
                self.value_for(*id).ok()?
            };
            if crate::lower::strict_values() && self.deferred_opaque_binds.contains(&v) {
                return None;
            }
            use almide_lang::types::constructor::TypeConstructorId as TC;
            if matches!(ty, Ty::Applied(TC::Option | TC::Result, _))
                && self.value_shapes.get(&v).is_none()
            {
                return None;
            }
            return Some(v);
        }
        if matches!(
            &expr.kind,
            IrExprKind::OptionSome { .. }
                | IrExprKind::OptionNone
                | IrExprKind::ResultOk { .. }
                | IrExprKind::ResultErr { .. }
        ) {
            let obj = self.try_lower_option_ctor(expr, ty)?;
            if !self.live_heap_handles.contains(&obj) {
                self.live_heap_handles.push(obj);
            }
            return Some(obj);
        }
        if let IrExprKind::IndexAccess { .. } = &expr.kind {
            if let Some(b) = self.try_lower_heap_field_borrow(expr) {
                return Some(b);
            }
        }
        let obj = self.lower_owned_heap_field(expr)?;
        if self.live_heap_handles.contains(&obj) {
            self.register_owned_heap_eq_drop(obj, ty);
        }
        Some(obj)
    }

    pub(crate) fn register_owned_heap_eq_drop(&mut self, obj: ValueId, ty: &Ty) {
        if let Some(n) = crate::lower::anon_tuple_list_route(ty) {
            self.value_drops.entry(obj).or_default().named_route = Some(n);
        } else if crate::lower::is_list_list_str_ty(ty) {
            self.value_drops.entry(obj).or_default().list_list_str = true;
        } else if crate::lower::is_list_str_str_ty(ty) {
            self.value_drops.entry(obj).or_default().str_str_elems = true;
        } else if crate::lower::is_list_int_str_ty(ty) {
            self.value_drops.entry(obj).or_default().named_route = Some("list_int_str".to_string());
        } else if let Some(n) = self.list_int_variant_drop(ty) {
            self.value_drops.entry(obj).or_default().named_route = Some(n);
        } else if crate::lower::is_lenlist_list_ty(ty) {
            self.value_drops.entry(obj).or_default().named_route = Some("list_lenlist".to_string());
        } else if is_heap_elem_list_ty(ty) {
            self.value_drops.entry(obj).or_default().flat_elems = true;
        }
        if crate::lower::is_value_ty(ty) {
            self.value_handles.insert(obj);
        }
    }

    fn lower_heap_result_if_inner(
        &mut self,
        cond: &IrExpr,
        then: &IrExpr,
        else_: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let cond_v = self.lower_heap_result_cond(cond)?;
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: cond_v, dst: Some(dst) });
        let outer: Vec<ValueId> = self.live_heap_handles.clone();
        let bindings = self.value_of.clone();
        let then_obj = self.lower_heap_result_branch(then, result_ty)?;
        let then_bindings = std::mem::replace(&mut self.value_of, bindings.clone());
        let consumed_by_then: Vec<ValueId> =
            outer.iter().copied().filter(|h| !self.live_heap_handles.contains(h)).collect();
        let else_marker_at = self.ops.len();
        self.ops.push(Op::Else { val: then_obj });
        let live_after_then: Vec<ValueId> = self.live_heap_handles.clone();
        let else_obj = self.lower_heap_result_branch(else_, result_ty)?;
        let consumed_by_else: Vec<ValueId> = live_after_then
            .iter()
            .copied()
            .filter(|h| !self.live_heap_handles.contains(h))
            .collect();
        for h in &consumed_by_then {
            if !consumed_by_else.contains(h) {
                let op = self.drop_op_for(*h);
                self.ops.push(op);
            }
        }
        for h in &consumed_by_else {
            if !consumed_by_then.contains(h) {
                let op = self.drop_op_for(*h);
                self.ops.insert(else_marker_at, op);
            }
        }
        if then_obj.is_none() && else_obj.is_none() { return None; }
        self.ops.push(Op::EndIf { val: else_obj });
        self.join_arm_bindings(bindings, &then_bindings);
        Some(dst)
    }

    fn join_arm_bindings(
        &mut self,
        before: std::collections::HashMap<VarId, ValueId>,
        then_bindings: &std::collections::HashMap<VarId, ValueId>,
    ) {
        let else_bindings = std::mem::replace(&mut self.value_of, before);
        self.value_of.retain(|var, v| {
            then_bindings.get(var) == Some(v) && else_bindings.get(var) == Some(v)
        });
    }
}
