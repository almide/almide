fn parse_tuple_acc_fold_tys(
    params: &[(VarId, Ty)],
    result_ty: &Ty,
    init: &IrExpr,
) -> Option<(VarId, VarId, bool, i64)> {
    use almide_lang::types::constructor::TypeConstructorId;
    if params.len() != 2 {
        return None;
    }
    let state_param = params[0].0;
    let elem_param = params[1].0;
    let tup_tys = match result_ty {
        Ty::Tuple(tys) if tys.len() == 2 => tys,
        _ => return None,
    };
    let list_elem_ty = match &tup_tys[0] {
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => a[0].clone(),
        _ => return None,
    };
    if !matches!(tup_tys[1], Ty::Int) {
        return None;
    }
    let list_elem_scalar = !is_heap_ty(&list_elem_ty);
    let list_elem_str = matches!(list_elem_ty, Ty::String);
    if !list_elem_scalar && !list_elem_str {
        return None;
    }
    let int_init_v = parse_tuple_acc_init(init)?;
    Some((state_param, elem_param, list_elem_str, int_init_v))
}

fn parse_tuple_acc_init(init: &IrExpr) -> Option<i64> {
    let init_elems = match &init.kind {
        IrExprKind::Tuple { elements } if elements.len() == 2 => elements,
        _ => return None,
    };
    match &init_elems[0].kind {
        IrExprKind::List { elements } if elements.is_empty() => {}
        _ => return None,
    }
    match &init_elems[1].kind {
        IrExprKind::LitInt { value } => Some(*value),
        _ => None,
    }
}

fn parse_tuple_acc_fold_body(
    state_param: VarId,
    body: &IrExpr,
) -> Option<(VarId, VarId, &[IrStmt], &[IrExpr])> {
    let (stmts, tail) = match &body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } if !stmts.is_empty() => (stmts, tail.as_ref()),
        _ => return None,
    };
    let (acc_var, n_var) = parse_state_destructure(state_param, &stmts[0])?;
    let tail_elems = parse_acc_append_tail(acc_var, tail)?;
    Some((acc_var, n_var, stmts, tail_elems))
}

fn parse_state_destructure(state_param: VarId, stmt: &IrStmt) -> Option<(VarId, VarId)> {
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_ir::IrStmtKind;
    let IrStmtKind::BindDestructure { pattern, value } = &stmt.kind else {
        return None;
    };
    match &value.kind {
        IrExprKind::Var { id } if *id == state_param => {}
        _ => return None,
    }
    match pattern {
        IrPattern::Tuple { elements } if elements.len() == 2 => {
            let a = match &elements[0] {
                IrPattern::Bind { var, ty }
                    if matches!(ty,
                        Ty::Applied(TypeConstructorId::List, l) if l.len() == 1) =>
                {
                    *var
                }
                _ => return None,
            };
            let b = match &elements[1] {
                IrPattern::Bind { var, ty } if matches!(ty, Ty::Int) => *var,
                _ => return None,
            };
            Some((a, b))
        }
        _ => None,
    }
}

fn parse_acc_append_tail(acc_var: VarId, tail: &IrExpr) -> Option<&[IrExpr]> {
    use almide_lang::types::constructor::TypeConstructorId;
    let tail_elems = match &tail.kind {
        IrExprKind::Tuple { elements } if elements.len() == 2 => elements,
        _ => return None,
    };
    match &tail_elems[0].kind {
        IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, left, .. } => {
            match &left.kind {
                IrExprKind::Var { id } if *id == acc_var => {}
                _ => return None,
            }
        }
        _ => return None,
    }
    if !matches!(tail_elems[0].ty,
        Ty::Applied(TypeConstructorId::List, ref a) if a.len() == 1)
        || !matches!(tail_elems[1].ty, Ty::Int)
    {
        return None;
    }
    Some(tail_elems)
}

fn unwrap_single_expr_block(body: &IrExpr) -> &IrExpr {
    match &body.kind {
        almide_ir::IrExprKind::Block { stmts, expr: Some(e) } if stmts.is_empty() => e.as_ref(),
        _ => body,
    }
}

