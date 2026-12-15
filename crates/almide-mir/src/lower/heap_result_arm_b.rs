impl LowerCtx {
    fn lower_heap_result_arm_result(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if crate::lower::is_value_result_ty(result_ty) =>
            {
                self.lower_value_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if crate::lower::is_str_int_result_ty(result_ty) =>
            {
                self.lower_str_int_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if self.is_rec_int_result_ty(result_ty) =>
            {
                self.lower_rec_int_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if self.variant_pair_result_drop_fn(result_ty).is_some() =>
            {
                self.lower_variant_pair_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if crate::lower::is_value_int_result_ty(result_ty) =>
            {
                self.lower_value_int_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if crate::lower::is_list_str_int_result_ty(result_ty) =>
            {
                self.lower_list_str_int_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if crate::lower::is_list_value_int_result_ty(result_ty) =>
            {
                self.lower_list_value_int_result_ctor_arm(arm, result_ty)
            }
            _ => self.lower_heap_result_record_variant_option_arm(arm, result_ty),
        }
    }

    fn lower_value_result_ctor_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_value_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_str_int_result_ctor_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_str_int_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_rec_int_result_ctor_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_rec_int_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_variant_pair_result_ctor_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_variant_pair_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_value_int_result_ctor_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_value_int_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_list_str_int_result_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_list_str_int_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_list_value_int_result_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_list_value_int_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_heap_result_record_variant_option_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if self.is_record_result_ty(result_ty) =>
            {
                self.lower_record_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultErr { .. } if self.is_scalar_ok_variant_err_result(result_ty) => {
                self.lower_scalar_ok_variant_err_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultErr { .. } if self.is_scalar_ok_rec_err_result(result_ty) => {
                self.lower_scalar_ok_rec_err_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if self.is_custom_variant_ok_payload_ty(result_ty) =>
            {
                self.lower_custom_variant_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if self.is_option_record_result_ty(result_ty) =>
            {
                self.lower_option_record_result_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
                if self.is_option_scalar_str_result_ty(result_ty) =>
            {
                self.lower_option_scalar_str_result_ctor_arm(arm, result_ty)
            }
            _ => self.lower_heap_result_str_payload_arm(arm, result_ty),
        }
    }

    fn lower_record_result_ctor_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_record_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_scalar_ok_variant_err_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_err_variant_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_scalar_ok_rec_err_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_err_record_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn is_custom_variant_ok_payload_ty(&self, result_ty: &Ty) -> bool {
        self.custom_variant_type_name(match result_ty {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                if a.len() == 2 && matches!(a[1], Ty::String) =>
            {
                &a[0]
            }
            _ => result_ty,
        })
        .is_some()
    }

    fn lower_custom_variant_result_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_variant_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_option_record_result_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_option_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_option_scalar_str_result_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_option_scalar_str_ctor(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_heap_result_str_payload_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::ResultOk { expr }
                if Self::is_heap_payload_of_heap_ok_result(&expr.ty, result_ty) =>
            {
                self.lower_heap_ok_str_wrap_arm(expr, result_ty)
            }
            IrExprKind::ResultErr { expr }
                if self.is_heap_err_variant_ctor_payload(expr, result_ty) =>
            {
                self.lower_heap_ok_variant_err_ctor_arm(arm, result_ty)
            }
            IrExprKind::ResultErr { expr }
                if Self::is_heap_payload_of_heap_ok_result(&expr.ty, result_ty) =>
            {
                self.lower_heap_err_str_wrap_arm(expr, result_ty)
            }
            IrExprKind::ResultOk { expr } if !is_heap_ty(&expr.ty) => {
                self.lower_scalar_or_unit_ok_wrap_arm(expr, result_ty)
            }
            IrExprKind::ResultErr { expr } if is_heap_ty(&expr.ty) => {
                self.lower_err_message_opt_str_wrap_arm(expr, result_ty)
            }
            IrExprKind::ResultErr { expr } if Self::is_scalar_scalar_result(result_ty) => {
                self.lower_scalar_err_wrap_arm(expr, result_ty)
            }
            _ => None,
        }
    }

    fn is_scalar_scalar_result(result_ty: &Ty) -> bool {
        matches!(result_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                if a.len() == 2 && !is_heap_ty(&a[0]) && !is_heap_ty(&a[1])
                    && a[0] != Ty::Unit && a[1] != Ty::Unit)
    }

    fn lower_scalar_err_wrap_arm(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let payload = self.lower_scalar_value(expr)?;
        let repr = repr_of(result_ty).ok()?;
        let obj = self.materialize_result_err_scalar(payload, repr);
        self.value_shapes.insert(obj, crate::lower::VariantShape::ResultScalar);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn is_heap_payload_of_heap_ok_result(payload_ty: &Ty, result_ty: &Ty) -> bool {
        is_heap_ty(payload_ty) && Self::is_heap_ok_result(result_ty)
    }

    fn is_heap_err_variant_ctor_payload(&self, expr: &IrExpr, result_ty: &Ty) -> bool {
        is_heap_ty(&expr.ty)
            && !matches!(&expr.kind, IrExprKind::Var { .. })
            && self.is_heap_ok_variant_err_result(result_ty)
    }

    fn lower_heap_ok_str_wrap_arm(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let piece = self.lower_result_str_piece(expr)?;
        let obj = self.materialize_result_str(piece, repr, false, false);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_heap_ok_variant_err_ctor_arm(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let obj = self.try_lower_result_err_variant_ctor_heap_ok(arm, result_ty)?;
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_heap_err_str_wrap_arm(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let piece = self.lower_result_str_piece(expr)?;
        let obj = self.materialize_result_str(piece, repr, true, false);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_scalar_or_unit_ok_wrap_arm(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let payload = if matches!(&expr.kind, IrExprKind::Unit)
            || (crate::lower::owned_tco_slots() && expr.ty == Ty::Unit
                && matches!(expr.kind, IrExprKind::Var { .. })) {
            let z = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: z, value: 0 });
            z
        } else if expr.ty == Ty::Unit {
            let ops_mark = self.ops.len();
            if self.lower_stmt_expr(expr).is_err() {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(arm_mark);
                return None;
            }
            let z = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: z, value: 0 });
            z
        } else {
            self.lower_scalar_value(expr)?
        };
        let repr = repr_of(result_ty).ok()?;
        let obj = self.materialize_result_ok(payload, repr);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_err_message_opt_str_wrap_arm(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let repr = repr_of(result_ty).ok()?;
        let arm_mark = self.live_heap_handles.len();
        let piece = self.lower_result_err_message_piece(expr)?;
        let obj = self.materialize_result_err_str(piece, repr);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn lower_result_err_message_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let piece = match &expr.kind {
            IrExprKind::Var { id } => {
                let src = self.value_for(*id).ok()?;
                if self.param_values.contains(&src) {
                    let p = self.fresh_value();
                    self.ops.push(Op::Dup { dst: p, src });
                    p
                } else {
                    src
                }
            }
            IrExprKind::LitStr { value } => {
                let pr = repr_of(&expr.ty).ok()?;
                let p = self.fresh_value();
                self.ops.push(Op::Alloc { dst: p, repr: pr, init: Init::Str(value.clone()) });
                p
            }
            IrExprKind::StringInterp { parts } => self.try_lower_string_interp(parts)?,
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. } => {
                self.try_lower_concat_str(expr)?
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let lowered = self.lower_call_args(args).ok()?;
                let pr = repr_of(&expr.ty).ok()?;
                let p = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(p),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(pr),
                });
                p
            }
            _ => return None,
        };
        Some(piece)
    }

}
