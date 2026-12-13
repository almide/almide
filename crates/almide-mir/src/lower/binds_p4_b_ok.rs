impl LowerCtx {
    fn try_lower_result_ok_heap(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        match &value.kind {
            IrExprKind::ResultOk { expr }
                if is_heap_ty(&expr.ty) && Self::is_heap_ok_result(ty) =>
            {
                let repr = repr_of(ty).ok()?;
                let piece = self.result_ok_heap_piece(expr)?;
                let dst = self.materialize_result_str(piece, repr, false, false);
                self.seed_variant_param(dst, ty);
                Some(dst)
            }
            _ => None,
        }
    }

    pub(crate) fn try_lower_result_ok_variant_ctor(
        &mut self,
        value: &IrExpr,
        ty: &Ty,
    ) -> Option<ValueId> {
        let IrExprKind::ResultOk { expr } = &value.kind else {
            return None;
        };
        if !Self::is_heap_ok_result(ty) {
            return None;
        }
        let ctor_name = match &expr.kind {
            IrExprKind::Record { name: Some(n), .. } => n.as_str().to_string(),
            IrExprKind::Call { target: CallTarget::Named { name }, .. } => name.as_str().to_string(),
            _ => return None,
        };
        let type_name = self.variant_layouts.lookup_ctor_for(&ctor_name, &expr.ty)?.0.to_string();
        let repr = repr_of(ty).ok()?;
        let needs_rec = self
            .variant_layouts
            .needs_recursive_drop(&type_name, &|rn| {
                crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
            });
        let piece = self.try_lower_variant_ctor(expr)?;
        let dst = if needs_rec {
            self.materialize_result_aggregate(piece, repr, false, type_name)
        } else {
            self.materialize_result_str(piece, repr, false, false)
        };
        self.seed_variant_param(dst, ty);
        Some(dst)
    }

    fn result_ok_heap_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let piece = match &expr.kind {
            IrExprKind::Var { id }
                if self
                    .value_for(*id)
                    .map(|v| self.live_heap_handles.contains(&v))
                    .unwrap_or(false) =>
            {
                self.piece_from_live_heap_var(*id)?
            }
            IrExprKind::Var { id }
                if self
                    .value_for(*id)
                    .map(|v| self.param_values.contains(&v))
                    .unwrap_or(false) =>
            {
                self.piece_from_borrowed_param_var(*id)?
            }
            IrExprKind::Var { id } if self.is_unmaterialized_global_var(*id) => {
                self.piece_from_global_var(*id)?
            }
            IrExprKind::LitStr { value } => self.piece_from_lit_str(&expr.ty, value)?,
            IrExprKind::Call {
                target: CallTarget::Named { name },
                args,
                ..
            } if !self.variant_layouts.is_ctor_for(name.as_str(), &expr.ty) => {
                self.piece_from_named_call(&expr.ty, name, args)?
            }
            IrExprKind::List { elements } => self.piece_from_ok_list_literal(expr, elements)?,
            IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                ..
            } => self.piece_from_concat_str(expr)?,
            IrExprKind::StringInterp { parts } if matches!(expr.ty, Ty::String) => {
                self.piece_from_string_interp(parts)?
            }
            IrExprKind::OptionSome { .. }
            | IrExprKind::OptionNone
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. } => self.try_lower_option_ctor(expr, &expr.ty)?,
            _ => return self.result_ok_heap_computed_piece(expr),
        };
        Some(piece)
    }

    fn result_ok_heap_computed_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        match &expr.kind {
            IrExprKind::Call {
                target: CallTarget::Module { .. },
                ..
            }
            | IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatList,
                ..
            } if matches!(&expr.ty, Ty::Applied(TypeConstructorId::List, a)
                    if a.len() == 1 && (!is_heap_ty(&a[0]) || matches!(a[0], Ty::String))) =>
            {
                self.piece_from_computed_scalar_list(expr)
            }
            IrExprKind::Call {
                target: CallTarget::Module { .. },
                ..
            } if matches!(&expr.ty, Ty::Applied(TypeConstructorId::Map, a)
                    if a.len() == 2 && is_heap_ty(&a[0]) && !is_heap_ty(&a[1])) =>
            {
                self.piece_from_computed_map(expr)
            }
            IrExprKind::Call {
                target: CallTarget::Module { .. },
                ..
            } if matches!(expr.ty, Ty::String) => self.piece_from_module_string_call(expr),
            IrExprKind::If { .. } | IrExprKind::Match { .. } if matches!(expr.ty, Ty::String) => {
                self.piece_from_heap_result_if_match(expr)
            }
            _ => None,
        }
    }

    fn piece_from_ok_list_literal(
        &mut self,
        expr: &IrExpr,
        elements: &[IrExpr],
    ) -> Option<ValueId> {
        match self.try_lower_str_list_literal(expr) {
            Some(obj) => Some(obj),
            None => self.try_lower_scalar_list_slots(elements),
        }
    }
}
