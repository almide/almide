struct ScalarForListPlan {
    elem_ty: Ty,
    elem_heap: bool,
    elem_is_aggregate: bool,
    tuple_binds: Option<Vec<almide_ir::IrPattern>>,
}

impl LowerCtx {
    pub(crate) fn try_lower_scalar_for_range(
        &mut self,
        var: VarId,
        var_tuple: &Option<Vec<VarId>>,
        iterable: &IrExpr,
        body: &[IrStmt],
    ) -> bool {
        let IrExprKind::Range { start, end, inclusive } = &iterable.kind else {
            return false;
        };
        if var_tuple.is_some()

            || matches!(find_var_ty(body, var), Some(t) if !matches!(t, Ty::Int))
            || !matches!(start.kind, IrExprKind::LitInt { .. })
        {
            return false;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        let value_of_snapshot = self.value_of.clone();
        self.precopy_borrowed_reassign_slots(body);

        let end_v = match self.lower_scalar_value(end) {
            Some(v) => v,
            None => {
                self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
                return false;
            }
        };
        if self.lower_bind(var, &Ty::Int, start).is_err() {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        }
        let Some(&i_v) = self.value_of.get(&var) else {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        };
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });
        let start_floor = match (*inclusive, &start.kind) {
            (true, IrExprKind::LitInt { value }) => {
                let v = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: v, value: *value });
                Some(v)
            }
            _ => None,
        };

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        let cmp = if *inclusive { IntOp::Le } else { IntOp::Lt };
        self.ops.push(Op::IntBinOp { dst: cond_v, op: cmp, a: i_v, b: end_v });
        let cond_v = if let Some(start_v) = start_floor {
            let in_v = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: in_v, op: IntOp::Ge, a: i_v, b: start_v });
            let both_v = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: both_v, op: IntOp::And, a: cond_v, b: in_v });
            both_v
        } else {
            cond_v
        };
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });

        let body_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.scalar_loop_depth += 1;
        let ok = match self.lower_while_body_stmts(body) {
            Ok(()) => true,
            Err(e) => {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!("[for-range] body stmt declined: {e:?}")
                });
                false
            }
        };
        self.scalar_loop_depth -= 1;
        self.in_frame -= 1;
        if !ok {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        }
        self.drop_arm_locals(body_mark);
        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);
        true
    }

    pub(crate) fn try_lower_scalar_for_list(
        &mut self,
        var: VarId,
        var_tuple: &Option<Vec<VarId>>,
        iterable: &IrExpr,
        body: &[IrStmt],
    ) -> bool {
        use crate::PrimKind;
        let Some(plan) = self.plan_scalar_for_list(var, var_tuple, iterable, body) else {
            return false;
        };
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        let value_of_snapshot = self.value_of.clone();
        self.precopy_borrowed_reassign_slots(body);

        let Some(list_v) = self.scalar_for_list_source(iterable, plan.elem_heap) else {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });
        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });
        let x_v = if plan.elem_heap {
            None
        } else {
            let x = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: x, value: 0 });
            self.value_of.insert(var, x);
            Some(x)
        };

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond_v, op: IntOp::Lt, a: i_v, b: len_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });
        let i8_v = self.fresh_value();
        let eight = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: eight, value: 8 });
        self.ops.push(Op::IntBinOp { dst: i8_v, op: IntOp::Mul, a: i_v, b: eight });
        let base = self.load_addr(h, 12);
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: base, b: i8_v });
        if !self.bind_scalar_for_list_element(var, &plan, addr, x_v) {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        }

        if !self.run_scalar_loop_body(body, i_v, one_v) {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        }
        true
    }

    pub(crate) fn try_lower_scalar_for_map(
        &mut self,
        var: VarId,
        var_tuple: &Option<Vec<VarId>>,
        iterable: &IrExpr,
        body: &[IrStmt],
    ) -> bool {
        use crate::PrimKind;
        if crate::lower::owned_tco_slots() && var_tuple.is_none() {
            if let Some((vars, body)) = self.native_map_entry_binding(var, iterable, body) {
                return self.try_lower_scalar_for_map(var, &Some(vars), iterable, &body);
            }
        }
        let Some(plan) = plan_scalar_for_map(var, var_tuple, iterable) else {
            return false;
        };
        let ScalarForMapPlan { k_var, v_var, k_heap, v_heap, interleaved, len_is_slots } = plan;

        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        let value_of_snapshot = self.value_of.clone();
        self.precopy_borrowed_reassign_slots(body);

        let Some(map_v) = self.borrow_loop_iterable(iterable) else {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![map_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });
        let entries_v = if len_is_slots {
            let two = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: two, value: 2 });
            let e = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: e, op: IntOp::Div, a: len_v, b: two });
            e
        } else {
            len_v
        };
        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });
        let k_local = if k_heap {
            None
        } else {
            let x = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: x, value: 0 });
            self.value_of.insert(k_var, x);
            Some(x)
        };
        let v_local = match v_var {
            Some(vv) if !v_heap => {
                let x = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: x, value: 0 });
                self.value_of.insert(vv, x);
                Some(x)
            }
            _ => None,
        };

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond_v, op: IntOp::Lt, a: i_v, b: entries_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });
        let base = self.load_addr(h, 12);
        let (addr_k, addr_v) = self.map_entry_addrs(interleaved, base, i_v, entries_v);
        let Ty::Applied(_, types) = &iterable.ty else { unreachable!("map plan checked") };
        let mut binds = vec![(k_local, k_var, addr_k, types[0].clone())];
        if let Some(vv) = v_var {
            binds.push((v_local, vv, addr_v, types[1].clone()));
        }
        self.bind_map_components(binds);

        if !self.run_scalar_loop_body(body, i_v, one_v) {
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
            return false;
        }
        true
    }

    fn plan_scalar_for_list(
        &self,
        var: VarId,
        var_tuple: &Option<Vec<VarId>>,
        iterable: &IrExpr,
        body: &[IrStmt],
    ) -> Option<ScalarForListPlan> {
        use almide_lang::types::constructor::TypeConstructorId;
        let elem_ty = match &iterable.ty {
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => a[0].clone(),
            _ => return None,
        };
        let elem_heap = is_heap_ty(&elem_ty);
        let elem_is_aggregate = elem_heap && self.aggregate_field_tys(&elem_ty).is_some();
        let var_ty = find_var_ty(body, var);
        if let Some(vt) = &var_ty {
            if is_heap_ty(vt) != elem_heap {
                return None;
            }
        }
        let tuple_binds: Option<Vec<almide_ir::IrPattern>> = match var_tuple {
            None => None,
            Some(vars) => {
                if !elem_is_aggregate {
                    return None;
                }
                match &elem_ty {
                    Ty::Tuple(ts) if ts.len() == vars.len() => Some(
                        vars.iter()
                            .zip(ts.iter())
                            .map(|(v, t)| almide_ir::IrPattern::Bind { var: *v, ty: t.clone() })
                            .collect(),
                    ),
                    _ => return None,
                }
            }
        };
        Some(ScalarForListPlan { elem_ty, elem_heap, elem_is_aggregate, tuple_binds })
    }

    fn scalar_for_list_source(&mut self, iterable: &IrExpr, elem_heap: bool) -> Option<ValueId> {
        let str_list_literal =
            elem_heap && matches!(&iterable.kind, IrExprKind::List { elements } if !elements.is_empty());
        if str_list_literal {
            let v = self.try_lower_record_list_literal(iterable)
                .or_else(|| self.try_lower_str_list_literal(iterable))?;
            if !self.live_heap_handles.contains(&v) { self.live_heap_handles.push(v); }
            return Some(v);
        }
        self.borrow_loop_iterable(iterable)
    }

    fn borrow_loop_iterable(&mut self, iterable: &IrExpr) -> Option<ValueId> {
        match self.lower_call_args(std::slice::from_ref(iterable)) {
            Ok(args) => match args.into_iter().next() {
                Some(CallArg::Handle(v)) => Some(v),
                _ => None,
            },
            Err(_) => None,
        }
    }

    fn bind_scalar_for_list_element(
        &mut self,
        var: VarId,
        plan: &ScalarForListPlan,
        addr: ValueId,
        x_v: Option<ValueId>,
    ) -> bool {
        use crate::PrimKind;
        if let Some(x_v) = x_v {
            let elem = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(elem), args: vec![addr] });
            self.ops.push(Op::SetLocal { local: x_v, src: elem });
            return true;
        }
        let elem = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(elem), args: vec![addr] });
        self.value_of.insert(var, elem);
        self.param_values.insert(elem);
        self.seed_variant_param(elem, &plan.elem_ty);
        if matches!(plan.elem_ty, Ty::Fn { .. }) {
            self.closure_values.insert(elem);
        }
        if plan.elem_is_aggregate {
            self.materialized_aggregates.insert(elem);
        }
        if let Some(pats) = &plan.tuple_binds {
            if !self.try_lower_tuple_destructure(pats, elem, Some(&plan.elem_ty)) {
                return false;
            }
        }
        true
    }

    fn map_entry_addrs(
        &mut self,
        interleaved: bool,
        base: ValueId,
        i_v: ValueId,
        entries_v: ValueId,
    ) -> (ValueId, ValueId) {
        if interleaved {
            let sixteen = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: sixteen, value: 16 });
            let i16_v = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: i16_v, op: IntOp::Mul, a: i_v, b: sixteen });
            let ak = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: ak, op: IntOp::Add, a: base, b: i16_v });
            let eight = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: eight, value: 8 });
            let av = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: av, op: IntOp::Add, a: ak, b: eight });
            (ak, av)
        } else {
            let eight = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: eight, value: 8 });
            let i8_v = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: i8_v, op: IntOp::Mul, a: i_v, b: eight });
            let ak = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: ak, op: IntOp::Add, a: base, b: i8_v });
            let ei = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: ei, op: IntOp::Add, a: entries_v, b: i_v });
            let ei8 = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: ei8, op: IntOp::Mul, a: ei, b: eight });
            let av = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: av, op: IntOp::Add, a: base, b: ei8 });
            (ak, av)
        }
    }

    fn run_scalar_loop_body(&mut self, body: &[IrStmt], i_v: ValueId, one_v: ValueId) -> bool {
        let body_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.scalar_loop_depth += 1;
        let ok = match self.lower_while_body_stmts(body) {
            Ok(()) => true,
            Err(e) => {
                crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[for-list] body stmt declined: {e:?}"));
                false
            }
        };
        self.scalar_loop_depth -= 1;
        self.in_frame -= 1;
        if !ok {
            return false;
        }
        self.drop_arm_locals(body_mark);
        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);
        true
    }

    fn bind_map_components(&mut self, binds: Vec<(Option<ValueId>, VarId, ValueId, Ty)>) {
        use crate::PrimKind;
        for (local, bind_var, addr, ty) in binds {
            if let Some(x) = local {
                let elem = self.fresh_value();
                self.ops
                    .push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(elem), args: vec![addr] });
                self.ops.push(Op::SetLocal { local: x, src: elem });
            } else {
                let elem = self.fresh_value();
                self.ops
                    .push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(elem), args: vec![addr] });
                self.value_of.insert(bind_var, elem);
                self.param_values.insert(elem);
                if crate::lower::owned_tco_slots() {
                    self.seed_faithful_read_shape(elem, &ty);
                    self.seed_variant_read_shape(elem, &ty);
                }
            }
        }
    }
}