impl LowerCtx {
    fn try_lower_cond_heap_acc_fold(
        &mut self,
        body: &IrExpr,
        acc_param: VarId,
        acc_local: ValueId,
    ) -> bool {
        use almide_ir::IrExprKind;
        let inner = unwrap_single_expr_block(body);
        let (cond, then, else_) = match &inner.kind {
            IrExprKind::If { cond, then, else_ } => (cond.as_ref(), then.as_ref(), else_.as_ref()),
            _ => return false,
        };
        match &else_.kind {
            IrExprKind::Var { id } if *id == acc_param => {}
            _ => return false,
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let cond_v = match self.lower_scalar_value(cond) {
            Some(v) => v,
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return false;
            }
        };
        self.ops.push(Op::IfThen { cond: cond_v, dst: None });
        let arm_mark = self.live_heap_handles.len();
        let new_v = match self.lower_cond_acc_then_value(then) {
            Some(v) => v,
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return false;
            }
        };
        let drop_op = self.drop_op_for(acc_local);
        self.ops.push(drop_op);
        self.ops.push(Op::SetLocal { local: acc_local, src: new_v });
        self.drop_arm_locals(arm_mark);
        self.ops.push(Op::Else { val: None });
        self.ops.push(Op::EndIf { val: None });
        true
    }

    fn lower_cond_acc_then_value(&mut self, then: &IrExpr) -> Option<ValueId> {
        use almide_ir::{BinOp, IrExprKind};
        match &then.kind {
            IrExprKind::Unwrap { expr } => self.lower_cond_acc_then_value(expr),
            IrExprKind::UnwrapOr { expr, fallback } => {
                self.try_lower_option_unwrap_or(expr, fallback, false)
            }
            IrExprKind::LitStr { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init: crate::Init::Str(value.clone()),
                });
                Some(dst)
            }
            IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => self.try_lower_concat_str(then),
            IrExprKind::BinOp { op: BinOp::ConcatList, .. } => self.try_lower_concat_list(then),
            IrExprKind::StringInterp { parts } => self.try_lower_string_interp(parts),
            IrExprKind::Var { id } => {
                let src = self.value_for(*id).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::Dup { dst, src });
                Some(dst)
            }
            IrExprKind::TupleIndex { object, index } => {
                use crate::{IntOp, PrimKind};
                let obj = match &object.kind {
                    IrExprKind::Var { id } => self.value_for(*id).ok()?,
                    _ => return None,
                };
                if !self.materialized_aggregates.contains(&obj) {
                    return None;
                }
                let off = self.aggregate_index_offset_any(&object.ty, *index)?;
                let h = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![obj] });
                let offc = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: offc, value: off as i64 });
                let addr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: offc });
                let raw = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(raw), args: vec![addr] });
                let dst = self.fresh_value();
                self.ops.push(Op::Dup { dst, src: raw });
                Some(dst)
            }
            _ => None,
        }
    }

    pub(crate) fn copy_heap_drop_class(&mut self, from: ValueId, to: ValueId) {
        if self.value_drops.get(&from).is_some_and(|d| d.flat_elems) {
            self.value_drops.entry(to).or_default().flat_elems = true;
        }
        if self.value_elem_lists.contains(&from) {
            self.value_elem_lists.insert(to);
        }
        if self.str_value_elem_lists.contains(&from) {
            self.str_value_elem_lists.insert(to);
        }
        if self.value_drops.get(&from).is_some_and(|d| d.str_str_elems) {
            self.value_drops.entry(to).or_default().str_str_elems = true;
        }
        if self.value_drops.get(&from).is_some_and(|d| d.list_list_str) {
            self.value_drops.entry(to).or_default().list_list_str = true;
        }
        if self.value_handles.contains(&from) {
            self.value_handles.insert(to);
        }
        if let Some(k) = self.value_drops.get(&from).and_then(|d| d.named_route.as_ref()).cloned() {
            self.value_drops.entry(to).or_default().named_route = Some(k);
        }
    }

    pub(crate) fn try_lower_line_cond_acc(
        &mut self,
        value: &IrExpr,
        acc_id: VarId,
        acc_local: ValueId,
    ) -> bool {
        use almide_ir::IrExprKind;
        let (cond, then, else_) = match &value.kind {
            IrExprKind::If { cond, then, else_ } => (cond.as_ref(), then.as_ref(), else_.as_ref()),
            _ => return false,
        };
        match &else_.kind {
            IrExprKind::Var { id } if *id == acc_id => {}
            _ => return false,
        }
        match self.var_read_counts.get(&acc_id) {
            Some(&whole_body) if whole_body == count_var_reads(value, acc_id) => {}
            _ => return false,
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let cond_v = match self.lower_scalar_value(cond) {
            Some(v) => v,
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return false;
            }
        };
        self.ops.push(Op::IfThen { cond: cond_v, dst: None });
        let arm_mark = self.live_heap_handles.len();
        let new_v = match self.lower_cond_acc_then_value(then) {
            Some(v) => v,
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return false;
            }
        };
        self.copy_heap_drop_class(new_v, acc_local);
        let drop_op = self.drop_op_for(acc_local);
        self.ops.push(drop_op);
        self.ops.push(Op::SetLocal { local: acc_local, src: new_v });
        self.drop_arm_locals(arm_mark);
        self.ops.push(Op::Else { val: None });
        self.ops.push(Op::EndIf { val: None });
        true
    }

    fn try_lower_defunc_tuple_acc_fold(
        &mut self,
        xs: &IrExpr,
        params: &[(VarId, Ty)],
        body: &IrExpr,
        init: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        use crate::PrimKind;

        let (state_param, elem_param, list_elem_str, int_init_v) =
            parse_tuple_acc_fold_tys(params, result_ty, init)?;
        let (acc_var, n_var, stmts, tail_elems) = parse_tuple_acc_fold_body(state_param, body)?;

        let list_v = match self.lower_call_args(std::slice::from_ref(xs)).ok()?.into_iter().next()? {
            CallArg::Handle(v) => v,
            _ => return None,
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });

        let zero_len = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero_len, value: 0 });
        let list_slot = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: list_slot,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: zero_len },
        });
        if list_elem_str {
            self.value_drops.entry(list_slot).or_default().flat_elems = true;
        }

        let int_slot = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: int_slot, value: 0 });
        let int_init_const = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: int_init_const, value: int_init_v });
        self.ops.push(Op::SetLocal { local: int_slot, src: int_init_const });

        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond_v, op: IntOp::Lt, a: i_v, b: len_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });

        let src_heap = matches!(&xs.ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && is_heap_ty(&a[0]));
        let i8_v = self.fresh_value();
        let eight = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: eight, value: 8 });
        self.ops.push(Op::IntBinOp { dst: i8_v, op: IntOp::Mul, a: i_v, b: eight });
        let src_base = self.load_addr(h, 12);
        let src_addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: src_addr, op: IntOp::Add, a: src_base, b: i8_v });
        let elem = self.fresh_value();
        let read_kind = if src_heap { PrimKind::LoadHandle } else { PrimKind::Load { width: 8 } };
        self.ops.push(Op::Prim { kind: read_kind, dst: Some(elem), args: vec![src_addr] });

        self.value_of.insert(elem_param, elem);
        if src_heap {
            self.param_values.insert(elem);
        }
        self.value_of.insert(acc_var, list_slot);
        self.value_of.insert(n_var, int_slot);
        self.materialized_lists.insert(list_slot);

        let body_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.in_defunc_body += 1;
        self.scalar_loop_depth += 1;
        let stmts_ok = stmts[1..].iter().all(|s| self.lower_tuple_fold_interior_stmt(s));
        let new_list = if stmts_ok { self.try_lower_concat_list(&tail_elems[0]) } else { None };
        let new_int = new_list.and_then(|_| self.lower_scalar_value(&tail_elems[1]));
        self.scalar_loop_depth -= 1;
        self.in_defunc_body -= 1;
        self.in_frame -= 1;
        let (new_list, new_int) = match (new_list, new_int) {
            (Some(l), Some(n)) => (l, n),
            _ => return None,
        };
        self.drop_arm_locals(body_mark);

        if list_elem_str {
            self.value_drops.entry(new_list).or_default().flat_elems = true;
        }
        let drop_old = self.drop_op_for(list_slot);
        self.ops.push(drop_old);
        self.ops.push(Op::SetLocal { local: list_slot, src: new_list });

        self.ops.push(Op::SetLocal { local: int_slot, src: new_int });

        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);

        if !self.live_heap_handles.contains(&list_slot) {
            self.live_heap_handles.push(list_slot);
        }
        let tup = self.build_tuple_acc_result(list_slot, int_slot)?;
        Some(tup)
    }

    fn lower_tuple_fold_interior_stmt(&mut self, s: &IrStmt) -> bool {
        use almide_ir::IrStmtKind;
        if let IrStmtKind::Bind { var, ty: bty, value, .. } = &s.kind {
            if is_heap_ty(bty)
                && matches!(&value.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })
            {
                let merged = match &value.kind {
                    IrExprKind::If { cond, then, else_ } => {
                        self.try_lower_heap_result_if(cond, then, else_, bty)
                    }
                    IrExprKind::Match { subject, arms } => self
                        .desugar_match_to_if(subject, arms, bty)
                        .and_then(|if_e| match &if_e.kind {
                            IrExprKind::If { cond, then, else_ } => {
                                self.try_lower_heap_result_if(cond, then, else_, bty)
                            }
                            _ => None,
                        }),
                    _ => None,
                };
                return match merged {
                    Some(dst) => {
                        self.value_of.insert(*var, dst);
                        if !self.live_heap_handles.contains(&dst) {
                            self.live_heap_handles.push(dst);
                        }
                        true
                    }
                    None => false,
                };
            }
        }
        self.lower_stmt(s).is_ok()
    }
}

pub(crate) fn count_var_reads(e: &IrExpr, id: VarId) -> u32 {
    struct C {
        id: VarId,
        n: u32,
    }
    impl almide_ir::visit::IrVisitor for C {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::Var { id } if *id == self.id) {
                self.n += 1;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut c = C { id, n: 0 };
    almide_ir::visit::IrVisitor::visit_expr(&mut c, e);
    c.n
}

