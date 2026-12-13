impl LowerCtx {
    fn try_lower_opt_tuple_and_variant_payloads(
        &mut self,
        value: &IrExpr,
        ty: &Ty,
    ) -> Option<ValueId> {
        let IrExprKind::OptionSome { expr } = &value.kind else {
            return None;
        };
        match &expr.kind {
            _ if Self::is_int_str_tuple(&expr.ty) => self.try_opt_int_str_tuple_payload(expr, ty),
            _ if self.variant_ctor_of(expr).is_some() => self.try_opt_variant_ctor_payload(expr, ty),
            IrExprKind::Record { .. } if self.aggregate_field_tys(&expr.ty).is_some() => {
                self.try_opt_record_aggregate_payload(expr, ty)
            }
            _ => self.try_lower_opt_tuple_and_record_payloads(expr, ty),
        }
    }

    fn try_lower_opt_tuple_and_record_payloads(
        &mut self,
        expr: &IrExpr,
        ty: &Ty,
    ) -> Option<ValueId> {
        match &expr.kind {
            _ if Self::is_all_scalar_tuple(&expr.ty) => {
                self.try_opt_scalar_tuple_payload(expr, ty)
            }
            _ if Self::is_str_str_tuple(&expr.ty) => {
                self.try_opt_str_str_tuple_payload(expr, ty)
            }
            _ if Self::is_str_int_tuple(&expr.ty) => {
                self.try_opt_str_int_tuple_payload(expr, ty)
            }
            _ if crate::lower::owned_tco_slots() && crate::lower::is_anon_tuple_list_elem(&expr.ty) => {
                self.try_opt_nested_tuple_payload(expr, ty)
            }
            _ if Self::is_value_or_liststr(&expr.ty) => self.try_opt_value_or_liststr_payload(expr, ty),
            IrExprKind::Record { .. } if self.record_or_anon_drop_type_name(&expr.ty).is_some() => {
                self.try_opt_record_drop_payload(expr, ty)
            }
            IrExprKind::Record { .. } if self.is_named_all_scalar_record(&expr.ty) => {
                self.try_opt_record_scalar_fields_payload(expr, ty)
            }
            _ => None,
        }
    }

    fn is_int_str_tuple(ty: &Ty) -> bool {
        matches!(ty, Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::Int) && matches!(tys[1], Ty::String))
    }

    pub(super) fn try_opt_nested_tuple_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = self.lower_owned_heap_field(expr)?;
        Some(self.materialize_opt_aggregate_some(piece, repr, crate::lower::anon_tuple_drop_name(&expr.ty)))
    }

    pub(crate) fn variant_ctor_of<'e>(&self, e: &'e IrExpr) -> Option<&'e str> {
        let name = match &e.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, .. } => name.as_str(),
            IrExprKind::Record { name: Some(ctor), .. } => ctor.as_str(),
            _ => return None,
        };
        self.variant_layouts.is_ctor_for(name, &e.ty).then_some(name)
    }

    fn is_all_scalar_tuple(ty: &Ty) -> bool {
        matches!(ty, Ty::Tuple(tys) if !tys.is_empty() && tys.iter().all(|t| !is_heap_ty(t)))
    }

    fn is_str_str_tuple(ty: &Ty) -> bool {
        matches!(ty, Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String) && matches!(tys[1], Ty::String))
    }

    fn is_str_int_tuple(ty: &Ty) -> bool {
        matches!(ty, Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String) && !is_heap_ty(&tys[1]))
    }

    fn is_value_or_liststr(ty: &Ty) -> bool {
        crate::lower::is_value_ty(ty)
            || matches!(ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, e)
                if e.len() == 1 && matches!(e[0], Ty::String))
    }

    fn is_named_all_scalar_record(&self, ty: &Ty) -> bool {
        matches!(ty, Ty::Named(..))
            && self.aggregate_field_tys(ty).is_some_and(|(_, tys)| tys.iter().all(|t| !is_heap_ty(t)))
    }

    fn try_opt_int_str_tuple_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = self.lower_owned_heap_field(expr)?;
        Some(self.materialize_opt_int_str_some(piece, repr))
    }

    fn try_opt_variant_ctor_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let name = self.variant_ctor_of(expr)?;
        let type_name = self
            .variant_layouts
            .lookup_ctor_for(name, &expr.ty)?
            .0
            .to_string();
        let needs_rec = self
            .variant_layouts
            .needs_recursive_drop(&type_name, &|rn| {
                crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
            });
        let piece = self.try_lower_variant_ctor(expr)?;
        Some(if needs_rec {
            self.materialize_opt_aggregate_some(piece, repr, type_name)
        } else {
            self.materialize_opt_str_some(piece, repr)
        })
    }

    fn try_opt_record_aggregate_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = self
            .try_lower_record_construct(expr)
            .or_else(|| self.try_lower_scalar_record_construct(expr))?;
        Some(match self.record_or_anon_drop_type_name(&expr.ty) {
            Some(rname) => self.materialize_opt_aggregate_some(piece, repr, rname),
            None => self.materialize_opt_str_some(piece, repr),
        })
    }

    fn try_opt_scalar_tuple_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = match &expr.kind {
            IrExprKind::Tuple { elements } => {
                let elements = elements.clone();
                self.try_lower_scalar_tuple_construct(&elements)?
            }
            _ => self.lower_owned_heap_field(expr)?,
        };
        Some(self.materialize_opt_str_some(piece, repr))
    }

    fn try_opt_str_str_tuple_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = match &expr.kind {
            IrExprKind::Tuple { elements } => {
                let elements = elements.clone();
                self.try_lower_tuple_construct(&elements)?
            }
            _ => self.lower_owned_heap_field(expr)?,
        };
        let obj = self.materialize_opt_str_some(piece, repr);
        self.value_drops.entry(obj).or_default().named_route = Some("opt_str_str".to_string());
        Some(obj)
    }

    fn try_opt_str_int_tuple_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = match &expr.kind {
            IrExprKind::Tuple { elements } => {
                let elements = elements.clone();
                self.try_lower_tuple_construct(&elements)?
            }
            _ => self.lower_owned_heap_field(expr)?,
        };
        let obj = self.materialize_opt_str_some(piece, repr);
        self.value_drops.entry(obj).or_default().named_route = Some("opt_str_int".to_string());
        Some(obj)
    }

    fn try_opt_value_or_liststr_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = self.lower_owned_heap_field(expr)?;
        Some(self.materialize_opt_str_some(piece, repr))
    }

    fn try_opt_record_drop_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let drop_fn = self.record_or_anon_drop_type_name(&expr.ty)?;
        let piece = self.try_lower_record_construct(expr)?;
        Some(self.materialize_opt_aggregate_some(piece, repr, drop_fn))
    }

    fn try_opt_record_scalar_fields_payload(&mut self, expr: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let repr = repr_of(ty).ok()?;
        let piece = self
            .try_lower_record_construct(expr)
            .or_else(|| self.try_lower_scalar_record_construct(expr))?;
        Some(self.materialize_opt_str_some(piece, repr))
    }

    fn try_lower_opt_heap_general(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        match &value.kind {
            IrExprKind::OptionSome { expr } if is_heap_ty(&expr.ty) => {
                let repr = repr_of(ty).ok()?;
                let piece = self.opt_heap_general_piece(expr)?;
                Some(self.materialize_opt_str_some(piece, repr))
            }
            _ => None,
        }
    }

    fn opt_heap_general_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let piece = match &expr.kind {
            IrExprKind::Tuple { elements } if crate::lower::owned_tco_slots() => {
                self.try_lower_tuple_construct(elements)?
            }
            IrExprKind::Var { id } if self.is_live_heap_var(*id) => {
                self.piece_from_live_heap_var(*id)?
            }
            IrExprKind::Var { id } if self.is_borrowed_param_var(*id) => {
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
            IrExprKind::OptionSome { .. }
            | IrExprKind::OptionNone
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. } => self.try_lower_option_ctor(expr, &expr.ty)?,
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } if matches!(expr.ty, Ty::String) => {
                self.piece_from_heap_field_projection(expr)?
            }
            IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                ..
            } => self.piece_from_concat_str(expr)?,
            IrExprKind::StringInterp { parts } if matches!(expr.ty, Ty::String) => {
                self.piece_from_string_interp(parts)?
            }
            IrExprKind::List { elements } if Self::is_scalar_list_ty(&expr.ty) => {
                self.try_lower_scalar_list_slots(elements)?
            }
            _ => return self.opt_heap_general_computed_piece(expr),
        };
        Some(piece)
    }

    fn opt_heap_general_computed_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::Call { target: CallTarget::Module { .. }, .. }
            | IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, .. }
                if Self::is_scalar_list_ty(&expr.ty) =>
            {
                self.piece_from_computed_scalar_list(expr)
            }
            IrExprKind::Call { target: CallTarget::Module { .. }, .. } if matches!(expr.ty, Ty::String) => {
                self.piece_from_module_string_call(expr)
            }
            IrExprKind::Call { target: CallTarget::Module { .. }, .. }
                if matches!(&expr.ty, Ty::Tuple(ts)
                    if !ts.is_empty() && ts.iter().all(|t| !is_heap_ty(t))) =>
            {
                self.piece_from_computed_scalar_list(expr)
            }
            IrExprKind::If { .. } | IrExprKind::Match { .. } if matches!(expr.ty, Ty::String) => {
                self.piece_from_heap_result_if_match(expr)
            }
            IrExprKind::Call { target: CallTarget::Module { .. }, .. } if Self::is_str_int_map_ty(&expr.ty) => {
                self.piece_from_computed_map(expr)
            }
            _ => None,
        }
    }

    fn is_live_heap_var(&self, id: almide_ir::VarId) -> bool {
        self.value_for(id).map(|v| self.live_heap_handles.contains(&v)).unwrap_or(false)
    }

    fn is_borrowed_param_var(&self, id: almide_ir::VarId) -> bool {
        self.value_for(id).map(|v| self.param_values.contains(&v)).unwrap_or(false)
    }

    pub(crate) fn is_unmaterialized_global_var(&self, id: almide_ir::VarId) -> bool {
        !self.value_of.contains_key(&id)
            && !self.cell_of.contains_key(&id)
            && (self.globals.contains_key(&id) || crate::lower::mutable_global_info(id).is_some())
    }

    pub(crate) fn piece_from_global_var(&mut self, id: almide_ir::VarId) -> Option<ValueId> {
        let src = self.value_or_global(id).ok()?;
        if !self.live_heap_handles.contains(&src) {
            return None;
        }
        let dup = self.fresh_value();
        self.ops.push(Op::Dup { dst: dup, src });
        Some(dup)
    }

    pub(crate) fn is_scalar_list_ty(ty: &Ty) -> bool {
        matches!(ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
            if a.len() == 1 && !is_heap_ty(&a[0]))
    }

    fn is_str_int_map_ty(ty: &Ty) -> bool {
        matches!(ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, a)
            if a.len() == 2 && is_heap_ty(&a[0]) && !is_heap_ty(&a[1]))
    }

    fn piece_from_live_heap_var(&mut self, id: almide_ir::VarId) -> Option<ValueId> {
        let src = self.value_for(id).ok()?;
        let dup = self.fresh_value();
        self.ops.push(Op::Dup { dst: dup, src });
        Some(dup)
    }

    fn piece_from_borrowed_param_var(&mut self, id: almide_ir::VarId) -> Option<ValueId> {
        let src = self.value_for(id).ok()?;
        let dup = self.fresh_value();
        self.ops.push(Op::Dup { dst: dup, src });
        Some(dup)
    }

    fn piece_from_lit_str(&mut self, expr_ty: &Ty, value: &str) -> Option<ValueId> {
        let pr = repr_of(expr_ty).ok()?;
        let p = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: p,
            repr: pr,
            init: Init::Str(value.to_string()),
        });
        Some(p)
    }

    fn piece_from_named_call(
        &mut self,
        expr_ty: &Ty,
        name: &almide_lang::intern::Sym,
        args: &[IrExpr],
    ) -> Option<ValueId> {
        let lowered = self.lower_call_args(args).ok()?;
        let pr = repr_of(expr_ty).ok()?;
        let p = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(p),
            name: name.as_str().to_string(),
            args: lowered,
            result: Some(pr),
        });
        Some(p)
    }

    fn piece_from_heap_field_projection(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let borrow = self.try_lower_heap_field_borrow(expr)?;
        let dup = self.fresh_value();
        self.ops.push(Op::Dup {
            dst: dup,
            src: borrow,
        });
        Some(dup)
    }

    fn piece_from_concat_str(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let mark = self.live_heap_handles.len();
        let obj = self.try_lower_concat_str(expr)?;
        self.drop_arm_locals(mark);
        Some(obj)
    }

    fn piece_from_string_interp(&mut self, parts: &[almide_ir::IrStringPart]) -> Option<ValueId> {
        let mark = self.live_heap_handles.len();
        let obj = self.try_lower_string_interp(parts)?;
        self.drop_arm_locals(mark);
        Some(obj)
    }

    fn piece_from_computed_scalar_list(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let p = self.lower_owned_heap_field(expr)?;
        self.live_heap_handles.retain(|h| *h != p);
        Some(p)
    }

    fn piece_from_module_string_call(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let p = self.lower_owned_heap_field(expr)?;
        self.live_heap_handles.retain(|h| *h != p);
        Some(p)
    }

    fn piece_from_heap_result_if_match(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let p = self.lower_owned_heap_field(expr)?;
        self.live_heap_handles.retain(|h| *h != p);
        Some(p)
    }

    fn piece_from_computed_map(&mut self, expr: &IrExpr) -> Option<ValueId> {
        let p = self.lower_owned_heap_field(expr)?;
        self.live_heap_handles.retain(|h| *h != p);
        Some(p)
    }

    fn try_lower_opt_fallback_and_none(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        match &value.kind {
            IrExprKind::OptionSome { expr } => {
                if is_heap_ty(&expr.ty) {
                    return None;
                }
                let payload = self.lower_scalar_value(expr)?;
                let dst = self.fresh_value();
                let repr = repr_of(ty).ok()?;
                self.ops.push(Op::Alloc {
                    dst,
                    repr,
                    init: Init::OptSome { payload },
                });
                self.value_shapes.insert(dst, crate::lower::VariantShape::Option);
                Some(dst)
            }
            IrExprKind::OptionNone => {
                let dst = self.fresh_value();
                let repr = repr_of(ty).ok()?;
                self.ops.push(Op::Alloc {
                    dst,
                    repr,
                    init: Init::OptNone,
                });
                self.value_shapes.insert(dst, crate::lower::VariantShape::Option);
                if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a) =
                    ty
                {
                    if a.len() == 1 && is_heap_ty(&a[0]) {
                        self.value_drops.entry(dst).or_default().flat_elems = true;
                    }
                }
                Some(dst)
            }
            _ => None,
        }
    }
}
