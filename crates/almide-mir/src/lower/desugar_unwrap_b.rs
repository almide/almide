fn effect_unwrap_admitted(
    result_ty: &Ty,
    layouts: &crate::lower::VariantLayouts,
) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    if let Ty::Applied(TypeConstructorId::Option, a) = result_ty {
        return a.len() == 1 && ok_payload_drop_proven(&a[0], layouts);
    }
    let Ty::Applied(TypeConstructorId::Result, a) = result_ty else {
        return false;
    };
    if a.len() != 2 || !matches!(a[1], Ty::String) {
        return false;
    }
    ok_payload_drop_proven(&a[0], layouts) || result_recursive_drop_proven(result_ty)
}

fn ok_payload_drop_proven(ok: &Ty, layouts: &crate::lower::VariantLayouts) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    if !is_heap_ty(ok) {
        return true;
    }
    if matches!(ok, Ty::String) || is_value_ty(ok) {
        return true;
    }
    if let Ty::Applied(TypeConstructorId::List, le) = ok {
        if le.len() == 1 && !is_heap_ty(&le[0]) {
            return true;
        }
    }
    if matches!(ok, Ty::Applied(TypeConstructorId::Bytes, _) | Ty::Bytes) {
        return true;
    }
    if matches!(ok, Ty::Record { .. }) {
        return true;
    }
    matches!(ok, Ty::Named(..)) && !layouts.field_is_variant(ok)
}

fn result_recursive_drop_proven(result_ty: &Ty) -> bool {
    is_result_listval_ty(result_ty)
        || is_str_int_result_ty(result_ty)
        || is_value_int_result_ty(result_ty)
        || is_list_str_int_result_ty(result_ty)
        || is_list_value_int_result_ty(result_ty)
}

fn collect_arm_unwrap_admit(
    e: &IrExpr,
    has: &mut bool,
    all_admitted: &mut bool,
    layouts: &crate::lower::VariantLayouts,
) {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Admit<'a> {
        has: bool,
        all_admitted: bool,
        layouts: &'a crate::lower::VariantLayouts,
    }
    impl IrVisitor for Admit<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Lambda { .. } | IrExprKind::ForIn { .. } | IrExprKind::While { .. } => return,
                IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => {
                    self.has = true;
                    self.all_admitted &= effect_unwrap_admitted(&expr.ty, self.layouts);
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut v = Admit { has: *has, all_admitted: *all_admitted, layouts };
    v.visit_expr(e);
    (*has, *all_admitted) = (v.has, v.all_admitted);
}

fn append_arm_continuation(
    arm: &IrExpr,
    after_stmts: &[IrStmt],
    tail: &Option<Box<IrExpr>>,
    result_ty: &Ty,
) -> IrExpr {
    let mut stmts: Vec<IrStmt> = Vec::new();
    match &arm.kind {
        IrExprKind::Block { stmts: bs, expr: be } => {
            stmts.extend(bs.iter().cloned());
            if let Some(be) = be {
                if !matches!(be.kind, IrExprKind::Unit) {
                    stmts.push(IrStmt {
                        kind: IrStmtKind::Expr { expr: (**be).clone() },
                        span: be.span.clone(),
                    });
                }
            }
        }
        IrExprKind::Unit => {}
        _ => stmts.push(IrStmt {
            kind: IrStmtKind::Expr { expr: arm.clone() },
            span: arm.span.clone(),
        }),
    }
    stmts.extend(after_stmts.iter().cloned());
    IrExpr {
        kind: IrExprKind::Block { stmts, expr: tail.clone() },
        ty: result_ty.clone(),
        span: arm.span.clone(),
        def_id: None,
    }
}

