#[derive(Copy, Clone)]
pub(crate) struct MatchRest<'a> {
    pub stmts: &'a [IrStmt],
    pub tail: &'a Option<Box<IrExpr>>,
}

impl LowerCtx {

    fn build_match_chain(
        &self,
        subject: &IrExpr,
        arms: &[IrMatchArm],
        result_ty: &Ty,
    ) -> Option<IrExpr> {
        let (first, rest) = arms.split_first()?;
        let subject_pure = matches!(
            &subject.kind,
            IrExprKind::Var { .. }
                | IrExprKind::LitInt { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::LitFloat { .. }
        );
        let bind_or_subst = |var: VarId, ty: &Ty, body: &IrExpr| -> IrExpr {
            if subject_pure {
                almide_ir::substitute_var_in_expr(body, var, subject)
            } else {
                Self::bind_subject(var, ty, subject, body)
            }
        };
        if let Some(guard) = &first.guard {
            let else_branch = self.build_match_chain(subject, rest, result_ty)?;
            let mk_if = |cond: IrExpr, then: &IrExpr, els: IrExpr| IrExpr {
                kind: IrExprKind::If {
                    cond: Box::new(cond),
                    then: Box::new(then.clone()),
                    else_: Box::new(els),
                },
                ty: result_ty.clone(),
                span: None,
                def_id: None,
            };
            return match &first.pattern {
                IrPattern::Wildcard => Some(mk_if(guard.clone(), &first.body, else_branch)),
                IrPattern::Bind { var, ty } => {
                    let inner = mk_if(guard.clone(), &first.body, else_branch);
                    Some(bind_or_subst(*var, ty, &inner))
                }
                IrPattern::Literal { expr } => {
                    let eq = IrExpr {
                        kind: IrExprKind::BinOp {
                            op: almide_ir::BinOp::Eq,
                            left: Box::new(subject.clone()),
                            right: Box::new(expr.clone()),
                        },
                        ty: Ty::Bool,
                        span: None,
                        def_id: None,
                    };
                    let cond = IrExpr {
                        kind: IrExprKind::BinOp {
                            op: almide_ir::BinOp::And,
                            left: Box::new(eq),
                            right: Box::new(guard.clone()),
                        },
                        ty: Ty::Bool,
                        span: None,
                        def_id: None,
                    };
                    Some(mk_if(cond, &first.body, else_branch))
                }
                _ => None,
            };
        }
        match &first.pattern {
            IrPattern::Wildcard => Some(first.body.clone()),
            IrPattern::Bind { var, ty } => Some(bind_or_subst(*var, ty, &first.body)),
            IrPattern::Literal { expr } => {
                let else_branch = self.build_match_chain(subject, rest, result_ty)?;
                let cond = IrExpr {
                    kind: IrExprKind::BinOp {
                        op: almide_ir::BinOp::Eq,
                        left: Box::new(subject.clone()),
                        right: Box::new(expr.clone()),
                    },
                    ty: Ty::Bool,
                    span: None,
                    def_id: None,
                };
                Some(IrExpr {
                    kind: IrExprKind::If {
                        cond: Box::new(cond),
                        then: Box::new(first.body.clone()),
                        else_: Box::new(else_branch),
                    },
                    ty: result_ty.clone(),
                    span: None,
                    def_id: None,
                })
            }
            _ => None,
        }
    }

    fn bind_subject(var: VarId, var_ty: &Ty, subject: &IrExpr, body: &IrExpr) -> IrExpr {
        let bind = IrStmt {
            kind: IrStmtKind::Bind {
                var,
                mutability: almide_ir::Mutability::Let,
                ty: var_ty.clone(),
                value: subject.clone(),
            },
            span: None,
        };
        let (stmts, tail): (Vec<IrStmt>, Option<Box<IrExpr>>) = match &body.kind {
            IrExprKind::Block { stmts, expr } => {
                let mut s = Vec::with_capacity(stmts.len() + 1);
                s.push(bind);
                s.extend(stmts.iter().cloned());
                (s, expr.clone())
            }
            _ => (vec![bind], Some(Box::new(body.clone()))),
        };
        IrExpr {
            kind: IrExprKind::Block { stmts, expr: tail },
            ty: body.ty.clone(),
            span: None,
            def_id: None,
        }
    }

    fn lower_unit_if_cond(&mut self, cond: &IrExpr, ops_mark: usize, lhh_mark: usize) -> Option<ValueId> {
    let cond_v = match self.lower_scalar_value(cond) {
        Some(v) => v,
        None => {
            let heap_eq = if let IrExprKind::BinOp { op, left, right } = &cond.kind {
                match op {
                    almide_ir::BinOp::Eq if is_heap_ty(&left.ty) => {
                        self.lower_heap_eq_cond(left, right, false)
                    }
                    almide_ir::BinOp::Neq if is_heap_ty(&left.ty) => {
                        self.lower_heap_eq_cond(left, right, true)
                    }
                    _ => None,
                }
            } else {
                None
            };
            match heap_eq {
                Some(v) => v,
                None => {
                    crate::trace::trace("ALMIDE_DBG_ANF", || {
                        format!(
                            "[unit-if] cond declined scalar lowering: {}",
                            kind_name(&cond.kind)
                        )
                    });
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                    return None;
                }
            }
        }
    };
        Some(cond_v)
    }

    pub(crate) fn try_lower_unit_if(&mut self, cond: &IrExpr, then: &IrExpr, else_: &IrExpr) -> bool {
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let Some(cond_v) = self.lower_unit_if_cond(cond, ops_mark, lhh_mark) else {
            return false;
        };
        self.ops.push(Op::IfThen { cond: cond_v, dst: None });
        self.unit_arm_depth += 1;
        let then_r = self.lower_branch_arm(None, then);
        if let Err(e) = &then_r {
            crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[unit-if] then arm declined: {e:?}"));
        }
        let then_ok = then_r.is_ok();
        let both_ok = then_ok && {
            self.ops.push(Op::Else { val: None });
            let else_r = self.lower_branch_arm(None, else_);
            if let Err(e) = &else_r {
                crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[unit-if] else arm declined: {e:?}"));
            }
            else_r.is_ok()
        };
        self.unit_arm_depth -= 1;
        if both_ok {
            self.ops.push(Op::EndIf { val: None });
            return true;
        }
        self.ops.truncate(ops_mark);
        self.live_heap_handles.truncate(lhh_mark);
        false
    }

    pub(crate) fn try_lower_unit_match_arm_tail(
        &mut self,
        tail: &IrExpr,
        subject: &IrExpr,
        arms: &[IrMatchArm],
    ) -> bool {
        if !matches!(tail.ty, Ty::Unit) {
            return false;
        }
        let Some(if_expr) = self.desugar_match_to_if(subject, arms, &Ty::Unit) else {
            return false;
        };
        let IrExprKind::If { cond, then, else_ } = &if_expr.kind else {
            return false;
        };
        self.try_lower_unit_if(cond, then, else_)
    }

    pub(crate) fn wrap_branch_arms(
        if_branch: &IrExpr,
        bind_var: VarId,
        bind_ty: &Ty,
        rest_stmts: &[IrStmt],
        rest_tail: &Option<Box<IrExpr>>,
        result_ty: &Ty,
    ) -> IrExpr {
        let IrExprKind::If { cond, then, else_ } = &if_branch.kind else {
            return Self::continuation_block(if_branch, bind_var, bind_ty, rest_stmts, rest_tail, result_ty);
        };
        let wrap = |arm: &IrExpr| -> IrExpr {
            if matches!(&arm.kind, IrExprKind::If { .. }) {
                Self::wrap_branch_arms(arm, bind_var, bind_ty, rest_stmts, rest_tail, result_ty)
            } else {
                Self::continuation_block(arm, bind_var, bind_ty, rest_stmts, rest_tail, result_ty)
            }
        };
        IrExpr {
            kind: IrExprKind::If {
                cond: cond.clone(),
                then: Box::new(wrap(then)),
                else_: Box::new(wrap(else_)),
            },
            ty: result_ty.clone(),
            span: None,
            def_id: None,
        }
    }

    pub(crate) fn wrap_match_arms(
        subject: &IrExpr,
        arms: &[IrMatchArm],
        bind_var: VarId,
        bind_ty: &Ty,
        rest: MatchRest<'_>,
        result_ty: &Ty,
    ) -> IrExpr {
        let MatchRest { stmts: rest_stmts, tail: rest_tail } = rest;
        let new_arms: Vec<IrMatchArm> = arms
            .iter()
            .map(|a| IrMatchArm {
                pattern: a.pattern.clone(),
                guard: a.guard.clone(),
                body: Self::continuation_block(
                    &a.body, bind_var, bind_ty, rest_stmts, rest_tail, result_ty,
                ),
            })
            .collect();
        IrExpr {
            kind: IrExprKind::Match { subject: Box::new(subject.clone()), arms: new_arms },
            ty: result_ty.clone(),
            span: None,
            def_id: None,
        }
    }

    fn continuation_block(
        arm_value: &IrExpr,
        bind_var: VarId,
        bind_ty: &Ty,
        rest_stmts: &[IrStmt],
        rest_tail: &Option<Box<IrExpr>>,
        result_ty: &Ty,
    ) -> IrExpr {
        if almide_ir::diverge::diverges(arm_value) {
            return IrExpr { kind: IrExprKind::Block { stmts: vec![], expr: Some(Box::new(arm_value.clone())) },
                ty: result_ty.clone(), span: arm_value.span, def_id: None };
        }
        let mut stmts: Vec<IrStmt> = Vec::with_capacity(rest_stmts.len() + 1);
        stmts.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: bind_var,
                mutability: almide_ir::Mutability::Let,
                ty: bind_ty.clone(),
                value: arm_value.clone(),
            },
            span: None,
        });
        stmts.extend(rest_stmts.iter().cloned());
        IrExpr {
            kind: IrExprKind::Block { stmts, expr: rest_tail.clone() },
            ty: result_ty.clone(),
            span: None,
            def_id: None,
        }
    }

    fn seed_option_some_payload_read_shape(&mut self, payload: ValueId, bind_ty: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId;
        if matches!(bind_ty, Ty::Applied(TypeConstructorId::Option, _)) {
            self.value_shapes.insert(payload, crate::lower::VariantShape::Option);
            if crate::lower::is_lenlist_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().named_route = Some("list_lenlist".to_string());
            } else if crate::lower::is_heap_elem_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().flat_elems = true;
            }
            return;
        }
        if crate::lower::is_result_ty(bind_ty) {
            let shape = match crate::lower::result_family(bind_ty) {
                crate::lower::ResultFamily::HeapOk if crate::lower::owned_tco_slots() => crate::lower::VariantShape::ResultHeapOk,
                _ => crate::lower::VariantShape::ResultScalar,
            };
            self.value_shapes.insert(payload, shape);
            if crate::lower::is_lenlist_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().named_route = Some("list_lenlist".to_string());
            } else if crate::lower::is_heap_elem_list_ty(bind_ty) {
                self.value_drops.entry(payload).or_default().flat_elems = true;
            }
            return;
        }
        if self.aggregate_field_tys(bind_ty).is_some() {
            self.materialized_aggregates.insert(payload);
        }
    }

}

