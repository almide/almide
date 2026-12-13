#[derive(Copy, Clone)]
pub(crate) struct TcoShape<'a> {
    pub fn_name: &'a str,
    pub params: &'a [almide_ir::IrParam],
    /// Which parameters are loop-carried.
    pub carried: &'a [bool],
    /// The variable holding the rewritten call's dispatch kind.
    pub rk: VarId,
    /// The induction variable, when the rewrite introduced one.
    pub idx: Option<VarId>,
    /// The variable the loop's result lands in.
    pub result: Option<VarId>,
}

pub(crate) struct TcoCounters<'a> {
    pub next_kind: &'a mut i64,
    pub next_var: &'a mut u32,
}

fn tco_rewrite(body: &IrExpr, shape: TcoShape<'_>, counters: &mut TcoCounters<'_>) -> IrExpr {
    let TcoShape { fn_name, rk, result, .. } = shape;
    match &body.kind {
        IrExprKind::If { cond, then, else_ } => tco_ir(
            IrExprKind::If {
                cond: cond.clone(),
                then: Box::new(tco_rewrite(then, shape, counters)),
                else_: Box::new(tco_rewrite(else_, shape, counters)),
            },
            Ty::Unit,
        ),
        IrExprKind::Match { subject, arms } => tco_ir(
            IrExprKind::Match {
                subject: subject.clone(),
                arms: arms
                    .iter()
                    .map(|a| almide_ir::IrMatchArm {
                        pattern: a.pattern.clone(),
                        guard: a.guard.clone(),
                        body: tco_rewrite(&a.body, shape, counters),
                    })
                    .collect(),
            },
            Ty::Unit,
        ),
        IrExprKind::Block { stmts, expr: Some(tail) } => tco_ir(
            IrExprKind::Block {
                stmts: stmts.clone(),
                expr: Some(Box::new(tco_rewrite(tail, shape, counters))),
            },
            Ty::Unit,
        ),
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }
            if matches!(&expr.kind,
                IrExprKind::Call { target: CallTarget::Named { name }, .. }
                    if name.as_str() == fn_name) =>
        {
            tco_rewrite(expr, shape, counters)
        }
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            if name.as_str() == fn_name =>
        {
            tco_rewrite_self_call(args, shape, counters)
        }
        _ => tco_rewrite_base(body, rk, result, counters),
    }
}

include!("tco_owned_args.rs");
include!("tco_short_circuit.rs");
include!("tco_capture_snapshots.rs");

fn tco_rewrite_base(
    body: &IrExpr,
    rk: VarId,
    result: Option<VarId>,
    counters: &mut TcoCounters<'_>,
) -> IrExpr {
    let k = *counters.next_kind;
    *counters.next_kind += 1;
    let mut stmts: Vec<IrStmt> = Vec::new();
    if let Some(rv) = result {
        stmts.push(IrStmt {
            kind: IrStmtKind::Assign { var: rv, value: body.clone() },
            span: None,
        });
    }
    stmts.push(IrStmt {
        kind: IrStmtKind::Assign {
            var: rk,
            value: tco_ir(IrExprKind::LitInt { value: k }, Ty::Int),
        },
        span: None,
    });
    tco_ir(IrExprKind::Block { stmts, expr: None }, Ty::Unit)
}

