fn desugar_nested_branch_arms(
    body: &IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    match &body.kind {
        IrExprKind::If { .. } => desugar_nested_branch_if_arm(body, next_var, layouts),
        IrExprKind::Match { .. } => desugar_nested_branch_match_arm(body, next_var, layouts),
        IrExprKind::Block { .. } => {
            desugar_nested_branch_block_arm(body, next_var, layouts)
        }
        IrExprKind::Call { target, .. }
            if !matches!(target,
                CallTarget::Module { module, func, .. }
                    if module.as_str() == "list" && func.as_str() == "fold") =>
        {
            desugar_nested_branch_call_arm(body)
        }
        IrExprKind::BinOp { .. } => desugar_nested_branch_binop_arm(body, next_var, layouts),
        _ => None,
    }
}

fn desugar_nested_branch_if_arm(
    body: &IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let IrExprKind::If { cond, then, else_ } = &body.kind else { return None };
    let nt = desugar_heap_branches_inner(then, next_var, layouts);
    let ne = desugar_heap_branches_inner(else_, next_var, layouts);
    if nt.is_none() && ne.is_none() {
        return None;
    }
    Some(IrExpr {
        kind: IrExprKind::If {
            cond: cond.clone(),
            then: Box::new(nt.unwrap_or_else(|| (**then).clone())),
            else_: Box::new(ne.unwrap_or_else(|| (**else_).clone())),
        },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

fn desugar_nested_branch_match_arm(
    body: &IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let IrExprKind::Match { subject, arms } = &body.kind else { return None };
    let new_subject = if expr_has_unwrap(subject)
        && matches!(subject.kind, IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. }) {
        desugar_heap_branches_inner(subject, next_var, layouts)
    } else { None };
    let mut changed = new_subject.is_some();
    let new_arms: Vec<almide_ir::IrMatchArm> = arms
        .iter()
        .map(|a| match desugar_heap_branches_inner(&a.body, next_var, layouts) {
            Some(nb) => {
                changed = true;
                almide_ir::IrMatchArm {
                    pattern: a.pattern.clone(),
                    guard: a.guard.clone(),
                    body: nb,
                }
            }
            None => a.clone(),
        })
        .collect();
    if !changed {
        return None;
    }
    Some(IrExpr {
        kind: IrExprKind::Match { subject: new_subject.map(Box::new).unwrap_or_else(|| subject.clone()), arms: new_arms },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

include!("desugar_branch_block.rs");

fn desugar_nested_branch_call_arm(body: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Call { target, args, type_args } = &body.kind else { return None };
    let mut changed = false;
    let new_args: Vec<IrExpr> = args
        .iter()
        .map(|a| match &a.kind {
            IrExprKind::Lambda { params, body: lam_body, lambda_id } => {
                match desugar_lambda_let_branches(lam_body) {
                    Some(nb) => {
                        changed = true;
                        IrExpr {
                            kind: IrExprKind::Lambda {
                                params: params.clone(),
                                body: Box::new(nb),
                                lambda_id: *lambda_id,
                            },
                            ty: a.ty.clone(),
                            span: a.span.clone(),
                            def_id: a.def_id,
                        }
                    }
                    None => a.clone(),
                }
            }
            _ => a.clone(),
        })
        .collect();
    if !changed {
        return None;
    }
    Some(IrExpr {
        kind: IrExprKind::Call {
            target: target.clone(),
            args: new_args,
            type_args: type_args.clone(),
        },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

fn desugar_nested_branch_binop_arm(
    body: &IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let IrExprKind::BinOp { op, left, right } = &body.kind else { return None };
    let nl = desugar_nested_branch_arms(left, next_var, layouts);
    let nr = desugar_nested_branch_arms(right, next_var, layouts);
    if nl.is_none() && nr.is_none() {
        return None;
    }
    Some(IrExpr {
        kind: IrExprKind::BinOp {
            op: *op,
            left: Box::new(nl.unwrap_or_else(|| (**left).clone())),
            right: Box::new(nr.unwrap_or_else(|| (**right).clone())),
        },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

fn desugar_lambda_let_branches(body: &IrExpr) -> Option<IrExpr> {
    let mut cur: Option<IrExpr> = None;
    loop {
        let src = cur.as_ref().unwrap_or(body);
        if let Some(r) = desugar_let_bound_heap_branch(src) {
            cur = Some(r);
            continue;
        }
        if let Some(r) = desugar_inline_single_use_match_subject(src) {
            cur = Some(r);
            continue;
        }
        break;
    }
    let src_owned = cur;
    let src = src_owned.as_ref().unwrap_or(body);
    let recursed = match &src.kind {
        IrExprKind::Block { expr: Some(_), .. } => recurse_lambda_branches_block(src),
        IrExprKind::If { .. } => recurse_lambda_branches_if(src),
        IrExprKind::Match { .. } => recurse_lambda_branches_match(src),
        IrExprKind::Call { target, .. }
            if !matches!(target,
                CallTarget::Module { module, func, .. }
                    if module.as_str() == "list" && func.as_str() == "fold") =>
        {
            recurse_lambda_branches_hof_args(src)
        }
        _ => None,
    };
    match (src_owned, recursed) {
        (_, Some(r)) => Some(r),
        (Some(s), None) => Some(s),
        (None, None) => None,
    }
}

fn recurse_lambda_branches_block(src: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: Some(tail) } = &src.kind else {
        unreachable!("caller matched a tailed block")
    };
    let mut changed = false;
    let new_stmts: Vec<IrStmt> = stmts
        .iter()
        .map(|s| match &s.kind {
            IrStmtKind::Bind { var, mutability, ty, value } => {
                match desugar_lambda_let_branches(value) {
                    Some(nv) => {
                        changed = true;
                        IrStmt {
                            kind: IrStmtKind::Bind {
                                var: *var,
                                mutability: *mutability,
                                ty: ty.clone(),
                                value: nv,
                            },
                            span: s.span.clone(),
                        }
                    }
                    None => s.clone(),
                }
            }
            _ => s.clone(),
        })
        .collect();
    let nt = desugar_lambda_let_branches(tail);
    if nt.is_some() {
        changed = true;
    }
    if changed {
        Some(IrExpr {
            kind: IrExprKind::Block {
                stmts: new_stmts,
                expr: Some(Box::new(nt.unwrap_or_else(|| (**tail).clone()))),
            },
            ty: src.ty.clone(),
            span: src.span.clone(),
            def_id: src.def_id,
        })
    } else {
        None
    }
}

fn recurse_lambda_branches_if(src: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::If { cond, then, else_ } = &src.kind else {
        unreachable!("caller matched an if")
    };
    let nt = desugar_lambda_let_branches(then);
    let ne = desugar_lambda_let_branches(else_);
    if nt.is_none() && ne.is_none() {
        None
    } else {
        Some(IrExpr {
            kind: IrExprKind::If {
                cond: cond.clone(),
                then: Box::new(nt.unwrap_or_else(|| (**then).clone())),
                else_: Box::new(ne.unwrap_or_else(|| (**else_).clone())),
            },
            ty: src.ty.clone(),
            span: src.span.clone(),
            def_id: src.def_id,
        })
    }
}

fn recurse_lambda_branches_match(src: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Match { subject, arms } = &src.kind else {
        unreachable!("caller matched a match")
    };
    let mut changed = false;
    let new_arms: Vec<almide_ir::IrMatchArm> = arms
        .iter()
        .map(|a| match desugar_lambda_let_branches(&a.body) {
            Some(nb) => {
                changed = true;
                almide_ir::IrMatchArm {
                    pattern: a.pattern.clone(),
                    guard: a.guard.clone(),
                    body: nb,
                }
            }
            None => a.clone(),
        })
        .collect();
    if changed {
        Some(IrExpr {
            kind: IrExprKind::Match { subject: subject.clone(), arms: new_arms },
            ty: src.ty.clone(),
            span: src.span.clone(),
            def_id: src.def_id,
        })
    } else {
        None
    }
}

fn recurse_lambda_branches_hof_args(src: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Call { target, args, type_args } = &src.kind else {
        unreachable!("caller matched a call")
    };
    let mut changed = false;
    let new_args: Vec<IrExpr> = args
        .iter()
        .map(|a| match &a.kind {
            IrExprKind::Lambda { params, body: lam_body, lambda_id } => {
                match desugar_lambda_let_branches(lam_body) {
                    Some(nb) => {
                        changed = true;
                        IrExpr {
                            kind: IrExprKind::Lambda {
                                params: params.clone(),
                                body: Box::new(nb),
                                lambda_id: *lambda_id,
                            },
                            ty: a.ty.clone(),
                            span: a.span.clone(),
                            def_id: a.def_id,
                        }
                    }
                    None => a.clone(),
                }
            }
            _ => a.clone(),
        })
        .collect();
    if changed {
        Some(IrExpr {
            kind: IrExprKind::Call {
                target: target.clone(),
                args: new_args,
                type_args: type_args.clone(),
            },
            ty: src.ty.clone(),
            span: src.span.clone(),
            def_id: src.def_id,
        })
    } else {
        None
    }
}

pub(crate) fn desugar_let_bound_heap_branch(body: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    fn arm_has_error_op(e: &IrExpr) -> bool {
        fn direct(e: &IrExpr) -> bool {
            match &e.kind {
                IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } => true,
                IrExprKind::Block { expr: Some(t), .. } => direct(t),
                _ => false,
            }
        }
        match &e.kind {
            IrExprKind::If { then, else_, .. } => direct(then) || direct(else_),
            IrExprKind::Match { arms, .. } => arms.iter().any(|a| direct(&a.body)),
            _ => false,
        }
    }
    let (i, bind_var, bind_ty, branch) = stmts.iter().enumerate().find_map(|(i, s)| match &s.kind {
        IrStmtKind::Bind { var, ty, value, .. }
            if (is_heap_ty(ty) || arm_has_error_op(value))
                && matches!(&value.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })
                && !is_first_ok_chain(value)
                && !(crate::lower::owned_tco_slots() && crate::native_propagation::joins_owned_carrier(value)) =>
        {
            Some((i, *var, ty.clone(), value))
        }
        _ => None,
    })?;
    let rest_branch_binds = stmts[i + 1..]
        .iter()
        .filter(|s| {
            matches!(
                &s.kind,
                IrStmtKind::Bind { ty, value, .. }
                    if is_heap_ty(ty)
                        && matches!(&value.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })
                        && !is_first_ok_chain(value)
            )
        })
        .count();
    if rest_branch_binds > 3 {
        return None;
    }
    let result_ty = &body.ty;
    let rest_stmts: Vec<IrStmt> = stmts[i + 1..].to_vec();
    let rest_tail: Option<Box<IrExpr>> = tail.clone();
    let rewritten_branch = match &branch.kind {
        IrExprKind::If { .. } => LowerCtx::wrap_branch_arms(
            branch, bind_var, &bind_ty, &rest_stmts, &rest_tail, result_ty,
        ),
        IrExprKind::Match { subject, arms } => {
            match LowerCtx::default().desugar_match_to_if(subject, arms, &branch.ty) {
                Some(if_branch) => LowerCtx::wrap_branch_arms(
                    &if_branch, bind_var, &bind_ty, &rest_stmts, &rest_tail, result_ty,
                ),
                None => LowerCtx::wrap_match_arms(
                    subject, arms, bind_var, &bind_ty,
                    crate::lower::control::MatchRest { stmts: &rest_stmts, tail: &rest_tail },
                    result_ty,
                ),
            }
        }
        _ => return None,
    };
    let prefix: Vec<IrStmt> = stmts[..i].to_vec();
    Some(IrExpr {
        kind: IrExprKind::Block { stmts: prefix, expr: Some(Box::new(rewritten_branch)) },
        ty: result_ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}


/// A UNIT statement-`if` whose arm(s) CONDITIONALLY REASSIGN one heap var declared earlier in
/// the SAME block (`var r = err(..); if c then { r = ok(42) } else { () }; …r…` — the lp5
/// shape) is SSA-IFIED into a fresh LET-bound value-`if`
/// (`let r' = if c then ok(42) else r; …r'…`): each assigning arm's assign becomes the arm's
/// TAIL value, a non-assigning arm keeps its statements and yields the old `r`, and every
/// LATER reference to `r` substitutes to `r'`. The let-bound heap `if` then flows through the
/// EXISTING tail-duplication + heap-result-`if` machinery (per-arm construction + release
/// parity — the `pick` Var-arm `Dup` precedent), so the conditional value merges BY VALUE
/// instead of by slot mutation — mod_p3's in-frame heap-assign elision (which silently
/// DROPPED the reassignment: probe `pick(true)` printed v0 `ok:42` vs v1 `err:normal`, the
/// B127-recorded lp5 LIVE WRONG-VALUE bug) is never reached for this shape. Guards: exactly
/// ONE heap var assigned across the two arms; at most one assign per arm, only as the arm's
/// LAST statement (deep-scanned: no nested assigns to it anywhere in either arm); `r` bound
/// EARLIER IN THIS BLOCK (an outer-block `r` would leave un-substituted references outside
/// this block's remainder); no LATER assign to `r` after the `if`. Anything else keeps its
/// existing path (the honest wall / the loop machinery). Count-invariant: the assign's value
/// moves to tail position, the substituted reads stay reads — no call added or removed — and
/// the pass runs inside the SHARED `desugar_heap_branches` fixpoint, so `mir == ir` holds.
pub fn desugar_unit_if_heap_reassign(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    use almide_ir::{substitute_var_in_expr, substitute_var_in_stmt, Mutability};
    fn assigns_to(e: &IrExpr, var: VarId) -> bool {
        use almide_ir::visit::IrVisitor;
        struct S {
            var: VarId,
            found: bool,
        }
        impl IrVisitor for S {
            fn visit_stmt(&mut self, s: &IrStmt) {
                if matches!(&s.kind, IrStmtKind::Assign { var, .. } | IrStmtKind::FieldAssign { target: var, .. } | IrStmtKind::IndexAssign { target: var, .. } | IrStmtKind::MapInsert { target: var, .. } if *var == self.var) {
                    self.found = true;
                }
                almide_ir::visit::walk_stmt(self, s);
            }
        }
        let mut s = S { var, found: false };
        s.visit_expr(e);
        s.found
    }
    fn captured_by_closure(stmts: &[IrStmt], tail: &Option<Box<IrExpr>>, var: VarId) -> bool {
        use almide_ir::visit::IrVisitor;
        struct S {
            var: VarId,
            found: bool,
        }
        impl IrVisitor for S {
            fn visit_expr(&mut self, e: &IrExpr) {
                if let IrExprKind::Lambda { params, body, .. } = &e.kind {
                    let bound = params.iter().map(|(v, _)| *v).collect();
                    self.found |= almide_ir::free_vars::free_vars(body, &bound).contains(&self.var);
                }
                almide_ir::visit::walk_expr(self, e);
            }
        }
        let mut s = S { var, found: false };
        stmts.iter().for_each(|stmt| s.visit_stmt(stmt));
        if let Some(tail) = tail {
            s.visit_expr(tail);
        }
        s.found
    }
    fn heap_assigned_vars(e: &IrExpr, out: &mut std::collections::HashSet<VarId>) {
        use almide_ir::visit::IrVisitor;
        struct S<'a>(&'a mut std::collections::HashSet<VarId>);
        impl IrVisitor for S<'_> {
            fn visit_stmt(&mut self, s: &IrStmt) {
                if let IrStmtKind::Assign { var, value } = &s.kind {
                    if is_heap_ty(&value.ty) {
                        self.0.insert(*var);
                    }
                }
                almide_ir::visit::walk_stmt(self, s);
            }
        }
        S(out).visit_expr(e);
    }
    fn is_unit_tail(t: &Option<Box<IrExpr>>) -> bool {
        match t.as_deref() {
            None => true,
            Some(e) => matches!(&e.kind, IrExprKind::Unit),
        }
    }
    fn any_pre_stmt_assigns(pre: &[IrStmt], r: VarId) -> bool {
        pre.iter().any(|s| {
            let probe = IrExpr {
                kind: IrExprKind::Block { stmts: vec![s.clone()], expr: Option::None },
                ty: Ty::Unit,
                span: Option::None,
                def_id: Option::None,
            };
            assigns_to(&probe, r)
        })
    }
    fn arm_split(arm: &IrExpr, r: VarId) -> Option<Option<(Vec<IrStmt>, IrExpr)>> {
        let deep_assigns = {
            let mut set = std::collections::HashSet::new();
            heap_assigned_vars(arm, &mut set);
            set.contains(&r)
        };
        if !deep_assigns {
            return Some(None);
        }
        let IrExprKind::Block { stmts, expr } = &arm.kind else { return None };
        if !is_unit_tail(expr) {
            return None;
        }
        let Some((last, pre)) = stmts.split_last() else { return None };
        let IrStmtKind::Assign { var, value } = &last.kind else { return None };
        if *var != r {
            return None;
        }
        if any_pre_stmt_assigns(pre, r) {
            return None;
        }
        Some(Some((pre.to_vec(), value.clone())))
    }
    fn qualifying_reassign_target(
        stmts: &[IrStmt],
        tail: &Option<Box<IrExpr>>,
        i: usize,
        cond: &IrExpr,
        then: &IrExpr,
        else_: &IrExpr,
    ) -> Option<(VarId, Ty)> {
        let mut assigned = std::collections::HashSet::new();
        heap_assigned_vars(then, &mut assigned);
        heap_assigned_vars(else_, &mut assigned);
        if assigned.len() != 1 {
            return None;
        }
        let r = *assigned.iter().next().expect("assigned.len() == 1, checked immediately above");
        let rty = stmts[..i].iter().find_map(|b| match &b.kind {
            IrStmtKind::Bind { var, ty, .. } if *var == r => Some(ty.clone()),
            _ => Option::None,
        })?;
        if !is_heap_ty(&rty) {
            return None;
        }
        if captured_by_closure(stmts, tail, r) {
            return None;
        }
        if assigns_to(cond, r) {
            return None;
        }
        let later = IrExpr {
            kind: IrExprKind::Block { stmts: stmts[i + 1..].to_vec(), expr: tail.clone() },
            ty: Ty::Unit,
            span: Option::None,
            def_id: Option::None,
        };
        if assigns_to(&later, r) {
            return None;
        }
        Some((r, rty))
    }
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    for (i, s) in stmts.iter().enumerate() {
        let IrStmtKind::Expr { expr: ife } = &s.kind else { continue };
        let IrExprKind::If { cond, then, else_ } = &ife.kind else { continue };
        let Some((r, rty)) = qualifying_reassign_target(stmts, tail, i, cond, then, else_)
        else {
            continue;
        };
        let (Some(then_split), Some(else_split)) = (arm_split(then, r), arm_split(else_, r))
        else {
            continue;
        };
        let rprime = VarId(*next_var);
        *next_var += 1;
        let old_r = IrExpr {
            kind: IrExprKind::Var { id: r },
            ty: rty.clone(),
            span: ife.span.clone(),
            def_id: Option::None,
        };
        let mk_arm = |split: Option<(Vec<IrStmt>, IrExpr)>, orig: &IrExpr| -> IrExpr {
            match split {
                Some((pre, val)) => IrExpr {
                    kind: IrExprKind::Block { stmts: pre, expr: Some(Box::new(val)) },
                    ty: rty.clone(),
                    span: orig.span.clone(),
                    def_id: Option::None,
                },
                Option::None => {
                    let kept = match &orig.kind {
                        IrExprKind::Block { stmts, .. } => stmts.clone(),
                        IrExprKind::Unit => vec![],
                        _ => vec![IrStmt {
                            kind: IrStmtKind::Expr { expr: orig.clone() },
                            span: orig.span.clone(),
                        }],
                    };
                    IrExpr {
                        kind: IrExprKind::Block {
                            stmts: kept,
                            expr: Some(Box::new(old_r.clone())),
                        },
                        ty: rty.clone(),
                        span: orig.span.clone(),
                        def_id: Option::None,
                    }
                }
            }
        };
        let new_if = IrExpr {
            kind: IrExprKind::If {
                cond: cond.clone(),
                then: Box::new(mk_arm(then_split, then)),
                else_: Box::new(mk_arm(else_split, else_)),
            },
            ty: rty.clone(),
            span: ife.span.clone(),
            def_id: Option::None,
        };
        let bind = IrStmt {
            kind: IrStmtKind::Bind {
                var: rprime,
                mutability: Mutability::Let,
                ty: rty.clone(),
                value: new_if,
            },
            span: s.span.clone(),
        };
        let rp_ref = IrExpr {
            kind: IrExprKind::Var { id: rprime },
            ty: rty,
            span: Option::None,
            def_id: Option::None,
        };
        let mut out = stmts[..i].to_vec();
        out.push(bind);
        for later_s in &stmts[i + 1..] {
            out.push(substitute_var_in_stmt(later_s, r, &rp_ref));
        }
        let new_tail =
            tail.as_deref().map(|t| Box::new(substitute_var_in_expr(t, r, &rp_ref)));
        return Some(IrExpr {
            kind: IrExprKind::Block { stmts: out, expr: new_tail },
            ty: body.ty.clone(),
            span: body.span.clone(),
            def_id: body.def_id,
        });
    }
    None
}
