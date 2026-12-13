impl LowerCtx {
    fn lower_call_arg_operator(
        &mut self,
        a: &IrExpr,
        out: &mut Vec<CallArg>,
    ) -> Result<Option<ArgOutcome>, LowerError> {
        let _ = &out;
        match &a.kind {
            IrExprKind::UnwrapOr { expr, fallback } => {
                self.lower_call_arg_unwrap_or(a, expr, fallback).map(Some)
            }
            IrExprKind::Match { subject, .. }
                if !is_heap_ty(&a.ty) && is_heap_ty(&subject.ty) =>
            {
                self.lower_call_arg_scalar_match_over_heap(a).map(Some)
            }
            IrExprKind::Unwrap { .. } => match self.lower_unwrap_by_return(a)? {
                Some(v) if is_heap_ty(&a.ty) => Ok(Some(ArgOutcome::Value(CallArg::Handle(v)))),
                Some(v) => Ok(Some(ArgOutcome::Value(CallArg::Scalar(v)))),
                None => Err(LowerError::Unsupported(
                    "unwrap `!` in a call-argument position cannot be faithfully computed \
                     (needs early-return propagation; a Const/Opaque would be a silently \
                     wrong value) not in this brick"
                        .into(),
                )),
            },
            IrExprKind::Range { start, end, inclusive } if is_heap_ty(&a.ty) => self
                .lower_call_arg_range_list(a, start, end, *inclusive, out)
                .map(Some),
            IrExprKind::BinOp { .. }
            | IrExprKind::UnOp { .. }
            | IrExprKind::Try { .. }
            | IrExprKind::ToOption { .. }
            | IrExprKind::OptionalChain { .. }
            | IrExprKind::Range { .. }
            | IrExprKind::RuntimeCall { .. }
            | IrExprKind::If { .. }
            | IrExprKind::Match { .. } => {
                self.lower_call_arg_fresh_operator_value(a).map(Some)
            }
            IrExprKind::Member { .. }
            | IrExprKind::IndexAccess { .. }
            | IrExprKind::MapAccess { .. }
            | IrExprKind::TupleIndex { .. } => {
                self.lower_call_arg_extraction(a, out).map(Some)
            }
            _ => Ok(None),
        }
    }

    fn lower_call_arg_unwrap_or(
        &mut self,
        a: &IrExpr,
        expr: &IrExpr,
        fallback: &IrExpr,
    ) -> Result<ArgOutcome, LowerError> {
        let mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        Ok(ArgOutcome::Value(
            match self.try_lower_option_unwrap_or(expr, fallback, true) {
                Some(v) if is_heap_ty(&a.ty) => CallArg::Handle(v),
                Some(v) => CallArg::Scalar(v),
                None => {
                    self.ops.truncate(mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    self.lifted.truncate(lifted_mark);
                    if is_heap_ty(&a.ty)
                        && (expr.ty.is_result()
                            || matches!(&expr.ty,
                                Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, _)))
                    {
                        let tmp = self.fresh_synth_var();
                        if self.lower_bind(tmp, &a.ty, a).is_ok() {
                            if let Ok(v) = self.value_for(tmp) {
                                return Ok(ArgOutcome::Value(CallArg::Handle(v)));
                            }
                        }
                        self.ops.truncate(mark);
                        self.live_heap_handles.truncate(lhh_mark);
                        self.lifted.truncate(lifted_mark);
                    }
                    self.deferred_unwrap_or_call_arg(a, expr)?
                }
            },
        ))
    }

    fn deferred_unwrap_or_call_arg(
        &mut self,
        a: &IrExpr,
        expr: &IrExpr,
    ) -> Result<CallArg, LowerError> {
        if is_heap_ty(&a.ty) {
            return Err(LowerError::Unsupported(
                "non-lowerable `??` with a heap result in a call-argument \
                 position (would borrow an empty deferred heap value)"
                    .into(),
            ));
        }
        if matches!(&expr.ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, _))
        {
            return Err(LowerError::Unsupported(
                "non-lowerable `??` over an Option operand in a call-argument \
                 position cannot be faithfully computed (a Const-0 would take \
                 the fallback when the Option is Some) not in this brick"
                    .into(),
            ));
        }
        let dst = self.fresh_value();
        self.record_elided_calls(a);
        if crate::lower::strict_values() {
            return Err(crate::lower::strict_const_wall(&format!(
                "call argument ({})",
                kind_name(&a.kind)
            )));
        }
        self.ops.push(Op::Const { dst });
        Ok(CallArg::Scalar(dst))
    }

    fn lower_call_arg_scalar_match_over_heap(
        &mut self,
        a: &IrExpr,
    ) -> Result<ArgOutcome, LowerError> {
        let mark = self.ops.len();
        Ok(ArgOutcome::Value(match self.lower_scalar_value(a) {
            Some(v) => CallArg::Scalar(v),
            None => {
                self.ops.truncate(mark);
                return Err(LowerError::shaped(
                    a.span,
                    WallShape::VariantValueMatch,
                    "scalar-result match over a heap subject in a call-argument \
                     position outside the executable subset cannot be faithfully \
                     computed (a Const-0 would silently pick a wrong arm) not in \
                     this brick",
                ));
            }
        }))
    }

    fn lower_call_arg_range_list(
        &mut self,
        a: &IrExpr,
        start: &IrExpr,
        end: &IrExpr,
        inclusive: bool,
        out: &mut Vec<CallArg>,
    ) -> Result<ArgOutcome, LowerError> {
        let range_mark = self.ops.len();
        let (s_v, e_v0) = match (
            self.lower_scalar_value(start),
            self.lower_scalar_value(end),
        ) {
            (Some(sv), Some(ev)) => (sv, ev),
            _ => {
                self.ops.truncate(range_mark);
                return Err(LowerError::Unsupported(
                    "heap-result Range in a call-argument position cannot be                                  faithfully computed in this brick (non-scalar bound)"
                        .into(),
                ));
            }
        };
        let repr = repr_of(&a.ty)?;
        let dst = self.materialize_int_range(s_v, e_v0, inclusive, repr);
        out.push(self.materialized_call_arg(dst, repr, &a.ty));
        Ok(ArgOutcome::Pushed)
    }

    fn lower_call_arg_fresh_operator_value(
        &mut self,
        a: &IrExpr,
    ) -> Result<ArgOutcome, LowerError> {
        if is_heap_ty(&a.ty) {
            return Err(LowerError::Unsupported(format!(
                "heap-result {} in a call-argument position cannot be faithfully \
                 computed in this brick (would borrow an empty deferred heap value)",
                kind_name(&a.kind)
            )));
        }
        let mark = self.ops.len();
        Ok(ArgOutcome::Value(match self.lower_scalar_value(a) {
            Some(v) => CallArg::Scalar(v),
            None => {
                self.ops.truncate(mark);
                let dst = self.fresh_value();
                self.record_elided_calls(a);
                if crate::lower::strict_values() {
                    return Err(crate::lower::strict_const_wall(&format!(
                        "call argument ({})",
                        kind_name(&a.kind)
                    )));
                }
                self.ops.push(Op::Const { dst });
                CallArg::Scalar(dst)
            }
        }))
    }

    fn lower_call_arg_extraction(
        &mut self,
        a: &IrExpr,
        out: &mut Vec<CallArg>,
    ) -> Result<ArgOutcome, LowerError> {
        if is_heap_ty(&a.ty) {
            return self.alias_heap_extraction_call_arg(a);
        }
        self.load_scalar_extraction_call_arg(a, out)
    }

    fn alias_heap_extraction_call_arg(
        &mut self,
        a: &IrExpr,
    ) -> Result<ArgOutcome, LowerError> {
        let repr = repr_of(&a.ty)?;
        let dst = self.lower_heap_extraction(a)?;
        Ok(ArgOutcome::Value(if self.param_values.contains(&dst) {
            CallArg::Handle(dst)
        } else {
            self.materialized_call_arg(dst, repr, &a.ty)
        }))
    }

    fn load_scalar_extraction_call_arg(
        &mut self,
        a: &IrExpr,
        out: &mut Vec<CallArg>,
    ) -> Result<ArgOutcome, LowerError> {
        let mark = self.ops.len();
        Ok(ArgOutcome::Value(match self.lower_scalar_value(a) {
            Some(v) => CallArg::Scalar(v),
            None => {
                self.ops.truncate(mark);
                let lifted = self.lift_call_result_field_load(a);
                if let Some(v) = lifted {
                    out.push(CallArg::Scalar(v));
                    return Ok(ArgOutcome::Pushed);
                }
                self.ops.truncate(mark);
                if let IrExprKind::Member { object, .. } = &a.kind {
                    if matches!(object.kind, IrExprKind::Call { .. }) {
                        return Err(LowerError::Unsupported(
                            "scalar field access on a computed call result \
                             cannot be faithfully computed in this brick (a \
                             Const-0 would read a wrong value) not in this brick"
                                .into(),
                        ));
                    }
                }
                let dst = self.fresh_value();
                if crate::lower::strict_values() {
                    return Err(crate::lower::strict_const_wall(&format!(
                        "call argument ({})",
                        kind_name(&a.kind)
                    )));
                }
                self.ops.push(Op::Const { dst });
                self.record_elided_calls(a);
                CallArg::Scalar(dst)
            }
        }))
    }

    fn lift_call_result_field_load(&mut self, a: &IrExpr) -> Option<ValueId> {
        let IrExprKind::Member { object, field } = &a.kind else {
            return None;
        };
        if matches!(object.kind, IrExprKind::Call { .. }) && is_heap_ty(&object.ty) {
            let tmp = self.fresh_synth_var();
            let field = *field;
            let obj_ty = object.ty.clone();
            self.lower_bind(tmp, &obj_ty, object).ok().and_then(|_| {
                let synth = IrExpr {
                    kind: IrExprKind::Member {
                        object: Box::new(IrExpr {
                            kind: IrExprKind::Var { id: tmp },
                            ty: obj_ty,
                            span: object.span.clone(),
                            def_id: None,
                        }),
                        field,
                    },
                    ty: a.ty.clone(),
                    span: a.span.clone(),
                    def_id: None,
                };
                self.lower_scalar_value(&synth)
            })
        } else {
            None
        }
    }

    fn lower_call_arg_call(
        &mut self,
        a: &IrExpr,
        out: &mut Vec<CallArg>,
    ) -> Result<Option<ArgOutcome>, LowerError> {
        Ok(Some(ArgOutcome::Value(match &a.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, .. }
                if self.variant_layouts.is_ctor_for(name.as_str(), &a.ty) =>
            {
                let repr = repr_of(&a.ty)?;
                match self.try_lower_variant_ctor(a) {
                    Some(dst) => self.materialized_call_arg(dst, repr, &a.ty),
                    None => {
                        return Err(LowerError::Unsupported(format!(
                            "variant constructor `{}` argument cannot be faithfully \
                             materialized in this brick (a heap/recursive field — ADT brick 5)",
                            name.as_str()
                        )))
                    }
                }
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args: inner, .. } => {
                let inner_args = self.lower_call_args(inner)?;
                let dst = self.fresh_value();
                let repr = repr_of(&a.ty)?;
                self.ops.push(Op::CallFn {
                    dst: Some(dst),
                    name: name.as_str().to_string(),
                    args: inner_args,
                    result: Some(repr),
                });
                let arg = self.materialized_call_arg(dst, repr, &a.ty);
                if is_variant_ty(&a.ty) {
                    self.seed_variant_param(dst, &a.ty);
                }
                arg
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args: inner, .. } => {
                let dst = self.lower_pure_module_value_call(
                    module.as_str(),
                    func.as_str(),
                    inner,
                    &a.ty,
                )?;
                let repr = repr_of(&a.ty)?;
                if self.param_values.contains(&dst) {
                    CallArg::Handle(dst)
                } else {
                    self.materialized_call_arg(dst, repr, &a.ty)
                }
            }
            IrExprKind::Call { target, args: inner, .. } => {
                return self.lower_call_arg_opaque_call(a, target, inner, out)
            }
            _ => return Ok(None),
        })))
    }

    fn lower_call_arg_opaque_call(
        &mut self,
        a: &IrExpr,
        target: &CallTarget,
        inner: &[IrExpr],
        out: &mut Vec<CallArg>,
    ) -> Result<Option<ArgOutcome>, LowerError> {
        if is_heap_ty(&a.ty) {
            if let CallTarget::Computed { callee } = target {
                if let Some(v) = self.try_heap_opaque_computed_arg(callee, inner, &a.ty) {
                    out.push(CallArg::Handle(v));
                    return Ok(Some(ArgOutcome::Pushed));
                }
            }
            return Err(LowerError::Unsupported(
                "unresolvable method/computed call with a heap result in a \
                 call-argument position (would borrow an empty deferred heap value)"
                    .into(),
            ));
        }
        let mark = self.ops.len();
        if let Some(v) = self.try_lower_scalar_call(a, &a.ty) {
            return Ok(Some(ArgOutcome::Value(CallArg::Scalar(v))));
        }
        self.ops.truncate(mark);
        let dst = self.fresh_value();
        self.record_elided_calls(a);
        if crate::lower::strict_values() {
            return Err(crate::lower::strict_const_wall(&format!(
                "call argument ({})",
                kind_name(&a.kind)
            )));
        }
        self.ops.push(Op::Const { dst });
        Ok(Some(ArgOutcome::Value(CallArg::Scalar(dst))))
    }

    fn try_heap_opaque_computed_arg(
        &mut self,
        callee: &IrExpr,
        inner: &[IrExpr],
        ty: &Ty,
    ) -> Option<ValueId> {
        let mark = self.ops.len();
        let lhh = self.live_heap_handles.len();
        if let Some(v) = self.try_inline_direct_lambda_call_heap(callee, inner, ty) {
            return Some(v);
        }
        self.ops.truncate(mark);
        self.live_heap_handles.truncate(lhh);
        let Some(blk) = self.lower_closure_callee(callee) else {
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh);
            return None;
        };
        if let (Ok(crepr), Ok(lowered)) = (repr_of(ty), self.lower_call_args(inner)) {
            let dst = self.fresh_value();
            self.emit_closure_call(blk, Some(dst), lowered, Some(crepr));
            self.live_heap_handles.push(dst);
            if matches!(ty, Ty::Fn { .. }) {
                self.closure_values.insert(dst);
            }
            return Some(dst);
        }
        self.ops.truncate(mark);
        self.live_heap_handles.truncate(lhh);
        None
    }
}

impl LowerCtx {
    fn heap_view_slot_handle(&mut self, e: &IrExpr) -> Option<ValueId> {
        match &e.kind {
            IrExprKind::Var { id } => self.value_for(*id).ok(),
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
                if !self.variant_layouts.is_ctor_for(name.as_str(), &e.ty) =>
            {
                let lowered = self.lower_call_args(args).ok()?;
                let erepr = repr_of(&e.ty).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(dst),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(erepr),
                });
                self.live_heap_handles.push(dst);
                Some(dst)
            }
            _ => {
                let mut out: Vec<CallArg> = Vec::new();
                match self.lower_call_arg_into(e, &mut out) {
                    Ok(()) => match out.pop() {
                        Some(CallArg::Handle(v)) => Some(v),
                        _ => None,
                    },
                    Err(_) => None,
                }
            }
        }
    }

}

include!("calls_arg_b_range.rs");

include!("calls_arg_b_var_list.rs");
