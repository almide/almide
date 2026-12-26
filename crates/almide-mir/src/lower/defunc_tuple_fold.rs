struct ScalarTupleFoldPlan<'a> {
    t1: Ty,
    t2: Ty,
    init_elems: &'a [IrExpr],
    extra_stmts: &'a [IrStmt],
    proj1: IrExpr,
    proj2: IrExpr,
    a1: VarId,
    a2: VarId,
}

fn plan_scalar_tuple_fold<'a>(
    params: &[(VarId, Ty)],
    body: &'a IrExpr,
    init: &'a IrExpr,
    result_ty: &Ty,
) -> Option<ScalarTupleFoldPlan<'a>> {
        let (t1, t2) = match result_ty {
            Ty::Tuple(ts) if ts.len() == 2 && !is_heap_ty(&ts[0]) && !is_heap_ty(&ts[1]) => {
                (ts[0].clone(), ts[1].clone())
            }
            _ => return None,
        };
        let _ = (&t1, &t2);
        let IrExprKind::Tuple { elements: init_elems } = &init.kind else { return None };
        if init_elems.len() != 2 {
            return None;
        }
        let acc_var = params[0].0;
        let IrExprKind::Block { stmts, expr: Some(tail) } = &body.kind else { return None };
        if stmts.is_empty() {
            return None;
        }
        let extra_stmts = &stmts[1..];
        let (a1, a2) = acc_pair_binds(&stmts[0], acc_var)?;
        fn project(e: &IrExpr, idx: usize, comp_ty: &Ty) -> Option<IrExpr> {
            match &e.kind {
                IrExprKind::Tuple { elements } if elements.len() == 2 => {
                    Some(elements[idx].clone())
                }
                IrExprKind::If { cond, then, else_ } => {
                    let t = project(then, idx, comp_ty)?;
                    let el = project(else_, idx, comp_ty)?;
                    Some(IrExpr {
                        kind: IrExprKind::If {
                            cond: cond.clone(),
                            then: Box::new(t),
                            else_: Box::new(el),
                        },
                        ty: comp_ty.clone(),
                        span: e.span.clone(),
                        def_id: e.def_id,
                    })
                }
                _ => None,
            }
        }
        let proj1 = project(tail, 0, &t1)?;
        let proj2 = project(tail, 1, &t2)?;
    Some(ScalarTupleFoldPlan { t1, t2, init_elems, extra_stmts, proj1, proj2, a1, a2 })
}

fn plan_scalar_tuple_option_match<'a>(
    subject: &IrExpr,
    arms: &'a [almide_ir::IrMatchArm],
) -> Option<&'a [IrExpr]> {
    use almide_ir::{IrMatchArm, IrPattern};
    if !is_option_scalar_pair_ty(&subject.ty) {
        return None;
    }
    if arms.len() != 2 || arms.iter().any(|a| a.guard.is_some()) {
        return None;
    }
    let find = |want_some: bool| -> Option<&IrMatchArm> {
        arms.iter().find(|a| match &a.pattern {
            IrPattern::Some { .. } => want_some,
            IrPattern::None | IrPattern::Wildcard => !want_some,
            _ => false,
        })
    };
    let some_arm = find(true)?;
    let none_arm = find(false)?;
    if !some_arm_is_payload_passthrough(some_arm) {
        return None;
    }
    let IrExprKind::Tuple { elements: fb } = &none_arm.body.kind else { return None };
    if fb.len() != 2 {
        return None;
    }
    Some(fb)
}

fn is_option_scalar_pair_ty(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(ty, Ty::Applied(TypeConstructorId::Option, a)
        if a.len() == 1
            && matches!(&a[0], Ty::Tuple(ts)
                if ts.len() == 2 && !is_heap_ty(&ts[0]) && !is_heap_ty(&ts[1])))
}

fn some_arm_is_payload_passthrough(some_arm: &almide_ir::IrMatchArm) -> bool {
    use almide_ir::IrPattern;
    let IrPattern::Some { inner } = &some_arm.pattern else { return false };
    let IrPattern::Bind { var, .. } = &**inner else { return false };
    matches!(&some_arm.body.kind, IrExprKind::Var { id } if id == var)
}

fn acc_pair_binds(stmt: &IrStmt, acc_var: VarId) -> Option<(VarId, VarId)> {
    use almide_ir::{IrPattern, IrStmtKind};
    let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements: pats }, value } =
        &stmt.kind
    else {
        return None;
    };
    if pats.len() != 2 || !matches!(&value.kind, IrExprKind::Var { id } if *id == acc_var) {
        return None;
    }
    let IrPattern::Bind { var: a1, .. } = &pats[0] else { return None };
    let IrPattern::Bind { var: a2, .. } = &pats[1] else { return None };
    Some((*a1, *a2))
}

