impl LowerCtx {
    pub(crate) fn closure_value_of(&self, callee: &IrExpr) -> Option<ValueId> {
        if let IrExprKind::Var { id } = &callee.kind {
            if let Some(v) = self.value_of.get(id) {
                if self.closure_values.contains(v) {
                    return Some(*v);
                }
            }
        }
        None
    }

    pub(crate) fn is_fn_member_callee(callee: &IrExpr) -> bool {
        matches!(&callee.kind, IrExprKind::Member { .. })
            && matches!(callee.ty, almide_lang::types::Ty::Fn { .. })
    }

    pub(crate) fn is_slot_global_fn(var: almide_ir::VarId) -> bool {
        crate::lower::mutable_global_info(var).is_some_and(|(_, ty)| matches!(ty, almide_lang::types::Ty::Fn { .. }))
    }

    pub(crate) fn is_fn_building_call(callee: &IrExpr) -> bool {
        matches!(callee.ty, almide_lang::types::Ty::Fn { .. })
            && matches!(
                &callee.kind,
                IrExprKind::Call {
                    target: CallTarget::Named { .. } | CallTarget::Module { .. } | CallTarget::Computed { .. },
                    ..
                }
            )
    }

    pub(crate) fn closure_block_of_mut(&mut self, callee: &IrExpr) -> Option<ValueId> {
        if let Some(v) = self.closure_value_of(callee) {
            return Some(v);
        }
        if let IrExprKind::Member { object, field } = &callee.kind {
            if matches!(callee.ty, almide_lang::types::Ty::Fn { .. }) {
                let offset = self.aggregate_field_offset_any(&object.ty, field.as_str())?;
                let h = self.resolve_aggregate_container_handle(object)?;
                let p = self.load_at_offset(h, offset as i64, crate::PrimKind::LoadHandle);
                self.param_values.insert(p);
                self.closure_values.insert(p);
                return Some(p);
            }
        }
        if matches!(callee.ty, almide_lang::types::Ty::Fn { .. })
            && matches!(
                &callee.kind,
                IrExprKind::IndexAccess { .. } | IrExprKind::TupleIndex { .. }
            )
        {
            if let Some(p) = self.try_lower_heap_field_borrow(callee) {
                self.closure_values.insert(p);
                return Some(p);
            }
        }
        None
    }

