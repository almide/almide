impl LowerCtx {
    fn classify_list_elem_drop(&self, elem_ty: &Ty) -> Option<ListElemDrop> {
        self.classify_elem_drop_heads(elem_ty)
            .or_else(|| self.classify_elem_drop_pairs(elem_ty))
            .or_else(|| self.classify_elem_drop_containers(elem_ty))
            .or_else(|| {
                crate::lower::is_anon_tuple_list_elem(elem_ty)
                    .then(|| ListElemDrop::AnonTuple(crate::lower::anon_tuple_drop_name(elem_ty)))
            })
            .or_else(|| {
                use almide_lang::types::constructor::TypeConstructorId as TC;
                let heap_ctor = matches!(elem_ty, Ty::Applied(TC::Option | TC::Result | TC::Map, a)
                    if a.iter().any(is_heap_ty)
                        && a.iter().all(|t| !is_heap_ty(t) || self.bang_tuple_slots_typed(t)));
                (crate::lower::owned_tco_slots()
                    && (heap_ctor
                        || ((crate::lower::tuple_needs_recursive_drop(elem_ty) || crate::lower::is_heap_list_ty(elem_ty))
                            && self.bang_tuple_slots_typed(elem_ty))))
                .then(|| ListElemDrop::AnonTuple(crate::lower::anon_tuple_drop_name(elem_ty)))
            })
    }

    fn classify_elem_drop_heads(&self, elem_ty: &Ty) -> Option<ListElemDrop> {
        if let Some(rname) = self.record_or_anon_drop_type_name(elem_ty) {
            return Some(ListElemDrop::Record(rname));
        }
        if is_heap_ty(elem_ty) && !matches!(elem_ty, Ty::Tuple(_)) {
            let rich = self.variant_layouts.is_rich_variant_ty(elem_ty, &|rn| {
                crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
            });
            if let Some(vname) = rich {
                return Some(ListElemDrop::Record(vname));
            }
            if self.custom_variant_type_name(elem_ty).is_some() {
                return Some(ListElemDrop::CtorFlat);
            }
        }
        if crate::lower::owned_tco_slots() {
            if let Ty::Named(name, args) = elem_ty {
                if args.is_empty() {
                    if let Some(runtime) = crate::native_runtime_types::RuntimeType::of(name.as_str()) {
                        return Some(ListElemDrop::Record(runtime.0.to_owned()));
                    }
                }
            }
        }
        None
    }

    fn classify_elem_drop_pairs(&self, elem_ty: &Ty) -> Option<ListElemDrop> {
        if matches!(elem_ty,
            Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String)
                && (matches!(tys[1], Ty::String)
                    || matches!(&tys[1],
                        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, b)
                            if b.len() == 1 && !is_heap_ty(&b[0]))
                    || crate::lower::lenlist_elem_class(&tys[1])
                        == Some(crate::lower::CtorElemClass::Flat)))
        {
            return Some(ListElemDrop::StrStr);
        }
        if matches!(elem_ty, Ty::Tuple(tys)
            if tys.len() == 2
                && is_heap_ty(&tys[0])
                && is_heap_ty(&tys[1])
                && self.is_flat_heap_tuple_slot(&tys[0])
                && self.is_flat_heap_tuple_slot(&tys[1]))
        {
            return Some(ListElemDrop::StrStr);
        }
        if matches!(elem_ty, Ty::Tuple(tys) if tys.len() == 2 && self.is_flat_heap_tuple_slot(&tys[0]) && is_heap_ty(&tys[0]) && !is_heap_ty(&tys[1]))
        {
            return Some(ListElemDrop::StrInt);
        }
        if matches!(elem_ty, Ty::Tuple(tys) if tys.len() == 2 && !is_heap_ty(&tys[0]) && self.is_flat_heap_tuple_slot(&tys[1]) && is_heap_ty(&tys[1]))
        {
            return Some(ListElemDrop::IntStr);
        }
        self.classify_elem_drop_str_keyed_pairs(elem_ty)
    }

    fn classify_elem_drop_str_keyed_pairs(&self, elem_ty: &Ty) -> Option<ListElemDrop> {
        let Ty::Tuple(tys) = elem_ty else { return None };
        let [k, v] = &tys[..] else { return None };
        if matches!(k, Ty::String) {
            return self.str_keyed_pair_drop(v);
        }
        if is_heap_ty(v) {
            return None;
        }
        Some(ListElemDrop::RecordInt(self.record_or_anon_drop_type_name(k)?))
    }

    fn str_keyed_pair_drop(&self, v: &Ty) -> Option<ListElemDrop> {
        use almide_lang::types::constructor::TypeConstructorId;
        if matches!(v, Ty::Applied(TypeConstructorId::Map, b)
            if b.len() == 2 && matches!(b[0], Ty::String) && matches!(b[1], Ty::String))
        {
            return Some(ListElemDrop::StrMapStr);
        }
        if is_msb_pair_value(v) {
            return Some(ListElemDrop::StrMapSkv);
        }
        if matches!(v, Ty::Applied(TypeConstructorId::List, b)
            if b.len() == 1
                && matches!(&b[0], Ty::Applied(TypeConstructorId::Option, o)
                    if o.len() == 1 && matches!(o[0], Ty::Int)))
        {
            return Some(ListElemDrop::StrListOpt);
        }
        if matches!(v, Ty::Fn { .. }) {
            return Some(ListElemDrop::StrClosure);
        }
        if !is_heap_ty(v) || self.is_flat_heap_tuple_slot(v) {
            return None;
        }
        Some(ListElemDrop::StrVariant(self.custom_variant_type_name(v)?))
    }

    fn classify_elem_drop_containers(&self, elem_ty: &Ty) -> Option<ListElemDrop> {
        if matches!(elem_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List
                | almide_lang::types::constructor::TypeConstructorId::Set, i)
                if i.len() == 1 && matches!(i[0], Ty::String))
        {
            return Some(ListElemDrop::ListStr);
        }
        if matches!(elem_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, kv)
                if kv.len() == 2 && matches!(kv[0], Ty::String)
                    && matches!(&kv[1],
                        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, b)
                            if b.len() == 1 && matches!(b[0], Ty::Int)))
        {
            return Some(ListElemDrop::MapHval);
        }
        if crate::lower::is_map_mlo_ty(elem_ty) {
            return Some(ListElemDrop::MapMlo);
        }
        if matches!(elem_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, b)
                if b.len() == 1 && !is_heap_ty(&b[0]))
        {
            return Some(ListElemDrop::ScalarAggregate);
        }
        if matches!(elem_ty, Ty::Tuple(tys) if !tys.is_empty() && tys.iter().all(|t| !is_heap_ty(t)))
        {
            return Some(ListElemDrop::ScalarAggregate);
        }
        self.classify_elem_drop_map_options(elem_ty)
    }

    fn register_list_drop_kind(&mut self, dst: ValueId, kind: ListElemDrop) {
        match kind {
            ListElemDrop::StrStr => {
                self.value_drops.entry(dst).or_default().str_str_elems = true;
            }
            ListElemDrop::ScalarAggregate | ListElemDrop::CtorFlat => {
                self.value_drops.entry(dst).or_default().flat_elems = true;
            }
            ListElemDrop::ListStr => {
                self.value_drops.entry(dst).or_default().list_list_str = true;
            }
            other => {
                let name = drop_route_name(other);
                self.value_drops.entry(dst).or_default().named_route = Some(name);
            }
        }
    }

    pub(crate) fn try_lower_record_list_literal_as(
        &mut self,
        value: &IrExpr,
        forced_elem: Option<&Ty>,
    ) -> Option<ValueId> {
        use crate::{IntOp, PrimKind};
        use almide_lang::types::constructor::TypeConstructorId;
        let IrExprKind::List { elements } = &value.kind else { return None };
        if elements.is_empty() {
            return None;
        }
        let elem_ty = match forced_elem {
            Some(t) => t.clone(),
            None => match &value.ty {
                Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => a[0].clone(),
                _ => return None,
            },
        };
        let Some(kind) = self.classify_list_elem_drop(&elem_ty) else {
            crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[record-list] no drop class: {elem_ty:?}"));
            return None;
        };
        let mut objs: Vec<ValueId> = Vec::with_capacity(elements.len());
        for e in elements {
            if let Some(obj) = self.lower_record_list_element(e, forced_elem, &elem_ty, kind.clone())? {
                objs.push(obj);
            }
        }
        let n = elements.len();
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
        for (i, obj) in objs.into_iter().enumerate() {
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: layout::slot_offset(i) as i64 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            let handle = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![obj] });
            self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![addr, handle] });
            self.ops.push(Op::Consume { v: obj });
            self.live_heap_handles.retain(|x| *x != obj);
        }
        self.register_list_drop_kind(dst, kind);
        self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(
            &Ty::Applied(TypeConstructorId::List, vec![elem_ty].into())));
        self.materialized_lists.insert(dst);
        self.live_heap_handles.push(dst);
        Some(dst)
    }

    pub(crate) fn try_lower_record_list_literal_tail(&mut self, value: &IrExpr) -> Option<ValueId> {
        let dst = self.try_lower_record_list_literal(value)?;
        self.live_heap_handles.retain(|h| *h != dst);
        Some(dst)
    }

    fn spread_base_block(&mut self, base: &IrExpr) -> Option<ValueId> {
        let resolved = match &base.kind {
            IrExprKind::Var { id } if is_heap_ty(&base.ty) => {
                let src = self.value_or_global(*id).ok()?;
                if !self.materialized_aggregates.contains(&src) && !self.param_values.contains(&src) {
                    crate::trace::trace("ALMIDE_DBG_ELEM", || {
                        format!("[spread] base Var {id:?} not a materialized aggregate")
                    });
                    return None;
                }
                src
            }
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                if is_heap_ty(&base.ty) =>
            {
                self.try_lower_heap_field_borrow(base)?
            }
            _ => {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!(
                        "[spread] base kind {} (ty {:?}) outside the Var/Member subset",
                        crate::lower::kind_name(&base.kind),
                        base.ty
                    )
                });
                return None;
            }
                };
        Some(resolved)
    }

    pub(crate) fn try_lower_spread_record_construct(&mut self, value: &IrExpr) -> Option<ValueId> {
        use crate::{IntOp, PrimKind};
        let IrExprKind::SpreadRecord { base, fields } = &value.kind else {
            return None;
        };
        let Some((names, tys)) = self.aggregate_field_tys(&value.ty) else {
            crate::trace::trace("ALMIDE_DBG_ELEM", || {
                format!("[spread] no aggregate layout for ty {:?}", value.ty)
            });
            return None;
        };
        let n = tys.len();
        if n == 0 || names.len() != n {
            return None;
        }
        let base_block = self.spread_base_block(base)?;
        let mut overrides: Vec<Option<&IrExpr>> = vec![None; n];
        for (name, expr) in fields {
            let idx = names.iter().position(|nm| nm == name)?;
            overrides[idx] = Some(expr);
        }
        let heap_slots: Vec<usize> = (0..n).filter(|&i| is_heap_ty(&tys[i])).collect();
        let mut override_vals: Vec<Option<(ValueId, bool)>> = vec![None; n];
        for (i, ov) in overrides.iter().enumerate() {
            if let Some(expr) = ov {
                if is_heap_ty(&tys[i]) {
                    let Some(obj) = self
                        .lower_owned_heap_field(expr)
                        .or_else(|| self.record_field_ctor_fallback(expr))
                    else {
                        crate::trace::trace("ALMIDE_DBG_ELEM", || {
                            format!(
                                "[spread] heap override {} ({}) declined",
                                names[i].as_str(),
                                crate::lower::kind_name(&expr.kind)
                            )
                        });
                        return None;
                    };
                    override_vals[i] = Some((obj, true));
                } else {
                    let Some(v) = self.lower_scalar_value(expr) else {
                        crate::trace::trace("ALMIDE_DBG_ELEM", || {
                            format!(
                                "[spread] scalar override {} ({}) declined",
                                names[i].as_str(),
                                crate::lower::kind_name(&expr.kind)
                            )
                        });
                        return None;
                    };
                    override_vals[i] = Some((v, false));
                }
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
        let bh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(bh), args: vec![base_block] });
        for i in 0..n {
            let is_heap = is_heap_ty(&tys[i]);
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: layout::slot_offset(i) as i64 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            let (slot_val, consume_owned) = match override_vals[i].take() {
                Some((v, true)) => {
                    let handle = self.fresh_value();
                    self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![v] });
                    (handle, Some(v))
                }
                Some((v, false)) => (v, None),
                None => {
                    let baddr = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: baddr, op: IntOp::Add, a: bh, b: off });
                    if is_heap {
                        let borrowed = self.fresh_value();
                        self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(borrowed), args: vec![baddr] });
                        let owned = self.fresh_value();
                        self.ops.push(Op::Dup { dst: owned, src: borrowed });
                        self.live_heap_handles.push(owned);
                        let handle = self.fresh_value();
                        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![owned] });
                        (handle, Some(owned))
                    } else {
                        let v = self.fresh_value();
                        self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(v), args: vec![baddr] });
                        (v, None)
                    }
                }
            };
            self.ops.push(Op::Prim {
                kind: PrimKind::Store { width: 8 },
                dst: None,
                args: vec![addr, slot_val],
            });
            if let Some(v) = consume_owned {
                self.ops.push(Op::Consume { v });
                self.live_heap_handles.retain(|x| *x != v);
            }
        }
        if !heap_slots.is_empty() {
            self.record_masks.insert(dst, heap_slots);
        }
        self.materialized_aggregates.insert(dst);
        Some(dst)
    }
}

