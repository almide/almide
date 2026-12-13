impl LowerCtx {
    pub(crate) fn is_rec_int_result_ty(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        matches!(ty,
            Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2
                && matches!(a[1], Ty::String)
                && matches!(&a[0], Ty::Tuple(ts) if ts.len() == 2
                    && matches!(ts[1], Ty::Int)
                    && self.aggregate_field_tys(&ts[0]).is_some()
                    && !matches!(ts[0], Ty::String)))
    }

    fn option_leaf_str_or_scalar<'t>(result_ty: &'t Ty) -> Option<(&'t Ty, bool)> {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::Result, a) = result_ty else { return None };
        if a.len() != 2 || !matches!(a[1], Ty::String) {
            return None;
        }
        let ok_ty = &a[0];
        let Ty::Applied(TypeConstructorId::Option, oa) = ok_ty else { return None };
        if oa.len() != 1 {
            return None;
        }
        let is_str = matches!(oa[0], Ty::String);
        let is_scalar = matches!(oa[0], Ty::Int | Ty::Float | Ty::Bool);
        (is_str || is_scalar).then_some((ok_ty, is_str))
    }

    fn rec_int_ok_payload(&self, result_ty: &Ty) -> Option<Ty> {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::Result, a) = result_ty else { return None };
        if a.len() != 2 || !matches!(a[1], Ty::String) {
            return None;
        }
        let Ty::Tuple(ts) = &a[0] else { return None };
        let ok = ts.len() == 2
            && matches!(ts[1], Ty::Int)
            && self.aggregate_field_tys(&ts[0]).is_some()
            && !matches!(ts[0], Ty::String);
        ok.then(|| ts[0].clone())
    }

    fn wrap_rec_int_result(
        &mut self,
        payload: ValueId,
        repr: crate::Repr,
        is_err: bool,
        drop_fn: Option<&str>,
    ) -> ValueId {
        if let Some(df) = drop_fn {
            return self.materialize_result_aggregate(payload, repr, is_err, df.to_string());
        }
        let obj = self.materialize_result_str(payload, repr, is_err, false);
        self.value_drops.get_mut(&obj).map(|d| d.flat_elems = false);
        self.value_drops.entry(obj).or_default().str_int_result = true;
        obj
    }

    fn rollback_ops(&mut self, ops_mark: usize, lhh_mark: usize) -> Option<ValueId> {
        self.ops.truncate(ops_mark);
        self.live_heap_handles.truncate(lhh_mark);
        None
    }

    pub(crate) fn try_lower_result_rec_int_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use crate::{IntOp, PrimKind};
        
        let rec_ty = self.rec_int_ok_payload(result_ty)?;
        let drop_fn = self.record_or_anon_drop_type_name(&rec_ty).map(|r| format!("tup_int_{r}"));
        let repr = repr_of(result_ty).ok()?;
        match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => {
                let IrExprKind::Tuple { elements } = &inner.kind else { return None };
                if elements.len() != 2 {
                    return None;
                }
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let rec = match self
                    .try_lower_record_construct(&elements[0])
                    .or_else(|| self.try_lower_scalar_record_construct(&elements[0]))
                    .or_else(|| self.lower_result_str_piece(&elements[0]))
                {
                    Some(v) => v,
                    None => return self.rollback_ops(ops_mark, lhh_mark),
                };
                let n = match self.lower_scalar_value(&elements[1]) {
                    Some(v) => v,
                    None => return self.rollback_ops(ops_mark, lhh_mark),
                };
                let two = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: two, value: 2 });
                let tup = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: tup,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init: crate::Init::DynList { len: two },
                });
                let th = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(th), args: vec![tup] });
                let rh = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(rh), args: vec![rec] });
                let s0 = self.load_addr(th, 12);
                self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![s0, rh] });
                self.ops.push(Op::Consume { v: rec });
                self.live_heap_handles.retain(|h| *h != rec);
                let s1o = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: s1o, value: 20 });
                let s1 = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: s1, op: IntOp::Add, a: th, b: s1o });
                self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![s1, n] });
                Some(self.wrap_rec_int_result(tup, repr, false, drop_fn.as_deref()))
            }
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                Some(self.wrap_rec_int_result(piece, repr, true, drop_fn.as_deref()))
            }
            _ => None,
        }
    }

    pub(crate) fn variant_pair_result_drop_fn(&self, ty: &Ty) -> Option<String> {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::Result, a) = ty else { return None };
        if a.len() != 2 || !matches!(a[1], Ty::String) {
            return None;
        }
        let Ty::Tuple(ts) = &a[0] else { return None };
        if ts.len() != 2 {
            return None;
        }
        let class = |t: &Ty| -> Option<(String, bool)> {
            match t {
                Ty::Named(n, args) if args.is_empty() => {
                    let ns = n.as_str();
                    if self.variant_layouts.needs_recursive_drop(ns, &|rn| {
                        crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
                    }) {
                        Some((ns.to_string(), true))
                    } else if self.variant_layouts.is_flat_variant_ty(t) {
                        Some((ns.to_string(), false))
                    } else if let Some(rn) = self.record_drop_type_name(t) {
                        Some((rn, true))
                    } else if self
                        .aggregate_field_tys(t)
                        .is_some_and(|(_, tys)| tys.iter().all(|f| !is_heap_ty(f)))
                    {
                        Some((ns.to_string(), false))
                    } else {
                        None
                    }
                }
                Ty::String => Some(("String".to_string(), false)),
                Ty::Bytes => Some(("Bytes".to_string(), false)),
                Ty::Applied(TypeConstructorId::List, la) if la.len() == 1 => {
                    if !is_heap_ty(&la[0]) {
                        Some(("list_scalar".to_string(), false))
                    } else if matches!(la[0], Ty::String) {
                        Some(("list_str".to_string(), true))
                    } else {
                        None
                    }
                }
                _ if !is_heap_ty(t) => Some(("scalar".to_string(), false)),
                _ => None,
            }
        };
        let (an, a_rich) = class(&ts[0])?;
        let (bn, b_rich) = class(&ts[1])?;
        (a_rich || b_rich).then(|| {
            format!(
                "vp_{}_{}",
                crate::lower::drop_fn_ident(&an),
                crate::lower::drop_fn_ident(&bn)
            )
        })
    }

    pub(crate) fn try_lower_result_variant_pair_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use crate::{IntOp, PrimKind};

        let drop_fn = self.variant_pair_result_drop_fn(result_ty)?;
        let repr = repr_of(result_ty).ok()?;
        match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => {
                if crate::lower::owned_tco_slots()
                    && matches!(&inner.kind, IrExprKind::Var { .. })
                {
                    let piece = self.lower_result_str_piece(inner)?;
                    return Some(self.materialize_result_aggregate(piece, repr, false, drop_fn));
                }
                let IrExprKind::Tuple { elements } = &inner.kind else { return None };
                if elements.len() != 2 {
                    return None;
                }
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let mut slot_vals: Vec<(ValueId, bool)> = Vec::with_capacity(2);
                for e in elements.iter() {
                    if is_heap_ty(&e.ty) {
                        match self.lower_owned_heap_field(e) {
                            Some(v) => slot_vals.push((v, true)),
                            None => return self.rollback_ops(ops_mark, lhh_mark),
                        }
                    } else {
                        match self.lower_scalar_value(e) {
                            Some(v) => slot_vals.push((v, false)),
                            None => return self.rollback_ops(ops_mark, lhh_mark),
                        }
                    }
                }
                let two = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: two, value: 2 });
                let tup = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: tup,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init: crate::Init::DynList { len: two },
                });
                let th = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(th), args: vec![tup] });
                for (idx, (v, is_heap)) in slot_vals.into_iter().enumerate() {
                    let off = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst: off, value: 12 + (idx as i64) * 8 });
                    let slot = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: slot, op: IntOp::Add, a: th, b: off });
                    let store_val = if is_heap {
                        let h = self.fresh_value();
                        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![v] });
                        h
                    } else {
                        v
                    };
                    self.ops.push(Op::Prim {
                        kind: PrimKind::Store { width: 8 },
                        dst: None,
                        args: vec![slot, store_val],
                    });
                    if is_heap {
                        self.ops.push(Op::Consume { v });
                        self.live_heap_handles.retain(|h| *h != v);
                    }
                }
                Some(self.materialize_result_aggregate(tup, repr, false, drop_fn))
            }
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                Some(self.materialize_result_aggregate(piece, repr, true, drop_fn))
            }
            _ => None,
        }
    }

    pub(crate) fn try_lower_result_record_ctor(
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
        let drop_fn = self.record_or_anon_drop_type_name(ok_ty)?;
        let repr = repr_of(result_ty).ok()?;
        match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                Some(self.materialize_result_aggregate(piece, repr, false, drop_fn))
            }
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                Some(self.materialize_result_aggregate(piece, repr, true, drop_fn))
            }
            _ => None,
        }
    }

    pub(crate) fn try_lower_result_variant_ctor(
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
        let type_name = self.custom_variant_type_name(ok_ty)?;
        let needs_rec = self
            .variant_layouts
            .needs_recursive_drop(&type_name, &|rn| {
                crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
            });
        let repr = repr_of(result_ty).ok()?;
        match &expr.kind {
            IrExprKind::ResultOk { expr: inner } => {
                let piece = self
                    .try_lower_variant_ctor(inner)
                    .or_else(|| self.lower_result_str_piece(inner))?;
                self.value_drops.get_mut(&piece).map(|d| d.named_route = None);
                self.value_drops.get_mut(&piece).map(|d| d.flat_elems = false);
                if needs_rec {
                    Some(self.materialize_result_aggregate(piece, repr, false, type_name))
                } else {
                    Some(self.materialize_result_str(piece, repr, false, false))
                }
            }
            IrExprKind::ResultErr { expr: inner } => {
                let piece = self.lower_result_str_piece(inner)?;
                if needs_rec {
                    Some(self.materialize_result_aggregate(piece, repr, true, type_name))
                } else {
                    Some(self.materialize_result_str(piece, repr, true, false))
                }
            }
            _ => None,
        }
    }

    pub(crate) fn is_scalar_ok_variant_err_result(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        matches!(ty, Ty::Applied(TypeConstructorId::Result, a)
            if a.len() == 2
                && !is_heap_ty(&a[0])
                && self.custom_variant_type_name(&a[1]).is_some())
    }

    pub(crate) fn try_lower_result_err_variant_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let err_ty = match result_ty {
            Ty::Applied(TypeConstructorId::Result, a)
                if a.len() == 2 && !is_heap_ty(&a[0]) =>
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
        let piece = match &inner.kind {
            IrExprKind::Var { .. } => self.lower_result_str_piece(inner)?,
            _ => self.try_lower_variant_ctor(inner)?,
        };
        let needs_rec = self.variant_layouts.needs_recursive_drop(&type_name, &|rn| {
            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
        });
        self.value_drops.get_mut(&piece).map(|d| d.named_route = None);
        self.value_drops.get_mut(&piece).map(|d| d.flat_elems = false);
        self.live_heap_handles.retain(|h| *h != piece);
        let obj = self.materialize_opt_str_some(piece, repr);
        self.value_shapes.remove(&obj);
        self.value_shapes.insert(obj, crate::lower::VariantShape::ResultScalar);
        if needs_rec {
            self.value_drops.get_mut(&obj).map(|d| d.flat_elems = false);
            self.value_drops.entry(obj).or_default().named_route = Some(format!("res_{type_name}"));
        }
        Some(obj)
    }

    pub(crate) fn is_scalar_ok_rec_err_result(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        matches!(ty, Ty::Applied(TypeConstructorId::Result, a)
            if a.len() == 2
                && !is_heap_ty(&a[0])
                && self.record_or_anon_drop_type_name(&a[1]).is_some())
    }

    pub(crate) fn try_lower_result_err_record_ctor(
        &mut self,
        expr: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let err_ty = match result_ty {
            Ty::Applied(TypeConstructorId::Result, a)
                if a.len() == 2 && !is_heap_ty(&a[0]) =>
            {
                &a[1]
            }
            _ => return None,
        };
        let drop_fn = self.record_or_anon_drop_type_name(err_ty)?;
        let repr = repr_of(result_ty).ok()?;
        let IrExprKind::ResultErr { expr: inner } = &expr.kind else {
            return None;
        };
        let piece = self.lower_result_str_piece(inner)?;
        self.value_drops.get_mut(&piece).map(|d| d.named_route = None);
        self.value_drops.get_mut(&piece).map(|d| d.flat_elems = false);
        self.live_heap_handles.retain(|h| *h != piece);
        let obj = self.materialize_opt_aggregate_some(piece, repr, drop_fn);
        self.value_shapes.remove(&obj);
        self.value_shapes.insert(obj, crate::lower::VariantShape::ResultScalar);
        Some(obj)
    }
}
