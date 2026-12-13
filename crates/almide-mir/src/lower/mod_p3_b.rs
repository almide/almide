impl LowerCtx {
    fn lower_stmt_assign_unit_scalar(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Option<Result<(), LowerError>> {
                if let Some(&local) = self.value_of.get(&var) {
                    if let Some(src) = self
                        .lower_scalar_value(value)
                        .or_else(|| self.try_lower_scalar_call(value, &value.ty))
                    {
                        self.ops.push(Op::SetLocal { local, src });
                        return Some(Ok(()));
                    }
                }
        None
    }

    fn lower_stmt_assign_unit_heap(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Option<Result<(), LowerError>> {
                if let Some(&local) = self.value_of.get(&var) {
                    if self.live_heap_handles.contains(&local)
                        && !self.param_values.contains(&local)
                    {
                        let mark = self.ops.len();
                        let lhh_mark = self.live_heap_handles.len();
                        let new = self.lower_owned_heap_field(value).or_else(|| {
                            if !matches!(&value.kind, IrExprKind::Call { .. }) {
                                return None;
                            }
                            match self.lower_call_args(std::slice::from_ref(value)) {
                                Ok(args) => match args.into_iter().next() {
                                    Some(crate::CallArg::Handle(v)) => Some(v),
                                    _ => None,
                                },
                                Err(_) => None,
                            }
                        });
                        if let Some(new) = new {
                            let drop_op = self.drop_op_for(local);
                            self.ops.push(drop_op);
                            self.ops.push(Op::SetLocal { local, src: new });
                            self.live_heap_handles.retain(|&v| v != new);
                            return Some(Ok(()));
                        }
                        self.ops.truncate(mark);
                        self.live_heap_handles.truncate(lhh_mark);
                    }
                }
        None
    }

    fn lower_stmt_index_assign(&mut self, target: VarId, index: &IrExpr, value: &IrExpr) -> Result<(), LowerError> {
                if !self.value_of.contains_key(&target) {
                    if let Some(g) = crate::lower::mutable_global_info(target) {
                        return self.lower_mutable_global_index_assign(target, index, value, g);
                    }
                }
                if let Some(&cell) = self.cell_of.get(&target).filter(|_| crate::lower::owned_tco_slots() && !is_heap_ty(&value.ty)) {
                    return self.lower_cell_index_assign(target, cell, index, value);
                }
                if matches!(&value.ty, Ty::String) || crate::lower::is_value_ty(&value.ty)
                    || (crate::lower::owned_tco_slots() && is_heap_ty(&value.ty)) {
                    return self.lower_heap_elem_index_rebind(target, index, value);
                }
                self.lower_place_mutation(target, value.span)?;
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let stored = if !is_heap_ty(&value.ty) {
                    if let (Ok(list), Some(idx), Some(val)) = (
                        self.value_for(target),
                        self.lower_scalar_value(index),
                        self.lower_scalar_value(value),
                    ) {
                        self.ops.push(Op::ListSetScalar { list, idx, val });
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !stored {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    if crate::lower::strict_values() {
                        return Err(LowerError::Unsupported(
                            "index-assign outside the scalar-element store subset (heap \
                             element or non-scalar index/value) — eliding the write would \
                             be a silent no-op not in this brick"
                                .into(),
                        ));
                    }
                    self.record_elided_calls(index);
                    self.record_elided_calls(value);
                }
                Ok(())
    }

    fn lower_mutable_global_index_assign(
        &mut self,
        target: VarId,
        index: &IrExpr,
        value: &IrExpr,
        global: (u32, Ty),
    ) -> Result<(), LowerError> {
        let (gindex, gty) = global;
        if self.in_frame > 0 && self.unit_arm_depth == 0 && self.scalar_loop_depth == 0 {
            return Err(LowerError::Unsupported(format!(
                "index-assign to mutable module-level var {target:?} inside \
                 a modeled (non-executable) frame"
            )));
        }
        let rebinds = matches!(&value.ty, Ty::String) || crate::lower::is_value_ty(&value.ty)
            || (crate::lower::owned_tco_slots() && is_heap_ty(&value.ty));
        if rebinds && crate::lower::is_heap_ty(&gty) {
            return self.lower_heap_elem_index_rebind(target, index, value);
        }
        if is_heap_ty(&value.ty)
            || !crate::lower::is_heap_ty(&gty)
            || crate::lower::is_heap_elem_list_ty(&gty)
        {
            return Err(LowerError::Unsupported(format!(
                "index-assign to mutable module-level var {target:?} outside \
                 the scalar-element subset is not in this brick"
            )));
        }
        let (idx, val) = match (self.lower_scalar_value(index), self.lower_scalar_value(value)) {
            (Some(i), Some(v)) => (i, v),
            _ => {
                return Err(LowerError::Unsupported(format!(
                    "index-assign to mutable module-level var {target:?} with \
                     a non-lowerable index/value"
                )))
            }
        };
        let repr = repr_of(&gty)?;
        let addr = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: addr, value: crate::mg_slot_addr(gindex) as i64 });
        self.store_scalar_elem_through_slot(addr, (repr, &gty), idx, val);
        Ok(())
    }

    fn lower_cell_index_assign(
        &mut self,
        target: VarId,
        cell: ValueId,
        index: &IrExpr,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        let wall = |what: &str| LowerError::at(value.span, format!("index-assign to shared-cell var {target:?} {what}"));
        if self.in_frame > 0 && self.unit_arm_depth == 0 && self.scalar_loop_depth == 0 {
            return Err(wall("inside a modeled (non-executable) frame"));
        }
        let ty = self.var_decl_tys.get(&target).cloned().ok_or_else(|| wall("with no recorded type"))?;
        if !crate::lower::is_heap_ty(&ty) || crate::lower::is_heap_elem_list_ty(&ty) {
            return Err(wall("outside the scalar-element subset"));
        }
        let (Some(idx), Some(val)) = (self.lower_scalar_value(index), self.lower_scalar_value(value)) else {
            return Err(wall("with a non-lowerable index/value"));
        };
        let repr = repr_of(&ty)?;
        let addr = self.cell_slot_addr(cell);
        self.store_scalar_elem_through_slot(addr, (repr, &ty), idx, val);
        Ok(())
    }

    fn store_scalar_elem_through_slot(&mut self, addr: ValueId, (repr, ty): (crate::Repr, &Ty), idx: ValueId, val: ValueId) {
        let taken = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(taken),
            name: crate::mir_ops::MG_TAKE.to_string(),
            args: vec![crate::CallArg::Scalar(addr)],
            result: Some(repr),
        });
        self.materialized_call_arg(taken, repr, ty);
        self.ops.push(Op::MakeUnique { v: taken });
        self.ops.push(Op::ListSetScalar { list: taken, idx, val });
        let h2 = self.fresh_value();
        self.ops.push(Op::Prim {
            kind: crate::PrimKind::Handle,
            dst: Some(h2),
            args: vec![taken],
        });
        self.ops.push(Op::Prim {
            kind: crate::PrimKind::Store { width: 8 },
            dst: None,
            args: vec![addr, h2],
        });
        self.ops.push(Op::Consume { v: taken });
        self.live_heap_handles.retain(|v| *v != taken);
    }

    fn lower_heap_elem_index_rebind(
        &mut self,
        target: VarId,
        index: &IrExpr,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        let global = !self.value_of.contains_key(&target) && crate::lower::mutable_global_info(target).is_some();
        let guarded = if global || (crate::lower::owned_tco_slots() && self.cell_of.contains_key(&target)) {
            self.value_or_global(target)
        } else {
            self.value_for(target)
        };
        match (guarded, self.lower_scalar_value(index)) {
            (Ok(list), Some(idx)) => {
                let h = self.fresh_value();
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::Handle,
                    dst: Some(h),
                    args: vec![list],
                });
                let addr = self.fresh_value();
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::ElemAddr,
                    dst: Some(addr),
                    args: vec![h, idx],
                });
            }
            _ if crate::lower::strict_values() => {
                return Err(LowerError::Unsupported(
                    "heap-element index-assign with a non-lowerable \
                     index — the C-067 bounds guard cannot be emitted"
                        .into(),
                ));
            }
            _ => {}
        }
        let list_ty = Ty::Applied(
            almide_lang::types::constructor::TypeConstructorId::List,
            vec![value.ty.clone()].into(),
        );
        let xs_expr = IrExpr {
            kind: IrExprKind::Var { id: target },
            ty: list_ty.clone(),
            span: value.span,
            def_id: None,
        };
        let call = IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Module {
                    module: almide_lang::intern::sym("list"),
                    func: almide_lang::intern::sym("set"),
                    def_id: None,
                },
                args: vec![xs_expr, index.clone(), value.clone()],
                type_args: Vec::new(),
            },
            ty: list_ty,
            span: value.span,
            def_id: None,
        };
        let assign = IrStmt {
            kind: IrStmtKind::Assign { var: target, value: call },
            span: value.span.clone(),
        };
        self.lower_stmt(&assign)
    }

    fn lower_stmt_field_assign(&mut self, target: VarId, field: almide_lang::intern::Sym, value: &IrExpr) -> Result<(), LowerError> {
                if !self.value_of.contains_key(&target) {
                    if let Some(global) = crate::lower::mutable_global_info(target) {
                        return self.lower_mutable_global_field_assign(target, global, field, value);
                    }
                }
                if self.try_lower_cell_field_assign(target, field, value)? {
                    return Ok(());
                }
                let in_place = crate::native_inout::is_lowering_inout_var(target) && !is_heap_ty(&value.ty);
                let rebind_ty = self.var_decl_tys.get(&target).cloned().filter(|_| !in_place).filter(|rec_ty| {
                    self.aggregate_field_tys(rec_ty).is_some_and(|(_, tys)| {
                        is_heap_ty(&value.ty) || tys.iter().any(is_heap_ty)
                            || self.cell_of.contains_key(&target)
                    })
                });
                if let Some(rec_ty) = rebind_ty {
                    let base = IrExpr {
                        kind: IrExprKind::Var { id: target },
                        ty: rec_ty.clone(),
                        span: None,
                        def_id: None,
                    };
                    let spread = IrExpr {
                        kind: IrExprKind::SpreadRecord {
                            base: Box::new(base),
                            fields: vec![(field, value.clone())],
                        },
                        ty: rec_ty,
                        span: None,
                        def_id: None,
                    };
                    let assign = IrStmt {
                        kind: IrStmtKind::Assign { var: target, value: spread },
                        span: None,
                    };
                    return self.lower_stmt(&assign);
                }
                self.lower_place_mutation(target, value.span)?;
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let stored = if !is_heap_ty(&value.ty) {
                    let slot = self
                        .var_decl_tys
                        .get(&target)
                        .cloned()
                        .and_then(|ty| self.aggregate_field_offset_any(&ty, field.as_str()))
                        .map(|off| {
                            (off - crate::lower::layout::BLOCK_HEADER)
                                / crate::lower::layout::SLOT_SIZE
                        });
                    if let (Ok(list), Some(slot), Some(val)) =
                        (self.value_for(target), slot, self.lower_scalar_value(value))
                    {
                        let idx = self.fresh_value();
                        self.ops.push(Op::ConstInt { dst: idx, value: slot as i64 });
                        self.ops.push(Op::ListSetScalar { list, idx, val });
                        true
                    } else {
                        false
                    }
                } else {
                    false
                };
                if !stored {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    if crate::lower::strict_values() {
                        return Err(LowerError::Unsupported(format!(
                            "field-assign `.{} = …` outside the scalar-slot store subset \
                             (heap-typed value, unresolved layout, or non-scalar RHS) — \
                             eliding the write would be a silent no-op not in this brick",
                            field.as_str()
                        )));
                    }
                    self.record_elided_calls(value);
                }
                Ok(())
    }

    fn lower_mutable_global_field_assign(
        &mut self,
        target: VarId,
        global: (u32, Ty),
        field: almide_lang::intern::Sym,
        value: &IrExpr,
    ) -> Result<(), LowerError> {
        let (index, gty) = global;
        if self.aggregate_field_tys(&gty).is_none() {
            return Err(LowerError::Unsupported(format!(
                "field-assign to mutable module-level var {target:?} whose type has no \
                 record layout is not in this brick"
            )));
        }
        let base = IrExpr { kind: IrExprKind::Var { id: target }, ty: gty.clone(), span: None, def_id: None };
        let spread = IrExpr {
            kind: IrExprKind::SpreadRecord { base: Box::new(base), fields: vec![(field, value.clone())] },
            ty: gty.clone(),
            span: None,
            def_id: None,
        };
        self.lower_mutable_global_assign(target, index, &gty, &spread)
    }

    fn lower_stmt_map_insert(&mut self, target: VarId, key: &IrExpr, value: &IrExpr) -> Result<(), LowerError> {
                let global_ty = if self.value_of.contains_key(&target) {
                    None
                } else {
                    crate::lower::mutable_global_info(target).map(|(_, ty)| ty)
                };
                if let Some(map_ty) = global_ty.or_else(|| self.var_decl_tys.get(&target).cloned()) {
                    let m_ref = IrExpr {
                        kind: IrExprKind::Var { id: target },
                        ty: map_ty.clone(),
                        span: None,
                        def_id: None,
                    };
                    let call = IrExpr {
                        kind: IrExprKind::Call {
                            target: CallTarget::Module {
                                module: sym("map"),
                                func: sym("set"),
                                def_id: None,
                            },
                            args: vec![m_ref, key.clone(), value.clone()],
                            type_args: vec![],
                        },
                        ty: map_ty,
                        span: None,
                        def_id: None,
                    };
                    let assign =
                        IrStmt { kind: IrStmtKind::Assign { var: target, value: call }, span: None };
                    return self.lower_stmt(&assign);
                }
                self.lower_place_mutation(target, value.span)?;
                if crate::lower::strict_values() {
                    return Err(LowerError::Unsupported(
                        "map-insert `m[k] = v` (in-place map mutation) — eliding the \
                         write would be a silent no-op not in this brick"
                            .into(),
                    ));
                }
                self.record_elided_calls(key);
                self.record_elided_calls(value);
                Ok(())
    }

    pub(crate) fn lower_stmt_expr(&mut self, expr: &IrExpr) -> Result<(), LowerError> {
        if crate::lower::bang_return_probe() && matches!(&expr.kind, IrExprKind::Unwrap { .. }) {
            let discard = VarId(crate::lower::desugar_var_seed());
            if self.try_lower_bind_unwrap_return(discard, &expr.ty, expr)? {
                return Ok(());
            }
        }
        match &expr.kind {
                IrExprKind::If { cond, then, else_ } => {
                    if self.try_lower_unit_if(cond, then, else_) {
                        Ok(())
                    } else {
                        self.lower_branch(expr)
                    }
                }
                IrExprKind::Match { subject, arms } => {
                    self.lower_unit_match_stmt(expr, subject, arms)
                }
                IrExprKind::ForIn { var, var_tuple, iterable, body } => {
                    self.lower_for_in(*var, var_tuple, iterable, body)
                }
                IrExprKind::While { cond, body } => self.lower_while(cond, body),
                IrExprKind::Block { stmts, expr: tail } => {
                    if almide_base::env::flag("ALMIDE_DBG_WHILE") {
                        eprintln!("STMT-BLOCK lowering ({} stmts, tail={})", stmts.len(), tail.is_some());
                    }
                    for s in stmts {
                        self.lower_stmt(s)?;
                    }
                    match tail {
                        Some(t) => self.lower_block_stmt_tail(t),
                        None => Ok(()),
                    }
                }
                IrExprKind::Break | IrExprKind::Continue => Ok(()),
                IrExprKind::Call { target: CallTarget::Module { .. }, .. } => {
                    match rewrite_inplace_mutation(expr) {
                        Some(stmt) => self.lower_stmt(&stmt),
                        None => self.lower_effect_call(expr),
                    }
                }
                _ => match self.lower_discarded_value(expr) {
                    Some(result) => result,
                    None => self.lower_effect_call(expr),
                },
        }
    }

    fn lower_unit_match_stmt(
        &mut self,
        expr: &IrExpr,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> Result<(), LowerError> {
        if let Some(if_expr) = self.desugar_match_to_if(subject, arms, &Ty::Unit) {
            if let IrExprKind::If { cond, then, else_ } = &if_expr.kind {
                if self.try_lower_unit_if(cond, then, else_) {
                    return Ok(());
                }
            }
        }
        if self.try_lower_tuple_refinement_unit_match(subject, arms) {
            return Ok(());
        }
        self.lower_branch(expr)
    }

    fn lower_block_stmt_tail(&mut self, t: &IrExpr) -> Result<(), LowerError> {
        match &t.kind {
            IrExprKind::Call { .. } if matches!(t.ty, Ty::Unit | Ty::Never) => self.lower_stmt_expr(t),
            IrExprKind::If { cond, then, else_ } => {
                if !self.try_lower_unit_if(cond, then, else_) {
                    self.lower_branch(t)?;
                }
                Ok(())
            }
            IrExprKind::Match { subject, arms } => {
                let mut done = false;
                if let Some(if_expr) = self.desugar_match_to_if(subject, arms, &Ty::Unit) {
                    if let IrExprKind::If { cond, then, else_ } = &if_expr.kind {
                        done = self.try_lower_unit_if(cond, then, else_);
                    }
                }
                if !done {
                    done = self.try_lower_tuple_refinement_unit_match(subject, arms);
                }
                if !done {
                    self.lower_branch(t)?;
                }
                Ok(())
            }
            IrExprKind::ForIn { var, var_tuple, iterable, body } => {
                self.lower_for_in(*var, var_tuple, iterable, body)
            }
            IrExprKind::While { cond, body } => self.lower_while(cond, body),
            IrExprKind::Block { stmts, expr } => {
                for s in stmts {
                    self.lower_stmt(s)?;
                }
                match expr.as_deref() {
                    Some(t2) => self.lower_block_stmt_tail(t2),
                    None => Ok(()),
                }
            }
            _ => {
                if let Some(result) = self.lower_discarded_value(t) { return result; }
                if crate::lower::strict_values() && crate::lower::expr_contains_call(t) {
                    return Err(LowerError::Unsupported(format!(
                        "call-bearing `{}` tail of a statement block cannot be \
                         faithfully executed in this brick (eliding it would drop \
                         its effects — a silently wrong value)",
                        kind_name(&t.kind)
                    )));
                }
                self.record_elided_calls(t);
                Ok(())
            }
        }
    }

    fn lower_discarded_value(&mut self, expr: &IrExpr) -> Option<Result<(), LowerError>> {
        if matches!(expr.ty, Ty::Unit | Ty::Never) || almide_ir::speculation::is_speculation_safe(expr) {
            return None;
        }
        let discard = self.fresh_synth_var();
        Some(self.lower_bind(discard, &expr.ty, expr))
    }
}

include!("mod_p3_mutators.rs");
