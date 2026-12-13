impl LowerCtx {
    fn lower_tail_heap_call_computed(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } = &tail.kind else { unreachable!() };
        let mark = self.live_heap_handles.len();
        let Some(blk) = self.closure_block_of_mut(callee) else {
            return Err(LowerError::at(
                tail.span,
                "heap-result method/computed call cannot be faithfully returned in this \
                 brick (would move out an empty deferred heap value)",
            ));
        };
        let lowered = self.lower_call_args(args)?;
        let dst = self.fresh_value();
        let repr = repr_of(&tail.ty)?;
        self.emit_closure_call(blk, Some(dst), lowered, Some(repr));
        self.drop_arm_locals(mark);
        Ok(Some(dst))
    }

    fn lower_tail_scalar(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        match &tail.kind {
            IrExprKind::Var { id } => Ok(Some(self.value_or_global(*id)?)),
            IrExprKind::Call { .. } => self.lower_tail_scalar_call(tail),
            IrExprKind::LitInt { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: *value });
                Ok(Some(dst))
            }
            IrExprKind::LitFloat { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: crate::lower::float_lit_bits(*value, &tail.ty) });
                Ok(Some(dst))
            }
            IrExprKind::LitBool { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: *value as i64 });
                Ok(Some(dst))
            }
            IrExprKind::BinOp { .. } | IrExprKind::RuntimeCall { .. } => {
                self.lower_tail_scalar_value_or_deferred(tail)
            }
            IrExprKind::Member { .. }
            | IrExprKind::TupleIndex { .. }
            | IrExprKind::IndexAccess { .. } => {
                self.lower_tail_scalar_value_or_deferred(tail)
            }
            IrExprKind::UnOp { .. } if !is_heap_ty(&tail.ty) => {
                self.lower_tail_scalar_value_or_deferred(tail)
            }
            IrExprKind::MapAccess { .. }
            | IrExprKind::Try { .. }
            | IrExprKind::ToOption { .. }
            | IrExprKind::OptionalChain { .. }
            | IrExprKind::Range { .. } => self.lower_tail_scalar_deferred_const(tail),
            IrExprKind::Unwrap { expr } => {
                if self.decl_ret_is_result || self.ret_is_result_abi {
                    self.lower_tail(Some(expr))
                } else {
                    self.lower_tail_scalar_value_or_deferred(tail)
                }
            }
            IrExprKind::UnwrapOr { .. } => self.lower_tail_scalar_unwrap_or(tail),
            IrExprKind::If { .. } => self.lower_tail_scalar_if(tail),
            IrExprKind::Match { .. } => self.lower_tail_scalar_match(tail),
            other => Err(LowerError::Unsupported(format!(
                "scalar tail {} not in this brick",
                kind_name(other)
            ))),
        }
    }

    fn lower_tail_scalar_call(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.try_lower_scalar_call(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        self.lower_tail_scalar_deferred_const(tail)
    }

    fn lower_tail_scalar_value_or_deferred(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let mark = self.ops.len();
        if let Some(dst) = self.lower_scalar_value(tail) {
            return Ok(Some(dst));
        }
        self.ops.truncate(mark);
        if let Some(container) = crate::lower::extraction_container(tail) {
            if is_heap_ty(&container.ty)
                && matches!(&container.kind, IrExprKind::UnwrapOr { .. } | IrExprKind::Call { .. })
            {
                let lhh_mark = self.live_heap_handles.len();
                let lifted_mark = self.lifted.len();
                let tmp = self.fresh_synth_var();
                if self.lower_bind(tmp, &container.ty, container).is_ok() {
                    let synth = IrExpr {
                        kind: IrExprKind::Var { id: tmp },
                        ty: container.ty.clone(),
                        span: container.span.clone(),
                        def_id: None,
                    };
                    let rebuilt = crate::lower::rebuild_extraction(tail, synth);
                    if let Some(dst) = self.lower_scalar_value(&rebuilt) {
                        return Ok(Some(dst));
                    }
                }
                self.ops.truncate(mark);
                self.live_heap_handles.truncate(lhh_mark);
                self.lifted.truncate(lifted_mark);
            }
        }
        self.lower_tail_scalar_deferred_const(tail)
    }

    fn lower_tail_scalar_deferred_const(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let dst = self.fresh_value();
        if crate::lower::strict_values() {
            return Err(crate::lower::strict_const_wall("tail"));
        }
        self.ops.push(Op::Const { dst });
        self.record_elided_calls(tail);
        Ok(Some(dst))
    }

    fn lower_tail_scalar_unwrap_or(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::UnwrapOr { expr, fallback } = &tail.kind else { unreachable!() };
        if let Some(dst) = self.try_lower_option_unwrap_or(expr, fallback, false) {
            return Ok(Some(dst));
        }
        if is_variant_ty(&expr.ty) {
            return Err(LowerError::Unsupported(
                "?? over an Option/Result operand in tail position outside the \
                 executable subset cannot be faithfully computed (a Const-0 would be \
                 a wrong value) not in this brick"
                    .into(),
            ));
        }
        self.lower_tail_scalar_deferred_const(tail)
    }

    fn lower_tail_scalar_if(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::If { cond, then, else_ } = &tail.kind else { unreachable!() };
        if let Some(dst) = self.try_lower_scalar_if(cond, then, else_, &tail.ty) {
            return Ok(Some(dst));
        }
        self.lower_tail_scalar_linearized_const(tail)
    }

    fn lower_tail_scalar_linearized_const(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        self.lower_branch(tail)?;
        let dst = self.fresh_value();
        if crate::lower::strict_values() {
            return Err(crate::lower::strict_const_wall("tail"));
        }
        self.ops.push(Op::Const { dst });
        Ok(Some(dst))
    }

    fn lower_tail_scalar_match(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Match { subject, arms } = &tail.kind else { unreachable!() };
        if let Some(dst) = self.try_lower_tuple_extract_scalar_slot(subject, arms) {
            return Ok(Some(dst));
        }
        if let Some(dst) =
            self.try_lower_custom_variant_match(subject, arms, &tail.ty)
        {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_tuple_refinement_match(subject, arms, &tail.ty) {
            return Ok(Some(dst));
        }
        if is_variant_ty(&subject.ty) {
            return self.lower_tail_scalar_variant_match(subject, arms, tail);
        }
        if let Some(if_expr) = self.desugar_match_to_if(subject, arms, &tail.ty) {
            let mark = self.ops.len();
            let lhh = self.live_heap_handles.len();
            if let Some(dst) = self.lower_scalar_arm(&if_expr) {
                return Ok(Some(dst));
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh);
        }
        self.lower_tail_scalar_linearized_const(tail)
    }

    fn try_lower_tuple_extract_scalar_slot(
        &mut self,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> Option<ValueId> {
        if let Some((idx, elem_ty)) = self.tuple_extract_match_index(subject, arms) {
            if !is_heap_ty(&elem_ty) {
                let synth = Self::synth_tuple_index(subject, idx, elem_ty);
                let mark = self.ops.len();
                if let Some(dst) = self.lower_scalar_value(&synth) {
                    return Some(dst);
                }
                self.ops.truncate(mark);
            }
        }
        None
    }

    fn lower_tail_scalar_variant_match(
        &mut self,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
        tail: &IrExpr,
    ) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.try_lower_variant_value_match(subject, arms, &tail.ty) {
            return Ok(Some(dst));
        }
        if matches!(tail.ty, Ty::Unit) {
            return self.lower_tail_scalar_linearized_const(tail);
        }
        Err(LowerError::Unsupported(
            "variant (Option/Result) match in tail position outside the \
             executable subset cannot be faithfully computed (a Const-0 would \
             silently pick a wrong arm) not in this brick"
                .into(),
        ))
    }
}

impl LowerCtx {
    fn lower_tail_heap_unwrap_or(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        use almide_ir::{IrMatchArm, IrPattern, VarId};
        let IrExprKind::UnwrapOr { expr, fallback } = &tail.kind else { unreachable!() };
        if !expr.ty.is_result() {
            let mark = self.ops.len();
            let lhh_mark = self.live_heap_handles.len();
            let lifted_mark = self.lifted.len();
            let first = self.lower_tail_heap_fresh(tail);
            if first.is_ok() {
                return first;
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
            self.lifted.truncate(lifted_mark);
            let tmp = self.fresh_synth_var();
            if self.lower_bind(tmp, &tail.ty, tail).is_ok() {
                let var_tail = IrExpr {
                    kind: IrExprKind::Var { id: tmp },
                    ty: tail.ty.clone(),
                    span: tail.span.clone(),
                    def_id: None,
                };
                if let Ok(v) = self.lower_tail_heap_var(&var_tail) {
                    return Ok(v);
                }
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
            self.lifted.truncate(lifted_mark);
            return first;
        }
        let payload_ty = tail.ty.clone();
        let p = VarId(crate::lower::desugar_var_seed());
        let bind = IrPattern::Bind { var: p, ty: payload_ty.clone() };
        let (hit, miss) = if expr.ty.is_result() {
            (
                IrPattern::Ok { inner: Box::new(bind) },
                IrPattern::Err { inner: Box::new(IrPattern::Wildcard) },
            )
        } else {
            (IrPattern::Some { inner: Box::new(bind) }, IrPattern::None)
        };
        let payload = IrExpr {
            kind: IrExprKind::Var { id: p },
            ty: payload_ty,
            span: tail.span.clone(),
            def_id: None,
        };
        let rewritten = IrExpr {
            kind: IrExprKind::Match {
                subject: expr.clone(),
                arms: vec![
                    IrMatchArm { pattern: hit, guard: None, body: payload },
                    IrMatchArm { pattern: miss, guard: None, body: (**fallback).clone() },
                ],
            },
            ty: tail.ty.clone(),
            span: tail.span.clone(),
            def_id: tail.def_id,
        };
        self.lower_tail_heap_match(&rewritten)
    }
}

impl LowerCtx {
    fn lower_tail_result_ctor_via_bound_payload(&mut self, tail: &IrExpr) -> Option<ValueId> {
        let dst = self.lower_result_ctor_bound_payload(tail, &tail.ty)?;
        if let Some(pos) = self.ops.iter().rposition(|op| matches!(op, Op::Consume { v } if *v == dst)) {
            self.ops.remove(pos);
        }
        Some(dst)
    }

    pub(crate) fn lower_result_ctor_arm_via_bound_payload(
        &mut self,
        arm: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let dst = self.lower_result_ctor_bound_payload(arm, result_ty)?;
        self.drop_arm_locals(arm_mark);
        Some(dst)
    }

    fn lower_result_ctor_bound_payload(&mut self, ctor: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let (IrExprKind::ResultOk { expr: payload }
        | IrExprKind::ResultErr { expr: payload }
        | IrExprKind::OptionSome { expr: payload }) = &ctor.kind
        else {
            return None;
        };
        let retried = |id: &VarId| {
            BOUND_PAYLOADS.with(|b| b.borrow().contains(id))
                || self.value_of.get(id).is_some_and(|v| self.param_values.contains(v))
        };
        if !is_heap_ty(&payload.ty) || matches!(&payload.kind, IrExprKind::Var { id } if retried(id)) {
            return None;
        }
        let mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        let tmp = self.fresh_synth_var();
        let lowered = self.lower_bind(tmp, &payload.ty, payload).ok().and_then(|()| {
            if self.ops[mark..]
                .iter()
                .any(|op| matches!(op, Op::Alloc { init: crate::Init::Opaque, .. }))
            {
                return None;
            }
            let var = IrExpr {
                kind: IrExprKind::Var { id: tmp },
                ty: payload.ty.clone(),
                span: payload.span,
                def_id: None,
            };
            let kind = match &ctor.kind {
                IrExprKind::ResultOk { .. } => IrExprKind::ResultOk { expr: Box::new(var) },
                IrExprKind::OptionSome { .. } => IrExprKind::OptionSome { expr: Box::new(var) },
                _ => IrExprKind::ResultErr { expr: Box::new(var) },
            };
            let rebuilt = IrExpr { kind, ..ctor.clone() };
            BOUND_PAYLOADS.with(|b| b.borrow_mut().insert(tmp));
            let arm = self.lower_heap_result_arm(&rebuilt, result_ty);
            BOUND_PAYLOADS.with(|b| b.borrow_mut().remove(&tmp));
            arm
        });
        if lowered.is_none() {
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
            self.lifted.truncate(lifted_mark);
        }
        lowered
    }
}

thread_local! {
    static BOUND_PAYLOADS: std::cell::RefCell<std::collections::HashSet<VarId>> = std::cell::RefCell::new(std::collections::HashSet::new());
}

include!("closure_variant_capture.rs");

#[cfg(test)]
mod result_payload_retry_tests {
    use super::*;
    #[test]
    fn bound_result_payload_does_not_retry_an_identical_constructor() {
        use almide_lang::types::constructor::TypeConstructorId as C;
        let mut ctx = LowerCtx::default();
        let ty = Ty::Tuple(vec![Ty::String, Ty::Int].into());
        let payload = IrExpr { kind: IrExprKind::Var { id: VarId(0) }, ty: ty.clone(), span: None, def_id: None };
        let ctor = IrExpr { kind: IrExprKind::ResultOk { expr: Box::new(payload) },
            ty: Ty::Applied(C::Result, vec![ty, Ty::String].into()), span: None, def_id: None };
        ctx.value_of.insert(VarId(0), ValueId(0));
        ctx.param_values.insert(ValueId(0));
        ctx.materialized_aggregates.insert(ValueId(0));
        assert!(ctx.lower_result_ctor_bound_payload(&ctor, &ctor.ty).is_none());
        assert!(ctx.ops.is_empty(), "a declined retry must leave the original binding intact");
    }
}
