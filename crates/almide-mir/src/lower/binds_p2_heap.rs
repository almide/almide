impl LowerCtx {
    pub(crate) fn lower_bind_heap(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        if !self.try_lower_bind_heap_unwrap_or_precheck(var, ty, value)? {
            self.lower_bind_heap_kind(var, ty, value)?;
        }
        if let Some(dst) = self.value_of.get(&var) {
            self.aggregate_blocks.entry(*dst).or_insert_with(|| crate::render_native_rec::block_key(ty));
        }
        Ok(())
    }

    fn try_lower_bind_heap_unwrap_or_precheck(
        &mut self,
        var: VarId,
        ty: &Ty,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        if let IrExprKind::UnwrapOr { expr, fallback } = &value.kind {
            crate::trace::trace("ALMIDE_DBG_QQ", || format!("[qq-bind] reached: expr.ty={:?} is_result={} is_option={}", expr.ty, expr.ty.is_result(), expr.ty.is_option()));
            let lifted_mark = self.lifted.len();
            if let Some(dst) = self.try_lower_option_unwrap_or(expr, fallback, true) {
                self.value_of.insert(var, dst);
                return Ok(true);
            }
            self.lifted.truncate(lifted_mark);
            if expr.ty.is_result() {
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let rewritten = Self::unwrap_or_as_result_match(value, expr, fallback);
                let r = self.lower_bind(var, ty, &rewritten);
                crate::trace::trace("ALMIDE_DBG_QQ", || format!("[qq-bind] result-match rewrite: {:?}", r.as_ref().err()));
                if r.is_ok() {
                    return Ok(true);
                }
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                self.lifted.truncate(lifted_mark);
            }
            if expr.ty.is_option() {
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let rewritten = Self::unwrap_or_as_option_match(value, expr, fallback);
                if self.lower_bind(var, ty, &rewritten).is_ok() {
                    return Ok(true);
                }
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                self.lifted.truncate(lifted_mark);
            }
            if is_variant_ty(&expr.ty) {
                return Err(LowerError::Unsupported(
                    "heap-result ?? over an Option/Result operand outside the executable subset \
                     (e.g. an Option[record] default) cannot be faithfully computed in this brick"
                        .into(),
                ));
            }
        }
        Ok(false)
    }

    pub(crate) fn unwrap_or_as_result_match(value: &IrExpr, expr: &IrExpr, fallback: &IrExpr) -> IrExpr {
        use almide_ir::{IrMatchArm, IrPattern};
        let payload_ty = value.ty.clone();
        let p = VarId(crate::lower::desugar_var_seed());
        let bind = IrPattern::Bind { var: p, ty: payload_ty.clone() };
        let payload = IrExpr {
            kind: IrExprKind::Var { id: p },
            ty: payload_ty,
            span: value.span.clone(),
            def_id: None,
        };
        IrExpr {
            kind: IrExprKind::Match {
                subject: Box::new(expr.clone()),
                arms: vec![
                    IrMatchArm {
                        pattern: IrPattern::Ok { inner: Box::new(bind) },
                        guard: None,
                        body: payload,
                    },
                    IrMatchArm {
                        pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) },
                        guard: None,
                        body: fallback.clone(),
                    },
                ],
            },
            ty: value.ty.clone(),
            span: value.span.clone(),
            def_id: value.def_id,
        }
    }

    pub(crate) fn unwrap_or_as_option_match(value: &IrExpr, expr: &IrExpr, fallback: &IrExpr) -> IrExpr {
        use almide_ir::{IrMatchArm, IrPattern};
        let payload_ty = value.ty.clone();
        let p = VarId(crate::lower::desugar_var_seed());
        let bind = IrPattern::Bind { var: p, ty: payload_ty.clone() };
        let payload = IrExpr {
            kind: IrExprKind::Var { id: p },
            ty: payload_ty,
            span: value.span.clone(),
            def_id: None,
        };
        IrExpr {
            kind: IrExprKind::Match {
                subject: Box::new(expr.clone()),
                arms: vec![
                    IrMatchArm {
                        pattern: IrPattern::Some { inner: Box::new(bind) },
                        guard: None,
                        body: payload,
                    },
                    IrMatchArm {
                        pattern: IrPattern::None,
                        guard: None,
                        body: fallback.clone(),
                    },
                ],
            },
            ty: value.ty.clone(),
            span: value.span.clone(),
            def_id: value.def_id,
        }
    }

    fn lower_bind_heap_kind(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        match &value.kind {
            IrExprKind::Var { .. } => self.lower_bind_heap_var_alias(var, ty, value),
            IrExprKind::Lambda { .. } => self.lower_bind_heap_lambda(var, ty, value),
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
            | IrExprKind::Unwrap { .. }
            | IrExprKind::UnwrapOr { .. }
            | IrExprKind::ToOption { .. }
            | IrExprKind::OptionalChain { .. }
            | IrExprKind::ClosureCreate { .. }
            | IrExprKind::RuntimeCall { .. } => {
                self.lower_bind_heap_fresh(var, ty, value)
            }
            IrExprKind::Range { .. } => self.lower_bind_heap_range(var, ty, value),
            IrExprKind::Member { .. }
            | IrExprKind::IndexAccess { .. }
            | IrExprKind::MapAccess { .. }
            | IrExprKind::TupleIndex { .. } => self.lower_bind_heap_extraction_arm(var, ty, value),
            IrExprKind::Call { target: CallTarget::Named { .. }, .. } => {
                self.lower_bind_heap_call_named(var, ty, value)
            }
            IrExprKind::Call { target: CallTarget::Module { .. }, .. } => {
                self.lower_bind_heap_call_module(var, ty, value)
            }
            IrExprKind::Call { target: CallTarget::Computed { callee }, .. }
                if self.closure_value_of(callee).is_some()
                    || Self::is_fn_member_callee(callee)
                    || Self::is_fn_building_call(callee)
                    || matches!(callee.kind, IrExprKind::Lambda { .. })
                    || matches!(&callee.kind, IrExprKind::Var { id } if Self::is_slot_global_fn(*id)) =>
            {
                self.lower_bind_heap_call_computed(var, ty, value)
            }
            IrExprKind::Call { .. } => {
                Err(LowerError::Unsupported(
                    "heap-result method/computed call bound to a var cannot be faithfully \
                     computed in this brick (would bind an empty deferred heap value)"
                        .into(),
                ))
            }
            IrExprKind::Match { .. } => {
                self.lower_bind_heap_match(var, ty, value)
            }
            IrExprKind::If { .. } => {
                self.lower_bind_heap_if(var, ty, value)
            }
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                for s in stmts {
                    self.lower_stmt(s)?;
                }
                self.lower_bind(var, ty, tail)
            }
            other => {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!("[heap-bind] declined value (ty {ty:?}): {other:#?}")
                });
                Err(LowerError::Unsupported(format!(
                    "heap bind from {} not in this brick",
                    kind_name(other)
                )))
            }
        }
    }

    pub(super) fn lower_bind_heap_var_alias(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::Var { id } = &value.kind else { unreachable!() };
        let src = self.value_or_global(*id)?;
        let dst = self.fresh_value();
        self.value_of.insert(var, dst);
        self.ops.push(Op::Dup { dst, src });
        self.live_heap_handles.push(dst);
        if self.materialized_aggregates.contains(&src)
            || (self.param_values.contains(&src) && self.aggregate_field_tys(ty).is_some())
        {
            self.materialized_aggregates.insert(dst);
        }
        if self.materialized_lists.contains(&src) {
            self.materialized_lists.insert(dst);
        }
        if self.closure_values.contains(&src) {
            self.closure_values.insert(dst);
        }
        if let Some(shape) = self.value_shapes.get(&src).cloned() {
            self.value_shapes.entry(dst).or_insert(shape);
        }
        if self.param_values.contains(&src) && is_scalar_elem_list_ty(ty) {
            self.materialized_lists.insert(dst);
        }
        if crate::native_inout::is_lowering_inout_var(*id)
            || (crate::lower::owned_tco_slots() && self.param_values.contains(&src))
        {
            self.seed_faithful_read_shape(dst, ty);
            self.seed_variant_read_shape(dst, ty);
        }
        if self.value_drops.get(&src).is_some_and(|d| d.flat_elems) {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
        if self.value_drops.get(&src).is_some_and(|d| d.str_str_elems) {
            self.value_drops.entry(dst).or_default().str_str_elems = true;
        }
        if self.value_handles.contains(&src) {
            self.value_handles.insert(dst);
        }
        if let Some(mask) = self.record_masks.get(&src).cloned() {
            self.record_masks.insert(dst, mask);
        }
        if let Some(route) = self.value_drops.get(&src).and_then(|d| d.named_route.as_ref()).cloned() {
            self.value_drops.entry(dst).or_default().named_route = Some(route);
        }
        Ok(())
    }

    fn lower_bind_heap_lambda(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::Lambda { params, body, .. } = &value.kind else { unreachable!() };
        if !self.reassigned_vars.contains(&var) {
            self.lambda_bindings.insert(var, (params.clone(), (**body).clone()));
        }
        if let Some(dst) = self.lift_lambda(params, body, ty) {
            self.value_of.insert(var, dst);
            return Ok(());
        }
        let dst = self.fresh_value();
        let repr = repr_of(ty)?;
        let init = alloc_init(value);
        if matches!(init, Init::Opaque) {
            self.deferred_opaque_binds.insert(dst);
        }
        self.value_of.insert(var, dst);
        if matches!(init, crate::Init::Empty) {
            self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&value.ty));
        }
        self.ops.push(Op::Alloc { dst, repr, init });
        self.live_heap_handles.push(dst);
        self.record_elided_calls(value);
        Ok(())
    }

    fn lower_bind_heap_extraction_arm(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let dst = self.lower_heap_extraction(value)?;
        self.value_of.insert(var, dst);
        if matches!(ty, Ty::Fn { .. }) {
            self.closure_values.insert(dst);
        }
        if self.param_values.contains(&dst) {
            self.seed_variant_read_shape(dst, ty);
            if crate::lower::owned_tco_slots() {
                self.seed_faithful_read_shape(dst, ty);
                self.seed_call_named_heap_drop_route(dst, ty);
            }
        }
        if !self.param_values.contains(&dst) {
            self.live_heap_handles.push(dst);
        } else if crate::lower::place_root(value).is_some_and(|r| self.borrow_release_roots.contains(&r)) {
            let owned = self.fresh_value();
            self.ops.push(Op::Dup { dst: owned, src: dst });
            self.seed_call_named_heap_drop_route(owned, ty);
            self.live_heap_handles.push(owned);
        }
        Ok(())
    }

    fn lower_bind_heap_fresh(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        if self.try_lower_bind_heap_fresh_quick(var, ty, value)? {
            return Ok(());
        }
        if self.try_lower_bind_heap_fresh_variant_honest_wall(var, ty, value)? {
            return Ok(());
        }
        if self.try_lower_bind_heap_fresh_tuple(var, value)? {
            return Ok(());
        }
        if self.try_lower_bind_heap_fresh_record(var, value)? {
            return Ok(());
        }
        if self.try_lower_bind_heap_fresh_spread_record(var, value)? {
            return Ok(());
        }
        if self.try_lower_bind_heap_fresh_scalar_list(var, ty, value)? {
            return Ok(());
        }
        self.lower_bind_heap_fresh_opaque(var, ty, value)
    }

    fn lower_bind_heap_range(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        if self.range_counting_vars.contains_key(&var) {
            return Ok(());
        }
        let IrExprKind::Range { start, end, inclusive } = &value.kind else { unreachable!() };
        let range_mark = self.ops.len();
        let (s_v, e_v0) = match (self.lower_scalar_value(start), self.lower_scalar_value(end)) {
            (Some(sv), Some(ev)) => (sv, ev),
            _ => {
                self.ops.truncate(range_mark);
                return Err(LowerError::Unsupported(
                    "a Range initializer with a non-scalar bound cannot be materialized \
                     in this brick (a deferred empty value would iterate zero times)"
                        .into(),
                ));
            }
        };
        let repr = repr_of(ty)?;
        let dst = self.materialize_int_range(s_v, e_v0, *inclusive, repr);
        self.value_of.insert(var, dst);
        self.seed_call_module_heap_read_shape(dst, ty, "list", "range", true);
        self.seed_call_module_heap_drop_route(dst, ty);
        Ok(())
    }
}
