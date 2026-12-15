enum ListElemArm {
    Built(ValueId),
    Decline,
    Fallthrough,
}

impl LowerCtx {
    fn lower_list_index_element(&mut self, e: &IrExpr) -> Option<ValueId> {
        use crate::PrimKind;
        let IrExprKind::IndexAccess { object, index } = &e.kind else { return None };
        if !crate::lower::is_heap_ty(&e.ty) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let container = match self.lower_call_args(std::slice::from_ref(&**object)) {
            Ok(args) => match args.into_iter().next() {
                Some(crate::CallArg::Handle(v)) => v,
                _ => {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            },
            Err(_) => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
        };
        let Some(idx) = self.lower_scalar_value(index) else {
            self.ops.truncate(ops_mark);
            self.live_heap_handles.truncate(lhh_mark);
            return None;
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![container] });
        let addr = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::ElemAddr, dst: Some(addr), args: vec![h, idx] });
        let borrowed = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(borrowed), args: vec![addr] });
        let owned = self.fresh_value();
        self.ops.push(Op::Dup { dst: owned, src: borrowed });
        Some(owned)
    }

    fn lower_record_list_element(
        &mut self,
        e: &IrExpr,
        forced_elem: Option<&Ty>,
        elem_ty: &Ty,
        kind: ListElemDrop,
    ) -> Option<Option<ValueId>> {
        
        let forced_e;
        let e_ref = match forced_elem {
            Some(ft) if matches!(e.kind, IrExprKind::Record { .. }) => {
                forced_e = IrExpr { ty: ft.clone(), ..e.clone() };
                &forced_e
            }
            _ => e,
        };
        if matches!(e_ref.kind, IrExprKind::Block { .. }) {
            return self.lower_block_list_element(e_ref, forced_elem, elem_ty, kind);
        }
        if matches!(e_ref.kind, IrExprKind::IndexAccess { .. }) {
            if let Some(obj) = self.lower_list_index_element(e_ref) {
                return self.track_list_element_handle(obj);
            }
            return None;
        }
        if matches!(e_ref.kind, IrExprKind::UnwrapOr { .. }) {
            return self.lower_unwrap_or_list_element(e_ref, forced_elem, elem_ty, kind);
        }
        self.lower_shaped_list_element(e_ref, elem_ty, &kind)
    }

    fn lower_shaped_list_element(
        &mut self,
        e_ref: &IrExpr,
        elem_ty: &Ty,
        kind: &ListElemDrop,
    ) -> Option<Option<ValueId>> {
        match self.lower_classified_list_element(e_ref, elem_ty, kind) {
            ListElemArm::Built(obj) => return self.track_list_element_handle(obj),
            ListElemArm::Decline => return None,
            ListElemArm::Fallthrough => {}
        }
        Some(Some(self.lower_owned_heap_field(e_ref)?))
    }

    fn lower_unwrap_or_list_element(
        &mut self,
        e_ref: &IrExpr,
        forced_elem: Option<&Ty>,
        elem_ty: &Ty,
        kind: ListElemDrop,
    ) -> Option<Option<ValueId>> {
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        if let Some(out) = self.lower_shaped_list_element(e_ref, elem_ty, &kind) {
            return Some(out);
        }
        self.ops.truncate(ops_mark);
        self.live_heap_handles.truncate(lhh_mark);
        self.lifted.truncate(lifted_mark);
        if !crate::lower::is_heap_ty(&e_ref.ty) {
            return None;
        }
        let tmp = self.fresh_synth_var();
        let bound = self.lower_bind(tmp, &e_ref.ty, e_ref).is_ok()
            && !self
                .value_of
                .get(&tmp)
                .is_some_and(|v| self.deferred_opaque_binds.contains(v));
        if !bound {
            self.ops.truncate(ops_mark);
            self.live_heap_handles.truncate(lhh_mark);
            self.lifted.truncate(lifted_mark);
            self.value_of.remove(&tmp);
            return None;
        }
        let synth = IrExpr {
            kind: IrExprKind::Var { id: tmp },
            ty: e_ref.ty.clone(),
            span: e_ref.span,
            def_id: None,
        };
        self.lower_record_list_element(&synth, forced_elem, elem_ty, kind)
    }

    fn track_list_element_handle(&mut self, obj: ValueId) -> Option<Option<ValueId>> {
        if !self.live_heap_handles.contains(&obj) {
            self.live_heap_handles.push(obj);
        }
        Some(Some(obj))
    }

    fn lower_classified_list_element(
        &mut self,
        e_ref: &IrExpr,
        elem_ty: &Ty,
        kind: &ListElemDrop,
    ) -> ListElemArm {
        match kind {
            ListElemDrop::ListStr => self.lower_inner_str_list_element(e_ref, elem_ty),
            ListElemDrop::ScalarAggregate => self.lower_scalar_aggregate_element(e_ref),
            ListElemDrop::RecordInt(_) => self.lower_record_int_tuple_element(e_ref, elem_ty),
            ListElemDrop::StrInt
            | ListElemDrop::IntStr
            | ListElemDrop::StrVariant(_)
            | ListElemDrop::StrMapStr
            | ListElemDrop::StrMapSkv
            | ListElemDrop::StrListOpt
            | ListElemDrop::AnonTuple(_) => self.lower_heap_pair_tuple_element(e_ref),
            ListElemDrop::Closure => self.lower_lambda_list_element(e_ref, elem_ty),
            ListElemDrop::CtorFlat
            | ListElemDrop::CtorLenLoop
            | ListElemDrop::OptMapSkv
            | ListElemDrop::OptRecord(_) => {
                self.lower_option_ctor_element(e_ref, elem_ty)
            }
            _ => ListElemArm::Fallthrough,
        }
    }

    fn lower_inner_str_list_element(&mut self, e_ref: &IrExpr, elem_ty: &Ty) -> ListElemArm {
        if matches!(e_ref.kind, IrExprKind::List { .. }) {
            if let Some(obj) = self.try_lower_str_list_literal(e_ref) {
                return ListElemArm::Built(obj);
            }
            return ListElemArm::Decline;
        }
        if e_ref.ty != *elem_ty {
            return ListElemArm::Decline;
        }
        ListElemArm::Fallthrough
    }

    fn lower_scalar_aggregate_element(&mut self, e_ref: &IrExpr) -> ListElemArm {
        if let IrExprKind::List { elements: iels } = &e_ref.kind {
            let iels = iels.clone();
            if let Some(obj) = self.try_lower_scalar_list_slots(&iels) {
                return ListElemArm::Built(obj);
            }
            return ListElemArm::Decline;
        }
        if let IrExprKind::Tuple { elements: tels } = &e_ref.kind {
            let tels = tels.clone();
            if let Some(obj) = self.try_lower_scalar_tuple_construct(&tels) {
                return ListElemArm::Built(obj);
            }
            return ListElemArm::Decline;
        }
        ListElemArm::Fallthrough
    }

    fn lower_record_int_tuple_element(&mut self, e_ref: &IrExpr, elem_ty: &Ty) -> ListElemArm {
        if let IrExprKind::Tuple { elements: tels } = &e_ref.kind {
            let Ty::Tuple(tys) = &elem_ty else { return ListElemArm::Decline };
            let mut tels = tels.clone();
            if matches!(tels[0].kind, IrExprKind::Record { .. }) {
                tels[0].ty = tys[0].clone();
            } else if tels[0].ty != tys[0] {
                return ListElemArm::Decline;
            }
            if let Some(obj) = self.try_lower_tuple_construct(&tels) {
                return ListElemArm::Built(obj);
            }
            return ListElemArm::Decline;
        }
        if e_ref.ty == *elem_ty { ListElemArm::Fallthrough } else { ListElemArm::Decline }
    }

    fn lower_heap_pair_tuple_element(&mut self, e_ref: &IrExpr) -> ListElemArm {
        if let IrExprKind::Tuple { elements: tels } = &e_ref.kind {
            let tels = tels.clone();
            if let Some(obj) = self.try_lower_tuple_construct(&tels) {
                return ListElemArm::Built(obj);
            }
            return ListElemArm::Decline;
        }
        ListElemArm::Fallthrough
    }

    fn lower_lambda_list_element(&mut self, e_ref: &IrExpr, elem_ty: &Ty) -> ListElemArm {
        if let IrExprKind::Lambda { params, body, .. } = &e_ref.kind {
            if let Some(obj) = self.lift_lambda(params, body, elem_ty) {
                return ListElemArm::Built(obj);
            }
            return ListElemArm::Decline;
        }
        if e_ref.ty != *elem_ty {
            return ListElemArm::Decline;
        }
        ListElemArm::Fallthrough
    }

    fn lower_option_ctor_element(&mut self, e_ref: &IrExpr, elem_ty: &Ty) -> ListElemArm {
        if let Some(obj) = self.try_lower_option_ctor(e_ref, &elem_ty) {
            return ListElemArm::Built(obj);
        }
        if e_ref.ty != *elem_ty {
            return ListElemArm::Decline;
        }
        ListElemArm::Fallthrough
    }

    fn lower_block_list_element(
        &mut self,
        e_ref: &IrExpr,
        forced_elem: Option<&Ty>,
        elem_ty: &Ty,
        kind: ListElemDrop,
    ) -> Option<Option<ValueId>> {
        let IrExprKind::Block { stmts, expr } = &e_ref.kind else { return None };
        let tail = expr.as_deref()?;
        let mark = self.live_heap_handles.len();
        for s in stmts {
            if let Err(e) = self.lower_stmt(s) {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!("[elem-block] stmt declined: {e:?}")
                });
                return None;
            }
        }
        let out = match self.lower_record_list_element(tail, forced_elem, elem_ty, kind) {
            Some(o) => o,
            None => {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!("[elem-block] tail declined: {:?}", tail.kind)
                });
                return None;
            }
        };
        if let Some(obj) = out {
            self.live_heap_handles.retain(|h| *h != obj);
        }
        self.drop_arm_locals(mark);
        if let Some(obj) = out {
            self.live_heap_handles.push(obj);
        }
        Some(out)
    }
}

impl LowerCtx {
    fn list_literal_elem_is_bound_block(e: &IrExpr) -> bool {
        crate::lower::owned_tco_slots()
            && matches!(&e.kind, IrExprKind::Block { stmts, expr: Some(_) }
                if stmts.iter().all(|s| matches!(s.kind, almide_ir::IrStmtKind::Bind { .. })))
    }

    fn lower_list_literal_elem_or_bound_block(
        &mut self,
        elem: &IrExpr,
        class: &StrListLiteralClass,
    ) -> Option<ValueId> {
        let IrExprKind::Block { stmts, expr: Some(tail) } = &elem.kind else {
            return self.lower_str_list_literal_elem(elem, class);
        };
        let mark = self.ops.len();
        for s in stmts {
            self.lower_stmt(s).ok()?;
        }
        let deferred = self.ops[mark..]
            .iter()
            .any(|op| matches!(op, Op::Alloc { init: Init::Opaque, .. }));
        if deferred || !self.str_list_literal_elem_lowerable(tail, class) {
            return None;
        }
        self.lower_str_list_literal_elem(tail, class)
    }
}
