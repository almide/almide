fn stmt_guard_value_exit(s: &IrStmt, ret_ty: &Ty) -> bool {
    match &s.kind {
        IrStmtKind::Guard { else_, .. } => else_.ty == *ret_ty,
        IrStmtKind::Expr { expr } | IrStmtKind::Bind { value: expr, .. } => {
            expr_has_value_exit(expr, Some((VarId(u32::MAX), VarId(u32::MAX), ret_ty)))
        }
        _ => false,
    }
}

fn unwrap_bearing_loop_stmt(s: &IrStmt) -> bool {
    let IrStmtKind::Expr { expr } = &s.kind else { return false };
    let (IrExprKind::ForIn { body: lbody, .. } | IrExprKind::While { body: lbody, .. }) = &expr.kind
    else {
        return false;
    };
    lbody.iter().any(stmt_has_unwrap)
}

fn alloc_value_exit_pair(has_vx: bool, next_var: &mut u32) -> (Option<VarId>, Option<VarId>) {
    if !has_vx {
        return (None, None);
    }
    let pair = (Some(VarId(*next_var)), Some(VarId(*next_var + 1)));
    *next_var += 2;
    pair
}

fn bool_prod(a: IrExpr, b: IrExpr) -> IrExpr {
    loop_uw_node(
        IrExprKind::BinOp { op: almide_ir::BinOp::MulInt, left: Box::new(a), right: Box::new(b) },
        Ty::Bool,
    )
}

fn not_exited_cond(ef: VarId, vf: Option<VarId>) -> IrExpr {
    let not_flag = |v: VarId| {
        loop_uw_node(
            IrExprKind::UnOp {
                op: almide_ir::UnOp::Not,
                operand: Box::new(loop_uw_node(IrExprKind::Var { id: v }, Ty::Bool)),
            },
            Ty::Bool,
        )
    };
    let base = not_flag(ef);
    match vf {
        None => base,
        Some(f) => bool_prod(base, not_flag(f)),
    }
}

#[allow(clippy::too_many_arguments)]
fn loop_exit_slot_binds(
    before: &[IrStmt],
    ef: VarId,
    ev: VarId,
    empty_err: IrExpr,
    err_ty: &Ty,
    value_exit: (Option<VarId>, Option<VarId>),
    ok_scalar_ty: &Ty,
) -> Vec<IrStmt> {
    let var_bind = |var: VarId, ty: Ty, value: IrExpr| IrStmt {
        kind: IrStmtKind::Bind { var, mutability: almide_ir::Mutability::Var, ty, value },
        span: None,
    };
    let lit_false = || loop_uw_node(IrExprKind::LitBool { value: false }, Ty::Bool);
    let mut out: Vec<IrStmt> = before.to_vec();
    out.push(var_bind(ef, Ty::Bool, lit_false()));
    out.push(var_bind(ev, err_ty.clone(), empty_err));
    if let (Some(f), Some(r)) = value_exit {
        out.push(var_bind(f, Ty::Bool, lit_false()));
        let zero = loop_uw_node(IrExprKind::LitInt { value: 0 }, ok_scalar_ty.clone());
        out.push(var_bind(r, ok_scalar_ty.clone(), zero));
    }
    out
}

fn rebuild_guarded_loop(
    for_parts: Option<(&VarId, &Option<Vec<VarId>>, &Box<IrExpr>)>,
    while_parts: Option<&Box<IrExpr>>,
    rewritten: IrExpr,
    not_exited: IrExpr,
) -> IrExpr {
    if let Some((var, var_tuple, iterable)) = for_parts {
        let guard_if = loop_uw_node(
            IrExprKind::If {
                cond: Box::new(not_exited),
                then: Box::new(rewritten),
                else_: Box::new(loop_uw_node(IrExprKind::Unit, Ty::Unit)),
            },
            Ty::Unit,
        );
        loop_uw_node(
            IrExprKind::ForIn {
                var: *var,
                var_tuple: var_tuple.clone(),
                iterable: iterable.clone(),
                body: vec![IrStmt { kind: IrStmtKind::Expr { expr: guard_if }, span: None }],
            },
            Ty::Unit,
        )
    } else {
        let cond = while_parts.expect("for/while dichotomy");
        let new_cond = bool_prod(not_exited.clone(), (**cond).clone());
        loop_uw_node(
            IrExprKind::While {
                cond: Box::new(new_cond),
                body: vec![IrStmt { kind: IrStmtKind::Expr { expr: rewritten }, span: None }],
            },
            Ty::Unit,
        )
    }
}

