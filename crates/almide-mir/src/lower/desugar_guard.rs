/// GUARD → IF RESTRUCTURE (a pre-lowering program pass, desugar-before-both): a
/// `guard cond else E` in a function-body BLOCK is a conditional early return —
/// when `!cond`, `E` is the function's result; otherwise execution continues.
/// v1 has no early-return control flow, so the Guard statement WALLED both legs
/// (deferring it silently miscompiles the `!cond` path). But at the FUNCTION-BODY
/// tail chain the early return IS expressible without any new control flow:
///
///   { s1; …; guard c else E; rest…; tail }
///     ≡  { s1; …; if c then { rest…; tail } else E }
///
/// — exact because the continuation of a fn-body-level guard is precisely the
/// function tail. The rewrite recurses into the `then` continuation (a later
/// guard is again at the fn tail) but NOT into nested blocks/ifs/loops: a guard
/// whose continuation is not the fn tail keeps the honest wall. Running ONCE on
/// the linked program in the SAME post-link fixup chain the pipeline and the
/// classify counter share keeps the caps `mir == ir` invariant (no calls are
/// added or removed — the exprs only move).
pub fn desugar_fn_body_guards(program: &mut almide_ir::IrProgram) {
    use almide_ir::{IrExpr, IrExprKind, IrStmtKind};

    fn rewrite_tail_block(e: IrExpr) -> IrExpr {
        let IrExpr { kind, ty, span, def_id } = e;
        let IrExprKind::Block { stmts, expr } = kind else {
            return IrExpr { kind, ty, span, def_id };
        };
        let mut before = Vec::with_capacity(stmts.len());
        let mut iter = stmts.into_iter();
        while let Some(stmt) = iter.next() {
            if let IrStmtKind::Guard { cond, else_ } = stmt.kind {
                let rest: Vec<_> = iter.collect();
                let cont = IrExpr {
                    kind: IrExprKind::Block { stmts: rest, expr },
                    ty: ty.clone(),
                    span: span.clone(),
                    def_id,
                };
                if let IrExprKind::LitBool { value } = cond.kind {
                    let taken = if value { rewrite_tail_block(cont) } else { else_ };
                    return IrExpr {
                        kind: IrExprKind::Block { stmts: before, expr: Some(Box::new(taken)) },
                        ty,
                        span,
                        def_id,
                    };
                }
                let if_expr = IrExpr {
                    kind: IrExprKind::If {
                        cond: Box::new(cond),
                        then: Box::new(rewrite_tail_block(cont)),
                        else_: Box::new(else_),
                    },
                    ty: ty.clone(),
                    span: span.clone(),
                    def_id,
                };
                return IrExpr {
                    kind: IrExprKind::Block { stmts: before, expr: Some(Box::new(if_expr)) },
                    ty,
                    span,
                    def_id,
                };
            }
            before.push(stmt);
        }
        IrExpr { kind: IrExprKind::Block { stmts: before, expr }, ty, span, def_id }
    }

    let unit = IrExpr {
        kind: IrExprKind::Unit,
        ty: almide_lang::types::Ty::Unit,
        span: None,
        def_id: None,
    };
    for func in program
        .functions
        .iter_mut()
        .chain(program.modules.iter_mut().flat_map(|m| m.functions.iter_mut()))
    {
        let body = std::mem::replace(&mut func.body, unit.clone());
        func.body = rewrite_tail_block(body);
    }
}