fn desugar_stmt_control_unwrap(
    body: &IrExpr,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    for (i, s) in stmts.iter().enumerate() {
        let IrStmtKind::Expr { expr: s_expr } = &s.kind else {
            continue;
        };
        if !matches!(&s_expr.kind, IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. }) {
            continue;
        }
        if !matches!(s_expr.ty, Ty::Unit) {
            continue;
        }
        let after_stmts = &stmts[i + 1..];
        if after_stmts.is_empty() && tail.is_none() {
            continue;
        }
        let (mut has, mut all_admitted) = (false, true);
        collect_arm_unwrap_admit(s_expr, &mut has, &mut all_admitted, layouts);
        has |= branch_arm_holds_propagating_loop(s_expr, &body.ty);
        if !has || !all_admitted {
            continue;
        }
        let new_s = match &s_expr.kind {
            IrExprKind::If { cond, then, else_ } => IrExpr {
                kind: IrExprKind::If {
                    cond: cond.clone(),
                    then: Box::new(append_arm_continuation(then, after_stmts, tail, &body.ty)),
                    else_: Box::new(append_arm_continuation(else_, after_stmts, tail, &body.ty)),
                },
                ty: body.ty.clone(),
                span: s_expr.span.clone(),
                def_id: s_expr.def_id,
            },
            IrExprKind::Match { subject, arms } => {
                let new_arms: Vec<almide_ir::IrMatchArm> = arms
                    .iter()
                    .map(|a| almide_ir::IrMatchArm {
                        pattern: a.pattern.clone(),
                        guard: a.guard.clone(),
                        body: append_arm_continuation(&a.body, after_stmts, tail, &body.ty),
                    })
                    .collect();
                IrExpr {
                    kind: IrExprKind::Match { subject: subject.clone(), arms: new_arms },
                    ty: body.ty.clone(),
                    span: s_expr.span.clone(),
                    def_id: s_expr.def_id,
                }
            }
            _ => append_arm_continuation(s_expr, after_stmts, tail, &body.ty),
        };
        return Some(IrExpr {
            kind: IrExprKind::Block { stmts: stmts[..i].to_vec(), expr: Some(Box::new(new_s)) },
            ty: body.ty.clone(),
            span: body.span.clone(),
            def_id: body.def_id,
        });
    }
    None
}

/// `{ …; let r = e!; ok(r) }` ≡ `{ …; e }` — the UNWRAP-REWRAP IDENTITY. `e!` unwraps `Ok(x)→x` /
/// propagates `Err`, and `ok(r)` re-wraps it UNCHANGED, so the trailing `let r = e!; ok(r)` collapses to
/// `e` (a `Result`-typed tail). This is the layer-3 simplifier for porta read_message's Content-Length
/// arms (`{ … let r = parse_and_wrap(body)!; ok(r) }` → `{ … parse_and_wrap(body) }`): the `!`-in-a-
/// heap-result-`if`-arm becomes a bare tail-call arm the real-recursive arm path already lowers. Gated:
/// the `Bind` is the LAST stmt, the tail is exactly `ok(Var r)` over that var, and `e` is `Result`-typed
/// (so the re-wrap is a true identity). Recurses via the shared pipeline (`desugar_nested_branch_arms`),
/// so a deeply-nested arm is reached. Pure IR→IR; NO certificate/Coq change.
pub fn desugar_unwrap_rewrap_identity(body: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: Some(tail) } = &body.kind else {
        return None;
    };
    let IrExprKind::ResultOk { expr: tail_inner } = &tail.kind else {
        return None;
    };
    let IrExprKind::Var { id: r } = &tail_inner.kind else {
        return None;
    };
    let last = stmts.last()?;
    let IrStmtKind::Bind { var, value, .. } = &last.kind else {
        return None;
    };
    if var != r {
        return None;
    }
    let IrExprKind::Unwrap { expr: e } = &value.kind else {
        return None;
    };
    if !e.ty.is_result() || e.ty != tail.ty {
        return None;
    }
    let mut new_stmts = stmts[..stmts.len() - 1].to_vec();
    let new_tail = (**e).clone();
    let _ = &mut new_stmts;
    Some(IrExpr {
        kind: IrExprKind::Block { stmts: new_stmts, expr: Some(Box::new(new_tail)) },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

enum LetUnwrapTarget {
    Single { var: VarId, ty: Ty, mutability: almide_ir::Mutability },
    Destructure { pattern: almide_ir::IrPattern },
}

fn find_let_unwrap_target(stmts: &[IrStmt]) -> Option<(usize, LetUnwrapTarget, IrExpr)> {
    stmts.iter().enumerate().find_map(|(i, s)| match &s.kind {
        IrStmtKind::Bind { var, ty, value, mutability } => match &value.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => {
                Some((i, LetUnwrapTarget::Single { var: *var, ty: ty.clone(), mutability: *mutability }, (**expr).clone()))
            }
            _ => None,
        },
        IrStmtKind::BindDestructure { pattern, value } => {
            let inner = match &value.kind {
                IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => Some((**expr).clone()),
                _ if value.ty.is_result() => Some(value.clone()),
                _ => None,
            }?;
            Some((i, LetUnwrapTarget::Destructure { pattern: pattern.clone() }, inner))
        }
        _ => None,
    })
}

fn anf_let_unwrap_match_operand(body: &IrExpr, i: usize, inner: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else { return None };
    if !matches!(inner.kind, IrExprKind::Match { .. }) {
        return None;
    }
    let u = VarId(crate::lower::desugar_var_seed());
    let mut anf_stmt = stmts.get(i)?.clone();
    let value = match &mut anf_stmt.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => value,
        _ => return None,
    };
    match &mut value.kind {
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => {
            *expr = Box::new(mk_at(body, IrExprKind::Var { id: u }, inner.ty.clone()));
        }
        _ => return None,
    }
    let lift = IrStmt {
        kind: IrStmtKind::Bind {
            var: u,
            mutability: almide_ir::Mutability::Let,
            ty: inner.ty.clone(),
            value: inner.clone(),
        },
        span: stmts[i].span.clone(),
    };
    let mut out: Vec<IrStmt> = stmts[..i].to_vec();
    out.push(lift);
    out.push(anf_stmt);
    out.extend(stmts[i + 1..].iter().cloned());
    Some(mk_at(body, IrExprKind::Block { stmts: out, expr: tail.clone() }, body.ty.clone()))
}

