impl LowerCtx {
    fn probe_rollback(&mut self, ops_mark: usize, lifted_mark: usize, lhh_mark: usize) {
        self.ops.truncate(ops_mark);
        self.lifted.truncate(lifted_mark);
        self.live_heap_handles.truncate(lhh_mark);
    }

    fn probe_heap_arm(
        &mut self,
        body: &IrExpr,
        result_ty: &Ty,
        ops_mark: usize,
        lifted_mark: usize,
        lhh_mark: usize,
    ) -> Option<ValueId> {
        let v = self.lower_heap_result_arm(body, result_ty);
        if v.is_none() {
            self.probe_rollback(ops_mark, lifted_mark, lhh_mark);
        }
        v
    }

    fn probe_match_subject(
        &mut self,
        subject: &IrExpr,
        ops_mark: usize,
        lifted_mark: usize,
        lhh_mark: usize,
    ) -> Option<ValueId> {
        let subj = match self
            .lower_call_args(std::slice::from_ref(subject))
            .ok()
            .and_then(|a| a.into_iter().next())
        {
            Some(CallArg::Handle(v)) => v,
            _ => {
                self.probe_rollback(ops_mark, lifted_mark, lhh_mark);
                return None;
            }
        };
        if self.deferred_opaque_binds.contains(&subj) {
            self.probe_rollback(ops_mark, lifted_mark, lhh_mark);
            return None;
        }
        Some(subj)
    }