struct ScalarForMapPlan {
    k_var: VarId,
    v_var: Option<VarId>,
    k_heap: bool,
    v_heap: bool,
    interleaved: bool,
    len_is_slots: bool,
}

fn plan_scalar_for_map(
    var: VarId,
    var_tuple: &Option<Vec<VarId>>,
    iterable: &IrExpr,
) -> Option<ScalarForMapPlan> {
    use almide_lang::types::constructor::TypeConstructorId;
    let (kty, vty) = match &iterable.ty {
        Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2 => (a[0].clone(), a[1].clone()),
        _ => return None,
    };
    let (k_var, v_var): (VarId, Option<VarId>) = match var_tuple {
        Some(vars) => {
            let [k, v] = vars.as_slice() else { return None };
            (*k, Some(*v))
        }
        None => (var, None),
    };
    let k_heap = is_heap_ty(&kty);
    let v_heap = is_heap_ty(&vty);
    let interleaved = match (&kty, &vty) {
        _ if crate::lower::owned_tco_slots() => false,
        _ if !k_heap && !v_heap => true,
        (Ty::String, Ty::String) => true,
        (Ty::String, _) if !v_heap => false,
        _ => return None,
    };
    let interleaved = interleaved && !crate::lower::owned_tco_slots();
    let len_is_slots = interleaved && k_heap;
    Some(ScalarForMapPlan { k_var, v_var, k_heap, v_heap, interleaved, len_is_slots })
}

include!("scalar_for_map_entry.rs");
