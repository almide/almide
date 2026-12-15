fn is_scalar_result_err_target(expr_ty: &Ty, ty: &Ty) -> bool {
    !is_heap_ty(expr_ty)
        && matches!(ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                if a.len() == 2 && !is_heap_ty(&a[0]) && !is_heap_ty(&a[1]))
}

impl LowerCtx {
    fn is_heap_err_variant_ctor_target(&self, value: &IrExpr, ty: &Ty) -> bool {
        if let IrExprKind::ResultErr { expr } = &value.kind {
            is_heap_ty(&expr.ty)
                && !matches!(&expr.kind, IrExprKind::Var { .. })
                && self.is_heap_ok_variant_err_result(ty)
        } else {
            false
        }
    }

    fn try_lower_result_small_arms(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        match &value.kind {
            IrExprKind::ResultOk { expr } if !is_heap_ty(&expr.ty) => {
                self.try_lower_result_ok_scalar(expr, ty)
            }
            IrExprKind::ResultErr { expr } if is_scalar_result_err_target(&expr.ty, ty) => {
                self.try_lower_result_err_scalar(expr, ty)
            }
            IrExprKind::ResultErr { .. } if self.is_scalar_ok_variant_err_result(ty) => {
                self.try_lower_result_err_variant_ctor(value, ty)
            }
            _ if self.is_heap_err_variant_ctor_target(value, ty) => {
                self.try_lower_result_err_variant_ctor_heap_ok(value, ty)
            }
            _ => None,
        }
    }

    fn try_lower_result_ok_scalar(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let payload = self.lower_scalar_value(expr)?;
        let repr = repr_of(ty).ok()?;
        let dst = self.materialize_result_ok(payload, repr);
        self.value_shapes.insert(dst, crate::lower::VariantShape::ResultScalar);
        Some(dst)
    }

    fn try_lower_result_err_scalar(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let payload = self.lower_scalar_value(expr)?;
        let repr = repr_of(ty).ok()?;
        let dst = self.materialize_result_err_scalar(payload, repr);
        self.value_shapes.insert(dst, crate::lower::VariantShape::ResultScalar);
        Some(dst)
    }

    fn try_lower_result_err_heap_ok_result(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        match &value.kind {
            IrExprKind::ResultErr { expr }
                if is_heap_ty(&expr.ty) && Self::is_heap_ok_result(ty) =>
            {
                self.result_err_heap_ok_result_body(expr, ty)
            }
            _ => None,
        }
    }

    fn result_err_heap_ok_result_body(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        if matches!(&expr.kind, IrExprKind::List { .. })
            && matches!(&expr.ty,
                        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, i)
                            if i.len() == 1 && matches!(i[0], Ty::String))
        {
            let obj = self.try_lower_str_list_literal(expr)?;
            let dst = self.materialize_result_str(obj, repr, true, false);
            self.value_drops.get_mut(&dst).map(|d| d.flat_elems = false);
            self.value_drops.entry(dst).or_default().list_list_str = true;
            return Some(dst);
        }
        let piece = self.lower_heap_err_common_piece(expr)?;
        Some(self.materialize_result_str(piece, repr, true, false))
    }

    fn try_lower_result_err_heap_fallback(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        match &value.kind {
            IrExprKind::ResultErr { expr } if is_heap_ty(&expr.ty) => {
                let repr = repr_of(ty).ok()?;
                let piece = self.result_err_heap_fallback_piece(expr)?;
                Some(self.materialize_result_err_str(piece, repr))
            }
            _ => None,
        }
    }

    fn result_err_heap_fallback_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        self.lower_heap_err_common_piece(expr)
    }

    fn lower_heap_err_common_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::Var { id }
                if self
                    .value_for(*id)
                    .map(|v| self.live_heap_handles.contains(&v))
                    .unwrap_or(false) =>
            {
                let src = self.value_for(*id).ok()?;
                let dup = self.fresh_value();
                self.ops.push(Op::Dup { dst: dup, src });
                Some(dup)
            }
            IrExprKind::Var { id }
                if self
                    .value_for(*id)
                    .map(|v| self.param_values.contains(&v))
                    .unwrap_or(false) =>
            {
                let src = self.value_for(*id).ok()?;
                let dup = self.fresh_value();
                self.ops.push(Op::Dup { dst: dup, src });
                Some(dup)
            }
            IrExprKind::LitStr { value } => {
                let pr = repr_of(&expr.ty).ok()?;
                let p = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: p,
                    repr: pr,
                    init: Init::Str(value.clone()),
                });
                Some(p)
            }
            IrExprKind::Call {
                target: CallTarget::Named { name },
                args,
                ..
            } => {
                let lowered = self.lower_call_args(args).ok()?;
                let pr = repr_of(&expr.ty).ok()?;
                let p = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(p),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(pr),
                });
                Some(p)
            }
            IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                ..
            } => {
                let mark = self.live_heap_handles.len();
                let obj = self.try_lower_concat_str(expr)?;
                self.drop_arm_locals(mark);
                Some(obj)
            }
            IrExprKind::StringInterp { parts } if matches!(expr.ty, Ty::String) => {
                let mark = self.live_heap_handles.len();
                let obj = self.try_lower_string_interp(parts)?;
                self.drop_arm_locals(mark);
                Some(obj)
            }
            IrExprKind::Call {
                target: CallTarget::Module { .. },
                ..
            } if matches!(expr.ty, Ty::String) => {
                let p = self.lower_owned_heap_field(expr)?;
                self.live_heap_handles.retain(|h| *h != p);
                Some(p)
            }
            IrExprKind::If { .. } | IrExprKind::Match { .. } if matches!(expr.ty, Ty::String) => {
                let p = self.lower_owned_heap_field(expr)?;
                self.live_heap_handles.retain(|h| *h != p);
                Some(p)
            }
            _ => None,
        }
    }
}
