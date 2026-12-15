impl LowerCtx {
    fn lower_tail_heap_fresh_list_concat_interp(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.try_lower_record_list_literal_tail(tail) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_str_list_literal(tail) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_scalar_list_construct(tail) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_concat_str(tail) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_concat_list(tail) {
            return Ok(Some(dst));
        }
        if let IrExprKind::StringInterp { parts } = &tail.kind {
            if let Some(dst) = self.try_lower_string_interp(parts) {
                return Ok(Some(dst));
            }
        }
        Ok(None)
    }

    fn lower_tail_heap_fresh_ctors_and_opaque(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.lower_tail_heap_fresh_variant_ctors(tail)? {
            return Ok(Some(dst));
        }
        if matches!(&tail.kind, IrExprKind::SpreadRecord { .. }) {
            let mark = self.live_heap_handles.len();
            if let Some(dst) = self.try_lower_spread_record_construct(tail) {
                self.ops.push(Op::Consume { v: dst });
                self.drop_arm_locals(mark);
                return Ok(Some(dst));
            }
        }
        if matches!(&tail.kind, IrExprKind::Record { .. }) {
            let mark = self.live_heap_handles.len();
            if let Some(dst) = self
                .try_lower_record_construct(tail)
                .or_else(|| self.try_lower_scalar_record_construct(tail))
            {
                self.ops.push(Op::Consume { v: dst });
                self.drop_arm_locals(mark);
                return Ok(Some(dst));
            }
        }
        if matches!(tail.kind, IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. })
            && matches!(
                &tail.ty,
                Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                    if a.len() == 2
            )
        {
            let ty = tail.ty.clone();
            if let Some(dst) = self.lower_heap_result_arm(tail, &ty) {
                if let Some(pos) = self
                    .ops
                    .iter()
                    .rposition(|op| matches!(op, Op::Consume { v } if *v == dst))
                {
                    self.ops.remove(pos);
                }
                return Ok(Some(dst));
            }
            if let Some(dst) = self.lower_tail_result_ctor_via_bound_payload(tail) {
                return Ok(Some(dst));
            }
        }
        let repr = repr_of(&tail.ty)?;
        let init = alloc_init(tail);
        if matches!(init, Init::Opaque) {
            return Err(LowerError::Unsupported(format!(
                "heap-result {} cannot be faithfully returned in this brick \
                 (would move out an empty deferred heap value)",
                kind_name(&tail.kind)
            )));
        }
        let dst = self.fresh_value();
        if matches!(init, crate::Init::Empty) {
            self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&tail.ty));
        }
        self.ops.push(Op::Alloc { dst, repr, init });
        self.record_elided_calls(tail);
        Ok(Some(dst))
    }

    fn lower_tail_heap_fresh_variant_ctors(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.lower_tail_heap_fresh_option_ctors(tail)? {
            return Ok(Some(dst));
        }
        self.lower_tail_heap_fresh_result_tuple_ctors(tail)
    }

    fn lower_tail_heap_fresh_option_ctors(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.try_lower_result_variant_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if self.is_scalar_ok_variant_err_result(&tail.ty) {
            if let Some(dst) = self.try_lower_result_err_variant_ctor(tail, &tail.ty) {
                self.live_heap_handles.retain(|h| *h != dst);
                return Ok(Some(dst));
            }
        }
        if let Some(dst) = self.try_lower_option_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let IrExprKind::UnwrapOr { expr, fallback } = &tail.kind {
            if let Some(dst) = self.try_lower_option_unwrap_or(expr, fallback, false) {
                return Ok(Some(dst));
            }
        }
        if let IrExprKind::ResultOk { expr } = &tail.kind {
            if matches!(expr.ty, Ty::Unit)
                && matches!(
                    expr.kind,
                    IrExprKind::Match { .. }
                        | IrExprKind::If { .. }
                        | IrExprKind::Block { .. }
                        | IrExprKind::Call { .. }
                )
            {
                let payload = (**expr).clone();
                self.lower_stmt_expr(&payload)?;
                let unit_ok = IrExpr {
                    kind: IrExprKind::ResultOk {
                        expr: Box::new(IrExpr {
                            kind: IrExprKind::Unit,
                            ty: Ty::Unit,
                            span: None,
                            def_id: None,
                        }),
                    },
                    ty: tail.ty.clone(),
                    span: None,
                    def_id: None,
                };
                if let Some(dst) = self.try_lower_result_scalar_ok_ctor(&unit_ok, &tail.ty) {
                    return Ok(Some(dst));
                }
                return Err(LowerError::Unsupported(
                    "unit-payload `ok(<effect>)` return whose `ok(())` block is \
                     outside the ctor subset (the payload's effects were already \
                     emitted) not in this brick"
                        .into(),
                ));
            }
        }
        Ok(None)
    }

    fn lower_tail_heap_fresh_result_tuple_ctors(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(dst) = self.try_lower_result_record_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_option_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_option_scalar_str_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_value_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_str_int_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_value_int_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_list_str_int_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_list_value_int_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_result_scalar_ok_ctor(tail, &tail.ty) {
            return Ok(Some(dst));
        }
        Ok(None)
    }

    fn lower_tail_heap_call_named_ctor(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        match self.try_lower_variant_ctor(tail) {
            Some(dst) => Ok(Some(dst)),
            None => Err(LowerError::Unsupported(
                "variant constructor returned directly cannot be faithfully \
                 materialized in this brick (a heap/recursive field outside the \
                 executable subset)"
                    .into(),
            )),
        }
    }

    fn lower_tail_heap_call_named(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &tail.kind else { unreachable!() };
        let mark = self.live_heap_handles.len();
        let lowered = self.lower_call_args(args)?;
        let dst = self.fresh_value();
        let repr = repr_of(&tail.ty)?;
        self.ops.push(Op::CallFn {
            dst: Some(dst),
            name: name.as_str().to_string(),
            args: lowered,
            result: Some(repr),
        });
        self.drop_arm_locals(mark);
        Ok(Some(dst))
    }

    fn lower_tail_heap_call_module(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &tail.kind else { unreachable!() };
        let mark = self.live_heap_handles.len();
        let dst = self.lower_pure_module_value_call(
            module.as_str(),
            func.as_str(),
            args,
            &tail.ty,
        )?;
        self.live_heap_handles.retain(|h| *h != dst);
        self.drop_arm_locals(mark);
        Ok(Some(dst))
    }

    fn lower_tail_heap_extraction(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let dst = self.lower_heap_extraction(tail)?;
        if self.param_values.contains(&dst) {
            let owned = self.fresh_value();
            self.ops.push(Op::Dup { dst: owned, src: dst });
            return Ok(Some(owned));
        }
        Ok(Some(dst))
    }

    fn lower_tail_heap_if(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::If { cond, then, else_ } = &tail.kind else { unreachable!() };
        if let Some(dst) = self.try_lower_heap_result_if(cond, then, else_, &tail.ty) {
            return Ok(Some(dst));
        }
        Err(LowerError::Unsupported(
            "heap-result `if` outside the executable subset cannot be faithfully \
             returned in this brick (would move out an empty deferred heap value)"
                .into(),
        ))
    }

    fn lower_tail_heap_match(&mut self, tail: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        let IrExprKind::Match { subject, arms } = &tail.kind else { unreachable!() };
        if let Some((idx, elem_ty)) = self.tuple_extract_match_index(subject, arms) {
            let synth = Self::synth_tuple_index(subject, idx, elem_ty);
            return self.lower_tail(Some(&synth));
        }
        if let Some(dst) =
            self.try_lower_custom_variant_match(subject, arms, &tail.ty)
        {
            return Ok(Some(dst));
        }
        if is_variant_ty(&subject.ty) {
            if let Some(dst) =
                self.try_lower_variant_value_match(subject, arms, &tail.ty)
            {
                return Ok(Some(dst));
            }
        }
        if let Some(dst) = self.try_lower_result_match_value(subject, arms, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_option_match_value(subject, arms, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_list_match_value(subject, arms, &tail.ty) {
            return Ok(Some(dst));
        }
        if let Some(dst) = self.try_lower_tuple_refinement_match(subject, arms, &tail.ty) {
            return Ok(Some(dst));
        }
        let lifted = self.desugar_match_to_if(subject, arms, &tail.ty).and_then(|e| {
            let (stmts, if_expr) = match e.kind {
                IrExprKind::If { .. } => (Vec::new(), e),
                IrExprKind::Block { stmts, expr: Some(t) } => (stmts, *t),
                _ => return None,
            };
            let IrExprKind::If { cond, then, else_ } = &if_expr.kind else { return None };
            for s in &stmts {
                self.lower_stmt(s).ok()?;
            }
            self.try_lower_heap_result_if(cond, then, else_, &tail.ty)
        });
        if let Some(dst) = lifted {
            return Ok(Some(dst));
        }
        Err(LowerError::Unsupported(
            "heap-result `match` outside the executable subset cannot be faithfully \
             returned in this brick (would move out an empty deferred heap value)"
                .into(),
        ))
    }
}
