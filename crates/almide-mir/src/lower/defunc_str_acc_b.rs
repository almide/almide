#[derive(Copy, Clone)]
pub(crate) struct ResultList<'a> {
    pub handle: ValueId,
    pub cursor: ValueId,
    pub elem: &'a Ty,
    /// The element stride in bytes, materialised once by the caller.
    pub elem_size: ValueId,
}

impl LowerCtx {
    fn append_variant_match_to_str_acc(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        acc: ValueId,
    ) -> Option<()> {
        use crate::PrimKind;
        if arms.len() != 2
            || arms.iter().any(|a| a.guard.is_some())
            || !is_self_host_option_call(subject)
            || !is_heap_ty(&subject.ty)
        {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let subj = match self
            .lower_call_args(std::slice::from_ref(subject))
            .ok()
            .and_then(|a| a.into_iter().next())
        {
            Some(CallArg::Handle(v)) => v,
            _ => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
        };
        self.value_shapes.insert(subj, crate::lower::VariantShape::Option);
        if crate::lower::is_heap_elem_list_ty(&subject.ty) {
            self.value_drops.entry(subj).or_default().flat_elems = true;
        }
        let ((some_body, some_bind), none_body) = match self.parse_option_append_arms(arms, subj) {
            Some(parsed) => parsed,
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });
        self.bind_variant_payload_from_slot0(h, some_bind);
        self.ops.push(Op::IfThen { cond: tag, dst: None });
        let pv_snapshot = self.param_values.clone();
        let lhh_snapshot = self.live_heap_handles.clone();
        let ma_snapshot = self.materialized_aggregates.clone();
        self.unit_arm_depth += 1;
        let some_ok = self.append_body_to_str_acc(some_body, acc);
        self.ops.push(Op::Else { val: None });
        self.param_values = pv_snapshot;
        self.live_heap_handles = lhh_snapshot;
        self.materialized_aggregates.restore_to(ma_snapshot);
        let none_ok = some_ok.and_then(|_| self.append_body_to_str_acc(none_body, acc));
        self.unit_arm_depth -= 1;
        self.ops.push(Op::EndIf { val: None });
        if none_ok.is_none() {
            self.ops.truncate(ops_mark);
            self.live_heap_handles.truncate(lhh_mark);
            return None;
        }
        self.drop_owned_subject_after_arms(subj);
        Some(())
    }