pub(crate) fn try_tco_rewrite(
    fn_name: &str,
    params: &[almide_ir::IrParam],
    body: &IrExpr,
    decls: TcoDecls<'_>,
) -> Option<IrExpr> {
    if !is_heap_ty(&body.ty) && has_tuple_destructure(body) && !crate::lower::owned_tco_slots() {
        return None;
    }
    let dbg_tco = almide_base::env::flag("ALMIDE_DBG_TCO");
    macro_rules! tco_trace {
        ($msg:expr) => {
            if dbg_tco {
                eprintln!("TCO {} :: {}", fn_name, $msg);
            }
        };
    }
    tco_trace!("candidate");
    let n = params.len();
    let max_v = crate::lower::desugar_var_seed();
    let rk = VarId(max_v + 1);
    let lit = try_list_iter_rewrite(fn_name, body, params, max_v + 2);
    let work_body: &IrExpr = lit.as_ref().map(|(b, _, _)| b).unwrap_or(body);
    let retyped = crate::lower::owned_tco_slots().then(|| {
        let mut b = work_body.clone();
        expose_guard_tails(&mut b, &body.ty);
        retype_tail_err_bases(&mut b, &body.ty);
        expose_short_circuit_tails(&mut b);
        b
    });
    let work_body: &IrExpr = retyped.as_ref().unwrap_or(work_body);
    let idx_var = lit.as_ref().map(|(_, iv, _)| *iv);

    let Some((calls0, bases0)) = collect_tco_shape(work_body, fn_name, params) else {
        tco_trace!("bail: collect0");
        return None;
    };
    if !crate::lower::owned_tco_slots() && bases0.iter().any(|b| {
        matches!(&b.kind, IrExprKind::ResultErr { expr } if matches!(&expr.kind, IrExprKind::Var { .. }))
    }) {
        return None;
    }
    let mut carried0 = carried_flags(&calls0, params);
    if let Some((_, _, ci)) = &lit {
        carried0[*ci] = false;
    }
    let Some(append_accs) = detect_append_accs(&calls0, params, &carried0) else {
        tco_trace!("bail: append-accs");
        return None;
    };
    let owned_only: Vec<usize> =
        append_accs.iter().copied().filter(|&i| !is_accumulator_carry(&calls0, params, i)).collect();
    drop(calls0);
    drop(bases0);

    let mut slot_next = max_v + 3;
    let (upfront, params_v, subst_body) =
        build_append_slot_subst(work_body, params, &append_accs, &owned_only, &mut slot_next);
    let work_ref: &IrExpr = subst_body.as_ref().unwrap_or(work_body);
    let params2: &[almide_ir::IrParam] = &params_v;

    let Some((calls, bases)) = collect_tco_shape(work_ref, fn_name, params2) else {
        tco_trace!("bail: collect1");
        return None;
    };
    let mut carried = carried_flags(&calls, params2);
    if let Some((_, _, ci)) = &lit {
        carried[*ci] = false;
    }
    let append_slots: std::collections::BTreeSet<VarId> =
        append_accs.iter().map(|&i| params2[i].var).collect();
    if (0..n)
        .any(|i| carried[i] && is_heap_ty(&params2[i].ty) && !append_slots.contains(&params2[i].var))
    {
        tco_trace!("bail: a heap carry outside an append slot");
        return None;
    }
    if !crate::lower::owned_tco_slots() && !simultaneous_update_safe(&calls, params2, &carried) {
        tco_trace!("bail: simultaneous update");
        return None;
    }
    let base_exprs: Vec<IrExpr> = bases.iter().map(|b| (*b).clone()).collect();
    let ret_ty = body.ty.clone();

    let Some(use_result_acc) = tco_result_acc_mode(work_ref, &base_exprs, &ret_ty) else {
        tco_trace!("bail: result accumulator mode");
        return None;
    };
    let result_slot: Option<(VarId, IrExpr)> = if use_result_acc {
        let Some(empty) = tco_slot_empty(&ret_ty, decls, TCO_SLOT_EMPTY_DEPTH) else {
            tco_trace!("bail: no empty value for the result slot");
            return None;
        };
        let rv = VarId(slot_next);
        slot_next += 1;
        Some((rv, empty))
    } else {
        None
    };
    let result_var: Option<VarId> = result_slot.as_ref().map(|(rv, _)| *rv);

    let mut next_kind = 1i64;
    let mut loop_body = tco_rewrite(
        work_ref,
        TcoShape {
            fn_name, params: params2, carried: &carried, rk,
            idx: idx_var, result: result_var,
        },
        &mut TcoCounters { next_kind: &mut next_kind, next_var: &mut slot_next },
    );
    if owned_tco_slots() {
        snapshot_tco_captures(&mut loop_body, params2, &carried, &mut slot_next);
    }

    let post = if let Some(rv) = result_var {
        tco_ir(IrExprKind::Var { id: rv }, ret_ty.clone())
    } else {
        tco_post_dispatch(&base_exprs, rk, &ret_ty)?
    };

    let mut inits: Vec<IrStmt> = upfront;
    inits.extend(tco_state_inits(idx_var, result_slot, rk, &ret_ty));
    let while_stmt = IrStmt {
        kind: IrStmtKind::Expr {
            expr: tco_ir(
                IrExprKind::While {
                    cond: Box::new(tco_eq_rk(rk, 0)),
                    body: vec![IrStmt { kind: IrStmtKind::Expr { expr: loop_body }, span: None }],
                },
                Ty::Unit,
            ),
        },
        span: None,
    };
    inits.push(while_stmt);
    Some(tco_ir(
        IrExprKind::Block { stmts: inits, expr: Some(Box::new(post)) },
        ret_ty,
    ))
}