impl LowerCtx {
    fn try_lower_fold_acc_call(&mut self, body: &IrExpr) -> Option<ValueId> {
        use almide_ir::IrExprKind;
        let inner = match &body.kind {
            IrExprKind::Block { stmts, expr: Some(e) } if stmts.is_empty() => e.as_ref(),
            _ => body,
        };
        match &inner.kind {
            IrExprKind::Call { target: CallTarget::Named { .. }, .. }
                if self.variant_ctor_of(inner).is_some() => None,
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let lowered = self.lower_call_args(args).ok()?;
                let repr = repr_of(&inner.ty).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(dst),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(repr),
                });
                Some(dst)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                if crate::purity::is_pure(module.as_str(), func.as_str()) =>
            {
                let mark = self.live_heap_handles.len();
                let v = self.lower_pure_module_value_call(module, func, args, &inner.ty).ok()?;
                if let Some(pos) = self.live_heap_handles.iter().rposition(|&h| h == v) {
                    self.live_heap_handles.remove(pos);
                }
                let _ = mark;
                Some(v)
            }
            _ => None,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn try_lower_defunc_scalar_tuple_fold(
        &mut self,
        xs: &IrExpr,
        lambda: DefuncLambda<'_>,
        init: &IrExpr,
        fuse_index: Option<VarId>,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let DefuncLambda { params, body } = lambda;
        use crate::{IntOp, PrimKind};
        let plan = plan_scalar_tuple_fold(params, body, init, result_ty)?;
        let ScalarTupleFoldPlan { t1, t2, init_elems, extra_stmts, proj1, proj2, a1, a2 } = plan;
        let _ = (&t1, &t2);

        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let vo_snapshot = self.value_of.clone();
        let mut fail = || -> Option<ValueId> {
            None
        };
        let _ = &mut fail;
        macro_rules! bail {
            () => {{
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                self.value_of = vo_snapshot;
                return None;
            }};
        }

        let s1 = match self.lower_scalar_value(&init_elems[0]) {
            Some(v) => self.own_scalar_slot(v),
            None => bail!(),
        };
        let s2 = match self.lower_scalar_value(&init_elems[1]) {
            Some(v) => self.own_scalar_slot(v),
            None => bail!(),
        };
        self.value_of.insert(a1, s1);
        self.value_of.insert(a2, s2);

        let list_v = match self.lower_call_args(std::slice::from_ref(xs)).ok().and_then(|mut a| a.pop())
        {
            Some(CallArg::Handle(v)) => v,
            _ => bail!(),
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });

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
        let base = self.load_addr(h, 12);
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: base, b: i8_v });
        let src_heap = matches!(&xs.ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 && is_heap_ty(&a[0]));
        let elem = self.fresh_value();
        let rk = if src_heap { PrimKind::LoadHandle } else { PrimKind::Load { width: 8 } };
        self.ops.push(Op::Prim { kind: rk, dst: Some(elem), args: vec![addr] });
        self.value_of.insert(params[1].0, elem);
        if let Some(iv) = fuse_index {
            self.value_of.insert(iv, i_v);
        }

        let body_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.in_defunc_body += 1;
        self.scalar_loop_depth += 1;
        let updates: Option<(ValueId, ValueId)> = (|| {
            for st in extra_stmts {
                if self.lower_stmt(st).is_err() {
                    return None;
                }
            }
            let v1 = self.lower_scalar_value(&proj1)?;
            let v2 = self.lower_scalar_value(&proj2)?;
            Some((v1, v2))
        })();
        self.scalar_loop_depth -= 1;
        self.in_defunc_body -= 1;
        self.in_frame -= 1;
        let (n1, n2) = match updates {
            Some(p) => p,
            None => {
                self.value_of = vo_snapshot;
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
        };
        self.drop_arm_locals(body_mark);
        self.ops.push(Op::SetLocal { local: s1, src: n1 });
        self.ops.push(Op::SetLocal { local: s2, src: n2 });
        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);

        let two = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: two, value: 2 });
        let tup = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: tup,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: two },
        });
        let th = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(th), args: vec![tup] });
        let sl0 = self.load_addr(th, 12);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![sl0, s1] });
        let sl1 = self.load_addr(th, 20);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![sl1, s2] });
        self.materialized_aggregates.insert(tup);
        self.last_call_had_unlifted_closure = false;
        Some(tup)
    }

    pub(crate) fn try_lower_scalar_tuple_option_match_bind(
        &mut self,
        subject: &IrExpr,
        arms: &[almide_ir::IrMatchArm],
    ) -> Option<ValueId> {
        use crate::{IntOp, PrimKind};
        let fb = plan_scalar_tuple_option_match(subject, arms)?;
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        macro_rules! bail {
            () => {{
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }};
        }
        let subj = match self.lower_call_args(std::slice::from_ref(subject)) {
            Ok(mut a) => match a.pop() {
                Some(CallArg::Handle(v)) => v,
                _ => bail!(),
            },
            Err(_) => bail!(),
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subj] });
        let tag = {
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: 4 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            let t = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Load { width: 4 }, dst: Some(t), args: vec![addr] });
            t
        };
        let mut comps: [ValueId; 2] = [ValueId(0), ValueId(0)];
        for (k, comp) in comps.iter_mut().enumerate() {
            let m = self.fresh_value();
            self.ops.push(Op::IfThen { cond: tag, dst: Some(m) });
            let ph = {
                let off = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: off, value: 12 });
                let addr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
                let p = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(p), args: vec![addr] });
                p
            };
            let ph64 = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(ph64), args: vec![ph] });
            let slot = {
                let off = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: off, value: 12 + (k as i64) * 8 });
                let addr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: ph64, b: off });
                let v = self.fresh_value();
                self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(v), args: vec![addr] });
                v
            };
            self.ops.push(Op::Else { val: Some(slot) });
            let fbv = match self.lower_scalar_value(&fb[k]) {
                Some(v) => v,
                None => bail!(),
            };
            self.ops.push(Op::EndIf { val: Some(fbv) });
            *comp = m;
        }
        let two = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: two, value: 2 });
        let tup = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: tup,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: two },
        });
        let th = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(th), args: vec![tup] });
        for (k, comp) in comps.iter().enumerate() {
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: 12 + (k as i64) * 8 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: th, b: off });
            self.ops.push(Op::Prim {
                kind: PrimKind::Store { width: 8 },
                dst: None,
                args: vec![addr, *comp],
            });
        }
        Some(tup)
    }
}
