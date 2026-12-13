impl LowerCtx {
    fn seed_nested_option_result_bind_payload(&mut self, payload: ValueId, bind_ty: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId;
        if matches!(bind_ty, Ty::Applied(TypeConstructorId::Option, _)) {
            self.value_shapes.insert(payload, crate::lower::VariantShape::Option);
            if crate::lower::is_lenlist_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().named_route = Some("list_lenlist".to_string());
            } else if crate::lower::is_heap_elem_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().flat_elems = true;
            }
            return;
        }
        if crate::lower::is_result_ty(bind_ty) {
            self.value_shapes.insert(payload, crate::lower::VariantShape::ResultScalar);
            if crate::lower::is_lenlist_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().named_route = Some("list_lenlist".to_string());
            } else if crate::lower::is_heap_elem_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().flat_elems = true;
            }
        }
    }

    pub(crate) fn try_lower_result_match(
        &mut self,
        subject_value: Option<ValueId>,
        arms: &[IrMatchArm],
        subject: &IrExpr,
    ) -> bool {
        use crate::PrimKind;
        let (subj, str_result) = match subject_value {
            Some(v) if self.value_shapes.get(&v) == Some(&crate::lower::VariantShape::ResultHeapOk) => (v, true),
            Some(v) if self.value_shapes.get(&v) == Some(&crate::lower::VariantShape::ResultScalar) => (v, false),
            _ => return false,
        };
        if !two_unguarded_arms(arms) {
            return false;
        }
        let expanded = crate::lower::owned_tco_slots()
            .then(|| desugar_tuple_payload_arms(subject, arms)).flatten();
        let arms = expanded.as_deref().unwrap_or(arms);
        let ((ok_body, ok_bind), (err_body, err_bind)) =
            match self.parse_result_match_arms(arms, subj, str_result) {
                Some(slots) => slots,
                None => return false,
            };
        if !both_unit(ok_body, err_body) {
            return false;
        }
        let ops_mark = self.ops.len();
        let lifted_mark = self.lifted.len();
        let lhh_mark = self.live_heap_handles.len();
        let rollback = |s: &mut Self| {
            s.ops.truncate(ops_mark);
            s.lifted.truncate(lifted_mark);
            s.live_heap_handles.truncate(lhh_mark);
            false
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag_off = if str_result { 16 } else { 4 };
        let tag = self.load_at_offset(h, tag_off, PrimKind::Load { width: 4 });
        self.ops.push(Op::IfThen { cond: tag, dst: None });
        self.bind_result_err_payload(h, err_bind);
        self.unit_arm_depth += 1;
        if let Err(e) = self.lower_branch_arm(None, err_body) {
            crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[result-stmt] err arm declined: {e:?}"));
            self.unit_arm_depth -= 1;
            return rollback(self);
        }
        self.ops.push(Op::Else { val: None });
        self.bind_result_ok_payload(h, ok_bind, str_result);
        let ok_ok = self.lower_branch_arm(None, ok_body).map_err(|e| {
            crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[result-stmt] ok arm declined: {e:?}")); e
        }).is_ok();
        self.unit_arm_depth -= 1;
        if !ok_ok {
            return rollback(self);
        }
        self.ops.push(Op::EndIf { val: None });
        true
    }

    #[allow(clippy::type_complexity)]
    fn parse_result_match_arms<'a>(
        &self,
        arms: &'a [IrMatchArm],
        subj: ValueId,
        str_result: bool,
    ) -> Option<(
        (&'a IrExpr, Option<(VarId, Ty)>),
        (&'a IrExpr, Option<(VarId, bool, Ty)>),
    )> {
        let mut ok: Option<(&IrExpr, Option<(VarId, Ty)>)> = None;
        let mut err: Option<(&IrExpr, Option<(VarId, bool, Ty)>)> = None;
        for arm in arms {
            match &arm.pattern {
                IrPattern::Ok { inner } => {
                    let bind = result_ok_arm_bind(inner, str_result).ok()?;
                    fill_once(&mut ok, (&arm.body, bind))?;
                }
                IrPattern::Err { inner } => {
                    let bind = self.result_err_bind(subj, inner).ok()?;
                    fill_once(&mut err, (&arm.body, bind))?;
                }
                IrPattern::Wildcard if err.is_some() && ok.is_none() => {
                    fill_once(&mut ok, (&arm.body, Option::None))?
                }
                IrPattern::Wildcard if ok.is_some() => {
                    fill_once(&mut err, (&arm.body, Option::None))?
                }
                _ => return None,
            }
        }
        match (ok, err) {
            (Some(o), Some(e)) => Some((o, e)),
            _ => None,
        }
    }

    fn result_err_bind(
        &self,
        subj: ValueId,
        inner: &IrPattern,
    ) -> Result<Option<(VarId, bool, Ty)>, ()> {
        match inner {
            IrPattern::Bind { var, ty }
                if is_heap_ty(ty)
                    && (self.value_drops.get(&subj).is_some_and(|d| d.flat_elems)
                        || self.value_drops.get(&subj).is_some_and(|d| d.value_result_list)
                        || self.value_drops.get(&subj).is_some_and(|d| d.value_result)
                        || self.value_drops.get(&subj).is_some_and(|d| d.str_int_result || d.value_int_result
                            || d.list_str_int_result || d.list_value_int_result || d.list_str_result)
                        || self
                            .value_drops
                            .get(&subj)
                            .and_then(|d| d.named_route.as_ref())
                            .is_some_and(|h| h.starts_with("res_"))) =>
            {
                Ok(Some((*var, true, ty.clone())))
            }
            IrPattern::Bind { var, ty }
                if !is_heap_ty(ty)
                    && self.value_shapes.get(&subj) == Some(&crate::lower::VariantShape::ResultScalar) =>
            {
                Ok(Some((*var, false, ty.clone())))
            }
            IrPattern::Wildcard => Ok(None),
            _ => Err(()),
        }
    }

    fn bind_result_err_payload(&mut self, h: ValueId, err_bind: Option<(VarId, bool, Ty)>) {
        use crate::PrimKind;
        match err_bind {
            Some((bind_var, true, bind_ty)) => {
                let payload = self.load_at_offset(h, 12, PrimKind::LoadHandle);
                self.value_of.insert(bind_var, payload);
                self.param_values.insert(payload);
                self.seed_faithful_read_shape(payload, &bind_ty);
            }
            Some((bind_var, false, _)) => {
                let payload = self.load_at_offset(h, 12, PrimKind::Load { width: 8 });
                self.value_of.insert(bind_var, payload);
            }
            None => {}
        }
    }

    fn bind_result_ok_payload(&mut self, h: ValueId, ok_bind: Option<(VarId, Ty)>, str_result: bool) {
        use crate::PrimKind;
        let Some((bind_var, bind_ty)) = ok_bind else { return };
        if self.bind_native_unit_payload(bind_var, &bind_ty) { return; }
        if str_result {
            let payload = self.load_at_offset(h, 12, PrimKind::LoadHandle);
            self.value_of.insert(bind_var, payload);
            self.param_values.insert(payload);
            self.seed_nested_option_result_bind_payload(payload, &bind_ty);
            self.seed_faithful_read_shape(payload, &bind_ty);
        } else {
            let payload = self.load_at_offset(h, 12, PrimKind::Load { width: 8 });
            self.value_of.insert(bind_var, payload);
        }
    }

    pub(crate) fn try_lower_variant_value_match(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if let Some(v) = self.try_lower_variant_value_match_direct(subject, arms, result_ty) {
            return Some(v);
        }
        if !matches!(subject.kind, IrExprKind::Call { .. } | IrExprKind::Match { .. })
            || !crate::lower::is_variant_ty(&subject.ty)
        {
            return None;
        }
        self.speculate(|ctx| {
            let t = almide_ir::VarId(crate::lower::desugar_var_seed());
            ctx.lower_bind(t, &subject.ty, subject).ok()?;
            if let Ok(tval) = ctx.value_for(t) {
                ctx.seed_variant_value_shape(tval, &subject.ty);
            }
            let tv = IrExpr {
                kind: IrExprKind::Var { id: t },
                ty: subject.ty.clone(),
                span: subject.span.clone(),
                def_id: None,
            };
            ctx.try_lower_variant_value_match_direct(&tv, arms, result_ty)
        })
    }

    fn try_lower_variant_value_match_direct(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        if !variant_match_entry_ok(subject, arms) {
            return None;
        }
        let desugared = desugar_tuple_payload_arms(subject, arms);
        let arms: &[IrMatchArm] = desugared.as_deref().unwrap_or(arms);
        let ops_mark = self.ops.len();
        let lifted_mark = self.lifted.len();
        let lhh_mark = self.live_heap_handles.len();
        let rollback = |s: &mut Self| {
            s.ops.truncate(ops_mark);
            s.lifted.truncate(lifted_mark);
            s.live_heap_handles.truncate(lhh_mark);
            None
        };
        let (subj, is_option, is_result_str, is_result) =
            self.variant_match_subject(subject, ops_mark, lhh_mark)?;
        let parsed_arms = self.parse_variant_match_arms(arms, subj, is_option, is_result);
        let ((then_body, then_bind), (else_body, else_bind)) = match parsed_arms {
            Some(slots) => slots,
            None => { crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[value-match] payload declined {:?}, drop {:?}", subject.ty, self.value_drops.get(&subj))); return rollback(self); },
        };
        let has_heap_bind = is_heap_payload_bind(&then_bind) || is_heap_payload_bind(&else_bind);
        let route = match self.variant_match_route(
            subj, result_ty, (is_option, is_result, is_result_str), has_heap_bind,
        ) {
            Some(r) => r,
            None => return rollback(self),
        };
        let tag_off = if is_result_str { 16 } else { 4 };
        let dst = self.fresh_value();
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag = self.load_at_offset(h, tag_off, PrimKind::Load { width: 4 });
        self.bind_variant_payload(h, then_bind);
        self.bind_variant_payload(h, else_bind);
        let subject_is_borrowed = self.subject_is_named_binding(subject, subj);
        if route.heap_res && !route.subject_drops_after() && !subject_is_borrowed {
            self.drop_owned_subject(subj);
        }
        self.ops.push(Op::IfThen { cond: tag, dst: Some(dst) });
        if self
            .lower_variant_match_branches((then_body, else_body), route.heap_res, result_ty)
            .is_none()
        {
            return rollback(self);
        }
        if route.subject_drops_after() && !subject_is_borrowed {
            self.drop_owned_subject(subj);
        }
        Some(dst)
    }

    fn subject_is_named_binding(&self, subject: &IrExpr, subj: ValueId) -> bool {
        matches!(&subject.kind, IrExprKind::Var { id }
            if self.value_for(*id).ok() == Some(subj))
    }

    fn drop_owned_subject(&mut self, subj: ValueId) {
        if let Some(pos) = self.live_heap_handles.iter().rposition(|&v| v == subj) {
            self.live_heap_handles.remove(pos);
            let op = self.drop_op_for(subj);
            self.ops.push(op);
        }
    }

    fn bind_variant_payload(&mut self, h: ValueId, bind: Option<(VarId, bool, Ty)>) {
        use crate::PrimKind;
        let Some((bind_var, is_heap, bind_ty)) = bind else { return };
        if self.bind_native_unit_payload(bind_var, &bind_ty) { return; }
        let payload = if is_heap {
            self.load_at_offset(h, 12, PrimKind::LoadHandle)
        } else {
            self.load_at_offset(h, 12, PrimKind::Load { width: 8 })
        };
        self.value_of.insert(bind_var, payload);
        if is_heap {
            self.aggregate_blocks.insert(payload, crate::render_native_rec::block_key(&bind_ty));
            self.param_values.insert(payload);
            self.seed_variant_param(payload, &bind_ty);
            if matches!(bind_ty, Ty::Fn { .. }) {
                self.closure_values.insert(payload);
            }
        }
    }

    fn bind_native_unit_payload(&mut self, var: VarId, ty: &Ty) -> bool {
        if !crate::lower::owned_tco_slots() || *ty != Ty::Unit { return false; }
        let value = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: value, value: 0 });
        self.value_of.insert(var, value);
        true
    }

    fn lower_variant_match_branches(
        &mut self,
        bodies: (&IrExpr, &IrExpr),
        heap_res: bool,
        result_ty: &Ty,
    ) -> Option<()> {
        let (then_body, else_body) = bodies;
        let lower_arm = |s: &mut Self, body: &IrExpr| -> Option<Option<ValueId>> {
            if heap_res {
                s.lower_heap_result_branch(body, result_ty)
            } else {
                s.lower_scalar_arm(body).map(Some)
            }
        };
        let pv_snapshot = self.param_values.clone();
        let lhh_snapshot = self.live_heap_handles.clone();
        let ma_snapshot = self.materialized_aggregates.clone();
        let then_val = lower_arm(self, then_body)?;
        let consumed_by_then: Vec<ValueId> = lhh_snapshot
            .iter()
            .copied()
            .filter(|h| !self.live_heap_handles.contains(h))
            .collect();
        let else_marker_at = self.ops.len();
        self.ops.push(Op::Else { val: then_val });
        self.param_values = pv_snapshot;
        self.live_heap_handles = lhh_snapshot.clone();
        self.materialized_aggregates.restore_to(ma_snapshot);
        let else_val = lower_arm(self, else_body)?;
        if then_val.is_none() && else_val.is_none() { return None; }
        let consumed_by_else: Vec<ValueId> = lhh_snapshot
            .iter()
            .copied()
            .filter(|h| !self.live_heap_handles.contains(h))
            .collect();
        for h in &consumed_by_then {
            if !consumed_by_else.contains(h) {
                let op = self.drop_op_for(*h);
                self.ops.push(op);
                self.live_heap_handles.retain(|x| x != h);
            }
        }
        for h in &consumed_by_else {
            if !consumed_by_then.contains(h) {
                let op = self.drop_op_for(*h);
                self.ops.insert(else_marker_at, op);
            }
        }
        self.ops.push(Op::EndIf { val: else_val });
        Some(())
    }

    #[allow(clippy::type_complexity)]
    fn parse_variant_match_arms<'a>(
        &self,
        arms: &'a [IrMatchArm],
        subj: ValueId,
        is_option: bool,
        is_result: bool,
    ) -> Option<(
        (&'a IrExpr, Option<(VarId, bool, Ty)>),
        (&'a IrExpr, Option<(VarId, bool, Ty)>),
    )> {
        let heap_or_scalar_bind = |inner: &IrPattern| -> Result<Option<(VarId, bool, Ty)>, ()> {
            match inner {
                IrPattern::Bind { var, ty } if !is_heap_ty(ty) => Ok(Some((*var, false, ty.clone()))),
                IrPattern::Bind { var, ty }
                    if is_heap_ty(ty)
                        && (self.value_drops.get(&subj).is_some_and(|d| d.flat_elems)
                            || self.value_drops.get(&subj).is_some_and(|d| d.list_list_str)
                            || self.value_drops.get(&subj).is_some_and(|d| d.value_result_list)
                            || self.value_drops.get(&subj).is_some_and(|d| d.value_result)
                            || self.value_drops
                                .get(&subj)
                                .and_then(|d| d.named_route.as_ref())
                                .is_some_and(|h| {
                                    h.starts_with("resrec:")
                                        || h.starts_with("optrec:")
                                        || (crate::lower::owned_tco_slots() && matches!(h.as_str(), "list_int_str" | "list_lenlist"))
                                        || h.starts_with("res_")
                                })) =>
                {
                    Ok(Some((*var, true, ty.clone())))
                }
                IrPattern::Wildcard => Ok(None),
                _ => Err(()),
            }
        };
        let mut then_slot: Option<(&IrExpr, Option<(VarId, bool, Ty)>)> = None;
        let mut else_slot: Option<(&IrExpr, Option<(VarId, bool, Ty)>)> = None;
        for arm in arms {
            let filled = (then_slot.is_some(), else_slot.is_some());
            let parsed = classify_variant_arm(arm, (is_option, is_result), filled, &heap_or_scalar_bind);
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

    fn variant_match_route(
        &self,
        subj: ValueId,
        result_ty: &Ty,
        flags: (bool, bool, bool),
        has_heap_bind: bool,
    ) -> Option<VariantMatchRoute> {
        let (is_option, is_result, is_result_str) = flags;
        let heap_res = is_heap_ty(result_ty);
        let str_heap_bind = heap_res && has_heap_bind && is_result_str;
        let opt_tuple_bind = heap_res && has_heap_bind && is_option;
        let result_heap_err_bind = heap_res
            && has_heap_bind
            && is_result
            && !is_result_str
            && self.value_drops.get(&subj).is_some_and(|d| d.flat_elems);
        if heap_res && has_heap_bind && !is_result_str && !opt_tuple_bind && !result_heap_err_bind {
            return None;
        }
        Some(VariantMatchRoute { heap_res, str_heap_bind, opt_tuple_bind, result_heap_err_bind })
    }

    fn track_heap_ok_result_subject_drop(&mut self, subj: ValueId, ty: &Ty) {
        if let Some(drop_fn) = self.result_ok_record_drop_fn(ty) {
            self.value_drops.entry(subj).or_default().named_route = Some(format!("resrec:{drop_fn}"));
            return;
        }
        if let Some(drop_fn) = self.variant_pair_result_drop_fn(ty) {
            self.value_drops.entry(subj).or_default().named_route = Some(format!("resrec:{drop_fn}"));
            return;
        }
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
}