    #[allow(clippy::type_complexity)]
    fn parse_option_append_arms<'a>(
        &self,
        arms: &'a [IrMatchArm],
        subj: ValueId,
    ) -> Option<((&'a IrExpr, Option<(VarId, bool)>), &'a IrExpr)> {
        let mut some: Option<(&IrExpr, Option<(VarId, bool)>)> = None;
        let mut none: Option<&IrExpr> = None;
        for arm in arms {
            match &arm.pattern {
                IrPattern::Some { inner } => {
                    let bind = self.heap_elem_list_or_scalar_bind(subj, inner.as_ref()).ok()?;
                    if some.is_some() {
                        return None;
                    }
                    some = Some((&arm.body, bind));
                }
                IrPattern::None | IrPattern::Wildcard => {
                    if none.is_some() {
                        return None;
                    }
                    none = Some(&arm.body);
                }
                _ => return None,
            }
        }
        match (some, none) {
            (Some(s), Some(n)) => Some((s, n)),
            _ => None,
        }
    }

    fn heap_elem_list_or_scalar_bind(
        &self,
        subj: ValueId,
        inner: &IrPattern,
    ) -> Result<Option<(VarId, bool)>, ()> {
        match inner {
            IrPattern::Bind { var, ty } if !is_heap_ty(ty) => Ok(Some((*var, false))),
            IrPattern::Bind { var, ty }
                if is_heap_ty(ty) && self.value_drops.get(&subj).is_some_and(|d| d.flat_elems) =>
            {
                Ok(Some((*var, true)))
            }
            IrPattern::Wildcard => Ok(None),
            _ => Err(()),
        }
    }

    fn bind_variant_payload_from_slot0(&mut self, h: ValueId, bind: Option<(VarId, bool)>) {
        use crate::PrimKind;
        if let Some((bind_var, is_heap)) = bind {
            let payload = if is_heap {
                self.load_at_offset(h, 12, PrimKind::LoadHandle)
            } else {
                self.load_at_offset(h, 12, PrimKind::Load { width: 8 })
            };
            self.value_of.insert(bind_var, payload);
            if is_heap {
                self.param_values.insert(payload);
            }
        }
    }

    fn drop_owned_subject_after_arms(&mut self, subj: ValueId) {
        if let Some(pos) = self.live_heap_handles.iter().rposition(|&v| v == subj) {
            self.live_heap_handles.remove(pos);
            let op = self.drop_op_for(subj);
            self.ops.push(op);
        }
    }

    fn track_heap_ok_result_subj_drop_no_record(&mut self, subj: ValueId, ty: &Ty) {
        if crate::lower::is_result_listval_ty(ty) {
            self.value_drops.entry(subj).or_default().value_result_list = true;
            return;
        }
        if crate::lower::is_value_result_ty(ty) {
            self.value_drops.entry(subj).or_default().value_result = true;
            return;
        }
        if crate::lower::is_str_int_result_ty(ty) {
            self.value_drops.entry(subj).or_default().str_int_result = true;
            return;
        }
        if crate::lower::is_value_int_result_ty(ty) {
            self.value_drops.entry(subj).or_default().value_int_result = true;
            return;
        }
        if crate::lower::is_list_str_int_result_ty(ty) {
            self.value_drops.entry(subj).or_default().list_str_int_result = true;
            return;
        }
        if crate::lower::is_list_value_int_result_ty(ty) {
            self.value_drops.entry(subj).or_default().list_value_int_result = true;
            return;
        }
        self.value_drops.entry(subj).or_default().flat_elems = true;
    }

    fn track_variant_match_subject_drop_sets(&mut self, subject: &IrExpr, subj: ValueId) {
        let is_named_call =
            matches!(&subject.kind, IrExprKind::Call { target: CallTarget::Named { .. }, .. });
        self.track_subject_as_option(subject, subj, is_named_call);
        self.track_subject_as_scalar_ok_result(subject, subj, is_named_call);
        self.track_subject_as_heap_ok_result(subject, subj, is_named_call);
    }

    fn track_subject_as_option(&mut self, subject: &IrExpr, subj: ValueId, is_named_call: bool) {
        if is_self_host_option_call(subject)
            || (is_named_call
                && is_variant_ty(&subject.ty)
                && !crate::lower::is_result_ty(&subject.ty))
        {
            self.value_shapes.insert(subj, crate::lower::VariantShape::Option);
            if crate::lower::is_heap_elem_list_ty(&subject.ty) {
                self.value_drops.entry(subj).or_default().flat_elems = true;
            }
        }
    }

    fn track_subject_as_scalar_ok_result(
        &mut self,
        subject: &IrExpr,
        subj: ValueId,
        is_named_call: bool,
    ) {
        if is_self_host_result_call(subject)
            || (is_named_call
                && crate::lower::is_result_ty(&subject.ty)
                && !Self::is_heap_ok_result(&subject.ty))
        {
            self.value_shapes.insert(subj, crate::lower::VariantShape::ResultScalar);
            if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a) =
                &subject.ty
            {
                if a.len() == 2 && !is_heap_ty(&a[0]) && is_heap_ty(&a[1]) {
                    self.value_drops.entry(subj).or_default().flat_elems = true;
                }
            }
        }
    }

    fn track_subject_as_heap_ok_result(
        &mut self,
        subject: &IrExpr,
        subj: ValueId,
        is_named_call: bool,
    ) {
        if is_self_host_result_str_call(subject)
            || (is_named_call && Self::is_heap_ok_result(&subject.ty))
        {
            self.value_shapes.insert(subj, crate::lower::VariantShape::ResultHeapOk);
            self.track_heap_ok_result_subj_drop_no_record(subj, &subject.ty);
        }
    }

    fn heap_or_scalar_variant_bind(
        &self,
        subj: ValueId,
        inner: &IrPattern,
    ) -> Result<Option<(VarId, bool)>, ()> {
        match inner {
            IrPattern::Bind { var, ty } if !is_heap_ty(ty) => Ok(Some((*var, false))),
            IrPattern::Bind { var, ty }
                if is_heap_ty(ty)
                    && (self.value_drops.get(&subj).is_some_and(|d| d.flat_elems)
                        || self.value_drops.get(&subj).is_some_and(|d| d.value_result_list)
                        || self.value_drops.get(&subj).is_some_and(|d| d.value_result)) =>
            {
                Ok(Some((*var, true)))
            }
            IrPattern::Wildcard => Ok(None),
            _ => Err(()),
        }
    }

    #[allow(clippy::type_complexity)]
    fn parse_keep_skip_arms<'a>(
        &self,
        arms: &'a [IrMatchArm],
        subj: ValueId,
        is_option: bool,
    ) -> Option<((&'a IrExpr, Option<(VarId, bool)>), (&'a IrExpr, Option<(VarId, bool)>))> {
        let mut then_slot: Option<(&IrExpr, Option<(VarId, bool)>)> = None;
        let mut else_slot: Option<(&IrExpr, Option<(VarId, bool)>)> = None;
        for arm in arms {
            let parsed: Result<(bool, Option<(VarId, bool)>), ()> =
                self.keep_skip_arm_side_and_bind(subj, is_option, &arm.pattern);
            match parsed {
                Ok((true, bind)) if then_slot.is_none() => then_slot = Some((&arm.body, bind)),
                Ok((false, bind)) if else_slot.is_none() => else_slot = Some((&arm.body, bind)),
                _ => return None,
            }
        }
        match (then_slot, else_slot) {
            (Some(t), Some(e)) => Some((t, e)),
            _ => None,
        }
    }

    fn keep_skip_arm_side_and_bind(
        &self,
        subj: ValueId,
        is_option: bool,
        pattern: &IrPattern,
    ) -> Result<(bool, Option<(VarId, bool)>), ()> {
        match pattern {
            IrPattern::Some { inner } if is_option => {
                self.heap_or_scalar_variant_bind(subj, inner).map(|b| (true, b))
            }
            IrPattern::None | IrPattern::Wildcard if is_option => Ok((false, None)),
            IrPattern::Err { inner } if !is_option => {
                self.heap_or_scalar_variant_bind(subj, inner).map(|b| (true, b))
            }
            IrPattern::Ok { inner } if !is_option => {
                self.heap_or_scalar_variant_bind(subj, inner).map(|b| (false, b))
            }
            _ => Err(()),
        }
    }

    fn append_variant_match_to_result_list(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        out: ResultList<'_>,
    ) -> Option<()> {
        let ResultList { handle: rh, cursor, elem: result_elem, elem_size: eight } = out;
        use crate::PrimKind;
        if arms.len() != 2 || arms.iter().any(|a| a.guard.is_some()) || !is_heap_ty(&subject.ty) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let rollback = |s: &mut Self| {
            s.ops.truncate(ops_mark);
            s.live_heap_handles.truncate(lhh_mark);
            None
        };
        let subj = match self
            .lower_call_args(std::slice::from_ref(subject))
            .ok()
            .and_then(|a| a.into_iter().next())
        {
            Some(CallArg::Handle(v)) => v,
            _ => return rollback(self),
        };
        self.track_variant_match_subject_drop_sets(subject, subj);
        let is_option = self.value_shapes.get(&subj) == Some(&crate::lower::VariantShape::Option);
        let is_result_str = self.value_shapes.get(&subj) == Some(&crate::lower::VariantShape::ResultHeapOk);
        let is_result = self.value_shapes.get(&subj) == Some(&crate::lower::VariantShape::ResultScalar) || is_result_str;
        if !is_option && !is_result {
            return rollback(self);
        }
        let tag_off = if is_result_str { 16 } else { 4 };
        let ((then_body, then_bind), (else_body, else_bind)) =
            match self.parse_keep_skip_arms(arms, subj, is_option) {
                Some(parsed) => parsed,
                None => return rollback(self),
            };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag = self.load_at_offset(h, tag_off, PrimKind::Load { width: 4 });
        self.bind_variant_payload_from_slot0(h, then_bind);
        self.bind_variant_payload_from_slot0(h, else_bind);
        self.ops.push(Op::IfThen { cond: tag, dst: None });
        let pv_snapshot = self.param_values.clone();
        let lhh_snapshot = self.live_heap_handles.clone();
        let ma_snapshot = self.materialized_aggregates.clone();
        self.unit_arm_depth += 1;
        let then_ok = self.emit_filter_map_arm(then_body, rh, cursor, result_elem, eight);
        self.ops.push(Op::Else { val: None });
        self.param_values = pv_snapshot;
        self.live_heap_handles = lhh_snapshot;
        self.materialized_aggregates.restore_to(ma_snapshot);
        let else_ok =
            then_ok.and_then(|_| self.emit_filter_map_arm(else_body, rh, cursor, result_elem, eight));
        self.unit_arm_depth -= 1;
        self.ops.push(Op::EndIf { val: None });
        if else_ok.is_none() {
            return rollback(self);
        }
        self.drop_owned_subject_after_arms(subj);
        Some(())
    }

    fn emit_filter_map_arm(
        &mut self,
        body: &IrExpr,
        rh: ValueId,
        cursor: ValueId,
        result_elem: &Ty,
        eight: ValueId,
    ) -> Option<()> {
        use crate::PrimKind;
        let body = match &body.kind {
            IrExprKind::Unwrap { expr } => expr.as_ref(),
            _ => body,
        };
        match &body.kind {
            IrExprKind::OptionNone => Some(()),
            IrExprKind::List { elements } if elements.is_empty() => Some(()),
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                let arm_mark = self.live_heap_handles.len();
                for s in stmts {
                    self.lower_stmt(s).ok()?;
                }
                let r = self.emit_filter_map_arm(tail, rh, cursor, result_elem, eight);
                self.drop_arm_locals(arm_mark);
                r
            }
            IrExprKind::If { cond, then, else_ } => {
                let cond_v = self.lower_heap_result_cond(cond)?;
                self.ops.push(Op::IfThen { cond: cond_v, dst: None });
                self.unit_arm_depth += 1;
                let then_ok = self.emit_filter_map_arm(then, rh, cursor, result_elem, eight);
                self.ops.push(Op::Else { val: None });
                let else_ok =
                    then_ok.and_then(|_| self.emit_filter_map_arm(else_, rh, cursor, result_elem, eight));
                self.unit_arm_depth -= 1;
                self.ops.push(Op::EndIf { val: None });
                else_ok
            }
            IrExprKind::OptionSome { expr } => {
                let arm_mark = self.live_heap_handles.len();
                let elem_v = self.lower_heap_result_arm(expr, result_elem)?;
                let c8 = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: c8, op: IntOp::Mul, a: cursor, b: eight });
                let rbase = self.load_addr(rh, 12);
                let raddr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: raddr, op: IntOp::Add, a: rbase, b: c8 });
                let eh = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(eh), args: vec![elem_v] });
                self.ops.push(Op::Prim {
                    kind: PrimKind::Store { width: 8 },
                    dst: None,
                    args: vec![raddr, eh],
                });
                let one = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: one, value: 1 });
                let cnext = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: cnext, op: IntOp::Add, a: cursor, b: one });
                self.ops.push(Op::SetLocal { local: cursor, src: cnext });
                self.drop_arm_locals(arm_mark);
                Some(())
            }
            _ => None,
        }
    }
}
