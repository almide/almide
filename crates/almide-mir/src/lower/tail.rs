use super::*;
use crate::{Init, Op, ValueId};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind,
};
use almide_lang::types::Ty;

fn scalar_retyped_match_tail(tail: &IrExpr) -> Option<IrExpr> {
    if !is_heap_ty(&tail.ty) {
        return None;
    }
    let IrExprKind::Match { subject, arms } = &tail.kind else {
        return None;
    };
    let arm_tys_scalar = !arms.is_empty()
        && arms.iter().all(|a| !is_heap_ty(&a.body.ty) && !matches!(a.body.ty, Ty::Unknown));
    if !arm_tys_scalar {
        return None;
    }
    Some(IrExpr {
        kind: IrExprKind::Match { subject: subject.clone(), arms: arms.clone() },
        ty: arms[0].body.ty.clone(),
        span: tail.span.clone(),
        def_id: tail.def_id,
    })
}

impl LowerCtx {
    pub(crate) fn unwrap_tail_err_mismatch(&self, inner: &IrExpr) -> bool {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        if let (Ty::Applied(TC::Result, a), Some(fe)) = (&inner.ty, &self.decl_fn_err) {
            a.len() == 2 && &a[1] != fe
        } else {
            false
        }
    }

    pub(crate) fn lower_heap_extraction(&mut self, expr: &IrExpr) -> Result<ValueId, LowerError> {
        if !self.binding_is_mutable {
            if let Some(borrowed) = self.try_lower_heap_field_borrow(expr) {
                return Ok(borrowed);
            }
        } else if let Some(borrowed) = self.try_lower_heap_field_borrow(expr) {
            let owned = self.fresh_value();
            self.ops.push(Op::Dup { dst: owned, src: borrowed });
            if crate::lower::owned_tco_slots() {
                self.seed_faithful_read_shape(owned, &expr.ty);
                self.seed_variant_read_shape(owned, &expr.ty);
                if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a) = &expr.ty {
                    if let Some(payload) = a.first().filter(|p| is_heap_ty(p)) {
                        self.value_shapes.insert(owned, crate::lower::VariantShape::Option);
                        let rn = self.record_or_anon_drop_type_name(payload);
                        let d = self.value_drops.entry(owned).or_default();
                        if let Some(rn) = rn {
                            d.named_route = Some(format!("optrec:{rn}"));
                        }
                        d.flat_elems = true;
                    }
                }
            }
            return Ok(owned);
        }
        let container = extraction_container(expr).ok_or_else(|| {
            LowerError::shaped(
                expr.span,
                WallShape::TailExtraction,
                format!("{} is not a field/element extraction", kind_name(&expr.kind)),
            )
        })?;
        let src = match &container.kind {
            IrExprKind::Var { id } if is_heap_ty(&container.ty) => self.value_or_global(*id)?,
            IrExprKind::Call { .. } | IrExprKind::UnwrapOr { .. } | IrExprKind::Record { .. }
                if is_heap_ty(&container.ty) =>
            {
                let tmp = self.fresh_synth_var();
                self.lower_bind(tmp, &container.ty, container)?;
                let synth_container = IrExpr {
                    kind: IrExprKind::Var { id: tmp },
                    ty: container.ty.clone(),
                    span: container.span,
                    def_id: None,
                };
                let synth_extraction = rebuild_extraction(expr, synth_container);
                return self.lower_heap_extraction(&synth_extraction);
            }
            other => {
                return Err(LowerError::Unsupported(format!(
                    "heap extraction whose container is {} (not a tracked heap var) not in this brick",
                    kind_name(other)
                )))
            }
        };
        let dst = self.fresh_value();
        self.ops.push(Op::Dup { dst, src });
        Ok(dst)
    }

    fn try_lower_heap_list_elem_borrow(&mut self, expr: &IrExpr) -> Option<ValueId> {
        use crate::PrimKind;
        let IrExprKind::IndexAccess { object, index } = &expr.kind else {
            unreachable!("caller matched an index access")
        };
        {
            if !crate::lower::is_heap_elem_list_ty(&object.ty) {
                return None;
            }
            let list = match &object.kind {
                IrExprKind::Var { id } if is_heap_ty(&object.ty) => {
                    let v = self.value_or_global(*id).ok()?;
                    let slot = crate::native_inout::is_lowering_inout_var(*id);
                    if !slot && !self.materialized_lists.contains(&v) && !self.param_values.contains(&v) {
                        return None;
                    }
                    v
                }
                IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                    if is_heap_ty(&object.ty) =>
                {
                    self.try_lower_heap_field_borrow(object)?
                }
                _ => return None,
            };
            let idx = self.lower_scalar_value(index)?;
            let h = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list] });
            let addr = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::ElemAddr, dst: Some(addr), args: vec![h, idx] });
            let dst = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(dst), args: vec![addr] });
            self.param_values.insert(dst);
            return Some(dst);
        }
    }

    pub(crate) fn tuple_extract_match_index(
        &self,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> Option<(usize, Ty)> {
        use almide_ir::IrPattern;
        if !matches!(subject.ty, Ty::Tuple(_)) {
            return None;
        }
        if arms.len() != 1 || arms[0].guard.is_some() {
            return None;
        }
        let elements = match &arms[0].pattern {
            IrPattern::Tuple { elements } => elements,
            _ => return None,
        };
        let mut bound: Option<(usize, almide_ir::VarId, Ty)> = None;
        for (i, p) in elements.iter().enumerate() {
            match p {
                IrPattern::Bind { var, ty } => {
                    if bound.is_some() {
                        return None;
                    }
                    bound = Some((i, *var, ty.clone()));
                }
                IrPattern::Wildcard => {}
                _ => return None,
            }
        }
        let (idx, var, ty) = bound?;
        match &arms[0].body.kind {
            IrExprKind::Var { id } if *id == var => Some((idx, ty)),
            _ => None,
        }
    }

    pub(crate) fn synth_tuple_index(subject: &IrExpr, index: usize, elem_ty: Ty) -> IrExpr {
        IrExpr {
            kind: IrExprKind::TupleIndex { object: Box::new(subject.clone()), index },
            ty: elem_ty,
            span: subject.span,
            def_id: None,
        }
    }

    pub(crate) fn lower_tail(&mut self, tail: Option<&IrExpr>) -> Result<Option<ValueId>, LowerError> {
        let tail = match tail {
            Some(t) => t,
            None => return Ok(None),
        };
        if let IrExprKind::Block { stmts, expr } = &tail.kind {
            for s in stmts {
                self.lower_stmt(s)?;
            }
            return self.lower_tail(expr.as_deref());
        }
        if let Some(retyped) = scalar_retyped_match_tail(tail) {
            return self.lower_tail_scalar(&retyped);
        }
        if matches!(tail.ty, Ty::Unit | Ty::Never) {
            return self.lower_tail_unit(tail);
        }
        if is_unit_result_ty(&tail.ty) && !self.decl_ret_is_result && !self.ret_is_result_abi {
            if let Some(r) = self.lower_voided_effect_tail(tail) {
                return r;
            }
        }
        if is_heap_ty(&tail.ty) {
            return self.lower_tail_heap(tail);
        }
        self.lower_tail_scalar(tail)
    }

    fn lower_voided_effect_tail(
        &mut self,
        tail: &IrExpr,
    ) -> Option<Result<Option<ValueId>, LowerError>> {
        match &tail.kind {
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => {
                Some(self.lower_tail(Some(expr)))
            }
            IrExprKind::Call { .. } => Some(match self.lower_effect_call(tail) {
                Ok(_) => Ok(None),
                Err(e) => Err(e),
            }),
            _ => None,
        }
    }

    fn lower_tail_unit(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        match &tail.kind {
            IrExprKind::Unit => Ok(None),
            IrExprKind::Call { .. } => {
                self.lower_stmt_expr(tail)?;
                Ok(None)
            }
            IrExprKind::If { cond, then, else_ }
                if self.try_lower_unit_if(cond, then, else_) =>
            {
                Ok(None)
            }
            IrExprKind::Match { subject, arms } => {
                if let Some(if_expr) = self.desugar_match_to_if(subject, arms, &Ty::Unit) {
                    if let IrExprKind::If { cond, then, else_ } = &if_expr.kind {
                        if self.try_lower_unit_if(cond, then, else_) {
                            return Ok(None);
                        }
                    }
                }
                if self.try_lower_tuple_refinement_unit_match(subject, arms) {
                    return Ok(None);
                }
                self.lower_branch(tail)?;
                Ok(None)
            }
            IrExprKind::If { .. } => {
                self.lower_branch(tail)?;
                Ok(None)
            }
            IrExprKind::ForIn { var, var_tuple, iterable, body } => {
                self.lower_for_in(*var, var_tuple, iterable, body)?;
                Ok(None)
            }
            IrExprKind::While { cond, body } => {
                self.lower_while(cond, body)?;
                Ok(None)
            }
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => {
                if self.unwrap_tail_err_mismatch(expr) {
                    return Err(LowerError::Unsupported(
                        "tail `!` propagates a Result whose err type differs from the fn's \
                         (v0 map_err-coerces it) — the pass-through would type-pun the err \
                         payload not in this brick"
                            .into(),
                    ));
                }
                self.lower_tail(Some(expr))
            }
            IrExprKind::Var { .. } => Ok(None),
            other => Err(LowerError::Unsupported(format!(
                "Unit-typed tail {} not in this brick",
                kind_name(other)
            ))),
        }
    }

    fn lower_tail_heap(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        match &tail.kind {
            IrExprKind::Var { .. } => self.lower_tail_heap_var(tail),
            IrExprKind::Unwrap { .. } => self.lower_tail_heap_unwrap(tail),
            IrExprKind::Lambda { .. } => self.lower_tail_heap_lambda(tail),
            IrExprKind::List { .. }
            | IrExprKind::MapLiteral { .. }
            | IrExprKind::EmptyMap
            | IrExprKind::Record { .. }
            | IrExprKind::SpreadRecord { .. }
            | IrExprKind::Tuple { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::StringInterp { .. }
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. }
            | IrExprKind::OptionSome { .. }
            | IrExprKind::OptionNone
            | IrExprKind::BinOp { .. }
            | IrExprKind::UnOp { .. }
            | IrExprKind::Try { .. }
            | IrExprKind::ToOption { .. }
            | IrExprKind::OptionalChain { .. }
            | IrExprKind::ClosureCreate { .. }
            | IrExprKind::Range { .. }
            | IrExprKind::RuntimeCall { .. } => self.lower_tail_heap_fresh(tail),
            IrExprKind::Call { target: CallTarget::Named { name }, .. }
                if self.variant_layouts.is_ctor_for(name.as_str(), &tail.ty) =>
            {
                self.lower_tail_heap_call_named_ctor(tail)
            }
            IrExprKind::Call { target: CallTarget::Named { .. }, .. } => {
                self.lower_tail_heap_call_named(tail)
            }
            IrExprKind::Call { target: CallTarget::Module { .. }, .. } => {
                self.lower_tail_heap_call_module(tail)
            }
            IrExprKind::Member { .. }
            | IrExprKind::IndexAccess { .. }
            | IrExprKind::MapAccess { .. }
            | IrExprKind::TupleIndex { .. } => self.lower_tail_heap_extraction(tail),
            IrExprKind::If { .. } => self.lower_tail_heap_if(tail),
            IrExprKind::Match { .. } => self.lower_tail_heap_match(tail),
            IrExprKind::UnwrapOr { .. } => self.lower_tail_heap_unwrap_or(tail),
            IrExprKind::Call { target: CallTarget::Computed { callee }, .. }
                if self.closure_value_of(callee).is_some() || Self::is_fn_member_callee(callee) =>
            {
                self.lower_tail_heap_call_computed(tail)
            }
            IrExprKind::Call { .. } => {
                Err(LowerError::Unsupported(
                    "heap-result method/computed call cannot be faithfully returned in this \
                     brick (would move out an empty deferred heap value)"
                        .into(),
                ))
            }
            other => Err(LowerError::Unsupported(format!(
                "heap move-out from {} (only a bound var, fresh literal, or call) not in this brick",
                kind_name(other)
            ))),
        }
    }

    fn lower_tail_heap_var(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Var { id } = &tail.kind else { unreachable!() };
        let v = self.value_or_global(*id)?;
        if crate::lower::strict_values() && self.deferred_opaque_binds.contains(&v) {
            return Err(LowerError::Unsupported(
                "deferred (Opaque) value returned — the caller would read an \
                 empty block not in this brick"
                    .into(),
            ));
        }
        if self.param_values.contains(&v) {
            let dst = self.fresh_value();
            self.ops.push(Op::Dup { dst, src: v });
            return Ok(Some(dst));
        }
        self.live_heap_handles.retain(|h| *h != v);
        Ok(Some(v))
    }

    fn lower_tail_heap_unwrap(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Unwrap { expr } = &tail.kind else { unreachable!() };
        if crate::lower::owned_tco_slots() && self.bang_dies {
            return Err(LowerError::at(
                tail.span,
                "tail `!` over a heap payload in a fn whose `!` ends the process: its value \
                 is the payload, and the Result cannot be handed back in its place",
            ));
        }
        if self.unwrap_tail_err_mismatch(expr) {
            return Err(LowerError::Unsupported(
                "tail `!` propagates a Result whose err type differs from the fn's \
                 (v0 map_err-coerces it) — the pass-through would type-pun the err \
                 payload not in this brick"
                    .into(),
            ));
        }
        self.lower_tail(Some(expr))
    }

    fn lower_tail_heap_lambda(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Lambda { params, body, .. } = &tail.kind else { unreachable!() };
        match self.lift_lambda(params, body, &tail.ty) {
            Some(blk) => {
                self.live_heap_handles.retain(|h| *h != blk);
                Ok(Some(blk))
            }
            None => Err(LowerError::Unsupported(
                "lambda outside the liftable subset returned (heap/Float captures \
                 are a later ratchet) — cannot be faithfully materialized"
                    .into(),
            )),
        }
    }

    fn lower_tail_heap_fresh(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.lower_tail_heap_fresh_literals(tail)? {
            return Ok(Some(dst));
        }
        self.lower_tail_heap_fresh_ctors_and_opaque(tail)
    }

    fn lower_tail_heap_fresh_literals(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.lower_tail_heap_fresh_record_tuple(tail)? {
            return Ok(Some(dst));
        }
        self.lower_tail_heap_fresh_list_concat_interp(tail)
    }

    fn lower_tail_heap_fresh_record_tuple(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let IrExprKind::Record { .. } = &tail.kind {
            if let Some(dst) = self
                .try_lower_record_construct(tail)
                .or_else(|| self.try_lower_scalar_record_construct(tail))
            {
                return Ok(Some(dst));
            }
        }
        if let IrExprKind::SpreadRecord { .. } = &tail.kind {
            if let Some(dst) = self.try_lower_spread_record_construct(tail) {
                return Ok(Some(dst));
            }
        }
        if let IrExprKind::Tuple { elements } = &tail.kind {
            if let Some(dst) = self
                .try_lower_scalar_tuple_construct(elements)
                .or_else(|| self.try_lower_tuple_construct(elements))
            {
                return Ok(Some(dst));
            }
        }
        Ok(None)
    }
}

include!("tail_b.rs");
include!("tail_c.rs");

include!("tail_aggregate.rs");