pub fn desugar_loop_unwrap(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    use almide_lang::types::constructor::TypeConstructorId;
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    let (ok_scalar_ty, err_ty) = match &body.ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 && matches!(a[1], Ty::String) => {
            (a[0].clone(), a[1].clone())
        }
        _ => return None,
    };
    let empty_err = tco_empty_for(&err_ty)?;
    let body_has_value_exit = |lbody: &[IrStmt]| -> bool {
        lbody.iter().any(|s| stmt_guard_value_exit(s, &body.ty))
    };
    let loop_idx = stmts.iter().position(unwrap_bearing_loop_stmt)?;
    let IrStmtKind::Expr { expr: loop_expr } = &stmts[loop_idx].kind else {
        return None;
    };
    let (for_parts, while_parts, lbody) = match &loop_expr.kind {
        IrExprKind::ForIn { var, var_tuple, iterable, body: lbody } => {
            (Some((var, var_tuple, iterable)), None, lbody)
        }
        IrExprKind::While { cond, body: lbody } => (None, Some(cond), lbody),
        _ => return None,
    };
    let has_vx = body_has_value_exit(lbody);
    if has_vx {
        let tail_foldable = stmts[loop_idx + 1..].is_empty()
            && tail.as_deref().is_some_and(|t| !crate::lower::expr_contains_call(t))
            && !is_heap_ty(&ok_scalar_ty);
        if !tail_foldable {
            return None;
        }
    }
    let ef = VarId(*next_var);
    let ev = VarId(*next_var + 1);
    *next_var += 2;
    let (vf, vres) = alloc_value_exit_pair(has_vx, next_var);
    let body_block =
        loop_uw_node(IrExprKind::Block { stmts: lbody.clone(), expr: None }, Ty::Unit);
    let vx = match (vf, vres) {
        (Some(f), Some(r)) => Some((f, r, &body.ty)),
        _ => None,
    };
    let rewritten =
        loop_uw_rewrite(&body_block, UwEnv { ef, ev, err_ty: &err_ty, vx }, next_var)?;
    let not_exited = not_exited_cond(ef, vf);
    let new_loop = rebuild_guarded_loop(for_parts, while_parts, rewritten, not_exited);
    let mut new_stmts = loop_exit_slot_binds(&stmts[..loop_idx], ef, ev, empty_err, &err_ty, (vf, vres), &ok_scalar_ty);
    new_stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: new_loop }, span: None });
    let post = if let (Some(f), Some(r)) = (vf, vres) {
        let r1 = VarId(*next_var);
        *next_var += 1;
        new_stmts.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: r1,
                mutability: almide_ir::Mutability::Var,
                ty: body.ty.clone(),
                value: (**tail.as_ref().expect("tail_foldable gate")).clone(),
            },
            span: None,
        });
        let assign_ok = IrStmt {
            kind: IrStmtKind::Assign {
                var: r1,
                value: loop_uw_node(
                    IrExprKind::ResultOk {
                        expr: Box::new(loop_uw_node(
                            IrExprKind::Var { id: r },
                            ok_scalar_ty.clone(),
                        )),
                    },
                    body.ty.clone(),
                ),
            },
            span: None,
        };
        new_stmts.push(IrStmt {
            kind: IrStmtKind::Expr {
                expr: loop_uw_node(
                    IrExprKind::If {
                        cond: Box::new(loop_uw_node(IrExprKind::Var { id: f }, Ty::Bool)),
                        then: Box::new(loop_uw_node(
                            IrExprKind::Block { stmts: vec![assign_ok], expr: None },
                            Ty::Unit,
                        )),
                        else_: Box::new(loop_uw_node(IrExprKind::Unit, Ty::Unit)),
                    },
                    Ty::Unit,
                ),
            },
            span: None,
        });
        loop_uw_node(IrExprKind::Var { id: r1 }, body.ty.clone())
    } else {
        loop_uw_node(
            IrExprKind::Block { stmts: stmts[loop_idx + 1..].to_vec(), expr: tail.clone() },
            body.ty.clone(),
        )
    };
    let err_payload = if has_vx {
        loop_uw_node(
            IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                left: Box::new(loop_uw_node(IrExprKind::Var { id: ev }, err_ty.clone())),
                right: Box::new(loop_uw_node(
                    IrExprKind::LitStr { value: String::new() },
                    Ty::String,
                )),
            },
            err_ty.clone(),
        )
    } else {
        loop_uw_node(IrExprKind::Var { id: ev }, err_ty.clone())
    };
    let err_result = loop_uw_node(
        IrExprKind::ResultErr { expr: Box::new(err_payload) },
        body.ty.clone(),
    );
    let new_tail = loop_uw_node(
        IrExprKind::If {
            cond: Box::new(loop_uw_node(IrExprKind::Var { id: ef }, Ty::Bool)),
            then: Box::new(err_result),
            else_: Box::new(post),
        },
        body.ty.clone(),
    );
    Some(loop_uw_node(
        IrExprKind::Block { stmts: new_stmts, expr: Some(Box::new(new_tail)) },
        body.ty.clone(),
    ))
}


