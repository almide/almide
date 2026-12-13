impl LowerCtx {
    fn lower_variant_ctor_field_tail(&mut self, arg: &IrExpr) -> Option<(ValueId, bool)> {
        if crate::lower::owned_tco_slots()
            && matches!(&arg.ty, Ty::Named(name, args) if args.is_empty()
                && crate::native_runtime_types::RuntimeType::of(name.as_str()).is_some())
        {
            return self.lower_owned_heap_field(arg).map(|v| (v, true));
        }
        if crate::lower::owned_tco_slots()
            && matches!(&arg.ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1
                    && (self.aggregate_field_tys(&a[0]).is_some() || self.variant_layouts.field_is_variant(&a[0])))
        {
            return self.lower_owned_heap_field(arg).map(|v| (v, true));
        }
        if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a) = &arg.ty {
            if a.len() == 1 && self.option_payload_drop_exact(&a[0]) {
                let obj = self
                    .try_lower_option_ctor(arg, &arg.ty)
                    .or_else(|| self.lower_owned_heap_field(arg))?;
                return Some((obj, true));
            }
            if a.len() == 1 && is_heap_ty(&a[0]) {
                return None;
            }
        }
        if matches!(&arg.ty, Ty::Fn { .. }) {
            let obj = self.lower_owned_heap_field(arg)?;
            return Some((obj, true));
        }
        if is_heap_ty(&arg.ty) {
            return None;
        }
        let v = self.lower_scalar_value(arg)?;
        Some((v, false))
    }

    fn emit_all_scalar_variant_ctor_block(
        &mut self,
        tag: i64,
        slot_count: usize,
        field_vals: &[(ValueId, bool)],
        needs_rec: bool,
        type_name: String,
    ) -> ValueId {
        let tagv = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: tagv, value: tag });
        let mut slot_vals: Vec<ValueId> = Vec::with_capacity(slot_count);
        slot_vals.push(tagv);
        for (v, _) in field_vals {
            slot_vals.push(*v);
        }
        while slot_vals.len() < slot_count {
            let z = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: z, value: 0 });
            slot_vals.push(z);
        }
        let dst = self.fresh_value();
        self.ops.push(Op::ListLit { dst, elems: slot_vals });
        self.aggregate_blocks.insert(dst, type_name.clone());
        if needs_rec {
            self.value_drops.entry(dst).or_default().named_route = Some(type_name);
        }
        self.materialized_aggregates.insert(dst);
        dst
    }

    fn emit_heap_field_variant_ctor_block(
        &mut self,
        tag: i64,
        slot_count: usize,
        field_vals: Vec<(ValueId, bool)>,
        needs_rec: bool,
        type_name: String,
    ) -> ValueId {
        use crate::{IntOp, PrimKind};
        let len = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: len, value: slot_count as i64 });
        let dst = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len },
        });
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![dst] });
        let tagv = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: tagv, value: tag });
        let store_addr = |s: &mut Self, slot: usize| {
            let off = s.fresh_value();
            s.ops.push(Op::ConstInt { dst: off, value: layout::slot_offset(slot) as i64 });
            let addr = s.fresh_value();
            s.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            addr
        };
        let addr0 = store_addr(self, 0);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![addr0, tagv] });
        let mut heap_slots: Vec<usize> = Vec::new();
        for (i, (v, is_heap)) in field_vals.into_iter().enumerate() {
            let slot = 1 + i;
            let addr = store_addr(self, slot);
            let store_val = if is_heap {
                let handle = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![v] });
                handle
            } else {
                v
            };
            self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![addr, store_val] });
            if is_heap {
                self.ops.push(Op::Consume { v });
                self.live_heap_handles.retain(|x| *x != v);
                heap_slots.push(slot);
            }
        }
        self.aggregate_blocks.insert(dst, type_name.clone());
        if needs_rec {
            self.value_drops.entry(dst).or_default().named_route = Some(type_name);
        } else if !heap_slots.is_empty() {
            self.record_masks.insert(dst, heap_slots);
        }
        self.materialized_aggregates.insert(dst);
        dst
    }

    fn record_field_ctor_fallback(&mut self, expr: &IrExpr) -> Option<ValueId> {
        if !matches!(
            expr.kind,
            IrExprKind::OptionSome { .. }
                | IrExprKind::OptionNone
                | IrExprKind::ResultOk { .. }
                | IrExprKind::ResultErr { .. }
        ) {
            return None;
        }
        let tmp = self.fresh_synth_var();
        if self.lower_bind(tmp, &expr.ty, expr).is_err() {
            return None;
        }
        if self
            .value_of
            .get(&tmp)
            .is_some_and(|v| self.deferred_opaque_binds.contains(v))
        {
            return None;
        }
        let synth = IrExpr {
            kind: IrExprKind::Var { id: tmp },
            ty: expr.ty.clone(),
            span: expr.span.clone(),
            def_id: None,
        };
        self.lower_owned_heap_field(&synth)
    }

    pub(crate) fn try_lower_record_construct(&mut self, value: &IrExpr) -> Option<ValueId> {
        let IrExprKind::Record { fields, .. } = &value.kind else {
            return None;
        };
        if let IrExprKind::Record { name: Some(n), .. } = &value.kind {
            if self.variant_layouts.is_ctor_for(n.as_str(), &value.ty) {
                return self.try_lower_variant_ctor(value);
            }
        }
        let Some((names, tys)) = self.aggregate_field_tys(&value.ty) else {
            crate::trace::trace("ALMIDE_DBG_ELEM", || {
                format!("[rec-construct] no aggregate layout for ty {:?}", value.ty)
            });
            return None;
        };
        if tys.is_empty() {
            return None;
        }
        let fields = self.record_fields_with_declared_defaults(&value.ty, &names, fields);
        let n = tys.len();
        let heap_slots = self.record_heap_slot_mask(&names, &tys, &fields)?;
        let slots = self.lower_record_field_slots(&names, &tys, &fields)?;
        let dst = self.emit_record_slot_block(n, slots);
        self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&value.ty));
        self.record_masks.insert(dst, heap_slots);
        self.materialized_aggregates.insert(dst);
        if let Some(name) = self.record_drop_type_name(&value.ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(name);
        }
        Some(dst)
    }

    fn record_fields_with_declared_defaults(
        &self, value_ty: &Ty, names: &[Sym], fields: &[(Sym, IrExpr)],
    ) -> Vec<(Sym, IrExpr)> {
        let mut fields = fields.to_vec();
        if let Ty::Named(rec_name, _) = value_ty {
            if let Some(defs) = self
                .variant_layouts
                .ctor_field_defaults
                .get(rec_name.as_str())
                .cloned()
            {
                for nm in names {
                    if fields.iter().any(|(fname, _)| fname == nm) {
                        continue;
                    }
                    if let Some(d) = defs.get(nm.as_str()) {
                        if !crate::lower::expr_contains_call(d) {
                            fields.push((*nm, d.clone()));
                        }
                    }
                }
            }
        }
        fields
    }

    fn record_heap_slot_mask(
        &self, names: &[Sym], tys: &[Ty], fields: &[(Sym, IrExpr)],
    ) -> Option<Vec<usize>> {
        let n = tys.len();
        let mut field_heap: Vec<Option<bool>> = vec![None; n];
        for (name, expr) in fields {
            let idx = names.iter().position(|n| n == name)?;
            field_heap[idx] = Some(is_heap_ty(&expr.ty));
        }
        for i in 0..n {
            if field_heap[i].is_none() && is_heap_ty(&tys[i]) {
                return None;
            }
        }
        let heap_slots: Vec<usize> =
            (0..n).filter(|&i| field_heap[i] == Some(true)).collect();
        if heap_slots.is_empty() {
            return None;
        }
        Some(heap_slots)
    }

    fn lower_record_field_slots(
        &mut self, names: &[Sym], tys: &[Ty], fields: &[(Sym, IrExpr)],
    ) -> Option<Vec<(usize, ValueId, bool)>> {
        let mut slots: Vec<(usize, ValueId, bool)> = Vec::with_capacity(fields.len());
        for (name, expr) in fields {
            let idx = names.iter().position(|n| n == name)?;
            let mut literal = expr.clone();
            self.contextualize_record_field_literal(&mut literal, &tys[idx]);
            let expr = &literal;
            let is_heap = is_heap_ty(&expr.ty);
            if is_heap {
                let Some(obj) = self
                    .lower_owned_heap_field(expr)
                    .or_else(|| self.record_field_ctor_fallback(expr))
                else {
                    crate::trace::trace("ALMIDE_DBG_ELEM", || {
                        format!(
                            "[rec-construct] heap field {} ({}) declined",
                            name.as_str(),
                            crate::lower::kind_name(&expr.kind)
                        )
                    });
                    return None;
                };
                slots.push((idx, obj, true));
            } else {
                let Some(v) = self.lower_scalar_value(expr) else {
                    crate::trace::trace("ALMIDE_DBG_ELEM", || {
                        format!(
                            "[rec-construct] scalar field {} ({}) declined",
                            name.as_str(),
                            crate::lower::kind_name(&expr.kind)
                        )
                    });
                    return None;
                };
                slots.push((idx, v, false));
            }
        }
        Some(slots)
    }

    fn contextualize_record_field_literal(&self, value: &mut IrExpr, expected: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId as C;
        if expected.has_unresolved_deep() { return; }
        match (&mut value.kind, expected) {
            (IrExprKind::Record { .. }, Ty::Named(_, args))
                if args.is_empty() && self.custom_variant_type_name(expected).is_none()
                    && self.aggregate_field_tys(expected).is_some() => {
                value.ty = expected.clone();
            }
            (IrExprKind::List { elements }, Ty::Applied(C::List, args)) if args.len() == 1 => {
                for e in elements { self.contextualize_record_field_literal(e, &args[0]); }
                value.ty = expected.clone();
            }
            (IrExprKind::OptionSome { expr }, Ty::Applied(C::Option, args)) if args.len() == 1 => {
                self.contextualize_record_field_literal(expr, &args[0]);
                value.ty = expected.clone();
            }
            (IrExprKind::OptionNone, Ty::Applied(C::Option, args)) if args.len() == 1 => {
                value.ty = expected.clone();
            }
            (IrExprKind::Tuple { elements }, Ty::Tuple(tys)) if elements.len() == tys.len() => {
                for (e, ty) in elements.iter_mut().zip(tys.iter()) { self.contextualize_record_field_literal(e, ty); }
                value.ty = expected.clone();
            }
            _ => {}
        }
    }

    fn emit_record_slot_block(&mut self, n: usize, slots: Vec<(usize, ValueId, bool)>) -> ValueId {
        use crate::{IntOp, PrimKind};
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
        for (idx, v, is_heap) in slots {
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
        dst
    }

    pub(crate) fn try_lower_record_list_literal(&mut self, value: &IrExpr) -> Option<ValueId> {
        self.try_lower_record_list_literal_as(value, None)
    }
}
