impl LowerCtx {
    fn lambda_call_arg(&mut self, params: &[(VarId, Ty)], body: &IrExpr, fn_ty: &Ty) -> Result<CallArg, LowerError> {
        Ok(
    match self.lift_lambda(params, body, fn_ty) {
        Some(blk) => CallArg::Handle(blk),
        None => {
            return Err(LowerError::Unsupported(
                "lambda outside the liftable subset in a call-argument \
                 position (would pass an empty deferred closure env)"
                    .into(),
            ))
        }
    })
    }

    fn string_interp_call_arg(&mut self, parts: &[almide_ir::IrStringPart], ty: &Ty) -> Result<CallArg, LowerError> {
        let repr = repr_of(ty)?;
        Ok(
    match self.try_lower_string_interp(parts) {
        Some(dst) => self.materialized_call_arg(dst, repr, ty),
        None => {
            return Err(LowerError::Unsupported(
                "non-lowerable string interpolation in a call-argument position \
                 (would borrow an empty deferred String)"
                    .into(),
            ))
        }
    })
    }

    fn materialize_arg_or_wall(
        &mut self,
        built: Option<ValueId>,
        repr: Repr,
        ty: &Ty,
        msg: &str,
    ) -> Result<CallArg, LowerError> {
        let dst = built.ok_or_else(|| LowerError::Unsupported(msg.to_string()))?;
        Ok(self.materialized_call_arg(dst, repr, ty))
    }