    pub(crate) fn try_lower_list_match_value(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        use almide_lang::types::constructor::TypeConstructorId;
        if !is_heap_ty(result_ty) || arms.len() != 2 || arms.iter().any(|a| a.guard.is_some()) {
            return None;
        }
        if !matches!(&subject.ty, Ty::Applied(TypeConstructorId::List, a) if a.len() == 1) {
            return None;
        }
        let (empty_body, (rest_body, rest_bind)) = classify_empty_rest_arms(arms)?;
        let ops_mark = self.ops.len();
        let lifted_mark = self.lifted.len();
        let lhh_mark = self.live_heap_handles.len();
        let subj = self.probe_match_subject(subject, ops_mark, lifted_mark, lhh_mark)?;
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: tag, dst: Some(dst) });
        if let Some(var) = rest_bind {
            self.value_of.insert(var, subj);
        }
        let outer: Vec<ValueId> = self.live_heap_handles.clone();
        let rest_obj =
            self.probe_heap_arm(rest_body, result_ty, ops_mark, lifted_mark, lhh_mark)?;
        let consumed_by_rest = self.consumed_since(&outer);
        let else_marker_at = self.ops.len();
        self.ops.push(Op::Else { val: Some(rest_obj) });
        let live_after_rest: Vec<ValueId> = self.live_heap_handles.clone();
        let empty_obj =
            self.probe_heap_arm(empty_body, result_ty, ops_mark, lifted_mark, lhh_mark)?;
        let consumed_by_empty = self.consumed_since(&live_after_rest);
        self.balance_arm_releases(&consumed_by_rest, &consumed_by_empty, else_marker_at);
        self.ops.push(Op::EndIf { val: Some(empty_obj) });
        Some(dst)
    }

    fn nested_refinement_pat_valid(&self, pat: &IrPattern, tyname: &str) -> bool {
        let IrPattern::Constructor { name, args } = pat else { return false };
        let Some(layout) = self.variant_layouts.by_type.get(tyname) else { return false };
        let Some(case) = layout.cases.iter().find(|c| c.ctor.as_str() == name.as_str()) else {
            return false;
        };
        if args.len() != case.fields.len() && !args.is_empty() {
            return false;
        }
        args.iter().zip(case.fields.iter()).all(|(a, (_, fty))| match a {
            IrPattern::Wildcard => true,
            IrPattern::Literal { expr } => {
                !is_heap_ty(fty)
                    && matches!(expr.kind, IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. })
            }
            IrPattern::Constructor { .. } => self
                .custom_variant_type_name(fty)
                .is_some_and(|inner| self.nested_refinement_pat_valid(a, &inner)),
            _ => false,
        })
    }

    fn nested_refinement_cond(
        &mut self,
        block: ValueId,
        pat: &IrPattern,
        tyname: &str,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        let IrPattern::Constructor { name, args } = pat else { return None };
        let layout = self.variant_layouts.by_type.get(tyname)?.clone();
        let case = layout.cases.iter().find(|c| c.ctor.as_str() == name.as_str())?.clone();
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![block] });
        let tagv = self.load_at_offset(h, 12, PrimKind::Load { width: 8 });
        let want = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: want, value: case.tag as i64 });
        let eq = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: eq, op: IntOp::Eq, a: tagv, b: want });
        let refut: Vec<(usize, &IrPattern)> = args
            .iter()
            .enumerate()
            .filter(|(_, a)| matches!(a, IrPattern::Constructor { .. } | IrPattern::Literal { .. }))
            .collect();
        if refut.is_empty() {
            return Some(eq);
        }
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: eq, dst: Some(dst) });
        let mut conj: Option<ValueId> = None;
        for (i, sub) in refut {
            let off = (12 + 8 * (i + 1)) as i64;
            let ci = match sub {
                IrPattern::Literal { expr } => {
                    let fv = self.load_at_offset(h, off, PrimKind::Load { width: 8 });
                    let lit = self.fresh_value();
                    let value = match &expr.kind {
                        IrExprKind::LitInt { value } => *value,
                        IrExprKind::LitBool { value } => *value as i64,
                        _ => return None,
                    };
                    self.ops.push(Op::ConstInt { dst: lit, value });
                    let c = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: c, op: IntOp::Eq, a: fv, b: lit });
                    c
                }
                IrPattern::Constructor { .. } => {
                    let fblock = self.load_at_offset(h, off, PrimKind::LoadHandle);
                    let inner = self.custom_variant_type_name(&case.fields[i].1)?;
                    self.nested_refinement_cond(fblock, sub, &inner)?
                }
                _ => unreachable!("filtered above"),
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
        self.ops.push(Op::Else { val: Some(conj?) });
        let zero = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
        self.ops.push(Op::EndIf { val: Some(zero) });
        Some(dst)
    }

    fn nested_refinement_chain(
        &mut self,
        subj: ValueId,
        arms: &[IrMatchArm],
        tyname: &str,
    ) -> Option<ValueId> {
        let arm = arms.first()?;
        if matches!(arm.pattern, IrPattern::Wildcard) {
            return self.lower_scalar_arm(&arm.body);
        }
        let cond = self.nested_refinement_cond(subj, &arm.pattern, tyname)?;
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond, dst: Some(dst) });
        let then_v = self.lower_scalar_arm(&arm.body)?;
        self.ops.push(Op::Else { val: Some(then_v) });
        let rest_v = self.nested_refinement_chain(subj, &arms[1..], tyname)?;
        self.ops.push(Op::EndIf { val: Some(rest_v) });
        Some(dst)
    }

    fn try_lower_nested_refinement_match(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if is_heap_ty(result_ty) {
            return None;
        }
        let type_name = self.custom_variant_type_name(&subject.ty)?;
        let has_nested = |p: &IrPattern| {
            matches!(p, IrPattern::Constructor { args, .. }
                if args.iter().any(|a| matches!(a,
                    IrPattern::Constructor { .. } | IrPattern::Literal { .. })))
        };
        if !arms.iter().any(|a| has_nested(&a.pattern)) {
            return None;
        }
        if !matches!(arms.last()?.pattern, IrPattern::Wildcard) {
            return None;
        }
        if !arms[..arms.len() - 1]
            .iter()
            .all(|a| self.nested_refinement_pat_valid(&a.pattern, &type_name))
        {
            return None;
        }
        let IrExprKind::Var { id } = &subject.kind else { return None };
        let subj = self.value_for(*id).ok()?;
        if !self.param_values.contains(&subj) && !self.materialized_aggregates.contains(&subj) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        match self.nested_refinement_chain(subj, arms, &type_name) {
            Some(dst) => Some(dst),
            None => {
                crate::trace::trace("ALMIDE_DBG_NESTED_MATCH", || format!(
                    "[nested-match] chain declined for {}", self.fn_name));
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                None
            }
        }
    }

    fn resolve_tuple_match_elems(
        &mut self,
        elements: &[IrExpr],
        ops_mark: usize,
        lhh_mark: usize,
    ) -> Option<Vec<(ValueId, Ty)>> {
    let mut elems: Vec<(ValueId, Ty)> = Vec::with_capacity(elements.len());
    for e in elements {
        let v = match &e.kind {
            IrExprKind::Var { id } => match self.value_for(*id) {
                Ok(v) => v,
                Err(_) => {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            },
            _ if !is_heap_ty(&e.ty) => match self.lower_scalar_value(e) {
                Some(v) => v,
                None => {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            },
            _ => {
                self.ops.truncate(ops_mark);
                        self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
        };
        elems.push((v, e.ty.clone()));
    }
        Some(elems)
    }

    pub(crate) fn try_lower_tuple_refinement_match(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let dbg = crate::trace::enabled("ALMIDE_DBG_NESTED_MATCH");
        crate::trace::trace("ALMIDE_DBG_NESTED_MATCH", || format!(
            "[tuple-match] entry: subj={:?} arms={}",
            std::mem::discriminant(&subject.kind), arms.len()));
        if arms.is_empty() {
            return None;
        }
        let IrExprKind::Tuple { elements } = &subject.kind else { return None };
        if arms.iter().any(|a| a.guard.is_some()) || !matches!(arms.last()?.pattern, IrPattern::Wildcard) {
            if dbg {
                crate::trace::trace("ALMIDE_DBG_NESTED_MATCH", || "[tuple-match] guard or non-wildcard last arm".to_string());
            }
            return self.try_lower_tuple_refinement_rows(elements, arms, result_ty);
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let rollback = |s: &mut Self| {
            s.ops.truncate(ops_mark);
            s.live_heap_handles.truncate(lhh_mark);
        };
        let Some(elems) = self.resolve_tuple_match_elems(elements, ops_mark, lhh_mark) else {
            return None;
        };

        if !self.tuple_refinement_rows_valid(&elems, arms) {
            rollback(self);
            return self.try_lower_tuple_refinement_rows(elements, arms, result_ty);
        }
        let dst = self.tuple_refinement_chain(&elems, arms, result_ty);
        if dst.is_none() {
            rollback(self);
        }
        dst
    }

    fn tuple_refinement_rows_valid(&self, elems: &[(ValueId, Ty)], arms: &[IrMatchArm]) -> bool {
        arms[..arms.len() - 1].iter().all(|a| {
            let IrPattern::Tuple { elements: pats } = &a.pattern else { return false };
            pats.len() == elems.len()
                && pats
                    .iter()
                    .zip(elems.iter())
                    .all(|(p, (_, ty))| self.tuple_refinement_row_valid(p, ty))
        })
    }

    fn tuple_refinement_row_valid(&self, p: &IrPattern, ty: &Ty) -> bool {
        match p {
            IrPattern::Wildcard => true,
            IrPattern::Literal { expr } => {
                !is_heap_ty(ty)
                    && matches!(expr.kind, IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. })
            }
            IrPattern::Constructor { .. } => self
                .custom_variant_type_name(ty)
                .is_some_and(|n| self.nested_refinement_pat_valid(p, &n)),
            _ => false,
        }
    }

    pub(crate) fn try_lower_tuple_refinement_unit_match(
        &mut self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
    ) -> bool {
        if arms.is_empty() || arms.iter().any(|a| a.guard.is_some()) {
            return false;
        }
        let IrExprKind::Tuple { elements } = &subject.kind else { return false };
        if !matches!(arms.last().map(|a| &a.pattern), Some(IrPattern::Wildcard)) {
            return false;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let mut elems: Vec<(ValueId, Ty)> = Vec::with_capacity(elements.len());
        for e in elements {
            let v = match &e.kind {
                IrExprKind::Var { id } => self.value_for(*id).ok(),
                _ if !is_heap_ty(&e.ty) => self.lower_scalar_value(e),
                _ => None,
            };
            match v {
                Some(v) => elems.push((v, e.ty.clone())),
                None => {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return false;
                }
            }
        }
        let valid = self.tuple_refinement_rows_valid(&elems, arms);
        if !valid || !self.tuple_refinement_unit_chain(&elems, arms) {
            self.ops.truncate(ops_mark);
            self.live_heap_handles.truncate(lhh_mark);
            return false;
        }
        true
    }

    fn tuple_refinement_unit_chain(
        &mut self,
        elems: &[(ValueId, Ty)],
        arms: &[IrMatchArm],
    ) -> bool {
        let Some(arm) = arms.first() else { return true };
        let lower_unit_arm = |s: &mut Self, body: &IrExpr| -> bool {
            let mark = s.live_heap_handles.len();
            s.unit_arm_depth += 1;
            let r = s.lower_branch_arm(None, body);
            s.unit_arm_depth -= 1;
            if r.is_err() {
                return false;
            }
            s.drop_arm_locals(mark);
            true
        };
        if matches!(arm.pattern, IrPattern::Wildcard) {
            return lower_unit_arm(self, &arm.body);
        }
        let IrPattern::Tuple { elements: pats } = &arm.pattern else { return false };
        let mut conj: Option<ValueId> = None;
        for (p, (v, ty)) in pats.iter().zip(elems.iter()) {
            let ci = match p {
                IrPattern::Wildcard => continue,
                IrPattern::Literal { expr } => {
                    let lit = self.fresh_value();
                    let value = match &expr.kind {
                        IrExprKind::LitInt { value } => *value,
                        IrExprKind::LitBool { value } => *value as i64,
                        _ => return false,
                    };
                    self.ops.push(Op::ConstInt { dst: lit, value });
                    let c = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: c, op: IntOp::Eq, a: *v, b: lit });
                    c
                }
                IrPattern::Constructor { .. } => {
                    let Some(vname) = self.custom_variant_type_name(ty) else { return false };
                    match self.nested_refinement_cond(*v, p, &vname) {
                        Some(c) => c,
                        None => return false,
                    }
                }
                _ => return false,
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
            return lower_unit_arm(self, &arm.body);
        };
        self.ops.push(Op::IfThen { cond, dst: None });
        if !lower_unit_arm(self, &arm.body) {
            return false;
        }
        self.ops.push(Op::Else { val: None });
        if !self.tuple_refinement_unit_chain(elems, &arms[1..]) {
            return false;
        }
        self.ops.push(Op::EndIf { val: None });
        true
    }
}
include!("result_match_value.rs");

fn classify_empty_rest_arms(
    arms: &[IrMatchArm],
) -> Option<(&IrExpr, (&IrExpr, Option<VarId>))> {
    let mut empty_arm: Option<&IrExpr> = None;
    let mut rest_arm: Option<(&IrExpr, Option<VarId>)> = None;
    for arm in arms {
        match &arm.pattern {
            IrPattern::List { elements, rest: None } if elements.is_empty() => {
                if empty_arm.is_some() {
                    return None;
                }
                empty_arm = Some(&arm.body);
            }
            IrPattern::Bind { var, .. } => {
                if rest_arm.is_some() {
                    return None;
                }
                rest_arm = Some((&arm.body, Some(*var)));
            }
            IrPattern::Wildcard => {
                if rest_arm.is_some() {
                    return None;
                }
                rest_arm = Some((&arm.body, None));
            }
            _ => return None,
        }
    }
    match (empty_arm, rest_arm) {
        (Some(e), Some(r)) => Some((e, r)),
        _ => None,
    }
}