fn drop_route_name(kind: ListElemDrop) -> String {
    match kind {
        ListElemDrop::Record(rname) | ListElemDrop::AnonTuple(rname) => format!("list_{rname}"),
        ListElemDrop::StrInt => "list_str_int".to_string(),
        ListElemDrop::IntStr => "list_int_str".to_string(),
        ListElemDrop::StrMapStr => "list_str_mss".to_string(),
        ListElemDrop::StrMapSkv => "list_str_msb".to_string(),
        ListElemDrop::OptMapSkv => "list_omb".to_string(),
        ListElemDrop::MapSkv => "list_mb".to_string(),
        ListElemDrop::StrListOpt => "list_str_mlo".to_string(),
        ListElemDrop::MapMlo => "list_map_mlo".to_string(),
        ListElemDrop::MapHval => "list_map_hval".to_string(),
        ListElemDrop::CtorLenLoop => "list_lenlist".to_string(),
        ListElemDrop::Closure => "list_closure".to_string(),
        ListElemDrop::StrClosure => "list_str_clo".to_string(),
        ListElemDrop::RecordInt(rname) => format!("list_{}_int", drop_fn_ident(&rname)),
        ListElemDrop::OptRecord(rname) => format!("list_opt_{}", drop_fn_ident(&rname)),
        ListElemDrop::StrVariant(vname) => format!("list_str_{}", drop_fn_ident(&vname)),
        ListElemDrop::StrStr
        | ListElemDrop::ScalarAggregate
        | ListElemDrop::CtorFlat
        | ListElemDrop::ListStr => {
            unreachable!("set-routed kinds are registered directly")
        }
    }
}