/// BREAK elimination — rewrite the FIRST `for`/`while` loop whose body carries a `break` into
/// the flag form: `var __bk = false` before the loop; each `break` (admitted ONLY as a WHOLE
/// `if` arm ON THE BODY'S TRAILING STATEMENT SPINE — the shape `guard c else break` desugars
/// to, with the iteration's remainder nested in the opposite arm, so nothing in the same
/// iteration follows the flag-set) becomes `{ __bk = true }`; a ForIn guards its body on
/// `not __bk` (finite iterable — the remaining no-op iterations terminate, the
/// `desugar_loop_unwrap` precedent), a While injects `not __bk and cond` (the body holds the
/// induction update, so a body-guard alone would spin).
/// The trailing-spine requirement is CHECKED, not assumed (#1277 measurement): the flag-set
/// only defers the exit to the next loop-head test, so for a NON-trailing break
/// (`if c then break` with statements after it) the rewrite ran the rest of the break
/// iteration — v1 native+wasm printed a deferred-break value where v0/interp break
/// immediately (probe `for k in 0..<10 { if k > 3 then break\n last = k }` → v1 `4`, v0 `3`).
/// A `break`/`continue` anywhere else declines — the shape routes to the scalar-loop
/// machinery's immediate `LoopBreakUnless`, or keeps its honest wall. Count-invariant
/// (flag literals only), so the shared-desugar caps accounting holds.
pub fn desugar_loop_break(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    fn scan_forbid(e: &IrExpr, bad: &mut bool) {
        use almide_ir::visit::{walk_expr, IrVisitor};
        struct F<'a> {
            bad: &'a mut bool,
        }
        impl IrVisitor for F<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                match &e.kind {
                    IrExprKind::Break | IrExprKind::Continue => *self.bad = true,
                    IrExprKind::ForIn { .. } | IrExprKind::While { .. } => {}
                    _ => walk_expr(self, e),
                }
            }
        }
        F { bad }.visit_expr(e);
    }
    fn scan_forbid_stmts(stmts: &[IrStmt], bad: &mut bool) {
        let blk = loop_uw_node(IrExprKind::Block { stmts: stmts.to_vec(), expr: None }, Ty::Unit);
        scan_forbid(&blk, bad);
    }
    fn scan_trailing(e: &IrExpr, any: &mut bool, bad: &mut bool) {
        match &e.kind {
            IrExprKind::If { cond, then, else_ } => {
                scan_forbid(cond, bad);
                for arm in [then, else_] {
                    if matches!(&arm.kind, IrExprKind::Break) {
                        *any = true;
                    } else {
                        scan_trailing(arm, any, bad);
                    }
                }
            }
            IrExprKind::Block { stmts, expr } => match expr.as_deref() {
                Some(t) => {
                    scan_forbid_stmts(stmts, bad);
                    scan_trailing(t, any, bad);
                }
                None => scan_trailing_stmts(stmts, any, bad),
            },
            IrExprKind::ForIn { .. } | IrExprKind::While { .. } => {}
            IrExprKind::Break | IrExprKind::Continue => *bad = true,
            _ => scan_forbid(e, bad),
        }
    }
    fn scan_trailing_stmts(stmts: &[IrStmt], any: &mut bool, bad: &mut bool) {
        let Some((last, init)) = stmts.split_last() else { return };
        scan_forbid_stmts(init, bad);
        match &last.kind {
            IrStmtKind::Expr { expr } => scan_trailing(expr, any, bad),
            _ => scan_forbid_stmts(std::slice::from_ref(last), bad),
        }
    }
    let has_admissible_break = |lbody: &[IrStmt]| -> Option<bool> {
        let (mut any, mut bad) = (false, false);
        scan_trailing_stmts(lbody, &mut any, &mut bad);
        if bad {
            return None;
        }
        Some(any)
    };
    let mut loop_idx = None;
    for (i, s) in stmts.iter().enumerate() {
        if let IrStmtKind::Expr { expr } = &s.kind {
            if let IrExprKind::ForIn { body: lbody, .. } | IrExprKind::While { body: lbody, .. } =
                &expr.kind
            {
                match has_admissible_break(lbody) {
                    Some(true) => {
                        loop_idx = Some(i);
                        break;
                    }
                    Some(false) => continue,
                    Option::None => return None,
                }
            }
        }
    }
    let loop_idx = loop_idx?;
    let IrStmtKind::Expr { expr: loop_expr } = &stmts[loop_idx].kind else { return None };
    let bk = VarId(*next_var);
    *next_var += 1;
    fn rewrite_breaks(e: &IrExpr, bk: VarId) -> IrExpr {
        let mut out = e.clone();
        out = out.map_children(&mut |c| match &c.kind {
            IrExprKind::ForIn { .. } | IrExprKind::While { .. } => c,
            _ => rewrite_breaks(&c, bk),
        });
        if let IrExprKind::If { cond, then, else_ } = &out.kind {
            let fix = |arm: &IrExpr| -> IrExpr {
                if matches!(&arm.kind, IrExprKind::Break) {
                    loop_uw_node(
                        IrExprKind::Block {
                            stmts: vec![IrStmt {
                                kind: IrStmtKind::Assign {
                                    var: bk,
                                    value: loop_uw_node(
                                        IrExprKind::LitBool { value: true },
                                        Ty::Bool,
                                    ),
                                },
                                span: None,
                            }],
                            expr: None,
                        },
                        Ty::Unit,
                    )
                } else {
                    arm.clone()
                }
            };
            return loop_uw_node(
                IrExprKind::If {
                    cond: cond.clone(),
                    then: Box::new(fix(then)),
                    else_: Box::new(fix(else_)),
                },
                out.ty.clone(),
            );
        }
        out
    }
    let not_bk = loop_uw_node(
        IrExprKind::UnOp {
            op: almide_ir::UnOp::Not,
            operand: Box::new(loop_uw_node(IrExprKind::Var { id: bk }, Ty::Bool)),
        },
        Ty::Bool,
    );
    let new_loop = match &loop_expr.kind {
        IrExprKind::ForIn { var, var_tuple, iterable, body: lbody } => {
            let blk = loop_uw_node(
                IrExprKind::Block { stmts: lbody.clone(), expr: None },
                Ty::Unit,
            );
            let rewritten = rewrite_breaks(&blk, bk);
            let guard_if = loop_uw_node(
                IrExprKind::If {
                    cond: Box::new(not_bk),
                    then: Box::new(rewritten),
                    else_: Box::new(loop_uw_node(IrExprKind::Unit, Ty::Unit)),
                },
                Ty::Unit,
            );
            loop_uw_node(
                IrExprKind::ForIn {
                    var: *var,
                    var_tuple: var_tuple.clone(),
                    iterable: iterable.clone(),
                    body: vec![IrStmt { kind: IrStmtKind::Expr { expr: guard_if }, span: None }],
                },
                Ty::Unit,
            )
        }
        IrExprKind::While { cond, body: lbody } => {
            let blk = loop_uw_node(
                IrExprKind::Block { stmts: lbody.clone(), expr: None },
                Ty::Unit,
            );
            let rewritten = rewrite_breaks(&blk, bk);
            let new_cond = loop_uw_node(
                IrExprKind::BinOp {
                    op: almide_ir::BinOp::And,
                    left: Box::new(not_bk),
                    right: Box::new((**cond).clone()),
                },
                Ty::Bool,
            );
            loop_uw_node(
                IrExprKind::While {
                    cond: Box::new(new_cond),
                    body: vec![IrStmt { kind: IrStmtKind::Expr { expr: rewritten }, span: None }],
                },
                Ty::Unit,
            )
        }
        _ => return None,
    };
    let mut new_stmts: Vec<IrStmt> = stmts[..loop_idx].to_vec();
    new_stmts.push(IrStmt {
        kind: IrStmtKind::Bind {
            var: bk,
            mutability: almide_ir::Mutability::Var,
            ty: Ty::Bool,
            value: loop_uw_node(IrExprKind::LitBool { value: false }, Ty::Bool),
        },
        span: None,
    });
    new_stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: new_loop }, span: None });
    new_stmts.extend_from_slice(&stmts[loop_idx + 1..]);
    Some(loop_uw_node(
        IrExprKind::Block { stmts: new_stmts, expr: tail.clone() },
        body.ty.clone(),
    ))
}