fn mk_at(body: &IrExpr, kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: body.span.clone(), def_id: body.def_id }
}

fn var_unread_after(var: VarId, rest: &[IrStmt], tail: &Option<Box<IrExpr>>) -> bool {
    let reads_stmt = rest.iter().any(|s| {
        let mut f = false;
        almide_ir::visit::walk_stmt(&mut VarUse { var, found: &mut f }, s);
        f
    });
    let reads_tail = tail.as_deref().is_some_and(|tl| {
        let mut f = false;
        almide_ir::visit::IrVisitor::visit_expr(&mut VarUse { var, found: &mut f }, tl);
        f
    });
    !reads_stmt && !reads_tail
}

fn let_unwrap_ok_binding(
    body: &IrExpr,
    target: LetUnwrapTarget,
    rest: &[IrStmt],
    tail: &Option<Box<IrExpr>>,
    ok_ty: &Ty,
) -> (almide_ir::IrPattern, Vec<IrStmt>) {
    match target {
        LetUnwrapTarget::Single { var, ty, .. }
            if matches!(ty, Ty::Unit) && var_unread_after(var, rest, tail) =>
        {
            (almide_ir::IrPattern::Wildcard, rest.to_vec())
        }
        LetUnwrapTarget::Single { var, ty, mutability } => {
            let pat = almide_ir::IrPattern::Bind { var, ty };
            let mut rest = rest.to_vec();
            if mutability == almide_ir::Mutability::Var {
                let wrapped = almide_ir::IrPattern::Ok { inner: Box::new(pat) };
                let mut next_var = crate::lower::desugar_var_seed();
                let almide_ir::IrPattern::Ok { inner } = mutable_unwrap_binding(
                    wrapped, &mut rest, &mut next_var, body.span,
                ) else { unreachable!() };
                (*inner, rest)
            } else { (pat, rest) }
        }
        LetUnwrapTarget::Destructure { pattern } => {
            let p2 = VarId(crate::lower::desugar_var_seed());
            let destr = IrStmt {
                kind: IrStmtKind::BindDestructure {
                    pattern,
                    value: mk_at(body, IrExprKind::Var { id: p2 }, ok_ty.clone()),
                },
                span: body.span.clone(),
            };
            let mut cs = vec![destr];
            cs.extend(rest.iter().cloned());
            (almide_ir::IrPattern::Bind { var: p2, ty: ok_ty.clone() }, cs)
        }
    }
}

fn never_err_short_circuit(
    body: &IrExpr,
    inner: &IrExpr,
    ok_arm: &almide_ir::IrMatchArm,
    before: &[IrStmt],
    ok_ty: &Ty,
) -> Option<IrExpr> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(&inner.ty, Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2) {
        return None;
    }
    let callee = match &inner.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, .. } => *name,
        IrExprKind::Call { target: CallTarget::Method { method, .. }, .. } => *method,
        _ => return None,
    };
    let never_err = crate::lower::NEVER_ERR_LIFTED_FNS
        .with(|s| s.borrow().contains(callee.as_str()))
        && !crate::lower::AUTO_WRAP_ABI_FNS.with(|s| s.borrow().contains(callee.as_str()));
    if !never_err {
        return None;
    }
    let almide_ir::IrPattern::Ok { inner: ok_inner } = &ok_arm.pattern else { return None };
    let var = match &**ok_inner {
        almide_ir::IrPattern::Bind { var, .. } => *var,
        almide_ir::IrPattern::Wildcard => VarId(crate::lower::desugar_var_seed()),
        _ => return None,
    };
    let bind_stmt = IrStmt {
        kind: IrStmtKind::Bind {
            var,
            mutability: almide_ir::Mutability::Let,
            ty: ok_ty.clone(),
            value: mk_at(body, inner.kind.clone(), ok_ty.clone()),
        },
        span: body.span.clone(),
    };
    let mut new_stmts = before.to_vec();
    new_stmts.push(bind_stmt);
    Some(mk_at(
        body,
        IrExprKind::Block { stmts: new_stmts, expr: Some(Box::new(ok_arm.body.clone())) },
        body.ty.clone(),
    ))
}

include!("desugar_error_text.rs");