fn is_msb_pair_value(v: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(v, Ty::Applied(TypeConstructorId::Map, b)
        if b.len() == 2 && matches!(b[0], Ty::String)
            && matches!(b[1], Ty::Bool | Ty::Int | Ty::Float))
        || matches!(v, Ty::Applied(TypeConstructorId::Option, o)
            if o.len() == 1 && matches!(o[0], Ty::String))
        || matches!(v, Ty::Applied(TypeConstructorId::Result, e)
            if e.len() == 2 && matches!(e[1], Ty::String)
                && (!is_heap_ty(&e[0]) || matches!(e[0], Ty::String)))
        || matches!(v, Ty::Tuple(ts) if !ts.is_empty() && ts.iter().all(|t| matches!(t, Ty::String)))
}

impl LowerCtx {
    pub(super) fn try_lower_owned_list_concat(&mut self, value: &IrExpr, left: &IrExpr,
        right: &IrExpr, elem: &Ty) -> Option<ValueId> {
        if !crate::lower::owned_tco_slots() { return None; }
        let kind = self.classify_list_elem_drop(elem)?;
        self.speculate_bindings(|ctx| {
            let lhs = match ctx.concat_left_in_place(left, right) {
                Some(slot) => slot,
                None => ctx.lower_owned_binding(left)?,
            };
            let rhs = ctx.lower_owned_binding(right)?;
            let args = vec![CallArg::Handle(lhs), CallArg::Handle(rhs)];
            let dst = ctx.fresh_value();
            ctx.ops.push(Op::CallFn { dst: Some(dst), name: crate::lower::LIST_CONCAT_RC.into(),
                args, result: Some(Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }) });
            ctx.register_list_drop_kind(dst, kind);
            ctx.materialized_lists.insert(dst);
            ctx.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&value.ty));
            Some(dst)
        })
    }
}

include!("binds_p3_b_map_options.rs");