include!("option_match.rs");
include!("control_p2.rs");
include!("control_p2_e.rs");
include!("control_p2_b.rs");
include!("control_p2_c.rs");
include!("control_p2_d.rs");
include!("tuple_refinement_rows.rs");
include!("control_p3.rs");
include!("control_p3_qq.rs");
include!("control_p3_b.rs");
include!("control_p3_c.rs");
include!("heap_eq_operand_and_result_if.rs");
include!("heap_result_arm.rs");
include!("heap_result_arm_b.rs");
include!("heap_result_ctrl_arms.rs");
include!("result_materialize.rs");
include!("result_ctors.rs");
include!("result_ctors_b.rs");
include!("scalar_for.rs");
include!("defunc_hof.rs");
include!("defunc_fold.rs");
include!("defunc_fold_b.rs");
include!("defunc_str_acc.rs");
include!("defunc_str_acc_b.rs");
include!("defunc_find.rs");
include!("defunc_tuple_fold.rs");
include!("defunc_tuple_fold_b.rs");
include!("control_while.rs");

fn is_self_host_option_call(subject: &IrExpr) -> bool {
    match &subject.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
            is_self_host_option_module_fn(module.as_str(), func.as_str())
        }
        _ => false,
    }
}

fn detect_zip_map_fusion<'a>(
    xs: &'a IrExpr,
    params: &[(VarId, Ty)],
    body: &IrExpr,
) -> Option<(&'a IrExpr, &'a IrExpr, VarId, Ty, VarId, Ty, IrExpr)> {
    let (a, b) = match &xs.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "list" && func.as_str() == "zip" && args.len() == 2 =>
        {
            (&args[0], &args[1])
        }
        _ => return None,
    };
    if params.len() != 1 {
        return None;
    }
    let pair_var = params[0].0;
    let (t0, t1) = match &params[0].1 {
        Ty::Tuple(ts) if ts.len() == 2 => (ts[0].clone(), ts[1].clone()),
        _ => return None,
    };
    let base = {
        use almide_ir::visit::{walk_expr, IrVisitor};
        struct M(u32);
        impl IrVisitor for M {
            fn visit_expr(&mut self, e: &IrExpr) {
                if let IrExprKind::Var { id } = &e.kind {
                    self.0 = self.0.max(id.0);
                }
                walk_expr(self, e);
            }
        }
        let mut m = M(pair_var.0);
        m.visit_expr(body);
        m.0 + 1
    };
    let p0 = VarId(base);
    let p1 = VarId(base + 1);
    fn rewrite(e: IrExpr, pair: VarId, p0: VarId, p1: VarId, escaped: &mut bool) -> IrExpr {
        if let IrExprKind::TupleIndex { object, index } = &e.kind {
            if let IrExprKind::Var { id } = &object.kind {
                if *id == pair && (*index == 0 || *index == 1) {
                    return IrExpr {
                        kind: IrExprKind::Var { id: if *index == 0 { p0 } else { p1 } },
                        ty: e.ty.clone(),
                        span: e.span.clone(),
                        def_id: e.def_id,
                    };
                }
            }
        }
        if let IrExprKind::Var { id } = &e.kind {
            if *id == pair {
                *escaped = true;
            }
        }
        e.map_children(&mut |c| rewrite(c, pair, p0, p1, escaped))
    }
    let mut escaped = false;
    let new_body = rewrite(body.clone(), pair_var, p0, p1, &mut escaped);
    if escaped {
        return None;
    }
    Some((a, b, p0, t0, p1, t1, new_body))
}