fn retype_tail_err_bases(e: &mut IrExpr, ret_ty: &Ty) {
    match &mut e.kind {
        IrExprKind::If { then, else_, .. } => {
            retype_tail_err_bases(then, ret_ty);
            retype_tail_err_bases(else_, ret_ty);
        }
        IrExprKind::Match { arms, .. } => {
            for a in arms {
                retype_tail_err_bases(&mut a.body, ret_ty);
            }
        }
        IrExprKind::Block { expr: Some(tail), .. } => retype_tail_err_bases(tail, ret_ty),
        IrExprKind::ResultErr { .. } => e.ty = ret_ty.clone(),
        _ => {}
    }
}

fn has_tuple_destructure(e: &IrExpr) -> bool {
    use almide_ir::visit::IrVisitor;
    struct C(bool);
    impl IrVisitor for C {
        fn visit_stmt(&mut self, s: &almide_ir::IrStmt) {
            if matches!(&s.kind, almide_ir::IrStmtKind::BindDestructure { .. }) {
                self.0 = true;
            }
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    let mut c = C(false);
    c.visit_expr(e);
    c.0
}

fn collect_tco_shape<'a>(
    body: &'a IrExpr,
    fn_name: &str,
    params: &[almide_ir::IrParam],
) -> Option<(Vec<&'a [IrExpr]>, Vec<&'a IrExpr>)> {
    let mixed_ok = crate::lower::owned_tco_slots() && params.iter().any(|p| is_heap_ty(&p.ty));
    let mut calls: Vec<&[IrExpr]> = Vec::new();
    let mut bases: Vec<&IrExpr> = Vec::new();
    tco_collect(body, fn_name, mixed_ok, &mut calls, &mut bases)?;
    if calls.is_empty() || bases.is_empty() {
        return None;
    }
    if calls.iter().any(|c| c.len() != params.len()) {
        return None;
    }
    if !mixed_ok && bases.iter().any(|b| tco_contains_self(b, fn_name)) {
        return None;
    }
    Some((calls, bases))
}

fn carried_flags(calls: &[&[IrExpr]], params: &[almide_ir::IrParam]) -> Vec<bool> {
    let n = params.len();
    let mut carried = vec![false; n];
    for c in calls {
        for i in 0..n {
            if !matches!(&c[i].kind, IrExprKind::Var { id } if *id == params[i].var) {
                carried[i] = true;
            }
        }
    }
    carried
}

fn concat_has_var_leaf(e: &IrExpr, acc: VarId) -> bool {
    match &e.kind {
        IrExprKind::Var { id } => *id == acc,
        IrExprKind::BinOp {
            op: almide_ir::BinOp::ConcatList | almide_ir::BinOp::ConcatStr,
            left,
            right,
        } => concat_has_var_leaf(left, acc) || concat_has_var_leaf(right, acc),
        _ => false,
    }
}

fn is_self_append(e: &IrExpr, acc: VarId) -> bool {
    matches!(
        &e.kind,
        IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList | almide_ir::BinOp::ConcatStr, .. }
    ) && concat_has_var_leaf(e, acc)
}