    pub(crate) fn lower_closure_callee(&mut self, callee: &IrExpr) -> Option<ValueId> {
        if let Some(v) = self.closure_block_of_mut(callee) {
            return Some(v);
        }
        if let IrExprKind::Var { id } = &callee.kind {
            if Self::is_slot_global_fn(*id) {
                let v = self.value_or_global(*id).ok()?;
                return self.closure_values.contains(&v).then_some(v);
            }
        }
        if !matches!(callee.ty, almide_lang::types::Ty::Fn { .. }) {
            return None;
        }
        let ptr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
        match &callee.kind {
            IrExprKind::UnwrapOr { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. }
            | IrExprKind::Block { .. } | IrExprKind::Lambda { .. }
                if owned_tco_slots() || matches!(callee.kind, IrExprKind::Lambda { .. }) =>
            {
                let v = self.lower_owned_binding(callee)?;
                self.closure_values.insert(v);
                Some(v)
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let lowered = self.lower_call_args(args).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(dst),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(ptr),
                });
                self.live_heap_handles.push(dst);
                self.closure_values.insert(dst);
                Some(dst)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                self.check_call_module_faithful(module.as_str(), func.as_str(), args).ok()?;
                let dst = self
                    .lower_pure_module_value_call(module.as_str(), func.as_str(), args, &callee.ty)
                    .ok()?;
                self.live_heap_handles.push(dst);
                self.closure_values.insert(dst);
                Some(dst)
            }
            IrExprKind::Call { target: CallTarget::Computed { callee: inner }, args, .. } => {
                let blk = self.lower_closure_callee(inner)?;
                let lowered = self.lower_call_args(args).ok()?;
                let dst = self.fresh_value();
                self.emit_closure_call(blk, Some(dst), lowered, Some(ptr));
                self.live_heap_handles.push(dst);
                self.closure_values.insert(dst);
                Some(dst)
            }
            _ => None,
        }
    }

    pub(crate) fn emit_closure_fnidx(&mut self, blk: ValueId) -> ValueId {
        let zero = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
        let idx = self.fresh_value();
        self.ops.push(Op::ListGetScalar { dst: idx, list: blk, idx: zero });
        idx
    }

    pub(crate) fn emit_closure_call(
        &mut self,
        blk: ValueId,
        dst: Option<ValueId>,
        user_args: Vec<CallArg>,
        result: Option<crate::Repr>,
    ) {
        let table_idx = self.emit_closure_fnidx(blk);
        let mut args = vec![CallArg::Handle(blk)];
        args.extend(user_args);
        self.ops.push(Op::CallIndirect { dst, table_idx, args, result });
    }

    pub(crate) fn try_lower_scalar_call(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        match &value.kind {
            IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } => {
                if !is_heap_ty(ty) {
                    if let Some(v) = self.try_inline_direct_lambda_call(callee, args, ty) {
                        return Some(v);
                    }
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                }
                let blk = match self.lower_closure_callee(callee) {
                    Some(b) => b,
                    None => {
                        self.ops.truncate(ops_mark);
                        self.live_heap_handles.truncate(lhh_mark);
                        return None;
                    }
                };
                let repr = repr_of(ty).ok()?;
                match self.lower_call_args(args) {
                    Ok(lowered) => {
                        let dst = self.fresh_value();
                        self.emit_closure_call(blk, Some(dst), lowered, Some(repr));
                        Some(dst)
                    }
                    Err(_) => {
                        self.ops.truncate(ops_mark);
                        self.live_heap_handles.truncate(lhh_mark);
                        None
                    }
                }
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let repr = repr_of(ty).ok()?;
                match self.lower_call_args(args) {
                    Ok(lowered) => {
                        let dst = self.fresh_value();
                        self.ops.push(Op::CallFn {
                            dst: Some(dst),
                            name: name.as_str().to_string(),
                            args: lowered,
                            result: Some(repr),
                        });
                        Some(dst)
                    }
                    Err(e) => {
                        crate::trace::trace("ALMIDE_DBG_ANF", || format!("[scalar-call] {name} arguments declined: {e:?}"));
                        self.ops.truncate(ops_mark);
                        self.live_heap_handles.truncate(lhh_mark);
                        None
                    }
                }
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                match self.lower_pure_module_value_call(module.as_str(), func.as_str(), args, ty) {
                    Ok(dst) => Some(dst),
                    Err(e) => {
                        crate::trace::trace("ALMIDE_DBG_ANF", || {
                            format!(
                                "[scalar-call] {}.{} declined: {e:?}",
                                module.as_str(),
                                func.as_str()
                            )
                        });
                        self.ops.truncate(ops_mark);
                        self.live_heap_handles.truncate(lhh_mark);
                        None
                    }
                }
            }
            _ => None,
        }
    }

    fn try_inline_direct_lambda_call(
        &mut self,
        callee: &IrExpr,
        args: &[IrExpr],
        ty: &Ty,
    ) -> Option<ValueId> {
        let (params, body) = match &callee.kind {
            IrExprKind::Var { id } => self.lambda_bindings.get(id)?.clone(),
            IrExprKind::Lambda { params, body, .. } => (params.clone(), (**body).clone()),
            _ => return None,
        };
        if params.len() != args.len() || !crate::lower::lambda_call_inlines(&body) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        for ((pvar, pty), arg) in params.iter().zip(args.iter()) {
            if is_heap_ty(pty) {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
            match self.lower_scalar_value(arg) {
                Some(v) => {
                    self.value_of.insert(*pvar, v);
                }
                None => {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            }
        }
        if matches!(ty, Ty::Unit) {
            let (stmts, tail): (&[IrStmt], Option<&IrExpr>) = match &body.kind {
                IrExprKind::Block { stmts, expr } => (stmts, expr.as_deref()),
                _ => (&[], Some(&body)),
            };
            for s in stmts {
                if self.lower_stmt(s).is_err() {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            }
            if let Some(t) = tail {
                if !matches!(t.kind, IrExprKind::Unit) && self.lower_stmt_expr(t).is_err() {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            }
            let dst = self.fresh_value();
            self.ops.push(Op::ConstInt { dst, value: 0 });
            return Some(dst);
        }
        match self.lower_scalar_value(&body) {
            Some(v) if !is_heap_ty(ty) => Some(v),
            _ => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                None
            }
        }
    }

    pub(crate) fn try_inline_direct_lambda_call_heap(
        &mut self,
        callee: &IrExpr,
        args: &[IrExpr],
        ty: &Ty,
    ) -> Option<ValueId> {
        if !is_heap_ty(ty) {
            return None;
        }
        let callee_var = match &callee.kind {
            IrExprKind::Var { id } => *id,
            _ => return None,
        };
        let (params, body) = self.lambda_bindings.get(&callee_var)?.clone();
        if params.len() != args.len() || !crate::lower::lambda_call_inlines(&body) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        for ((pvar, pty), arg) in params.iter().zip(args.iter()) {
            let bound = if is_heap_ty(pty) {
                match &arg.kind {
                    IrExprKind::Var { id } => self.value_for(*id).ok(),
                    _ => None,
                }
            } else {
                self.lower_scalar_value(arg)
            };
            match bound {
                Some(v) => {
                    self.value_of.insert(*pvar, v);
                }
                None => {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            }
        }
        match self.lower_inline_lambda_heap_body(&body) {
            Some(v) => Some(v),
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                None
            }
        }
    }

    fn lower_inline_lambda_heap_body(&mut self, body: &IrExpr) -> Option<ValueId> {
        match &body.kind {
            IrExprKind::Block { stmts, expr } => {
                let tail = expr.as_deref()?;
                let mark = self.live_heap_handles.len();
                self.in_frame += 1;
                let mut ok = true;
                for stmt in stmts {
                    if self.lower_stmt(stmt).is_err() {
                        ok = false;
                        break;
                    }
                }
                let obj = if ok { self.lower_inline_lambda_heap_body(tail) } else { None };
                self.in_frame -= 1;
                let obj = obj?;
                let frame = self.live_heap_handles.split_off(mark.min(self.live_heap_handles.len()));
                for v in frame.into_iter().rev() {
                    if v != obj {
                        let op = self.drop_op_for(v);
                        self.ops.push(op);
                    }
                }
                self.live_heap_handles.push(obj);
                Some(obj)
            }
            _ => self.lower_owned_heap_field(body),
        }
    }

    pub(crate) fn aggregate_field_tys(&self, ty: &Ty) -> Option<(Vec<almide_lang::intern::Sym>, Vec<Ty>)> {
        match ty {
            Ty::Record { fields } => {
                Some((fields.iter().map(|(n, _)| *n).collect(), fields.iter().map(|(_, t)| t.clone()).collect()))
            }
            Ty::Tuple(elems) => Some((Vec::new(), elems.clone().into_vec())),
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::UserDefined(n), args) => {
                self.aggregate_field_tys(&Ty::Named(almide_lang::intern::sym(n), args.clone()))
            }
            Ty::Named(name, args) => {
                let key = crate::lower::canonical_record_key(&self.record_layouts, name.as_str())?;
                let (generics, decl_fields) = self.record_layouts.get(key)?;
                let mut subst: std::collections::HashMap<almide_lang::intern::Sym, Ty> =
                    std::collections::HashMap::new();
                for (g, a) in generics.iter().zip(args.iter()) {
                    subst.insert(*g, a.clone());
                }
                let names = decl_fields.iter().map(|(n, _)| *n).collect();
                let tys = decl_fields
                    .iter()
                    .map(|(_, t)| subst_type_var(t, &subst))
                    .collect();
                Some((names, tys))
            }
            _ => None,
        }
    }

    pub(crate) fn aggregate_field_offset_any(&self, ty: &Ty, field: &str) -> Option<u32> {
        let (names, _tys) = self.aggregate_field_tys(ty)?;
        let idx = names.iter().position(|n| n.as_str() == field)?;
        Some(layout::slot_offset(idx))
    }

    pub(crate) fn aggregate_index_offset_any(&self, ty: &Ty, index: usize) -> Option<u32> {
        if !matches!(ty, Ty::Tuple(_)) {
            return None;
        }
        let (_, tys) = self.aggregate_field_tys(ty)?;
        if index >= tys.len() {
            return None;
        }
        Some(layout::slot_offset(index))
    }

    pub(crate) fn lower_scalar_field_access(&mut self, expr: &IrExpr) -> Option<ValueId> {
        if is_heap_ty(&expr.ty) {
            return None;
        }
        let (container, offset) = match &expr.kind {
            IrExprKind::Member { object, field } => {
                (object, self.aggregate_field_offset_any(&object.ty, field.as_str())?)
            }
            IrExprKind::TupleIndex { object, index } => {
                (object, self.aggregate_index_offset_any(&object.ty, *index)?)
            }
            _ => return None,
        };
        let block = self.resolve_aggregate_container_block(container)?;
        let slot = (offset - crate::lower::layout::BLOCK_HEADER) / crate::lower::layout::SLOT_SIZE;
        let idx = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: idx, value: slot as i64 });
        let dst = self.fresh_value();
        self.ops.push(Op::ListGetScalar { dst, list: block, idx });
        Some(dst)
    }

    pub(crate) fn lower_scalar_index_access(
        &mut self,
        object: &IrExpr,
        index: &IrExpr,
        elem_ty: &Ty,
    ) -> Option<ValueId> {
        if is_heap_ty(elem_ty) {
            return None;
        }
        let list = match &object.kind {
            IrExprKind::Var { id } if is_heap_ty(&object.ty) => {
                let v = self.value_or_global(*id).ok()?;
                let readable = self.materialized_lists.contains(&v)
                    || self.param_values.contains(&v)
                    || crate::native_inout::is_lowering_inout_var(*id);
                if !readable {
                    return None;
                }
                v
            }
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
            | IrExprKind::IndexAccess { .. }
                if is_heap_ty(&object.ty) =>
            {
                self.try_lower_heap_field_borrow(object)?
            }
            IrExprKind::List { .. } if is_heap_ty(&object.ty) => {
                let tmp = self.fresh_synth_var();
                self.lower_bind(tmp, &object.ty, object).ok()?;
                let v = self.value_for(tmp).ok()?;
                if !self.materialized_lists.contains(&v) {
                    return None;
                }
                v
            }
            _ => return None,
        };
        let idx = self.lower_scalar_value(index)?;
        let dst = self.fresh_value();
        self.ops.push(Op::ListGetScalar { dst, list, idx });
        Some(dst)
    }
}

include!("calls_container.rs");
include!("calls_p3_scalar.rs");