fn unit_main_has_bang(e: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct U(bool);
    impl IrVisitor for U {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } => self.0 = true,
                IrExprKind::Lambda { .. } => return,
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut u = U(false);
    u.visit_expr(e);
    u.0
}

fn unit_main_loop_body_declines(e: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct D(bool);
    impl IrVisitor for D {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Break | IrExprKind::Continue => self.0 = true,
                IrExprKind::BinOp { op: almide_ir::BinOp::And | almide_ir::BinOp::Or, right, .. }
                    if unit_main_has_bang(right) =>
                {
                    self.0 = true
                }
                IrExprKind::Lambda { .. } => return,
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut d = D(false);
    d.visit_expr(e);
    d.0
}

pub(crate) fn desugar_unit_main_loop(
    loop_expr: &IrExpr,
    next_var: &mut u32,
    ret_is_result: bool,
) -> Option<IrExpr> {
    if crate::lower::bang_return_probe() {
        return None;
    }
    let lbody = match &loop_expr.kind {
        IrExprKind::ForIn { body, .. } => body,
        IrExprKind::While { cond, body } if !unit_main_has_bang(cond) => body,
        _ => return None,
    };
    let mut cur = loop_uw_node(IrExprKind::Block { stmts: lbody.clone(), expr: None }, Ty::Unit);
    if !unit_main_has_bang(&cur) || unit_main_loop_body_declines(&cur) {
        return None;
    }
    let mut changed = false;
    for _ in 0..256 {
        let Some(n) = desugar_callarg_unwrap(&cur, next_var) else { break };
        cur = n;
        changed = true;
    }
    if let Some(r) = unit_main_branch_stmt_bangs(&cur, next_var, ret_is_result) {
        cur = r;
        changed = true;
    }
    if !changed {
        return None;
    }
    let new_body = vec![IrStmt { kind: IrStmtKind::Expr { expr: cur }, span: loop_expr.span.clone() }];
    let kind = match &loop_expr.kind {
        IrExprKind::ForIn { var, var_tuple, iterable, .. } => IrExprKind::ForIn {
            var: *var,
            var_tuple: var_tuple.clone(),
            iterable: iterable.clone(),
            body: new_body,
        },
        IrExprKind::While { cond, .. } => IrExprKind::While { cond: cond.clone(), body: new_body },
        _ => unreachable!("matched above"),
    };
    Some(IrExpr { kind, ty: loop_expr.ty.clone(), span: loop_expr.span.clone(), def_id: loop_expr.def_id })
}

fn desugar_unit_main_block_loops(
    body: &IrExpr,
    next_var: &mut u32,
    ret_is_result: bool,
) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else { return None };
    for (i, s) in stmts.iter().enumerate() {
        let IrStmtKind::Expr { expr } = &s.kind else { continue };
        let Some(nl) = desugar_unit_main_loop(expr, next_var, ret_is_result) else { continue };
        let mut new_stmts = stmts.clone();
        new_stmts[i] = IrStmt { kind: IrStmtKind::Expr { expr: nl }, span: s.span.clone() };
        return Some(IrExpr {
            kind: IrExprKind::Block { stmts: new_stmts, expr: tail.clone() },
            ty: body.ty.clone(),
            span: body.span.clone(),
            def_id: body.def_id,
        });
    }
    None
}

include!("desugar_unit_main_stmt.rs");
