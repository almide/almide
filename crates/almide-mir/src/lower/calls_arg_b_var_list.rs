impl LowerCtx {
    pub(crate) fn try_lower_heap_var_list_literal(&mut self, a: &IrExpr) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        let IrExprKind::List { elements } = &a.kind else { return None };
        if elements.is_empty() {
            return None;
        }
        let elem_ty = match &a.ty {
            Ty::Applied(TypeConstructorId::List, ts) if ts.len() == 1 => &ts[0],
            _ => return None,
        };
        let flat_content = matches!(elem_ty, Ty::String | Ty::Bytes)
            || matches!(elem_ty,
                Ty::Applied(TypeConstructorId::Bytes, _))
            || matches!(elem_ty,
                Ty::Applied(TypeConstructorId::List, inner)
                    if inner.len() == 1
                        && (!is_heap_ty(&inner[0])
                            || self.aggregate_field_tys(&inner[0])
                                .and_then(|(_, tys)| crate::lower::layout::scalar_slots(&tys))
                                .is_some()))
            || self
                .aggregate_field_tys(elem_ty)
                .and_then(|(_, tys)| crate::lower::layout::scalar_slots(&tys))
                .is_some();
        let one_exact = |t: &Ty| !is_heap_ty(t)
            || matches!(t, Ty::String | Ty::Bytes)
            || crate::lower::is_flat_scalar_block_ty(t)
            || crate::lower::lenlist_elem_class(t)
                == Some(crate::lower::CtorElemClass::Flat);
        let routable_map = self.map_named_value_drop(elem_ty).is_some()
            || crate::lower::is_map_hval_ty(elem_ty)
            || crate::lower::is_map_ivh_ty(elem_ty)
            || crate::lower::is_map_msv_ty(elem_ty)
            || crate::lower::is_map_mlo_ty(elem_ty)
            || matches!(elem_ty,
                Ty::Applied(TypeConstructorId::Map, a)
                    if a.len() == 2 && one_exact(&a[0]) && one_exact(&a[1]))
            || matches!(elem_ty,
                Ty::Applied(TypeConstructorId::Result, a)
                    if a.len() == 2 && matches!(a[1], Ty::String) && one_exact(&a[0]))
            ;
        if !flat_content && !routable_map {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let mut handles: Vec<ValueId> = Vec::with_capacity(elements.len());
        for e in elements {
            let Some(src) = self.heap_view_slot_handle(e) else {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            };
            handles.push(src);
        }
        let n = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: n, value: elements.len() as i64 });
        let list = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: list,
            repr: Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: Init::DynListStr { len: n },
        });
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(h), args: vec![list] });
        for (i, src) in handles.into_iter().enumerate() {
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: 12 + (i as i64) * 8 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off });
            let oh = self.fresh_value();
            self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(oh), args: vec![src] });
            self.ops.push(Op::Prim {
                kind: crate::PrimKind::Store { width: 8 },
                dst: None,
                args: vec![addr, oh],
            });
        }
        self.live_heap_handles.push(list);
        Some(list)
    }
}