/// TAIL ERR-RAISE BRANCH → BIND-POSITION UNWRAP (a pre-lowering program pass,
/// shared chain like [`desugar_fn_body_guards`], which feeds it: a fn-body guard
/// whose else is `err(x)` / `err(x)!` restructures into exactly this shape). A
/// SCALAR-tail `if` whose one arm RAISES (`if c then a / b else err("…")[!]` —
/// an always-Err Result, with or without the explicit `!`; see
/// `err_raise_inner`) cannot lower on the scalar tail path (no early return).
/// But the SAME semantics in bind position is the machinery the `!` desugars
/// already prove end-to-end (the lifted-Result materialization):
///
///   { …; if c then T else err(e)! }         (T scalar, fn can-err)
///     ≡  { …; let $g = (if c then ok(T) else err(e))!; $g }
///
/// — the Result-typed `if` materializes via the heap-result-if arms, and the
/// bind-position `!` propagates the Err exactly as the caller observes on v0.
/// Both orientations (raise in then / raise in else) normalize. Only the
/// FN-BODY tail chain is rewritten (same scope as the guard pass); no calls
/// are added or removed, so the caps `mir == ir` invariant holds.
///
/// The same normalization covers the tail-position variant `match` with a raise
/// leaf — the shape `guard let v = int.parse(s) else err("…")` desugars to. That
/// rewrite happens in the FRONTEND (`lower_block_body`), so it never reaches the
/// MIR `Guard` statement or the `if`-restructure above; it arrives here already
/// shaped as
///
///   { match int.parse(s) { ok(v) => v * 2, _ => err("…") } }
///
/// nested one level under the fn-body Block. That one level is the whole
/// difference: the auto-wrap ABI retype (`auto_wrap_abi_body`) rewrites the ty of
/// the body ROOT only, so a BARE `= match … { ok(v) => v*2, err(_) => err("…") }`
/// tail carries the `Result[Int, String]` carrier and lowers through the proven
/// heap-tail match, while the identical match one level down keeps its `Int` ty,
/// falls to `lower_tail_scalar_match`, and hits the variant-match wall. Folding
/// the non-root branch into the Result-typed bind shape puts it back on the same
/// proven path. Root branches are left ALONE (they lower today — normalizing them
/// would take a working shape off a proven path, the over-reach that regressed the
/// first heap-`??` attempt).
pub fn normalize_tail_err_raise_ifs(program: &mut almide_ir::IrProgram) {
    use almide_ir::{IrExpr, IrExprKind, IrMatchArm, IrStmt, IrStmtKind, Mutability, VarTable};
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;

    fn is_scalar_value_ty(ty: &Ty) -> bool {
        matches!(ty, Ty::Int | Ty::Float | Ty::Bool | Ty::String | Ty::Unit)
    }
    fn err_raise_inner(e: &IrExpr) -> Option<&IrExpr> {
        match &e.kind {
            IrExprKind::Unwrap { expr } => {
                matches!(expr.kind, IrExprKind::ResultErr { .. }).then_some(expr.as_ref())
            }
            IrExprKind::ResultErr { .. } => Some(e),
            _ => None,
        }
    }

    fn rewrite_tail(e: &mut IrExpr, vt: &mut VarTable, root: bool) {
        match &mut e.kind {
            IrExprKind::Block { stmts, expr: Some(t) } => {
                rewrite_tail(t, vt, false);
                if let IrExprKind::Block { stmts: inner, expr: Some(iv) } = &mut t.kind {
                    if !inner.is_empty() {
                        stmts.extend(inner.drain(..));
                        let v = (**iv).clone();
                        **t = v;
                    }
                }
            }
            IrExprKind::If { .. } => rewrite_tail_raise_branch(e, vt),
            IrExprKind::Match { subject, .. }
                if !root && crate::lower::is_variant_ty(&subject.ty) =>
            {
                rewrite_tail_raise_branch(e, vt)
            }
            _ => {}
        }
    }

    fn rewrite_tail_raise_branch(e: &mut IrExpr, vt: &mut VarTable) {
        fn peel(e: &IrExpr) -> &IrExpr {
            match &e.kind {
                IrExprKind::Block { stmts, expr: Some(t) } if stmts.is_empty() => peel(t),
                _ => e,
            }
        }
        fn rewrite_unit_tail_guard(e: &mut IrExpr, vt: &mut VarTable) -> bool {
            if e.ty != Ty::Unit {
                return false;
            }
            let IrExprKind::If { cond, then, else_ } = &e.kind else { return false };
            let then_is_raise = err_raise_inner(peel(then)).is_some();
            let raise = err_raise_inner(peel(else_)).cloned();
            let (false, Some(inner)) = (then_is_raise, raise) else { return false };
            let Ty::Applied(TypeConstructorId::Result, a) = &inner.ty else { return false };
            if a.len() != 2 {
                return false;
            }
            let result_ty = Ty::result(Ty::Unit, a[1].clone());
            let unit_ok = IrExpr {
                kind: IrExprKind::ResultOk {
                    expr: Box::new(IrExpr {
                        kind: IrExprKind::Unit,
                        ty: Ty::Unit,
                        span: None,
                        def_id: None,
                    }),
                },
                ty: result_ty.clone(),
                span: else_.span,
                def_id: None,
            };
            let err_leaf = IrExpr { ty: result_ty.clone(), ..inner };
            let verdict = IrExpr {
                kind: IrExprKind::If {
                    cond: cond.clone(),
                    then: Box::new(unit_ok),
                    else_: Box::new(err_leaf),
                },
                ty: result_ty.clone(),
                span: e.span,
                def_id: None,
            };
            let r = vt.alloc(
                almide_lang::intern::sym("__guard_res"),
                result_ty.clone(),
                Mutability::Let,
                None,
            );
            let g = vt.alloc(
                almide_lang::intern::sym("__guard_ok"),
                Ty::Unit,
                Mutability::Let,
                None,
            );
            let bind_r = IrStmt {
                kind: IrStmtKind::Bind {
                    var: r,
                    ty: result_ty.clone(),
                    value: verdict,
                    mutability: Mutability::Let,
                },
                span: None,
            };
            let bind_g = IrStmt {
                kind: IrStmtKind::Bind {
                    var: g,
                    ty: Ty::Unit,
                    value: IrExpr {
                        kind: IrExprKind::Unwrap {
                            expr: Box::new(IrExpr {
                                kind: IrExprKind::Var { id: r },
                                ty: result_ty,
                                span: None,
                                def_id: None,
                            }),
                        },
                        ty: Ty::Unit,
                        span: e.span,
                        def_id: None,
                    },
                    mutability: Mutability::Let,
                },
                span: None,
            };
            let continuation = (**then).clone();
            *e = IrExpr {
                kind: IrExprKind::Block {
                    stmts: vec![bind_r, bind_g],
                    expr: Some(Box::new(continuation)),
                },
                ty: Ty::Unit,
                span: e.span,
                def_id: e.def_id,
            };
            if let IrExprKind::Block { stmts, expr: Some(t) } = &mut e.kind {
                rewrite_tail(t, vt, false);
                if let IrExprKind::Block { stmts: inner, expr: Some(iv) } =
                    &mut t.kind
                {
                    if !inner.is_empty() {
                        stmts.append(inner);
                        let v = (**iv).clone();
                        **t = v;
                    }
                }
            }
            true
        }
        if rewrite_unit_tail_guard(e, vt) {
            return;
        }
        fn classify_chain(e: &IrExpr) -> Option<(Ty, Option<Ty>)> {
            let e = peel(e);
            if let Some(inner) = err_raise_inner(e) {
                let Ty::Applied(TypeConstructorId::Result, a) = &inner.ty else {
                    return None;
                };
                if a.len() != 2 {
                    return None;
                }
                return Some((Ty::Unknown, Some(a[1].clone())));
            }
            fn unify(a: &Ty, b: &Ty) -> Option<Ty> {
                match (a, b) {
                    (Ty::Unknown, v) | (v, Ty::Unknown) => Some(v.clone()),
                    (x, y) if x == y => Some(x.clone()),
                    _ => None,
                }
            }
            if let IrExprKind::If { then, else_, .. } = &e.kind {
                let (t_val, t_err) = classify_chain(then)?;
                let (e_val, e_err) = classify_chain(else_)?;
                return Some((unify(&t_val, &e_val)?, t_err.or(e_err)));
            }
            if let IrExprKind::Match { arms, .. } = &e.kind {
                let mut val = Ty::Unknown;
                let mut err = None;
                for arm in arms {
                    if arm.guard.is_some() {
                        return None;
                    }
                    let (a_val, a_err) = classify_chain(&arm.body)?;
                    val = unify(&val, &a_val)?;
                    err = err.or(a_err);
                }
                return Some((val, err));
            }
            Some((e.ty.clone(), None))
        }
        let Some((value_arm_ty, Some(err_ty))) = classify_chain(e) else { return };
        if !is_scalar_value_ty(&value_arm_ty) {
            return;
        }
        let result_ty = Ty::result(value_arm_ty.clone(), err_ty);
        fn to_result_tree(e: &IrExpr, result_ty: &Ty) -> IrExpr {
            let e = peel(e);
            if let Some(inner) = err_raise_inner(e) {
                return IrExpr { ty: result_ty.clone(), ..inner.clone() };
            }
            if let IrExprKind::If { cond, then, else_ } = &e.kind {
                return IrExpr {
                    kind: IrExprKind::If {
                        cond: cond.clone(),
                        then: Box::new(to_result_tree(then, result_ty)),
                        else_: Box::new(to_result_tree(else_, result_ty)),
                    },
                    ty: result_ty.clone(),
                    span: e.span.clone(),
                    def_id: None,
                };
            }
            if let IrExprKind::Match { subject, arms } = &e.kind {
                return IrExpr {
                    kind: IrExprKind::Match {
                        subject: subject.clone(),
                        arms: arms
                            .iter()
                            .map(|arm| IrMatchArm {
                                pattern: arm.pattern.clone(),
                                guard: arm.guard.clone(),
                                body: to_result_tree(&arm.body, result_ty),
                            })
                            .collect(),
                    },
                    ty: result_ty.clone(),
                    span: e.span.clone(),
                    def_id: None,
                };
            }
            IrExpr {
                kind: IrExprKind::ResultOk { expr: Box::new(e.clone()) },
                ty: result_ty.clone(),
                span: e.span.clone(),
                def_id: None,
            }
        }
        let result_branch = to_result_tree(e, &result_ty);
        let r = vt.alloc(
            almide_lang::intern::sym("__guard_res"),
            result_ty.clone(),
            Mutability::Let,
            None,
        );
        let g = vt.alloc(
            almide_lang::intern::sym("__guard_ok"),
            value_arm_ty.clone(),
            Mutability::Let,
            None,
        );
        let bind_r = IrStmt {
            kind: IrStmtKind::Bind {
                var: r,
                ty: result_ty.clone(),
                value: result_branch,
                mutability: Mutability::Let,
            },
            span: None,
        };
        let r_ref = IrExpr {
            kind: IrExprKind::Var { id: r },
            ty: result_ty,
            span: None,
            def_id: None,
        };
        let bind_g = IrStmt {
            kind: IrStmtKind::Bind {
                var: g,
                ty: value_arm_ty.clone(),
                value: IrExpr {
                    kind: IrExprKind::Unwrap { expr: Box::new(r_ref) },
                    ty: value_arm_ty.clone(),
                    span: e.span.clone(),
                    def_id: None,
                },
                mutability: Mutability::Let,
            },
            span: None,
        };
        let g_ref = IrExpr {
            kind: IrExprKind::Var { id: g },
            ty: value_arm_ty,
            span: None,
            def_id: None,
        };
        *e = IrExpr {
            kind: IrExprKind::Block {
                stmts: vec![bind_r, bind_g],
                expr: Some(Box::new(g_ref)),
            },
            ty: e.ty.clone(),
            span: e.span.clone(),
            def_id: e.def_id,
        };
    }

    let almide_ir::IrProgram { functions, modules, var_table, .. } = program;
    for func in functions
        .iter_mut()
        .chain(modules.iter_mut().flat_map(|m| m.functions.iter_mut()))
    {
        rewrite_tail(&mut func.body, var_table, true);
    }
}

