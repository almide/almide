impl LowerCtx {
    pub(crate) fn open_library_loop(&mut self) {
        self.ops.push(Op::LoopStart);
        if crate::charge_probe::probe_enabled() {
            self.ops.push(crate::charge_probe::FREE_LOOP);
        }
    }

    pub(crate) fn fresh_value(&mut self) -> ValueId {
        let id = ValueId(self.next_value);
        self.next_value += 1;
        id
    }

    pub(crate) fn fresh_synth_var(&mut self) -> almide_ir::VarId {
        let id = almide_ir::VarId(u32::MAX - self.synth_var_count);
        self.synth_var_count += 1;
        id
    }

    pub(crate) fn bind_params(&mut self, params: &[IrParam]) -> Result<Vec<MirParam>, LowerError> {
        let mut out = Vec::new();
        for p in params {
            let v = self.fresh_value();
            self.value_of.insert(p.var, v);
            self.var_decl_tys.insert(p.var, p.ty.clone());
            if matches!(p.ty, Ty::Fn { .. }) {
                self.closure_values.insert(v);
            }
            let repr = param_repr_of(&p.ty)?;
            if repr.is_heap() {
                self.param_values.insert(v);
                self.seed_variant_param(v, &p.ty);
            }
            out.push(MirParam { value: v, repr });
        }
        Ok(out)
    }

    fn seed_heap_result_param(&mut self, v: ValueId, ty: &Ty, err_ty: &Ty) {
        self.value_shapes.insert(v, crate::lower::VariantShape::ResultHeapOk);
        if is_result_listval_ty(ty) {
            self.value_drops.entry(v).or_default().value_result_list = true;
            return;
        }
        if is_value_result_ty(ty) {
            self.value_drops.entry(v).or_default().value_result = true;
            return;
        }
        self.value_drops.entry(v).or_default().flat_elems = true;
        let Some(vn) = self.custom_variant_type_name(err_ty) else {
            return;
        };
        if !self.variant_layouts.needs_recursive_drop(&vn, &|rn| {
            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
        }) {
            return;
        }
        self.value_drops.entry(v).or_default().named_route = Some(format!("reserr:{vn}"));
    }

    fn seed_variant_param(&mut self, v: ValueId, ty: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId;
        match ty {
            Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => {
                self.value_shapes.insert(v, crate::lower::VariantShape::Option);
                if is_heap_ty(&a[0]) {
                    self.value_drops.entry(v).or_default().flat_elems = true;
                }
            }
            Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => {
                if is_heap_ty(&a[0]) && is_heap_ty(&a[1]) {
                    self.seed_heap_result_param(v, ty, &a[1]);
                } else {
                    self.value_shapes.insert(v, crate::lower::VariantShape::ResultScalar);
                    if is_heap_ty(&a[1]) {
                        self.value_drops.entry(v).or_default().flat_elems = true;
                    }
                }
            }
            Ty::Record { .. } | Ty::Tuple(_) | Ty::Named(..)
                if self.aggregate_field_tys(ty).is_some() =>
            {
                self.materialized_aggregates.insert(v);
            }
            _ => {}
        }
    }

    fn first_body_desugar(&self, body: &IrExpr) -> Option<IrExpr> {
        self.first_resolution_desugar(body)
            .or_else(|| self.first_match_shape_desugar(body))
    }

    fn first_resolution_desugar(&self, body: &IrExpr) -> Option<IrExpr> {
        if let Some(rewritten) = crate::lower::desugar_method_calls(body, &self.record_layouts) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_guard(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_beta_reduce(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_tuple_unwrap_or(body) {
            return Some(rewritten);
        }
        let unit_main = self.fn_name == "main" && !self.decl_ret_is_result;
        if let Some(rewritten) =
            desugar_effect_unwrap(body, unit_main, self.ret_is_result_abi, &self.variant_layouts)
        {
            return Some(rewritten);
        }
        if unit_main {
            if let Some(rewritten) = crate::lower::desugar_unit_main_err_arms(body) {
                return Some(rewritten);
            }
        }
        if let Some(rewritten) = crate::lower::desugar_sort_by_cached_keys(body) {
            return Some(rewritten);
        }
        None
    }

    fn first_match_shape_desugar(&self, body: &IrExpr) -> Option<IrExpr> {
        if let Some(rewritten) = crate::lower::desugar_to_option_calls(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_result_combinator_to_match(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_offtype_testing_asserts(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = desugar_heap_branches(body, &self.variant_layouts) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_scalar_tuple_literal_match(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_scalar_guard_match(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_tuple_variant_match(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) =
            crate::lower::desugar_tuple_variant_match_deep(body, &self.variant_layouts)
        {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_tuple_empty_list_match(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_fan_block(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_record_destructure_match(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_list_pattern_match(body) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_variant_guard_match(body, &self.variant_layouts) {
            return Some(rewritten);
        }
        if let Some(rewritten) = crate::lower::desugar_prune_unreachable_arms(body) {
            return Some(rewritten);
        }
        None
    }

    pub(crate) fn lower_body_into(&mut self, body: &IrExpr) -> Result<Option<ValueId>, LowerError> {
        if let Some(rewritten) = self.first_body_desugar(body) {
            return self.lower_body_into(&rewritten);
        }
        crate::trace::trace_for("ALMIDE_DBG_LOWER_FN", &self.fn_name, || format!(
            "=== LOWER-BODY {} ===\n{}", self.fn_name, crate::lower::dump_ir(body)));
        for v in crate::lower::loop_reassigned_vars(body) {
            self.loop_reassigned_vars.insert(v);
        }
        self.reassigned_vars.extend(crate::lower::reassigned_vars(body));
        self.borrow_release_roots.extend(crate::lower::borrow_release_roots(body));
        self.precopy_branch_mutated_params(body);
        for (v, r) in crate::lower::range_counting_vars(body) {
            self.range_counting_vars.entry(v).or_insert(r);
        }
        let (stmts, tail): (&[IrStmt], Option<&IrExpr>) = match &body.kind {
            IrExprKind::Block { stmts, expr } => (stmts, expr.as_deref()),
            _ => (&[], Some(body)),
        };
        for stmt in stmts {
            self.lower_stmt(stmt)?;
        }
        let ret = self.lower_tail(tail)?;
        self.emit_scope_end_drops();
        Ok(ret)
    }

    pub(crate) fn lower_stmt(&mut self, stmt: &IrStmt) -> Result<(), LowerError> {
        self.pending_inplace_receiver = None;
        match &stmt.kind {
            IrStmtKind::Bind { var, ty, value, mutability } => {
                self.var_decl_tys.insert(*var, ty.clone());
                let prev = self.binding_is_mutable;
                let prev_var = self.binding_var;
                self.binding_is_mutable = matches!(mutability, almide_ir::Mutability::Var);
                self.binding_var = Some(*var);
                let r = self.lower_bind(*var, ty, value);
                self.binding_is_mutable = prev;
                self.binding_var = prev_var;
                r
            }
            IrStmtKind::Assign { var, value } => self.lower_stmt_assign(*var, value),
            IrStmtKind::BindDestructure { pattern, value } => {
                self.lower_destructure(pattern, value)
            }
            IrStmtKind::IndexAssign { target, index, value } => self.lower_stmt_index_assign(*target, index, value),
            IrStmtKind::FieldAssign { target, field, value } => self.lower_stmt_field_assign(*target, *field, value),
            IrStmtKind::MapInsert { target, key, value } => self.lower_stmt_map_insert(*target, key, value),
            IrStmtKind::Expr { expr } => self.lower_stmt_expr(expr),
            IrStmtKind::Comment { .. } => Ok(()),
            IrStmtKind::Guard { cond, else_ } => {
                self.record_elided_calls(cond);
                self.record_elided_calls(else_);
                let _ = (cond, else_);
                Err(LowerError::Unsupported(
                    "guard-else early return cannot be faithfully lowered (v1 has no early-return                      control flow; deferring it silently miscompiles the !cond path) not in this brick"
                        .into(),
                ))
            }
            other => Err(LowerError::Unsupported(format!(
                "statement {} not in the value-semantics subset",
                stmt_kind_name(other)
            ))),
        }
    }

    fn lower_stmt_assign(&mut self, var: VarId, value: &IrExpr) -> Result<(), LowerError> {
        if let Some(&cell) = self.cell_of.get(&var) {
            return self.lower_cell_assign(var, cell, value);
        }
        if !self.value_of.contains_key(&var) {
            if let Some((index, gty)) = crate::lower::mutable_global_info(var) {
                return self.lower_mutable_global_assign(var, index, &gty, value);
            }
        }
        if crate::native_inout::is_lowering_inout_var(var) && is_heap_ty(&value.ty) {
            return self.lower_scalar_loop_heap_reassign(var, value);
        }
        if self.is_while_body_local(var) && is_heap_ty(&value.ty) {
            return self.lower_straight_rebind(var, value);
        }
        if self.scalar_loop_depth > 0 {
            return self.lower_stmt_assign_scalar_loop(var, value);
        }
        if self.unit_arm_depth > 0 {
            if let Some(result) = self.lower_stmt_assign_unit_arm(var, value) {
                return result;
            }
        }
        self.lower_stmt_assign_fallback(var, value)
    }

    fn lower_stmt_assign_unit_arm(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Option<Result<(), LowerError>> {
        if is_heap_ty(&value.ty) {
            self.lower_stmt_assign_unit_heap(var, value)
        } else {
            self.lower_stmt_assign_unit_scalar(var, value)
        }
    }

    fn lower_stmt_assign_fallback(&mut self, var: VarId, value: &IrExpr) -> Result<(), LowerError> {
        if self.in_frame > 0 && is_heap_ty(&value.ty) {
            if crate::lower::strict_values() {
                return Err(LowerError::Unsupported(
                    "heap reassignment inside a control-flow frame — deferring \
                     the write would be a silent no-op; the branch-merged handle \
                     slot is not in this brick"
                        .into(),
                ));
            }
            if let Some(wall) = self.elided_outer_while_accumulation(var) {
                return Err(wall);
            }
            self.record_elided_calls(value);
            Ok(())
        } else {
            self.lower_straight_rebind(var, value)
        }
    }

    fn lower_stmt_assign_scalar_loop(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        if is_heap_ty(&value.ty) {
            return self.lower_scalar_loop_heap_reassign(var, value);
        }
        self.lower_scalar_loop_scalar_reassign(var, value)
    }

    fn lower_scalar_loop_heap_reassign(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        if self.try_lower_scalar_loop_self_append(var, value) {
            return Ok(());
        }
        if self.try_lower_scalar_loop_empty_reset(var, value) {
            return Ok(());
        }
        if let Some(&slot_local) = self.value_of.get(&var) {
            let new = self.lower_scalar_loop_fresh_owned_producer(value);
            if let Some(new) = new {
                if new != slot_local {
                    if self.rebind_loop_slot(var, slot_local, new)? {
                        self.live_heap_handles.retain(|&v| v != new);
                    }
                    return Ok(());
                }
            }
        }
        crate::trace::trace("ALMIDE_DBG_ELEM", || {
            format!(
                "[loop-assign] var {var:?} slot={} value kind {} ty {:?}",
                self.value_of.contains_key(&var),
                crate::lower::kind_name(&value.kind),
                value.ty
            )
        });
        Err(LowerError::Unsupported(
            "heap reassignment in a scalar loop body".into(),
        ))
    }

    fn try_lower_scalar_loop_self_append(&mut self, var: VarId, value: &IrExpr) -> bool {
        if let IrExprKind::BinOp {
            op: almide_ir::BinOp::ConcatList,
            left,
            ..
        } = &value.kind
        {
            if matches!(&left.kind, IrExprKind::Var { id } if id == &var) {
                if let Some(&slot_local) = self.value_of.get(&var) {
                    if let Some(new) = self.try_lower_concat_list(value) {
                        return self.rebind_loop_slot(var, slot_local, new).is_ok();
                    }
                }
            }
        }
        false
    }

    fn try_lower_scalar_loop_empty_reset(&mut self, var: VarId, value: &IrExpr) -> bool {
        if let Some(&slot_local) = self.value_of.get(&var) {
            let empty = match &value.kind {
                IrExprKind::List { elements } if elements.is_empty() => Some(
                    crate::Init::IntList(vec![]),
                ),
                IrExprKind::LitStr { value: s } if s.is_empty() => {
                    Some(crate::Init::Str(String::new()))
                }
                _ => None,
            };
            if let Some(init) = empty {
                let new = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: new,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init,
                });
                return self.rebind_loop_slot(var, slot_local, new).is_ok();
            }
        }
        false
    }

    fn lower_scalar_loop_fresh_owned_producer(&mut self, value: &IrExpr) -> Option<ValueId> {
        match &value.kind {
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, .. } => {
                self.try_lower_concat_list(value)
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. } => {
                self.try_lower_concat_str(value)
            }
            IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } => {
                self.lower_loop_slot_result(value, expr)
            }
            IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. }
                if self.closure_value_of(callee).is_some() =>
            {
                let blk = self.closure_value_of(callee).expect("this arm's guard already proved closure_value_of(callee).is_some() for the same callee");
                match (repr_of(&value.ty), self.lower_call_args(args)) {
                    (Ok(repr), Ok(lowered)) => {
                        let new = self.fresh_value();
                        self.emit_closure_call(blk, Some(new), lowered, Some(repr));
                        Some(new)
                    }
                    _ => None,
                }
            }
            _ => self.lower_loop_slot_value(value),
        }
    }

    fn lower_scalar_loop_scalar_reassign(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        let local = *self.value_of.get(&var).ok_or_else(|| {
            LowerError::Unsupported("scalar loop reassigns an unbound var".into())
        })?;
        let src = self
            .lower_scalar_value(value)
            .or_else(|| self.try_lower_scalar_call(value, &value.ty))
            .ok_or_else(|| {
                LowerError::Unsupported(
                    "non-scalar value in a scalar loop reassignment".into(),
                )
            })?;
        self.ops.push(Op::SetLocal { local, src });
        Ok(())
    }
}

include!("mod_p3_delivery.rs");