fn destructured_entry_binds(
    first: &almide_ir::IrStmt,
    entry_var: VarId,
) -> Option<(VarId, VarId, Ty)> {
    use almide_ir::{IrPattern, IrStmtKind};
    let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value } = &first.kind
    else {
        return None;
    };
    if elements.len() != 2 {
        return None;
    }
    match &value.kind {
        IrExprKind::Var { id } if *id == entry_var => {}
        _ => return None,
    }
    let i_var = match &elements[0] {
        IrPattern::Bind { var, .. } => *var,
        _ => return None,
    };
    let (key_var, key_ty) = match &elements[1] {
        IrPattern::Bind { var, ty } => (*var, ty.clone()),
        _ => return None,
    };
    Some((i_var, key_var, key_ty))
}

fn detect_enum_map_fusion<'a>(
    xs: &'a IrExpr,
    params: &[(VarId, Ty)],
    body: &IrExpr,
) -> Option<(&'a IrExpr, VarId, VarId, Ty, IrExpr)> {
    let real = match &xs.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "list" && func.as_str() == "enumerate" && args.len() == 1 =>
        {
            &args[0]
        }
        _ => return None,
    };
    if params.len() != 1 {
        return None;
    }
    let entry_var = params[0].0;
    let IrExprKind::Block { stmts, expr } = &body.kind else {
        return None;
    };
    let first = stmts.first()?;
    let (i_var, key_var, key_ty) = destructured_entry_binds(first, entry_var)?;
    let tail = IrExpr {
        kind: IrExprKind::Block { stmts: stmts[1..].to_vec(), expr: expr.clone() },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    };
    Some((real, i_var, key_var, key_ty, tail))
}