fn absorb_constructor_block(e: &mut IrExpr) -> bool {
    let payload = match &mut e.kind {
        IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } => expr,
        _ => return false,
    };
    let IrExprKind::Block { stmts, expr: Some(tail) } = &mut payload.kind else { return false };
    let stmts = std::mem::take(stmts);
    **payload = (**tail).clone();
    let constructor = e.clone();
    e.kind = IrExprKind::Block { stmts, expr: Some(Box::new(constructor)) };
    true
}

/// ARG-POSITION BLOCK HOIST (a pre-lowering program pass, shared chain like the
/// guard passes above): a BLOCK expression as a call argument
/// (`int.abs({ let a = -5; let b = -3; a + b })` — scope_test's "block expression
/// as argument") has no faithful lowering as an operand. But the block can ABSORB
/// the call:
///
///   f(p…, { stmts; e }, q…)  ≡  { stmts; f(p…, e, q…) }
///
/// — exact when every argument BEFORE the block is effect-free (a Var/literal;
/// their evaluation now happens after `stmts`, which is unobservable for pure
/// operands; arguments AFTER the block already evaluated after `stmts`). One
/// block argument per call (two block args would interleave their stmts). No
/// calls are added or removed — the caps `mir == ir` invariant holds.
pub fn hoist_block_call_args(program: &mut almide_ir::IrProgram) {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    use almide_ir::{IrExpr, IrExprKind};

    fn is_pure_operand(e: &IrExpr) -> bool {
        matches!(
            e.kind,
            IrExprKind::Var { .. }
                | IrExprKind::LitInt { .. }
                | IrExprKind::LitFloat { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::LitStr { .. }
                | IrExprKind::Unit
        )
    }

    struct H<'a> {
        vt: &'a mut almide_ir::VarTable,
    }
    impl IrMutVisitor for H<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            if absorb_constructor_block(e)
                || absorb_unwrap_or_block_operand(e)
                || absorb_interp_block_parts(e, self.vt)
                || absorb_block_scrutinee(e)
            {
                return;
            }
            let (IrExprKind::Call { args, .. } | IrExprKind::List { elements: args }) = &mut e.kind else { return };
            let blocks: Vec<usize> = args
                .iter()
                .enumerate()
                .filter(|(_, a)| {
                    matches!(&a.kind,
                        IrExprKind::Block { stmts, expr: Some(_) } if !stmts.is_empty())
                })
                .map(|(i, _)| i)
                .collect();
            let [bi] = blocks.as_slice() else { return };
            let bi = *bi;
            let Some(mut hoisted) = bind_earlier_call_operands(args, bi, self.vt) else {
                return;
            };
            let IrExprKind::Block { stmts, expr: Some(tail) } = &mut args[bi].kind else {
                return;
            };
            hoisted.append(stmts);
            let tail = (**tail).clone();
            args[bi] = tail;
            let call = std::mem::replace(
                e,
                IrExpr {
                    kind: IrExprKind::Unit,
                    ty: almide_lang::types::Ty::Unit,
                    span: None,
                    def_id: None,
                },
            );
            *e = IrExpr {
                ty: call.ty.clone(),
                span: call.span.clone(),
                def_id: call.def_id,
                kind: IrExprKind::Block { stmts: hoisted, expr: Some(Box::new(call)) },
            };
        }
    }
    fn hoist_in_stmts(stmts: &mut Vec<almide_ir::IrStmt>) {
        let mut i = 0;
        while i < stmts.len() {
            let hoisted = take_first_block_part(&mut stmts[i]);
            if hoisted.is_empty() {
                i += 1;
                continue;
            }
            for (k, s) in hoisted.into_iter().enumerate() {
                stmts.insert(i + k, s);
            }
        }
    }

    fn take_first_block_part(stmt: &mut almide_ir::IrStmt) -> Vec<almide_ir::IrStmt> {
        use almide_ir::{IrExprKind, IrStmtKind, IrStringPart};
        let IrStmtKind::Bind { value, .. } = &mut stmt.kind else { return Vec::new() };
        let IrExprKind::StringInterp { parts } = &mut value.kind else { return Vec::new() };
        let mut earlier_pure = true;
        for part in parts.iter_mut() {
            let IrStringPart::Expr { expr } = part else { continue };
            let IrExprKind::Block { stmts: inner, expr: Some(tail) } = &mut expr.kind else {
                if !is_pure_operand(expr) {
                    earlier_pure = false;
                }
                continue;
            };
            if !earlier_pure || inner.is_empty() {
                return Vec::new();
            }
            let hoisted = std::mem::take(inner);
            let t = (**tail).clone();
            *expr = t;
            return hoisted;
        }
        Vec::new()
    }
    struct S2;
    impl IrMutVisitor for S2 {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            if let IrExprKind::Block { stmts, .. } = &mut e.kind {
                hoist_in_stmts(stmts);
            }
        }
    }
    let almide_ir::IrProgram { functions, modules, var_table, .. } = program;
    for func in functions
        .iter_mut()
        .chain(modules.iter_mut().flat_map(|m| m.functions.iter_mut()))
    {
        H { vt: &mut *var_table }.visit_expr_mut(&mut func.body);
        S2.visit_expr_mut(&mut func.body);
        normalize_stmt_lists(&mut func.body, &mut *var_table);
    }
}

fn absorb_block_scrutinee(e: &mut almide_ir::IrExpr) -> bool {
    use almide_ir::{IrExpr, IrExprKind};
    let scrutinee = match &mut e.kind {
        IrExprKind::Match { subject, .. } => subject,
        IrExprKind::If { cond, .. } => cond,
        _ => return false,
    };
    let IrExprKind::Block { stmts, expr: Some(tail) } = &mut scrutinee.kind else {
        return false;
    };
    if stmts.is_empty() {
        return false;
    }
    let hoisted = std::mem::take(stmts);
    let tail = (**tail).clone();
    **scrutinee = tail;
    let branch = std::mem::replace(
        e,
        IrExpr { kind: IrExprKind::Unit, ty: almide_lang::types::Ty::Unit, span: None, def_id: None },
    );
    *e = IrExpr {
        ty: branch.ty.clone(),
        span: branch.span.clone(),
        def_id: branch.def_id,
        kind: IrExprKind::Block { stmts: hoisted, expr: Some(Box::new(branch)) },
    };
    true
}

include!("desugar_guard_assert.rs");