fn is_wrapped_growth(e: &IrExpr, acc: VarId) -> bool {
    matches!(&e.kind,
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if crate::purity::is_pure(module.as_str(), func.as_str())
                && args.iter().any(|a|
                    is_self_append(a, acc)
                        || matches!(&a.kind, IrExprKind::Var { id } if *id == acc)))
}

fn is_reset(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::List { elements } if elements.is_empty())
        || matches!(&e.kind, IrExprKind::LitStr { value } if value.is_empty())
}

fn detect_append_accs(
    calls: &[&[IrExpr]],
    params: &[almide_ir::IrParam],
    carried: &[bool],
) -> Option<Vec<usize>> {
    let mut append_accs: Vec<usize> = Vec::new();
    for i in 0..params.len() {
        if carried[i] && is_heap_ty(&params[i].ty) {
            if is_accumulator_carry(calls, params, i) || crate::lower::owned_tco_slots() {
                append_accs.push(i);
            } else {
                return None;
            }
        }
    }
    Some(append_accs)
}

fn is_accumulator_carry(calls: &[&[IrExpr]], params: &[almide_ir::IrParam], i: usize) -> bool {
    calls.iter().all(|c| {
        matches!(&c[i].kind, IrExprKind::Var { id } if *id == params[i].var)
            || is_self_append(&c[i], params[i].var)
            || is_reset(&c[i])
            || is_wrapped_growth(&c[i], params[i].var)
    })
}

fn slot_binds_param(owned_only: bool, ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    match ty {
        Ty::String | Ty::Applied(TC::List, _) => false,
        Ty::Applied(TC::Map | TC::Set, _) => owned_only,
        _ => owned_only || crate::lower::owned_tco_slots(),
    }
}

fn build_append_slot_subst(
    work_body: &IrExpr,
    params: &[almide_ir::IrParam],
    append_accs: &[usize],
    owned_only: &[usize],
    slot_next: &mut u32,
) -> (Vec<IrStmt>, Vec<almide_ir::IrParam>, Option<IrExpr>) {
    let mut upfront: Vec<IrStmt> = Vec::new();
    let mut params_v: Vec<almide_ir::IrParam> = params.to_vec();
    if append_accs.is_empty() {
        return (upfront, params_v, None);
    }
    let mut b = work_body.clone();
    for &ai in append_accs {
        let slot = VarId(*slot_next);
        *slot_next += 1;
        let acc_var = params[ai].var;
        let list_ty = params[ai].ty.clone();
        if slot_binds_param(owned_only.contains(&ai), &list_ty) {
            upfront.push(IrStmt {
                kind: IrStmtKind::Bind {
                    var: slot,
                    mutability: almide_ir::Mutability::Var,
                    ty: list_ty.clone(),
                    value: tco_ir(IrExprKind::Var { id: acc_var }, list_ty.clone()),
                },
                span: None,
            });
            let slot_ref = tco_ir(IrExprKind::Var { id: slot }, list_ty);
            b = almide_ir::substitute_var_in_expr(&b, acc_var, &slot_ref);
            params_v[ai].var = slot;
            continue;
        }
        let (empty, concat_op) = if matches!(list_ty, Ty::String) {
            (tco_ir(IrExprKind::LitStr { value: String::new() }, Ty::String), almide_ir::BinOp::ConcatStr)
        } else {
            (tco_ir(IrExprKind::List { elements: vec![] }, list_ty.clone()), almide_ir::BinOp::ConcatList)
        };
        let copy = tco_ir(
            IrExprKind::BinOp {
                op: concat_op,
                left: Box::new(tco_ir(IrExprKind::Var { id: acc_var }, list_ty.clone())),
                right: Box::new(empty),
            },
            list_ty.clone(),
        );
        upfront.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: slot,
                mutability: almide_ir::Mutability::Var,
                ty: list_ty.clone(),
                value: copy,
            },
            span: None,
        });
        let slot_ref = tco_ir(IrExprKind::Var { id: slot }, list_ty);
        b = almide_ir::substitute_var_in_expr(&b, acc_var, &slot_ref);
        params_v[ai].var = slot;
    }
    (upfront, params_v, Some(b))
}