    fn lower_call_arg_leaf(
        &mut self,
        a: &IrExpr,
        out: &mut Vec<CallArg>,
    ) -> Result<Option<ArgOutcome>, LowerError> {
        if a.ty == Ty::Unit {
            if matches!(a.kind, IrExprKind::Unit | IrExprKind::Var { .. }
                | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                | IrExprKind::IndexAccess { .. }) {
                let value = self.lower_scalar_value(a).ok_or_else(||
                    LowerError::at(a.span, "Unit argument value could not be lowered"))?;
                return Ok(Some(ArgOutcome::Value(CallArg::Scalar(value))));
            }
            self.lower_stmt_expr(a)?;
            return Ok(Some(ArgOutcome::Value(CallArg::Imm(0))));
        }
        let _ = &out;
        Ok(Some(ArgOutcome::Value(match &a.kind {
            IrExprKind::Block { expr: Some(_), .. } => {
                let var = self.fresh_synth_var();
                self.lower_bind(var, &a.ty, a)?;
                let value = IrExpr { kind: IrExprKind::Var { id: var }, ty: a.ty.clone(), span: a.span, def_id: None };
                self.lower_call_arg_into(&value, out)?;
                return Ok(Some(ArgOutcome::Pushed));
            }
            IrExprKind::Var { id } if matches!(a.ty, Ty::Fn { .. }) => {
                let v = self.value_or_global(*id)?;
                if self.closure_values.contains(&v) { CallArg::Handle(v) } else { CallArg::Scalar(v) }
            }
            IrExprKind::Var { id } if is_heap_ty(&a.ty) => {
                let v = self.value_or_global(*id)?;
                if crate::lower::strict_values() && self.deferred_opaque_binds.contains(&v) {
                    return Err(LowerError::Unsupported(
                        "deferred (Opaque) value passed as a call argument — the callee \
                         would read an empty block not in this brick"
                            .into(),
                    ));
                }
                CallArg::Handle(v)
            }
            IrExprKind::Var { id } => CallArg::Scalar(self.value_or_global(*id)?),
            IrExprKind::LitInt { value } => CallArg::Imm(*value),
            IrExprKind::Lambda { params, body, .. } => self.lambda_call_arg(params, body, &a.ty)?,
            IrExprKind::StringInterp { parts } => self.string_interp_call_arg(parts, &a.ty)?,
            IrExprKind::OptionSome { .. }
            | IrExprKind::OptionNone
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. } => {
                let repr = repr_of(&a.ty)?;
                let built = self.try_lower_option_ctor(a, &a.ty);
                self.materialize_arg_or_wall(built, repr, &a.ty, &format!(
                    "{} argument cannot be faithfully materialized in this brick \
                     (a heap payload outside the executable subset)",
                    kind_name(&a.kind)
                ))?
            }
            IrExprKind::Record { .. } => {
                let repr = repr_of(&a.ty)?;
                let built = self
                    .try_lower_record_construct(a)
                    .or_else(|| self.try_lower_scalar_record_construct(a));
                self.materialize_arg_or_wall(built, repr, &a.ty,
                    "record argument cannot be faithfully materialized in this \
                     brick (a field outside the executable subset)")?
            }
            IrExprKind::SpreadRecord { .. } => {
                let repr = repr_of(&a.ty)?;
                let built = self.try_lower_spread_record_construct(a);
                self.materialize_arg_or_wall(built, repr, &a.ty,
                    "spread-record argument cannot be faithfully materialized in this \
                     brick (a non-materialized base or a field outside the subset)")?
            }
            _ => return Ok(None),
        })))
    }

    fn heap_if_call_arg(
        &mut self,
        cond: &IrExpr,
        then: &IrExpr,
        else_: &IrExpr,
        ty: &Ty,
    ) -> Result<CallArg, LowerError> {
        Ok(    match self.try_lower_heap_result_if(cond, then, else_, ty) {
        Some(dst) => {
            let repr = repr_of(ty)?;
            self.materialized_call_arg(dst, repr, ty)
        }
        None => {
            return Err(LowerError::Unsupported(
                "heap-result `if` in a call-argument position outside the executable \
                 subset"
                    .into(),
            ))
        }
    })
    }

    pub(crate) fn try_lower_heap_match_via_if(
        &mut self,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
        ty: &Ty,
    ) -> Option<ValueId> {
        let e = self.desugar_match_to_if(subject, arms, ty)?;
        let (stmts, if_expr) = match e.kind {
            IrExprKind::If { .. } => (Vec::new(), e),
            IrExprKind::Block { stmts, expr: Some(tail) } => (stmts, *tail),
            _ => return None,
        };
        let IrExprKind::If { cond, then, else_ } = &if_expr.kind else { return None };
        let mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let dst = stmts.iter().all(|s| self.lower_stmt(s).is_ok()).then(|| {
            self.try_lower_heap_result_if(cond, then, else_, ty)
        }).flatten();
        if dst.is_none() {
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
        }
        dst
    }

    fn heap_match_call_arg(
        &mut self,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
        ty: &Ty,
    ) -> Result<CallArg, LowerError> {
        let value = {
            let lifted = self.try_lower_heap_match_via_if(subject, arms, ty);
            let lifted = lifted.or_else(|| {
                let builtin = is_variant_ty(&subject.ty);
                if !builtin && !(crate::lower::owned_tco_slots() && self.custom_variant_type_name(&subject.ty).is_some()) {
                    return None;
                }
                let mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let dst = self.try_lower_custom_variant_match(subject, arms, ty)
                    .or_else(|| builtin.then(|| self.try_lower_variant_value_match(subject, arms, ty)).flatten())
                    .or_else(|| self.try_lower_result_match_value(subject, arms, ty))
                    .or_else(|| self.try_lower_option_match_value(subject, arms, ty));
                if dst.is_none() {
                    self.ops.truncate(mark);
                    self.live_heap_handles.truncate(lhh_mark);
                }
                dst
            });
            match lifted {
                Some(dst) => {
                    let repr = repr_of(ty)?;
                    if crate::lower::owned_tco_slots() {
                        self.seed_variant_value_shape(dst, ty);
                    }
                    self.materialized_call_arg(dst, repr, ty)
                }
                None => {
                    return Err(LowerError::Unsupported(
                        "heap-result `match` in a call-argument position outside the \
                         executable subset"
                            .into(),
                    ))
                }
            }
        };
        Ok(value)
    }

    fn literal_call_arg(&mut self, a: &IrExpr, out: &mut Vec<CallArg>) -> Result<Option<ArgOutcome>, LowerError> {
        let repr = repr_of(&a.ty)?;
        Ok(Some(ArgOutcome::Value({
    if matches!(&a.kind, IrExprKind::EmptyMap)
        || matches!(&a.kind, IrExprKind::MapLiteral { entries } if entries.is_empty())
    {
        if let Some(dst) = self.try_lower_scalar_list_slots(&[]) {
            out.push(self.materialized_call_arg(dst, repr, &a.ty));
            return Ok(Some(ArgOutcome::Pushed));
        }
    }
    if matches!(&a.kind, IrExprKind::List { .. }) {
        if let Some(dst) = self.try_lower_record_list_literal(a) {
            out.push(CallArg::Handle(dst));
            return Ok(Some(ArgOutcome::Pushed));
        }
        if let Some(dst) = self
            .try_lower_str_list_literal(a)
            .or_else(|| self.try_lower_scalar_list_construct(a))
        {
            out.push(self.materialized_call_arg(dst, repr, &a.ty));
            return Ok(Some(ArgOutcome::Pushed));
        }
        if let Some(dst) = self.try_lower_heap_var_list_literal(a) {
            out.push(CallArg::Handle(dst));
            return Ok(Some(ArgOutcome::Pushed));
        }
    }
    let init = alloc_init(a);
    if matches!(init, Init::Opaque) {
        return Err(LowerError::Unsupported(format!(
            "{} argument cannot be faithfully materialized in this brick \
             (would borrow an empty deferred heap value)",
            kind_name(&a.kind)
        )));
    }
    let dst = self.fresh_value();
    if matches!(init, crate::Init::Empty) {
        self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&a.ty));
    }
    self.ops.push(Op::Alloc { dst, repr, init });
    self.record_elided_calls(a);
    self.materialized_call_arg(dst, repr, &a.ty)
})))
    }

    fn lower_call_arg_aggregate(
        &mut self,
        a: &IrExpr,
        out: &mut Vec<CallArg>,
    ) -> Result<Option<ArgOutcome>, LowerError> {
        let _ = &out;
        Ok(Some(ArgOutcome::Value(match &a.kind {
            IrExprKind::Tuple { elements } => {
                let repr = repr_of(&a.ty)?;
                let built = self
                    .try_lower_tuple_construct(elements)
                    .or_else(|| self.try_lower_scalar_tuple_construct(elements));
                self.materialize_arg_or_wall(built, repr, &a.ty,
                    "Tuple argument cannot be faithfully materialized in this brick \
                     (an element outside the executable subset)")?
            }
            IrExprKind::If { cond, then, else_ } if is_heap_ty(&a.ty) => {
                self.heap_if_call_arg(cond, then, else_, &a.ty)?
            }
            IrExprKind::Match { subject, arms } if is_heap_ty(&a.ty) => {
                self.heap_match_call_arg(subject, arms, &a.ty)?
            }
            IrExprKind::LitStr { .. }
            | IrExprKind::List { .. }
            | IrExprKind::MapLiteral { .. }
            | IrExprKind::EmptyMap
            | IrExprKind::ClosureCreate { .. } => return self.literal_call_arg(a, out),
            IrExprKind::LitBool { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: if *value { 1 } else { 0 } });
                CallArg::Scalar(dst)
            }
            IrExprKind::LitFloat { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: crate::lower::float_lit_bits(*value, &a.ty) });
                CallArg::Scalar(dst)
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. } => {
                let repr = repr_of(&a.ty)?;
                match self.try_lower_concat_str(a) {
                    Some(dst) => self.materialized_call_arg(dst, repr, &a.ty),
                    None => {
                        return Err(LowerError::Unsupported(
                            "non-lowerable string concat in a call-argument position \
                             (would borrow an empty deferred String)"
                                .into(),
                        ))
                    }
                }
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, .. } => {
                let repr = repr_of(&a.ty)?;
                match self.try_lower_concat_list(a) {
                    Some(dst) => self.materialized_call_arg(dst, repr, &a.ty),
                    None => {
                        return Err(LowerError::Unsupported(
                            "non-lowerable list concat in a call-argument position \
                             (would borrow an empty deferred list)"
                                .into(),
                        ))
                    }
                }
            }
            _ => return Ok(None),
        })))
    }
}

include!("calls_arg_b.rs");
