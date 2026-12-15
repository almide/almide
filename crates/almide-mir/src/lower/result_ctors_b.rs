impl LowerCtx {
    pub(crate) fn is_heap_ok_variant_err_result(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        matches!(ty, Ty::Applied(TypeConstructorId::Result, a)
            if a.len() == 2
                && is_heap_ty(&a[0])
                && self.custom_variant_type_name(&a[1]).is_some())
    }

    pub(crate) fn try_lower_result_err_variant_ctor_heap_ok(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let err_ty = match result_ty {
            Ty::Applied(TypeConstructorId::Result, a)
                if a.len() == 2 && is_heap_ty(&a[0]) =>
            {
                &a[1]
            }
            _ => return None,
        };
        let type_name = self.custom_variant_type_name(err_ty)?;
        let repr = repr_of(result_ty).ok()?;
        let IrExprKind::ResultErr { expr: inner } = &expr.kind else {
            return None;
        };
        let piece = self.try_lower_variant_ctor(inner)?;
        let needs_rec = self.variant_layouts.needs_recursive_drop(&type_name, &|rn| {
            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
        });
        self.value_drops.get_mut(&piece).map(|d| d.named_route = None);
        self.value_drops.get_mut(&piece).map(|d| d.flat_elems = false);
        self.live_heap_handles.retain(|h| *h != piece);
        let obj = self.materialize_result_str(piece, repr, true, false);
        if needs_rec {
            self.value_drops.get_mut(&obj).map(|d| d.flat_elems = false);
            self.value_drops.entry(obj).or_default().named_route = Some(format!("reserr:{type_name}"));
        }
        Some(obj)
    }

    pub(crate) fn try_lower_result_option_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let ok_ty = match result_ty {
            Ty::Applied(TypeConstructorId::Result, a)
                if a.len() == 2 && matches!(a[1], Ty::String) =>
            {
                &a[0]
            }
            _ => return None,
        };
        let rec = match ok_ty {
            Ty::Applied(TypeConstructorId::Option, oa) if oa.len() == 1 => &oa[0],
            _ => return None,
        };
        let rec_drop = self.record_or_anon_drop_type_name(rec)?;
        let drop_fn = format!("opt_{rec_drop}");
        let repr = repr_of(result_ty).ok()?;
        match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => {
                let piece = self.lower_option_piece(inner, rec)?;
                Some(self.materialize_result_aggregate(piece, repr, false, drop_fn))
            }
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                Some(self.materialize_result_aggregate(piece, repr, true, drop_fn))
            }
            _ => None,
        }
    }

    pub(crate) fn try_lower_result_option_scalar_str_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let (ok_ty, is_str) = Self::option_leaf_str_or_scalar(result_ty)?;
        let repr = repr_of(result_ty).ok()?;
        match &expr.kind {
            IrExprKind::ResultOk { expr: inner }
                if inner.ty == *ok_ty
                    && matches!(
                        &inner.kind,
                        IrExprKind::Var { .. }
                            | IrExprKind::Call { target: CallTarget::Named { .. }, .. }
                    ) =>
            {
                let piece = self.lower_result_str_piece(inner)?;
                if is_str {
                    Some(self.materialize_result_aggregate(piece, repr, false, "opt_str".to_string()))
                } else {
                    Some(self.materialize_result_str(piece, repr, false, false))
                }
            }
            IrExprKind::ResultOk { expr: inner } => {
                if is_str {
                    let opt_repr = repr_of(ok_ty).ok()?;
                    let piece = match &inner.kind {
                        IrExprKind::OptionSome { expr: payload } => {
                            let s = self.lower_owned_heap_field(payload)?;
                            self.materialize_opt_str_some(s, opt_repr)
                        }
                        IrExprKind::OptionNone => self.materialize_opt_str_none(opt_repr),
                        _ => return None,
                    };
                    self.value_drops.get_mut(&piece).map(|d| d.flat_elems = false);
                    Some(self.materialize_result_aggregate(piece, repr, false, "opt_str".to_string()))
                } else {
                    let piece = self.try_lower_option_ctor(inner, ok_ty)?;
                    Some(self.materialize_result_str(piece, repr, false, false))
                }
            }
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                if is_str {
                    Some(self.materialize_result_aggregate(piece, repr, true, "opt_str".to_string()))
                } else {
                    Some(self.materialize_result_str(piece, repr, true, false))
                }
            }
            _ => None,
        }
    }

    fn lower_option_piece(&mut self, inner: &IrExpr, rec: &Ty) -> Option<ValueId> {
        match &inner.kind {
            IrExprKind::Var { id } => {
                let src = self.value_for(*id).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::Dup { dst, src });
                Some(dst)
            }
            IrExprKind::OptionNone => {
                let repr = repr_of(&inner.ty).ok()?;
                let z = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: z, value: 0 });
                let obj = self.fresh_value();
                self.ops
                    .push(Op::Alloc { dst: obj, repr, init: crate::Init::DynListStr { len: z } });
                self.value_drops.entry(obj).or_default().named_route = Some(format!("opt_{}", self.record_or_anon_drop_type_name(rec)?));
                Some(obj)
            }
            IrExprKind::OptionSome { expr: rec_expr } => {
                let repr = repr_of(&inner.ty).ok()?;
                let piece = self.lower_result_str_piece(rec_expr)?;
                let drop_fn = self.record_or_anon_drop_type_name(rec)?;
                Some(self.materialize_opt_aggregate_some(piece, repr, drop_fn))
            }
            _ => None,
        }
    }

    pub(crate) fn try_lower_result_scalar_ok_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let ok_ty = match result_ty {
            Ty::Applied(TypeConstructorId::Result, a)
                if a.len() == 2 && matches!(a[1], Ty::String) =>
            {
                &a[0]
            }
            _ => return None,
        };
        if is_heap_ty(ok_ty) {
            return None;
        }
        let IrExprKind::ResultOk { expr: inner } = &expr.kind else {
            return None;
        };
        if is_heap_ty(&inner.ty) {
            return None;
        }
        let payload = if matches!(&inner.kind, IrExprKind::Unit) {
            let z = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: z, value: 0 });
            z
        } else {
            self.lower_scalar_value(inner)?
        };
        let repr = repr_of(result_ty).ok()?;
        Some(self.materialize_result_ok(payload, repr))
    }

    pub(crate) fn try_lower_result_value_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if !crate::lower::is_value_result_ty(result_ty) {
            return None;
        }
        let repr = repr_of(result_ty).ok()?;
        match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => {
                let piece = self.lower_owned_heap_field(inner)?;
                Some(self.materialize_result_str(piece, repr, false, true))
            }
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                Some(self.materialize_result_str(piece, repr, true, true))
            }
            _ => None,
        }
    }

    pub(crate) fn try_lower_result_str_int_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let is_str_int = matches!(result_ty,
            Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2
                && matches!(&a[0], Ty::Tuple(ts) if ts.len() == 2
                    && matches!(ts[0], Ty::String) && matches!(ts[1], Ty::Int))
                && matches!(a[1], Ty::String));
        if !is_str_int {
            return None;
        }
        let repr = repr_of(result_ty).ok()?;
        let obj = match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => match &inner.kind {
                IrExprKind::Tuple { elements } => {
                    let tup = self.try_lower_tuple_construct(elements)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
                _ => {
                    let tup = self.lower_owned_heap_field(inner)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
            },
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                self.materialize_result_str(piece, repr, true, false)
            }
            _ => return None,
        };
        self.value_drops.get_mut(&obj).map(|d| d.flat_elems = false);
        self.value_drops.entry(obj).or_default().str_int_result = true;
        Some(obj)
    }

    pub(crate) fn try_lower_result_value_int_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if !crate::lower::is_value_int_result_ty(result_ty) {
            return None;
        }
        let repr = repr_of(result_ty).ok()?;
        let obj = match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => match &inner.kind {
                IrExprKind::Tuple { elements } => {
                    let tup = self.try_lower_tuple_construct(elements)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
                _ => {
                    let tup = self.lower_owned_heap_field(inner)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
            },
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                self.materialize_result_str(piece, repr, true, false)
            }
            _ => return None,
        };
        self.value_drops.get_mut(&obj).map(|d| d.flat_elems = false);
        self.value_drops.entry(obj).or_default().value_int_result = true;
        Some(obj)
    }

    pub(crate) fn try_lower_result_list_value_int_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if !crate::lower::is_list_value_int_result_ty(result_ty) {
            return None;
        }
        let repr = repr_of(result_ty).ok()?;
        let obj = match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => match &inner.kind {
                IrExprKind::Tuple { elements } => {
                    let tup = self.try_lower_tuple_construct(elements)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
                _ => {
                    let tup = self.lower_owned_heap_field(inner)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
            },
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                self.materialize_result_str(piece, repr, true, false)
            }
            _ => return None,
        };
        self.value_drops.get_mut(&obj).map(|d| d.flat_elems = false);
        self.value_drops.entry(obj).or_default().list_value_int_result = true;
        Some(obj)
    }

    pub(crate) fn try_lower_result_list_str_int_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if !crate::lower::is_list_str_int_result_ty(result_ty) {
            return None;
        }
        let repr = repr_of(result_ty).ok()?;
        let obj = match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => match &inner.kind {
                IrExprKind::Tuple { elements } => {
                    let tup = self.try_lower_tuple_construct(elements)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
                _ => {
                    let tup = self.lower_owned_heap_field(inner)?;
                    self.materialize_result_str(tup, repr, false, false)
                }
            },
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                self.materialize_result_str(piece, repr, true, false)
            }
            _ => return None,
        };
        self.value_drops.get_mut(&obj).map(|d| d.flat_elems = false);
        self.value_drops.entry(obj).or_default().list_str_int_result = true;
        Some(obj)
    }

    fn const_add(&mut self, base: ValueId, k: i64) -> ValueId {
        let c = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: c, value: k });
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op: IntOp::Add, a: base, b: c });
        dst
    }

    pub(crate) fn materialize_result_err_scalar(
        &mut self,
        payload: ValueId,
        repr: crate::Repr,
    ) -> ValueId {
        use crate::PrimKind;
        let one = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one, value: 1 });
        let obj = self.fresh_value();
        self.ops.push(Op::Alloc { dst: obj, repr, init: Init::DynList { len: one } });
        let oh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(oh), args: vec![obj] });
        let twelve = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: twelve, value: 12 });
        let daddr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: daddr, op: IntOp::Add, a: oh, b: twelve });
        self.ops.push(Op::Prim {
            kind: PrimKind::Store { width: 8 },
            dst: None,
            args: vec![daddr, payload],
        });
        obj
    }

    pub(crate) fn materialize_result_ok(&mut self, payload: ValueId, repr: crate::Repr) -> ValueId {
        let obj = self.fresh_value();
        self.ops.push(Op::Alloc { dst: obj, repr, init: Init::ResOkScalar { payload } });
        self.value_drops.entry(obj).or_default().flat_elems = true;
        obj
    }
}