/// SIMULTANEOUS-UPDATE SAFETY. `tco_rewrite` stages scalar updates in temps and runs the heap
/// accumulator assigns BEFORE committing them, so scalar↔scalar and heap-reads-scalar are correct.
/// A HEAP accumulator arg that reads ANOTHER carried HEAP accumulator (`rows = rows + [cur]` while
/// `cur = []`) is handled by emitting the heap assigns in READ-DEPENDENCY order (reader before the
/// accumulator it reads — `order_heap_accs_by_read_dep` in tco_rewrite), so the reader sees the OLD
/// value. WALL only the residual the topological order CANNOT serialize: a CYCLE (`a = a + b`,
/// `b = b + a` — no order sees both olds; needs owned-temp staging, not in this brick).
///
/// PURE-VAR ALIAS HAZARD: a carried scalar whose new value is exactly ANOTHER carried param
/// (`start = pos`) cannot be staged in a copy temp — `let t = pos` ALIASES pos's local, so the
/// later `start = t` reads pos's ALREADY-updated value (off-by-one). A COMPUTED arg (`pos + 1`)
/// stages a fresh value and is fine. Wall the pure-var-aliasing form (rare; the parser loops use
/// computed indices like `pos + 1`).
fn simultaneous_update_safe(
    calls: &[&[IrExpr]],
    params2: &[almide_ir::IrParam],
    carried: &[bool],
) -> bool {
    let n = params2.len();
    for c in calls {
        let changed_heap: Vec<usize> = (0..n)
            .filter(|&i| {
                carried[i]
                    && is_heap_ty(&params2[i].ty)
                    && !matches!(&c[i].kind, IrExprKind::Var { id } if *id == params2[i].var)
            })
            .collect();
        if order_heap_accs_by_read_dep(&changed_heap, c, params2).is_none() {
            return false;
        }
    }
    let carried_scalars: std::collections::BTreeSet<VarId> = (0..n)
        .filter(|&i| carried[i] && !is_heap_ty(&params2[i].ty))
        .map(|i| params2[i].var)
        .collect();
    for c in calls {
        for i in 0..n {
            if carried[i] {
                if let IrExprKind::Var { id } = &c[i].kind {
                    if *id != params2[i].var && carried_scalars.contains(id) {
                        return false;
                    }
                }
            }
        }
    }
    true
}

fn tco_result_acc_mode(work_ref: &IrExpr, base_exprs: &[IrExpr], ret_ty: &Ty) -> Option<bool> {
    use almide_lang::types::constructor::TypeConstructorId;
    let loop_lets = almide_ir::free_vars::bound_vars(work_ref);
    let base_reads_loop_local = base_exprs.iter().any(|b| {
        almide_ir::free_vars::free_vars(b, &std::collections::HashSet::new())
            .iter()
            .any(|v| loop_lets.contains(v))
    });
    let tuple_with_value = matches!(ret_ty, Ty::Tuple(tys) if tys.iter().any(is_value_ty));
    let non_heap_ok_result = matches!(ret_ty,
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 && !is_heap_ty(&a[0]));
    let option_nested_ok_result = matches!(ret_ty,
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 && matches!(&a[1], Ty::String)
            && matches!(&a[0], Ty::Applied(TypeConstructorId::Option, oa)
                if oa.len() == 1 && is_heap_ty(&oa[0]) && !matches!(&oa[0], Ty::String)));
    if (base_reads_loop_local || tuple_with_value)
        && (non_heap_ok_result || option_nested_ok_result)
        && !crate::lower::owned_tco_slots()
    {
        return None;
    }
    Some(base_reads_loop_local || tuple_with_value)
}

fn tco_eq_rk(rk: VarId, k: i64) -> IrExpr {
    tco_ir(
        IrExprKind::BinOp {
            op: almide_ir::BinOp::Eq,
            left: Box::new(tco_ir(IrExprKind::Var { id: rk }, Ty::Int)),
            right: Box::new(tco_ir(IrExprKind::LitInt { value: k }, Ty::Int)),
        },
        Ty::Bool,
    )
}

include!("mod_p5_b_post.rs");