fn detect_enum_fold_fusion<'a>(
    xs: &'a IrExpr,
    params: &[(VarId, Ty)],
    body: &IrExpr,
) -> Option<(&'a IrExpr, VarId, (VarId, Ty), VarId, Ty, IrExpr)> {
    use almide_ir::{IrPattern, IrStmtKind};
    let real = match &xs.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "list" && func.as_str() == "enumerate" && args.len() == 1 =>
        {
            &args[0]
        }
        _ => return None,
    };
    if params.len() != 2 {
        return None;
    }
    let acc_param = params[0].clone();
    let entry_var = params[1].0;
    let IrExprKind::Block { stmts, expr } = &body.kind else {
        return None;
    };
    let entry_at = stmts.iter().take(2).position(|st| {
        matches!(&st.kind,
            IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value }
                if elements.len() == 2
                    && matches!(&value.kind, IrExprKind::Var { id } if *id == entry_var))
    })?;
    let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, .. } =
        &stmts[entry_at].kind
    else {
        return None;
    };
    let i_var = match &elements[0] {
        IrPattern::Bind { var, .. } => *var,
        _ => return None,
    };
    let (key_var, key_ty) = match &elements[1] {
        IrPattern::Bind { var, ty } => (*var, ty.clone()),
        _ => return None,
    };
    let mut rest: Vec<almide_ir::IrStmt> = stmts.to_vec();
    rest.remove(entry_at);
    let tail = IrExpr {
        kind: IrExprKind::Block { stmts: rest, expr: expr.clone() },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    };
    Some((real, i_var, acc_param, key_var, key_ty, tail))
}

include!("tracked_calls.rs");
