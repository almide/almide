impl LowerCtx {
    pub(crate) fn try_lower_result_match_value(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        let (ok_pay_ty, err_pay_ty) = Self::result_match_payload_types(subject, arms, result_ty)?;
        if Self::split_result_match_arms(arms).is_none() {
            let arms = desugar_tuple_payload_arms_with(arms, Some((&ok_pay_ty, &err_pay_ty)))?;
            Self::split_result_match_arms(&arms)?;
            return self.try_lower_result_match_value(subject, &arms, result_ty);
        }
        let heap_ok = is_heap_ty(&ok_pay_ty);
        let tag_off = if heap_ok { 16 } else { 4 };
        let ((ok_body, ok_bind), (err_body, err_bind)) = Self::split_result_match_arms(arms)?;
        let ops_mark = self.ops.len();
        let lifted_mark = self.lifted.len();
        let lhh_mark = self.live_heap_handles.len();
        let Some(subj) = self.materialize_owned_match_subject(subject) else {
            self.rollback_match_attempt(ops_mark, lifted_mark, lhh_mark);
            return None;
        };
        if heap_ok {
            let rec_drop = self.record_or_anon_drop_type_name(&ok_pay_ty).or_else(|| {
                self.custom_variant_type_name(&ok_pay_ty).filter(|tn| {
                    self.variant_layouts.needs_recursive_drop(tn, &|rn| {
                        crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
                    })
                })
            });
            let d = self.value_drops.entry(subj).or_default();
            match rec_drop {
                Some(drop_fn) if d.named_route.is_none() => {
                    d.named_route = Some(format!("resrec:{drop_fn}"));
                }
                _ => d.flat_elems = true,
            }
        } else {
            let rec_drop = self.record_or_anon_drop_type_name(&err_pay_ty).or_else(|| {
                self.custom_variant_type_name(&err_pay_ty).filter(|tn| {
                    self.variant_layouts.needs_recursive_drop(tn, &|rn| {
                        crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
                    })
                })
            });
            if let Some(drop_fn) = rec_drop {
                let d = self.value_drops.entry(subj).or_default();
                if d.named_route.is_none() {
                    d.named_route = Some(format!("optrec:{drop_fn}"));
                }
            }
        }
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag = self.load_at_offset(h, tag_off, PrimKind::Load { width: 4 });
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: tag, dst: Some(dst) });
        self.bind_result_arm_payload(h, err_bind, &err_pay_ty);
        let Some((err_obj, consumed_by_err)) =
            self.lower_arm_tracking_consumed(err_body, result_ty)
        else {
            self.rollback_match_attempt(ops_mark, lifted_mark, lhh_mark);
            return None;
        };
        let else_marker_at = self.ops.len();
        self.ops.push(Op::Else { val: err_obj });
        self.bind_result_arm_payload(h, ok_bind, &ok_pay_ty);
        let Some((ok_obj, consumed_by_ok)) = self.lower_arm_tracking_consumed(ok_body, result_ty)
        else {
            self.rollback_match_attempt(ops_mark, lifted_mark, lhh_mark);
            return None;
        };
        self.emit_arm_release_parity(&consumed_by_err, &consumed_by_ok, else_marker_at);
        if err_obj.is_none() && ok_obj.is_none() {
            self.rollback_match_attempt(ops_mark, lifted_mark, lhh_mark);
            return None;
        }
        self.ops.push(Op::EndIf { val: ok_obj });
        Some(dst)
    }

    fn result_match_payload_types(
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<(Ty, Ty)> {
        use almide_lang::types::constructor::TypeConstructorId;
        if !is_heap_ty(result_ty) || arms.len() != 2 || arms.iter().any(|a| a.guard.is_some()) {
            return None;
        }
        match &subject.ty {
            Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => {
                Some((a[0].clone(), a[1].clone()))
            }
            _ => None,
        }
    }

    fn result_arm_payload_bind(inner: &IrPattern) -> Option<Option<VarId>> {
        match inner {
            IrPattern::Bind { var, .. } => Some(Some(*var)),
            IrPattern::Wildcard => Some(None),
            _ => None,
        }
    }

    #[allow(clippy::type_complexity)]
    fn split_result_match_arms(
        arms: &[IrMatchArm],
    ) -> Option<((&IrExpr, Option<VarId>), (&IrExpr, Option<VarId>))> {
        let mut ok_arm: Option<(&IrExpr, Option<VarId>)> = None;
        let mut err_arm: Option<(&IrExpr, Option<VarId>)> = None;
        for arm in arms {
            match &arm.pattern {
                IrPattern::Ok { inner } => {
                    let bind = Self::result_arm_payload_bind(inner)?;
                    if ok_arm.is_some() {
                        return None;
                    }
                    ok_arm = Some((&arm.body, bind));
                }
                IrPattern::Err { inner } => {
                    let bind = Self::result_arm_payload_bind(inner)?;
                    if err_arm.is_some() {
                        return None;
                    }
                    err_arm = Some((&arm.body, bind));
                }
                IrPattern::Wildcard => {
                    if err_arm.is_some() {
                        return None;
                    }
                    err_arm = Some((&arm.body, None));
                }
                _ => return None,
            }
        }
        match (ok_arm, err_arm) {
            (Some(o), Some(e)) => Some((o, e)),
            _ => None,
        }
    }

    fn rollback_match_attempt(&mut self, ops_mark: usize, lifted_mark: usize, lhh_mark: usize) {
        self.ops.truncate(ops_mark);
        self.lifted.truncate(lifted_mark);
        self.live_heap_handles.truncate(lhh_mark);
    }

    fn materialize_owned_match_subject(&mut self, subject: &IrExpr) -> Option<ValueId> {
        if self.is_effect_result_subject(subject) {
            return self.try_materialize_effect_result_subject(subject);
        }
        let subj = match self
            .lower_call_args(std::slice::from_ref(subject))
            .ok()
            .and_then(|a| a.into_iter().next())
        {
            Some(CallArg::Handle(v)) => v,
            _ => return None,
        };
        if self.deferred_opaque_binds.contains(&subj) {
            return None;
        }
        Some(subj)
    }

    fn bind_result_arm_payload(&mut self, h: ValueId, bind: Option<VarId>, pay_ty: &Ty) {
        use crate::PrimKind;
        if let Some(var) = bind {
            let payload = if is_heap_ty(pay_ty) {
                let p = self.load_at_offset(h, 12, PrimKind::LoadHandle);
                self.param_values.insert(p);
                p
            } else {
                self.load_at_offset(h, 12, PrimKind::Load { width: 8 })
            };
            self.value_of.insert(var, payload);
            if is_heap_ty(pay_ty) {
                self.aggregate_blocks.insert(payload, crate::render_native_rec::block_key(pay_ty));
                self.seed_variant_param(payload, pay_ty);
                if matches!(pay_ty, Ty::Fn { .. }) {
                    self.closure_values.insert(payload);
                }
            }
        }
    }

    fn lower_arm_tracking_consumed(
        &mut self,
        body: &IrExpr,
        result_ty: &Ty,
    ) -> Option<(Option<ValueId>, Vec<ValueId>)> {
        let outer: Vec<ValueId> = self.live_heap_handles.clone();
        let obj = self.lower_heap_result_branch(body, result_ty)?;
        let consumed: Vec<ValueId> =
            outer.iter().copied().filter(|x| !self.live_heap_handles.contains(x)).collect();
        Some((obj, consumed))
    }

    fn emit_arm_release_parity(
        &mut self,
        consumed_by_then: &[ValueId],
        consumed_by_else: &[ValueId],
        else_marker_at: usize,
    ) {
        for x in consumed_by_then {
            if !consumed_by_else.contains(x) {
                let op = self.drop_op_for(*x);
                self.ops.push(op);
            }
        }
        for x in consumed_by_else {
            if !consumed_by_then.contains(x) {
                let op = self.drop_op_for(*x);
                self.ops.insert(else_marker_at, op);
            }
        }
    }
}