fn let_unwrap_err_payload(
    body: &IrExpr,
    fresh: VarId,
    err_ty: &Ty,
    result_ty: &Ty,
) -> Option<IrExpr> {
    use almide_lang::types::constructor::TypeConstructorId;
    let fn_err = match result_ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => a[1].clone(),
        _ => Ty::String,
    };
    let err_var = mk_at(body, IrExprKind::Var { id: fresh }, err_ty.clone());
    if *err_ty == fn_err {
        return Some(err_var);
    }
    let list_str_err = matches!(err_ty,
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(a[0], Ty::String));
    if !matches!(fn_err, Ty::String) {
        return None;
    }
    if !list_str_err {
        return Some(erased_err_text(err_var));
    }
    Some(mk_at(
        body,
        IrExprKind::Call {
            target: almide_ir::CallTarget::Module {
                module: almide_lang::intern::sym("list"),
                func: almide_lang::intern::sym("__join_string"),
                def_id: None,
            },
            args: vec![
                err_var,
                mk_at(body, IrExprKind::LitStr { value: ", ".into() }, Ty::String),
            ],
            type_args: vec![],
        },
        Ty::String,
    ))
}

/// `{ …; let v = e!; rest }` — an unwrap-`!` bound to a let (an EFFECT-fn early-return on Err) →
/// `{ …; match e { ok(v) => { rest }, err($x) => err($x) } }`. The `!` IS exactly this: evaluate `e`,
/// bind the Ok payload to `v` and continue, else return the Err from the enclosing fn. Pushing the
/// continuation into the ok-arm makes the `match` the block TAIL, so the err-arm `err($x)` IS the
/// function's return (byte-identical to v0's `?`-style propagation). A SCALAR Ok payload then lowers
/// via the proven scalar-payload value-match; a HEAP Ok payload stays the Camp-4 frontier. Eliminates
/// the unwrap-bound-to-let wall — the top cross-repo wall reason (toml, base64 decode_chunks, porta).
pub fn desugar_let_unwrap(body: &IrExpr) -> Option<IrExpr> {
    use almide_lang::types::constructor::TypeConstructorId;
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    let (i, target, inner) = find_let_unwrap_target(stmts)?;
    if let Some(anf) = anf_let_unwrap_match_operand(body, i, &inner) {
        return Some(anf);
    }
    let (ok_ty, err_ty) = match &inner.ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => (a[0].clone(), a[1].clone()),
        _ => return None,
    };
    let result_ty = body.ty.clone();
    let fresh = VarId(crate::lower::desugar_var_seed());
    let mk = |kind: IrExprKind, ty: Ty| IrExpr {
        kind,
        ty,
        span: body.span.clone(),
        def_id: body.def_id,
    };
    let rest = &stmts[i + 1..];
    let (ok_pattern, cont_stmts) =
        let_unwrap_ok_binding(body, target, rest, tail, &ok_ty);
    let cont = mk(
        IrExprKind::Block { stmts: cont_stmts, expr: tail.clone() },
        result_ty.clone(),
    );
    let ok_arm = almide_ir::IrMatchArm {
        pattern: almide_ir::IrPattern::Ok { inner: Box::new(ok_pattern) },
        guard: None,
        body: cont,
    };
    if let Some(short) = never_err_short_circuit(body, &inner, &ok_arm, &stmts[..i], &ok_ty) {
        return Some(short);
    }
    let err_payload = let_unwrap_err_payload(body, fresh, &err_ty, &result_ty)?;
    let err_body = mk(IrExprKind::ResultErr { expr: Box::new(err_payload) }, result_ty.clone());
    let err_arm = almide_ir::IrMatchArm {
        pattern: almide_ir::IrPattern::Err {
            inner: Box::new(almide_ir::IrPattern::Bind { var: fresh, ty: err_ty }),
        },
        guard: None,
        body: err_body,
    };
    let match_expr = mk(
        IrExprKind::Match { subject: Box::new(inner), arms: vec![ok_arm, err_arm] },
        result_ty.clone(),
    );
    Some(mk(
        IrExprKind::Block { stmts: stmts[..i].to_vec(), expr: Some(Box::new(match_expr)) },
        result_ty,
    ))
}

fn expr_has_unwrap(e: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct U(bool);
    impl IrVisitor for U {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::Unwrap { .. }) {
                self.0 = true;
            }
            walk_expr(self, e);
        }
    }
    let mut u = U(false);
    u.visit_expr(e);
    u.0
}

fn stmt_has_unwrap(s: &IrStmt) -> bool {
    use almide_ir::visit::{walk_stmt, IrVisitor};
    struct U(bool);
    impl IrVisitor for U {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::Unwrap { .. }) {
                self.0 = true;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut u = U(false);
    walk_stmt(&mut u, s);
    u.0
}

include!("desugar_unwrap_if_arm.rs");
