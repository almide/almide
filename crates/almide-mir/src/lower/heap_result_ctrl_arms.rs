impl LowerCtx {
    fn lower_heap_result_arm_ctrl(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::IndexAccess { .. } if crate::lower::owned_tco_slots() => {
                let mark = self.live_heap_handles.len();
                let obj = self.lower_owned_heap_field(arm)?;
                self.ops.push(Op::Consume { v: obj });
                self.live_heap_handles.retain(|v| *v != obj);
                self.drop_arm_locals(mark);
                Some(obj)
            }
            IrExprKind::Lambda { params, body, .. } if matches!(result_ty, Ty::Fn { .. }) => {
                let mark = self.live_heap_handles.len();
                let obj = self.lift_lambda(params, body, result_ty)?;
                self.ops.push(Op::Consume { v: obj });
                self.live_heap_handles.retain(|v| *v != obj);
                self.drop_arm_locals(mark);
                Some(obj)
            }
            IrExprKind::Match { subject, arms }
                if self.is_variant_shaped_match_subject(&subject.ty) =>
            {
                self.lower_variant_subject_match_arm(subject, arms, result_ty)
            }
            IrExprKind::If { .. } => None,
            IrExprKind::List { elements }
                if Self::is_heap_elem_list_literal_result(result_ty) =>
            {
                self.lower_heap_elem_list_literal_arm(arm, elements)
            }
            IrExprKind::Block { stmts, expr } => {
                self.lower_block_stmts_then_tail_arm(stmts, expr, result_ty)
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                self.lower_named_call_or_variant_ctor_arm(arm, name, args, result_ty)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                self.lower_pure_module_call_arm(module, func, args, result_ty)
            }
            IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. }
                if is_heap_ty(&arm.ty) && self.closure_value_of(callee).is_some() =>
            {
                self.lower_known_funcref_call_arm(callee, args, result_ty)
            }
            IrExprKind::Match { subject, arms } => {
                self.lower_desugarable_match_arm(subject, arms, result_ty)
            }
            IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. }
                if is_heap_ty(&arm.ty) && matches!(callee.kind, IrExprKind::Member { .. }) =>
            {
                self.lower_closure_field_call_arm(arm, callee, args, result_ty)
            }
            IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. }
                if is_heap_ty(&arm.ty) =>
            {
                self.lower_inline_lambda_call_arm(callee, args, result_ty)
            }
            _ => self.lower_borrowed_projection_or_scalar_ok_arm(arm, result_ty),
        }
    }

    fn lower_borrowed_projection_or_scalar_ok_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::Member { object, field }
                if self.is_projectable_borrowed_container(object) =>
            {
                self.lower_borrowed_field_projection_arm(object, field)
            }
            IrExprKind::TupleIndex { object, index }
                if self.is_projectable_borrowed_container(object) =>
            {
                self.lower_borrowed_tuple_projection_arm(object, *index)
            }
            _ if Self::is_scalar_ok_payload_of_result(&arm.ty, result_ty) => {
                self.lower_scalar_result_ok_wrap_arm(arm, result_ty)
            }
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. }
                if is_heap_ty(&arm.ty) && matches!(object.kind, IrExprKind::Call { .. }) =>
            {
                self.lower_fresh_container_projection_arm(arm, object, result_ty)
            }
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                if is_heap_ty(&arm.ty) && arm.ty == *result_ty =>
            {
                self.speculate(|this| this.lower_bound_value_arm(arm))
            }
            _ => None,
        }
    }

    fn lower_bound_value_arm(&mut self, arm: &IrExpr) -> Option<ValueId> {
        let tmp = self.fresh_synth_var();
        let bind = IrStmt {
            kind: IrStmtKind::Bind { var: tmp, mutability: almide_ir::Mutability::Let, ty: arm.ty.clone(), value: arm.clone() },
            span: arm.span,
        };
        let var = IrExpr { kind: IrExprKind::Var { id: tmp }, ty: arm.ty.clone(), span: arm.span, def_id: None };
        self.lower_block_stmts_then_tail_arm(&[bind], &Some(Box::new(var)), &arm.ty)
    }

    fn lower_fresh_container_projection_arm(
        &mut self,
        arm: &IrExpr,
        object: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let tmp = self.fresh_synth_var();
        let bind = IrStmt {
            kind: IrStmtKind::Bind {
                var: tmp,
                mutability: almide_ir::Mutability::Let,
                ty: object.ty.clone(),
                value: object.clone(),
            },
            span: object.span,
        };
        let var = IrExpr { kind: IrExprKind::Var { id: tmp }, ty: object.ty.clone(), span: object.span, def_id: None };
        let mut projected = arm.clone();
        match &mut projected.kind {
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => **object = var,
            _ => return None,
        }
        self.lower_block_stmts_then_tail_arm(&[bind], &Some(Box::new(projected)), result_ty)
    }

    fn is_variant_shaped_match_subject(&self, ty: &Ty) -> bool {
        crate::lower::is_variant_ty(ty) || self.custom_variant_type_name(ty).is_some()
    }

    fn lower_variant_subject_match_arm(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_variant_value_match(subject, arms, result_ty)
            .or_else(|| self.try_lower_result_match_value(subject, arms, result_ty))
            .or_else(|| self.try_lower_option_match_value(subject, arms, result_ty))
            .or_else(|| self.try_lower_custom_variant_match(subject, arms, result_ty))?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn is_heap_elem_list_literal_result(result_ty: &Ty) -> bool {
        matches!(result_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 && crate::lower::is_heap_ty(&a[0]))
    }

    fn lower_heap_elem_list_literal_arm(
        &mut self,
        arm: &IrExpr,
        elements: &[IrExpr],
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = if elements.is_empty() {
            let len = self.fresh_value();
            self.ops.push(crate::Op::ConstInt { dst: len, value: 0 });
            let dst = self.fresh_value();
            self.ops.push(crate::Op::Alloc {
                dst,
                repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                init: crate::Init::DynList { len },
            });
            dst
        } else {
            self.try_lower_record_list_literal(arm)?
        };
        self.ops.push(crate::Op::Consume { v: obj });
        self.live_heap_handles.retain(|x| *x != obj);
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_closure_field_call_arm(
        &mut self,
        arm: &IrExpr,
        callee: &IrExpr,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let f = self.fresh_synth_var();
        let bind = IrStmt {
            kind: IrStmtKind::Bind {
                var: f, mutability: almide_ir::Mutability::Let,
                ty: callee.ty.clone(), value: callee.clone(),
            },
            span: callee.span,
        };
        let read = IrExpr { kind: IrExprKind::Var { id: f }, ty: callee.ty.clone(), span: callee.span, def_id: None };
        let call = IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Computed { callee: Box::new(read) },
                args: args.to_vec(), type_args: Vec::new(),
            },
            ..arm.clone()
        };
        self.lower_block_stmts_then_tail_arm(&[bind], &Some(Box::new(call)), result_ty)
    }

    fn lower_block_stmts_then_tail_arm(
        &mut self,
        stmts: &[IrStmt],
        expr: &Option<Box<IrExpr>>,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let tail = expr.as_deref()?;
        let arm_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        let mut ok = true;
        for stmt in stmts {
            if let Err(e) = self.lower_stmt(stmt) {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!("[heap-if-arm] Block stmt declined: {e:?}")
                });
                ok = false;
                break;
            }
        }
        let obj = if ok {
            self.lower_heap_result_arm(tail, result_ty)
        } else {
            None
        };
        self.drop_arm_locals(arm_mark);
        self.in_frame -= 1;
        obj
    }

    fn lower_named_call_or_variant_ctor_arm(
        &mut self,
        arm: &IrExpr,
        name: &almide_lang::intern::Sym,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let _ = name;
        if self.variant_layouts.is_ctor_for(name.as_str(), &arm.ty) {
            let arm_mark = self.live_heap_handles.len();
            let obj = self.try_lower_variant_ctor(arm)?;
            self.live_heap_handles.retain(|x| *x != obj);
            self.ops.push(Op::Consume { v: obj });
            self.drop_arm_locals(arm_mark);
            return Some(obj);
        }
        let repr = repr_of(result_ty).ok()?;
        let arm_mark = self.live_heap_handles.len();
        let lowered = self.lower_call_args(args).ok()?;
        let obj = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(obj),
            name: name.as_str().to_string(),
            args: lowered,
            result: Some(repr),
        });
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_pure_module_call_arm(
        &mut self,
        module: &almide_lang::intern::Sym,
        func: &almide_lang::intern::Sym,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self
            .lower_pure_module_value_call(module.as_str(), func.as_str(), args, result_ty)
            .inspect_err(|e| crate::trace::trace("ALMIDE_DBG_ELEM", ||
                format!("[heap-if-arm] {module}.{func} declined: {e:?}")))
            .ok()?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_known_funcref_call_arm(
        &mut self,
        callee: &IrExpr,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let blk = self.closure_value_of(callee)?;
        let lowered = self.lower_call_args(args).ok()?;
        let obj = self.fresh_value();
        let repr = repr_of(result_ty).ok()?;
        self.emit_closure_call(blk, Some(obj), lowered, Some(repr));
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_desugarable_match_arm(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        if is_variant_ty(&subject.ty) {
            if let Some(dst) =
                self.try_lower_variant_value_match(subject, arms, result_ty)
            {
                self.drop_arm_locals(arm_mark);
                return Some(dst);
            }
        }
        if let Some(dst) = self.try_lower_list_match_value(subject, arms, result_ty) {
            self.drop_arm_locals(arm_mark);
            return Some(dst);
        }
        if let IrExprKind::Tuple { elements } = &subject.kind {
            if let Some(dst) = self.try_lower_tuple_refinement_rows(elements, arms, result_ty) {
                self.drop_arm_locals(arm_mark);
                return Some(dst);
            }
        }
        if let Some(if_expr) = self.desugar_match_to_if(subject, arms, result_ty) {
            if let IrExprKind::If { cond, then, else_ } = &if_expr.kind {
                if let Some(dst) =
                    self.lower_heap_result_if_inner(cond, then, else_, result_ty)
                {
                    self.drop_arm_locals(arm_mark);
                    return Some(dst);
                }
            }
        }
        None
    }

    fn lower_inline_lambda_call_arm(
        &mut self,
        callee: &IrExpr,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_inline_direct_lambda_call_heap(callee, args, result_ty)?;
        self.live_heap_handles.retain(|h| *h != obj);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn is_projectable_borrowed_container(&self, object: &IrExpr) -> bool {
        self.is_borrowed_param_container(object) || self.is_materialized_local_container(object)
    }

    fn lower_borrowed_field_projection_arm(
        &mut self,
        object: &IrExpr,
        field: &almide_lang::intern::Sym,
    ) -> Option<ValueId> {
        let offset = self.aggregate_field_offset_any(&object.ty, field.as_str())?;
        let arm_mark = self.live_heap_handles.len();
        let h = self.resolve_aggregate_container_handle(object)?;
        let owned = self.dup_borrowed_slot(h, offset);
        self.ops.push(Op::Consume { v: owned });
        self.live_heap_handles.retain(|x| *x != owned);
        self.drop_arm_locals(arm_mark);
        Some(owned)
    }

    fn lower_borrowed_tuple_projection_arm(
        &mut self,
        object: &IrExpr,
        index: usize,
    ) -> Option<ValueId> {
        let offset = self.aggregate_index_offset_any(&object.ty, index)?;
        let arm_mark = self.live_heap_handles.len();
        let h = self.resolve_aggregate_container_handle(object)?;
        let owned = self.dup_borrowed_slot(h, offset);
        self.ops.push(Op::Consume { v: owned });
        self.live_heap_handles.retain(|x| *x != owned);
        self.drop_arm_locals(arm_mark);
        Some(owned)
    }

    fn is_scalar_ok_payload_of_result(arm_ty: &Ty, result_ty: &Ty) -> bool {
        !is_heap_ty(arm_ty)
            && matches!(result_ty,
                Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                    if a.len() == 2 && a[0] == *arm_ty && matches!(a[1], Ty::String))
    }

    fn lower_scalar_result_ok_wrap_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let payload = self.lower_scalar_value(arm)?;
        let repr = repr_of(result_ty).ok()?;
        let obj = self.materialize_result_ok(payload, repr);
        self.ops.push(Op::Consume { v: obj });
        Some(obj)
    }
}
