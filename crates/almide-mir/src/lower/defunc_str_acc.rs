impl LowerCtx {
    fn lower_defunc_str_acc_hof(
        &mut self,
        xs: &IrExpr,
        params: &[(VarId, Ty)],
        body: &IrExpr,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        if !is_heap_ty(&body.ty) {
            return None;
        }

        let list_v = match self.lower_call_args(std::slice::from_ref(xs)).ok()?.into_iter().next()? {
            CallArg::Handle(v) => v,
            _ => return None,
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });

        let zero_len = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero_len, value: 0 });
        let acc = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: acc,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: zero_len },
        });
        if crate::lower::is_list_list_str_ty(&body.ty) {
            self.value_drops.entry(acc).or_default().list_list_str = true;
        } else {
            self.value_drops.entry(acc).or_default().flat_elems = true;
        }

        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond_v, op: IntOp::Lt, a: i_v, b: len_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });

        let src_heap = matches!(&xs.ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 && is_heap_ty(&a[0]));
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

        self.value_of.insert(params[0].0, elem);
        if src_heap {
            self.param_values.insert(elem);
        }

        self.in_frame += 1;
        self.in_defunc_body += 1;
        let ok = self.append_body_to_str_acc(body, acc).is_some();
        self.in_defunc_body -= 1;
        self.in_frame -= 1;
        if !ok {
            return None;
        }

        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);

        Some(acc)
    }

    fn lower_defunc_filter_map_hof(
        &mut self,
        xs: &IrExpr,
        params: &[(VarId, Ty)],
        body: &IrExpr,
        result_elem: &Ty,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        let keep_skip = filter_map_keep_skip_body(body);

        let list_v = match self.lower_call_args(std::slice::from_ref(xs)).ok()?.into_iter().next()? {
            CallArg::Handle(v) => v,
            _ => return None,
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });

        let dst = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: len_v },
        });
        let rh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(rh), args: vec![dst] });
        let result_is_str_value_tuple = matches!(result_elem,
            Ty::Tuple(tys) if tys.len() == 2
                && matches!(tys[0], Ty::String) && crate::lower::is_value_ty(&tys[1]));
        if result_is_str_value_tuple {
            self.str_value_elem_lists.insert(dst);
        } else if crate::lower::is_value_ty(result_elem) {
            self.value_elem_lists.insert(dst);
        } else {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
        let cursor = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: cursor, value: 0 });

        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond_v, op: IntOp::Lt, a: i_v, b: len_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });

        let eight = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: eight, value: 8 });
        let i8_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: i8_v, op: IntOp::Mul, a: i_v, b: eight });
        let src_base = self.load_addr(h, 12);
        let src_addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: src_addr, op: IntOp::Add, a: src_base, b: i8_v });
        let src_heap = matches!(&xs.ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 && is_heap_ty(&a[0]));
        let elem = self.fresh_value();
        let read_kind = if src_heap { PrimKind::LoadHandle } else { PrimKind::Load { width: 8 } };
        self.ops.push(Op::Prim { kind: read_kind, dst: Some(elem), args: vec![src_addr] });

        self.value_of.insert(params[0].0, elem);
        if src_heap {
            self.param_values.insert(elem);
            if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a) = &xs.ty {
                if a.len() == 1
                    && (matches!(&a[0], Ty::Tuple(_)) || self.aggregate_field_tys(&a[0]).is_some())
                {
                    self.materialized_aggregates.insert(elem);
                }
            }
        }

        self.in_frame += 1;
        self.in_defunc_body += 1;
        let out = ResultList { handle: rh, cursor, elem: result_elem, elem_size: eight };
        let ok = match keep_skip {
            Some((lead_stmts, subject, arms)) => {
                lead_stmts.iter().all(|stmt| self.lower_stmt(stmt).is_ok())
                    && self.append_variant_match_to_result_list(subject, arms, out).is_some()
            }
            None => self.emit_filter_map_arm(body, rh, cursor, result_elem, eight).is_some(),
        };
        self.in_defunc_body -= 1;
        self.in_frame -= 1;
        if !ok {
            return None;
        }

        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);

        let four = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: four, value: 4 });
        let lenaddr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: lenaddr, op: IntOp::Add, a: rh, b: four });
        self.ops.push(Op::Prim {
            kind: PrimKind::Store { width: 4 },
            dst: None,
            args: vec![lenaddr, cursor],
        });
        Some(dst)
    }

    fn append_body_to_str_acc(&mut self, body: &IrExpr, acc: ValueId) -> Option<()> {
        match &body.kind {
            IrExprKind::Unwrap { expr } => self.append_body_to_str_acc(expr, acc),
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                let arm_mark = self.live_heap_handles.len();
                for s in stmts {
                    self.lower_stmt(s).ok()?;
                }
                let r = self.append_body_to_str_acc(tail, acc);
                self.drop_arm_locals(arm_mark);
                r
            }
            IrExprKind::If { cond, then, else_ } => {
                let cond_v = self.lower_heap_result_cond(cond)?;
                self.ops.push(Op::IfThen { cond: cond_v, dst: None });
                self.unit_arm_depth += 1;
                let then_ok = self.append_body_to_str_acc(then, acc);
                self.ops.push(Op::Else { val: None });
                let else_ok = then_ok.and_then(|_| self.append_body_to_str_acc(else_, acc));
                self.unit_arm_depth -= 1;
                self.ops.push(Op::EndIf { val: None });
                else_ok
            }
            IrExprKind::Match { subject, arms } if !is_variant_ty(&subject.ty) => {
                let if_expr = self.desugar_match_to_if(subject, arms, &body.ty)?;
                self.append_body_to_str_acc(&if_expr, acc)
            }
            IrExprKind::Match { subject, arms } if is_variant_ty(&subject.ty) => {
                self.append_variant_match_to_str_acc(subject, arms, acc)
            }
            IrExprKind::OptionNone => Some(()),
            IrExprKind::List { elements } if elements.is_empty() => Some(()),
            IrExprKind::OptionSome { expr } => {
                let arm_mark = self.live_heap_handles.len();
                let piece = self.lower_owned_str_payload(expr)?;
                let sub = self.materialize_str_singleton(piece);
                self.append_owned_sub_to_acc(sub, acc, arm_mark)
            }
            IrExprKind::List { .. } | IrExprKind::Call { .. } | IrExprKind::UnwrapOr { .. } => {
                let arm_mark = self.live_heap_handles.len();
                let sub = self.lower_owned_str_sublist(body)?;
                self.append_owned_sub_to_acc(sub, acc, arm_mark)
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, left, right } => {
                let ops_mark = self.ops.len();
                let arm_mark = self.live_heap_handles.len();
                if let Some(sub) = self.lower_owned_str_sublist(body) {
                    return self.append_owned_sub_to_acc(sub, acc, arm_mark);
                }
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(arm_mark);
                self.append_body_to_str_acc(left, acc)?;
                self.append_body_to_str_acc(right, acc)
            }
            IrExprKind::Var { id } => {
                let sub = self.value_for(*id).ok()?;
                let new = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(new),
                    name: "__list_concat_rc".to_string(),
                    args: vec![CallArg::Handle(acc), CallArg::Handle(sub)],
                    result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }),
                });
                self.value_drops.entry(new).or_default().flat_elems = true;
                let drop_acc = self.drop_op_for(acc);
                self.ops.push(drop_acc);
                self.ops.push(Op::SetLocal { local: acc, src: new });
                Some(())
            }
            _ => None,
        }
    }
}

fn filter_map_keep_skip_body(body: &IrExpr) -> Option<(&[almide_ir::IrStmt], &IrExpr, &[IrMatchArm])> {
    match &body.kind {
        IrExprKind::Match { subject, arms } if is_variant_ty(&subject.ty) => {
            Some((&[], subject.as_ref(), arms.as_slice()))
        }
        IrExprKind::Block { stmts, expr: Some(tail) } => match &tail.kind {
            IrExprKind::Match { subject, arms } if is_variant_ty(&subject.ty) => {
                Some((stmts.as_slice(), subject.as_ref(), arms.as_slice()))
            }
            _ => None,
        },
        _ => None,
    }
}
