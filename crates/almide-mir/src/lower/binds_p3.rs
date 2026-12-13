#[derive(Clone)]
enum ListElemDrop {
    Record(String),
    StrStr,
    StrInt,
    IntStr,
    StrVariant(String),
    StrMapStr,
    StrMapSkv,
    OptMapSkv,
    MapSkv,
    StrListOpt,
    RecordInt(String),
    MapMlo,
    ListStr,
    MapHval,
    ScalarAggregate,
    CtorFlat,
    CtorLenLoop,
    OptRecord(String),
    Closure,
    StrClosure,
    AnonTuple(String),
}

use almide_lang::intern::Sym;

impl LowerCtx {
    pub(crate) fn try_lower_scalar_list_construct(&mut self, value: &IrExpr) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let IrExprKind::List { elements } = &value.kind else {
            return None;
        };
        let scalar_list = matches!(&value.ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && !is_heap_ty(&a[0]));
        if !scalar_list || elements.is_empty() {
            return None;
        }
        self.try_lower_scalar_list_slots(elements)
    }

    pub(crate) fn try_lower_scalar_tuple_construct(&mut self, elements: &[IrExpr]) -> Option<ValueId> {
        if elements.iter().any(|e| is_heap_ty(&e.ty)) {
            return None;
        }
        let dst = self.try_lower_scalar_list_slots(elements)?;
        let ty = almide_lang::types::Ty::Tuple(elements.iter().map(|e| e.ty.clone()).collect());
        self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&ty));
        self.materialized_aggregates.insert(dst);
        Some(dst)
    }

    fn try_lower_scalar_tuple_construct_for_elem(&mut self, elem: &IrExpr) -> Option<ValueId> {
        let IrExprKind::Tuple { elements } = &elem.kind else {
            return None;
        };
        self.try_lower_scalar_tuple_construct(elements)
    }

    pub(crate) fn try_lower_tuple_construct(&mut self, elements: &[IrExpr]) -> Option<ValueId> {
        use crate::{IntOp, PrimKind};
        if elements.is_empty() {
            return None;
        }
        let n = elements.len();
        let heap_slots: Vec<usize> =
            (0..n).filter(|&i| is_heap_ty(&elements[i].ty)).collect();
        if heap_slots.is_empty() {
            return None;
        }
        let mut slots: Vec<(ValueId, bool)> = Vec::with_capacity(n);
        for e in elements {
            if is_heap_ty(&e.ty) {
                let obj = self.lower_owned_heap_field(e)?;
                slots.push((obj, true));
            } else {
                let v = self.lower_scalar_value(e)?;
                slots.push((v, false));
            }
        }
        let len = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: len, value: n as i64 });
        let dst = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len },
        });
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![dst] });
        for (idx, (v, is_heap)) in slots.into_iter().enumerate() {
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: layout::slot_offset(idx) as i64 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            let store_val = if is_heap {
                let handle = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![v] });
                handle
            } else {
                v
            };
            self.ops.push(Op::Prim {
                kind: PrimKind::Store { width: 8 },
                dst: None,
                args: vec![addr, store_val],
            });
            if is_heap {
                self.ops.push(Op::Consume { v });
                self.live_heap_handles.retain(|x| *x != v);
            }
        }
        let ty = Ty::Tuple(elements.iter().map(|e| e.ty.clone()).collect());
        self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&ty));
        self.record_masks.insert(dst, heap_slots);
        self.materialized_aggregates.insert(dst);
        Some(dst)
    }

    pub(crate) fn try_lower_scalar_record_construct(
        &mut self,
        value: &IrExpr,
    ) -> Option<ValueId> {
        use crate::{IntOp, PrimKind};
        let IrExprKind::Record { fields, .. } = &value.kind else {
            return None;
        };
        if let IrExprKind::Record { name: Some(n), .. } = &value.kind {
            if self.variant_layouts.is_ctor_for(n.as_str(), &value.ty) {
                return self.try_lower_variant_ctor(value);
            }
        }
        let (names, tys) = self.aggregate_field_tys(&value.ty)?;
        let n = if crate::lower::owned_tco_slots() && tys.is_empty() { 0 }
            else { layout::scalar_slots(&tys)? };
        if names.len() != n {
            return None;
        }
        let mut field_vals: Vec<(usize, ValueId)> = Vec::with_capacity(fields.len());
        for (name, expr) in fields {
            let idx = names.iter().position(|n| n == name)?;
            if is_heap_ty(&expr.ty) {
                return None;
            }
            let v = self.lower_scalar_value(expr)?;
            field_vals.push((idx, v));
        }
        let _ = IntOp::Add;
        let _ = PrimKind::Handle;
        let mut slot_vals: Vec<ValueId> = Vec::with_capacity(n);
        for idx in 0..n {
            if let Some((_, v)) = field_vals.iter().find(|(i, _)| *i == idx) {
                slot_vals.push(*v);
            } else {
                let z = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: z, value: 0 });
                slot_vals.push(z);
            }
        }
        let dst = self.fresh_value();
        self.ops.push(Op::ListLit { dst, elems: slot_vals });
        self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&value.ty));
        self.materialized_aggregates.insert(dst);
        Some(dst)
    }

    pub(crate) fn option_payload_drop_exact(&self, payload: &Ty) -> bool {
        !is_heap_ty(payload)
            || matches!(payload, Ty::String)
            || self.variant_layouts.is_flat_variant_ty(payload)
            || self
                .variant_layouts
                .field_variant_name(payload)
                .is_some_and(|n| self.variant_layouts.needs_recursive_drop(&n, &|_| false))
    }

    fn ctor_field_native_owned_map(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::Map, a) = ty else { return false };
        crate::lower::owned_tco_slots()
            && a.len() == 2
            && (matches!(a[0], Ty::String) || (!is_heap_ty(&a[0]) && !matches!(a[0], Ty::Float)))
            && !is_heap_ty(&a[1])
    }

    fn ctor_list_field_drop_freeable(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        let Ty::Applied(TypeConstructorId::List, a) = ty else { return false };
        if a.len() != 1 {
            return false;
        }
        if !is_heap_ty(&a[0]) || matches!(a[0], Ty::String) {
            return true;
        }
        self.variant_layouts
            .field_variant_name(&a[0])
            .is_some_and(|n| self.variant_layouts.needs_recursive_drop(&n, &|_| false))
            || self.variant_layouts.is_flat_variant_ty(&a[0])
            || matches!(&a[0], Ty::Tuple(tys) if tys.iter().all(|t| !is_heap_ty(t)))
    }

    pub(crate) fn is_flat_heap_tuple_slot(&self, ty: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId;
        if !is_heap_ty(ty) {
            return true;
        }
        matches!(ty, Ty::String | Ty::Bytes)
            || matches!(ty, Ty::Applied(TypeConstructorId::List, a)
                if a.len() == 1 && !is_heap_ty(&a[0]))
            || self.variant_layouts.is_flat_variant_ty(ty)
            || crate::lower::lenlist_elem_class(ty) == Some(crate::lower::CtorElemClass::Flat)
            || (self.record_or_anon_drop_type_name(ty).is_none()
                && self
                    .aggregate_field_tys(ty)
                    .is_some_and(|(_, tys)| tys.iter().all(|t| !is_heap_ty(t))))
    }

    pub(crate) fn try_lower_variant_ctor(&mut self, value: &IrExpr) -> Option<ValueId> {
        let (ctor_name, args) = self.variant_ctor_name_and_ordered_args(value)?;
        let (tag, slot_count, arity, type_name) = {
            let (ty, layout, case) = self.variant_layouts.lookup_ctor_for(&ctor_name, &value.ty)?;
            (case.tag as i64, layout.slot_count, case.fields.len(), ty.to_string())
        };
        if args.len() != arity {
            return None;
        }
        let needs_rec = self
            .variant_layouts
            .needs_recursive_drop(&type_name, &|rn| {
                crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
            });
        let mut field_vals: Vec<(ValueId, bool )> = Vec::with_capacity(args.len());
        for arg in &args {
            field_vals.push(self.lower_variant_ctor_field(arg, needs_rec)?);
        }
        if field_vals.iter().all(|(_, is_heap)| !is_heap) {
            return Some(self.emit_all_scalar_variant_ctor_block(
                tag, slot_count, &field_vals, needs_rec, type_name,
            ));
        }
        Some(self.emit_heap_field_variant_ctor_block(tag, slot_count, field_vals, needs_rec, type_name))
    }

    fn variant_ctor_name_and_ordered_args(
        &self,
        value: &IrExpr,
    ) -> Option<(String, Vec<IrExpr>)> {
        match &value.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                Some((name.as_str().to_string(), args.clone()))
            }
            IrExprKind::Record { name: Some(ctor), fields }
                if self.variant_layouts.is_ctor_for(ctor.as_str(), &value.ty) =>
            {
                let ctor_s = ctor.as_str().to_string();
                let (case_fields, defaults_key) = {
                    let (owner, _, case) = self.variant_layouts.lookup_ctor_for(&ctor_s, &value.ty)?;
                    (case.fields.clone(), format!("{owner}::{}", case.ctor))
                };
                let mut ordered = Vec::with_capacity(case_fields.len());
                for (fname, _) in &case_fields {
                    let e = match fields.iter().find(|(n, _)| n == fname) {
                        Some((_, e)) => e.clone(),
                        Option::None => {
                            let d = self
                                .variant_layouts
                                .ctor_field_defaults
                                .get(&defaults_key)
                                .and_then(|m| m.get(fname.as_str()))?;
                            if crate::lower::expr_contains_call(d) {
                                return Option::None;
                            }
                            d.clone()
                        }
                    };
                    ordered.push(e);
                }
                Some((ctor_s, ordered))
            }
            _ => None,
        }
    }

    fn lower_variant_ctor_field(&mut self, arg: &IrExpr, needs_rec: bool) -> Option<(ValueId, bool)> {
        if self.variant_layouts.field_is_variant(&arg.ty) {
            let is_ctor_call = matches!(
                &arg.kind,
                IrExprKind::Call { target: CallTarget::Named { name }, .. }
                    if self.variant_layouts.is_ctor_for(name.as_str(), &arg.ty)
            ) || matches!(
                &arg.kind,
                IrExprKind::Record { name: Some(n), .. }
                    if self.variant_layouts.is_ctor_for(n.as_str(), &arg.ty)
            );
            let v = if is_ctor_call {
                self.try_lower_variant_ctor(arg)?
            } else {
                self.lower_owned_heap_field(arg)?
            };
            return Some((v, true));
        }
        if matches!(arg.ty, Ty::String) || (matches!(arg.ty, Ty::Bytes) && !needs_rec) {
            let obj = self.lower_owned_heap_field(arg)?;
            return Some((obj, true));
        }
        if self.ctor_field_native_owned_map(&arg.ty) {
            let obj = self.lower_owned_heap_field(arg)?;
            return Some((obj, true));
        }
        if self.ctor_list_field_drop_freeable(&arg.ty) {
            let obj = self.lower_owned_heap_field(arg)?;
            return Some((obj, true));
        }
        if (matches!(&arg.ty, Ty::Named(..) | Ty::Record { .. })
            || matches!(&arg.ty, Ty::Tuple(..)))
            && self.aggregate_field_tys(&arg.ty).is_some()
        {
            let obj = match &arg.kind {
                IrExprKind::Record { .. } => self
                    .try_lower_record_construct(arg)
                    .or_else(|| self.try_lower_scalar_record_construct(arg))?,
                _ => self.lower_owned_heap_field(arg)?,
            };
            return Some((obj, true));
        }
        self.lower_variant_ctor_field_tail(arg)
    }
}
