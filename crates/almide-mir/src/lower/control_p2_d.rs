#[derive(Copy, Clone)]
pub(crate) struct VariantArm<'a> {
    pub kind: &'a VariantArmKind,
    pub body: &'a IrExpr,
}

impl LowerCtx {
    fn consumed_since(&self, before: &[ValueId]) -> Vec<ValueId> {
        before.iter().copied().filter(|x| !self.live_heap_handles.contains(x)).collect()
    }

    fn balance_arm_releases(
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

impl LowerCtx {

    fn tuple_refinement_chain(
        &mut self,
        elems: &[(ValueId, Ty)],
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let heap = is_heap_ty(result_ty);
        let lower_arm = |s: &mut Self, body: &IrExpr| -> Option<ValueId> {
            if heap {
                s.lower_heap_result_arm(body, result_ty)
            } else {
                s.lower_scalar_arm(body)
            }
        };
        let arm = arms.first()?;
        if matches!(arm.pattern, IrPattern::Wildcard) {
            return lower_arm(self, &arm.body);
        }
        let IrPattern::Tuple { elements: pats } = &arm.pattern else { return None };
        let mut conj: Option<ValueId> = None;
        for (p, (v, ty)) in pats.iter().zip(elems.iter()) {
            let ci = match p {
                IrPattern::Wildcard => continue,
                IrPattern::Literal { expr } => {
                    let lit = self.fresh_value();
                    let value = match &expr.kind {
                        IrExprKind::LitInt { value } => *value,
                        IrExprKind::LitBool { value } => *value as i64,
                        _ => return None,
                    };
                    self.ops.push(Op::ConstInt { dst: lit, value });
                    let c = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: c, op: IntOp::Eq, a: *v, b: lit });
                    c
                }
                IrPattern::Constructor { .. } => {
                    let vname = self.custom_variant_type_name(ty)?;
                    self.nested_refinement_cond(*v, p, &vname)?
                }
                _ => return None,
            };
            conj = Some(match conj {
                None => ci,
                Some(prev) => {
                    let c = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: c, op: IntOp::Mul, a: prev, b: ci });
                    c
                }
            });
        }
        let Some(cond) = conj else {
            return lower_arm(self, &arm.body);
        };
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond, dst: Some(dst) });
        let outer: Vec<ValueId> = self.live_heap_handles.clone();
        let then_v = lower_arm(self, &arm.body)?;
        let consumed_by_then = self.consumed_since(&outer);
        let else_marker_at = self.ops.len();
        self.ops.push(Op::Else { val: Some(then_v) });
        let live_after_then: Vec<ValueId> = self.live_heap_handles.clone();
        let rest_v = self.tuple_refinement_chain(elems, &arms[1..], result_ty)?;
        let consumed_by_else = self.consumed_since(&live_after_then);
        self.balance_arm_releases(&consumed_by_then, &consumed_by_else, else_marker_at);
        self.ops.push(Op::EndIf { val: Some(rest_v) });
        Some(dst)
    }

    pub(crate) fn try_lower_custom_variant_match(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if arms.is_empty() || arms.iter().any(|a| a.guard.is_some()) {
            return None;
        }
        if let Some(dst) = self.try_lower_nested_refinement_match(subject, arms, result_ty) {
            return Some(dst);
        }
        let type_name = self.custom_variant_type_name(&subject.ty)?;
        let layout = self.variant_layouts.by_type.get(&type_name)?.clone();
        let stripped = self.strip_single_ctor_outer(&layout, arms);
        let unwrap_single = stripped.is_some();
        let (layout, arms) = match &stripped {
            Some((inner_layout, inner_arms)) => (inner_layout, &inner_arms[..]),
            None => (&layout, arms),
        };
        let plans = self.parse_variant_arms(layout, arms)?;
        let sole_ctor_heap = is_heap_ty(result_ty)
            && plans.len() == 1
            && matches!(plans[0].0, VariantArmKind::Ctor { .. });
        if is_heap_ty(result_ty) && plans.len() == 1 && !sole_ctor_heap {
            return None;
        }
        let ops_mark = self.ops.len();
        let lifted_mark = self.lifted.len();
        let lhh_mark = self.live_heap_handles.len();
        let Some(subj) = self.materialize_variant_subject(subject) else {
            self.probe_rollback(ops_mark, lifted_mark, lhh_mark);
            return None;
        };
        let (h, tag) = self.variant_dispatch_handle_and_tag(subj, unwrap_single);
        let emitted = if sole_ctor_heap && owned_tco_slots() && layout.cases.len() == 1 {
            let (kind, body) = &plans[0];
            self.bind_variant_arm(kind, h, subj);
            let mark = self.live_heap_handles.len();
            let value = self.lower_owned_binding(body);
            if let Some(v) = value {
                self.live_heap_handles.retain(|h| *h != v);
                self.drop_arm_locals(mark);
            }
            value
        } else if sole_ctor_heap {
            let (kind, body) = &plans[0];
            self.emit_single_ctor_heap_arm(h, tag, VariantArm { kind, body }, result_ty, subj)
        } else {
            self.emit_variant_arm_chain(h, tag, &plans, result_ty, subj)
        };
        if emitted.is_none() {
            self.probe_rollback(ops_mark, lifted_mark, lhh_mark);
        }
        emitted
    }

    fn strip_single_ctor_outer(
        &self,
        layout: &VariantLayout,
        arms: &[IrMatchArm],
    ) -> Option<(VariantLayout, Vec<IrMatchArm>)> {
        let [case] = &layout.cases[..] else { return None };
        if case.fields.len() != 1 {
            return None;
        }
        let all_nested = arms.iter().all(|a| matches!(&a.pattern,
            IrPattern::Constructor { name, args }
                if *name == case.ctor && args.len() == 1
                    && matches!(args[0], IrPattern::Constructor { .. })));
        if !all_nested {
            return None;
        }
        let inner_name = self.custom_variant_type_name(&case.fields[0].1)?;
        let inner_layout = self.variant_layouts.by_type.get(&inner_name).cloned()?;
        let stripped = arms
            .iter()
            .map(|a| {
                let IrPattern::Constructor { args, .. } = &a.pattern else {
                    unreachable!("gated by all_nested")
                };
                IrMatchArm {
                    pattern: args[0].clone(),
                    guard: a.guard.clone(),
                    body: a.body.clone(),
                }
            })
            .collect();
        Some((inner_layout, stripped))
    }

    fn materialize_variant_subject(&mut self, subject: &IrExpr) -> Option<ValueId> {
        let arg = self.lower_call_args(std::slice::from_ref(subject)).ok()?.into_iter().next()?;
        let CallArg::Handle(subj) = arg else { return None };
        if self.deferred_opaque_binds.contains(&subj) {
            return None;
        }
        Some(subj)
    }

    fn variant_dispatch_handle_and_tag(
        &mut self,
        subj: ValueId,
        unwrap_single: bool,
    ) -> (ValueId, ValueId) {
        use crate::PrimKind;
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        if !unwrap_single {
            let idx = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: idx, value: 0 });
            let tag = self.fresh_value();
            self.ops.push(Op::ListGetScalar { dst: tag, list: subj, idx });
            return (h, tag);
        }
        let payload = self.load_at_offset(h, layout::slot_offset(1) as i64, PrimKind::LoadHandle);
        self.param_values.insert(payload);
        let ph = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(ph), args: vec![payload] });
        let tag = self.load_at_offset(ph, layout::slot_offset(0) as i64, PrimKind::Load { width: 8 });
        (ph, tag)
    }

    fn emit_single_ctor_heap_arm(
        &mut self,
        h: ValueId,
        tag: ValueId,
        arm: VariantArm<'_>,
        result_ty: &Ty,
        subj: ValueId,
    ) -> Option<ValueId> {
        let VariantArm { kind, body } = arm;
        let arm_tag = match kind {
            VariantArmKind::Ctor { tag, .. } => *tag,
            VariantArmKind::Wildcard | VariantArmKind::BindAll { .. } => return None,
        };
        let dst = self.fresh_value();
        let tc = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: tc, value: arm_tag });
        let cond = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond, op: IntOp::Eq, a: tag, b: tc });
        self.ops.push(Op::IfThen { cond, dst: Some(dst) });
        let then_v = self.lower_variant_arm_value(VariantArm { kind, body }, h, result_ty, true, subj)?;
        self.ops.push(Op::Else { val: Some(then_v) });
        let repr = repr_of(result_ty).ok()?;
        let else_v = self.fresh_value();
        self.ops.push(Op::Alloc { dst: else_v, repr, init: crate::Init::Str(String::new()) });
        self.ops.push(Op::Consume { v: else_v });
        self.ops.push(Op::EndIf { val: Some(else_v) });
        Some(dst)
    }

    fn parse_variant_arms<'a>(
        &self,
        layout: &VariantLayout,
        arms: &'a [IrMatchArm],
    ) -> Option<Vec<(VariantArmKind, &'a IrExpr)>> {
        let mut plans: Vec<(VariantArmKind, &IrExpr)> = Vec::with_capacity(arms.len());
        for arm in arms {
            if arm.guard.is_some() {
                return None;
            }
            let kind = match &arm.pattern {
                IrPattern::Constructor { name, args } => {
                    self.variant_arm_kind_from_constructor(layout, name, args)?
                }
                IrPattern::RecordPattern { name, fields, rest: _ } => {
                    self.variant_arm_kind_from_record_pattern(layout, name, fields)?
                }
                IrPattern::Wildcard => VariantArmKind::Wildcard,
                IrPattern::Bind { var, ty } if is_heap_ty(ty) => {
                    VariantArmKind::BindAll { var: *var }
                }
                _ => return None,
            };
            plans.push((kind, &arm.body));
        }
        Some(plans)
    }

    fn variant_arm_kind_from_constructor(
        &self,
        layout: &VariantLayout,
        name: &str,
        args: &[IrPattern],
    ) -> Option<VariantArmKind> {
        let case = layout.case_by_ctor(name)?;
        if args.len() != case.fields.len() {
            return None;
        }
        let mut binds = Vec::new();
        for (i, fp) in args.iter().enumerate() {
            match fp {
                IrPattern::Wildcard => {}
                IrPattern::Bind { var, ty } if !is_heap_ty(ty) => {
                    binds.push((1 + i, *var, false, ty.clone()))
                }
                IrPattern::Bind { var, ty } if is_heap_ty(ty) => {
                    binds.push((1 + i, *var, true, ty.clone()))
                }
                _ => return None,
            }
        }
        Some(VariantArmKind::Ctor { tag: case.tag as i64, binds })
    }

    fn variant_arm_kind_from_record_pattern(
        &self,
        layout: &VariantLayout,
        name: &str,
        fields: &[almide_ir::IrFieldPattern],
    ) -> Option<VariantArmKind> {
        let case = layout.case_by_ctor(name)?;
        let mut binds = Vec::new();
        for f in fields {
            let idx = case.fields.iter().position(|(n, _)| n.as_str() == f.name)?;
            match &f.pattern {
                None | Some(IrPattern::Wildcard) => {}
                Some(IrPattern::Bind { var, ty }) if !is_heap_ty(ty) => {
                    binds.push((1 + idx, *var, false, ty.clone()))
                }
                Some(IrPattern::Bind { var, ty }) if is_heap_ty(ty) => {
                    binds.push((1 + idx, *var, true, ty.clone()))
                }
                _ => return None,
            }
        }
        Some(VariantArmKind::Ctor { tag: case.tag as i64, binds })
    }

    fn bind_variant_arm(&mut self, kind: &VariantArmKind, h: ValueId, subj: ValueId) {
        if let VariantArmKind::BindAll { var } = kind {
            self.value_of.insert(*var, subj);
            self.param_values.insert(subj);
            return;
        }
        if let VariantArmKind::Ctor { binds, .. } = kind {
            for (slot, var, is_heap, fty) in binds {
                let off = layout::slot_offset(*slot) as i64;
                if *is_heap {
                    let p = self.load_at_offset(h, off, crate::PrimKind::LoadHandle);
                    self.bind_borrowed_heap_slot(p, *var, fty);
                } else {
                    let _ = off;
                    let idx = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst: idx, value: *slot as i64 });
                    let payload = self.fresh_value();
                    self.ops.push(Op::ListGetScalar { dst: payload, list: subj, idx });
                    self.value_of.insert(*var, payload);
                }
            }
        }
    }

    pub(crate) fn bind_borrowed_heap_slot(&mut self, p: ValueId, var: VarId, fty: &Ty) {
        self.aggregate_blocks.insert(p, crate::render_native_rec::block_key(fty));
        self.param_values.insert(p);
        if matches!(fty,
            Ty::Applied(
                almide_lang::types::constructor::TypeConstructorId::Option
                    | almide_lang::types::constructor::TypeConstructorId::Result,
                _
            ))
        {
            self.seed_variant_param(p, fty);
        }
        if matches!(fty, Ty::Fn { .. }) {
            self.closure_values.insert(p);
        }
        self.value_of.insert(var, p);
    }

    pub(crate) fn lower_custom_variant_unit_match(
        &mut self,
        subject_ty: &Ty,
        subject_value: Option<ValueId>,
        arms: &[IrMatchArm],
    ) -> Result<(), LowerError> {
        use crate::PrimKind;
        let wall = |what: &str| {
            Err(LowerError::Unsupported(format!(
                "custom-variant statement match {what} cannot be faithfully lowered (a both-arms \
                 linearization would run every arm's effects) not in this brick"
            )))
        };
        let Some(subj) = subject_value else {
            return wall("over a non-materialized subject");
        };
        if self.deferred_opaque_binds.contains(&subj) {
            return wall("over a deferred (unmaterialized) subject");
        }
        let type_name = match self.custom_variant_type_name(subject_ty) {
            Some(n) => n,
            None => return wall("over an unresolved variant type"),
        };
        let layout = match self.variant_layouts.by_type.get(&type_name) {
            Some(l) => l.clone(),
            None => return wall("over an unregistered variant"),
        };
        let plans = match self.parse_variant_arms(&layout, arms) {
            Some(p) if !p.is_empty() => p,
            _ => return wall("with an arm outside the scalar-field subset"),
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let idx = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: idx, value: 0 });
        let tag = self.fresh_value();
        self.ops.push(Op::ListGetScalar { dst: tag, list: subj, idx });
        self.emit_variant_unit_chain(h, tag, &plans, subj)
    }

    fn emit_variant_unit_chain(
        &mut self,
        h: ValueId,
        tag: ValueId,
        plans: &[(VariantArmKind, &IrExpr)],
        subj: ValueId,
    ) -> Result<(), LowerError> {
        let Some(((kind, body), rest)) = plans.split_first() else {
            return Ok(());
        };
        if rest.is_empty() || matches!(kind, VariantArmKind::Wildcard | VariantArmKind::BindAll { .. }) {
            return self.lower_variant_unit_arm(kind, body, h, subj);
        }
        let arm_tag = match kind {
            VariantArmKind::Ctor { tag, .. } => *tag,
            VariantArmKind::Wildcard | VariantArmKind::BindAll { .. } => {
                unreachable!("handled above")
            }
        };
        let tc = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: tc, value: arm_tag });
        let cond = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond, op: IntOp::Eq, a: tag, b: tc });
        self.ops.push(Op::IfThen { cond, dst: None });
        self.lower_variant_unit_arm(kind, body, h, subj)?;
        self.ops.push(Op::Else { val: None });
        self.emit_variant_unit_chain(h, tag, rest, subj)?;
        self.ops.push(Op::EndIf { val: None });
        Ok(())
    }

    fn lower_variant_unit_arm(
        &mut self,
        kind: &VariantArmKind,
        body: &IrExpr,
        h: ValueId,
        subj: ValueId,
    ) -> Result<(), LowerError> {
        let mark = self.live_heap_handles.len();
        self.bind_variant_arm(kind, h, subj);
        self.unit_arm_depth += 1;
        let r = self.lower_branch_arm(None, body);
        self.unit_arm_depth -= 1;
        r?;
        self.drop_arm_locals(mark);
        Ok(())
    }

    fn emit_variant_arm_chain(
        &mut self,
        h: ValueId,
        tag: ValueId,
        plans: &[(VariantArmKind, &IrExpr)],
        result_ty: &Ty,
        subj: ValueId,
    ) -> Option<ValueId> {
        let heap = is_heap_ty(result_ty);
        let ((kind, body), rest) = plans.split_first()?;
        if rest.is_empty() || matches!(kind, VariantArmKind::Wildcard | VariantArmKind::BindAll { .. }) {
            return self.lower_variant_arm_value(VariantArm { kind, body }, h, result_ty, heap, subj);
        }
        let arm_tag = match kind {
            VariantArmKind::Ctor { tag, .. } => *tag,
            VariantArmKind::Wildcard | VariantArmKind::BindAll { .. } => {
                unreachable!("handled above")
            }
        };
        let dst = self.fresh_value();
        let tc = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: tc, value: arm_tag });
        let cond = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond, op: IntOp::Eq, a: tag, b: tc });
        self.ops.push(Op::IfThen { cond, dst: Some(dst) });
        let outer: Vec<ValueId> = self.live_heap_handles.clone();
        let then_v = self.lower_variant_arm_value(VariantArm { kind, body }, h, result_ty, heap, subj)?;
        let consumed_by_then = self.consumed_since(&outer);
        let else_marker_at = self.ops.len();
        self.ops.push(Op::Else { val: Some(then_v) });
        let live_after_then: Vec<ValueId> = self.live_heap_handles.clone();
        let else_v = self.emit_variant_arm_chain(h, tag, rest, result_ty, subj)?;
        let consumed_by_else = self.consumed_since(&live_after_then);
        self.balance_arm_releases(&consumed_by_then, &consumed_by_else, else_marker_at);
        self.ops.push(Op::EndIf { val: Some(else_v) });
        Some(dst)
    }

    fn lower_variant_arm_value(
        &mut self,
        arm: VariantArm<'_>,
        h: ValueId,
        result_ty: &Ty,
        heap: bool,
        subj: ValueId,
    ) -> Option<ValueId> {
        let VariantArm { kind, body } = arm;
        let mark = self.live_heap_handles.len();
        self.bind_variant_arm(kind, h, subj);
        let v = if heap {
            self.lower_heap_result_arm(body, result_ty)
        } else {
            self.lower_scalar_arm(body)
        }?;
        self.drop_arm_locals(mark);
        Some(v)
    }
}
