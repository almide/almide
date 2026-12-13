enum KnownCtor<'a> {
    Ok(&'a IrExpr),
    Err(&'a IrExpr),
}

fn known_ctor(e: &IrExpr) -> Option<KnownCtor<'_>> {
    match &e.kind {
        IrExprKind::ResultOk { expr } => Some(KnownCtor::Ok(expr)),
        IrExprKind::ResultErr { expr } => Some(KnownCtor::Err(expr)),
        _ => None,
    }
}

#[allow(clippy::result_unit_err)]
fn known_ctor_arm(ctor: &KnownCtor<'_>, pat: &IrPattern) -> Option<Result<Option<VarId>, ()>> {
    let inner = match (ctor, pat) {
        (_, IrPattern::Wildcard) => return Some(Ok(None)),
        (KnownCtor::Ok(_), IrPattern::Ok { inner }) | (KnownCtor::Err(_), IrPattern::Err { inner }) => {
            inner
        }
        (_, IrPattern::Ok { .. } | IrPattern::Err { .. }) => return Some(Err(())),
        _ => return None,
    };
    match &**inner {
        IrPattern::Wildcard => Some(Ok(None)),
        IrPattern::Bind { var, .. } => Some(Ok(Some(*var))),
        _ => None,
    }
}

fn known_ctor_payload_inert(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. }
        | IrExprKind::LitInt { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::LitStr { .. }
        | IrExprKind::Unit => true,
        IrExprKind::Tuple { elements } => elements.iter().all(known_ctor_payload_inert),
        _ => false,
    }
}

fn known_ctor_payload_substitutable(p: &IrExpr, body: &IrExpr, var: VarId) -> bool {
    fn literal(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::LitInt { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::Unit => true,
            IrExprKind::Tuple { elements } => elements.iter().all(literal),
            _ => false,
        }
    }
    if literal(p) {
        return true;
    }
    let is_binder = |e: &IrExpr| matches!(e.kind, IrExprKind::Var { id } if id == var);
    known_ctor_payload_inert(p)
        && match &body.kind {
            IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } => is_binder(expr),
            _ => is_binder(body),
        }
}

fn drop_inert_expr_stmts(mut e: IrExpr) -> IrExpr {
    let IrExprKind::Block { stmts, expr } = &mut e.kind else { return e };
    stmts.retain(|s| {
        !matches!(&s.kind, almide_ir::IrStmtKind::Expr { expr } if known_ctor_payload_inert(expr))
    });
    if stmts.is_empty() {
        if let Some(t) = expr.take() {
            return *t;
        }
    }
    e
}

fn reduce_known_ctor_match(subject: &IrExpr, arms: &[IrMatchArm], ty: &Ty) -> Option<IrExpr> {
    use almide_ir::{IrStmt, IrStmtKind, Mutability};
    if !ty.is_result() || arms.iter().any(|a| &a.body.ty != ty) {
        return None;
    }
    let ctor = known_ctor(subject)?;
    let (KnownCtor::Ok(payload) | KnownCtor::Err(payload)) = ctor;
    let inert = known_ctor_payload_inert(payload);
    for arm in arms {
        match known_ctor_arm(&ctor, &arm.pattern)? {
            Err(()) => continue,
            Ok(_) if arm.guard.is_some() => return None,
            Ok(None) if inert => return Some(arm.body.clone()),
            Ok(None) => return None,
            Ok(Some(var)) if known_ctor_payload_substitutable(payload, &arm.body, var) => {
                let body = almide_ir::substitute::substitute_var_in_expr(&arm.body, var, payload);
                return Some(drop_inert_expr_stmts(body));
            }
            Ok(Some(var)) => {
                let bind = IrStmt {
                    kind: IrStmtKind::Bind {
                        var,
                        mutability: Mutability::Let,
                        ty: payload.ty.clone(),
                        value: payload.clone(),
                    },
                    span: payload.span.clone(),
                };
                return Some(IrExpr {
                    kind: IrExprKind::Block {
                        stmts: vec![bind],
                        expr: Some(Box::new(arm.body.clone())),
                    },
                    ty: ty.clone(),
                    span: arm.body.span.clone(),
                    def_id: None,
                });
            }
        }
    }
    None
}

fn reduce_let_bound_known_ctor_match(e: &mut IrExpr) -> bool {
    use almide_ir::{IrStmtKind, Mutability};
    let IrExprKind::Block { stmts, expr: Some(tail) } = &e.kind else { return false };
    let Some(last) = stmts.last() else { return false };
    let IrStmtKind::Bind { var, mutability: Mutability::Let, value, .. } = &last.kind else {
        return false;
    };
    if known_ctor(value).is_none() {
        return false;
    }
    let IrExprKind::Match { subject, arms } = &tail.kind else { return false };
    if !matches!(subject.kind, IrExprKind::Var { id } if id == *var)
        || count_var_uses(tail, *var) != 1
    {
        return false;
    }
    let (hoisted, ctor) = match known_ctor(value) {
        Some(KnownCtor::Ok(p) | KnownCtor::Err(p))
            if !known_ctor_payload_inert(p) && matches!(p.ty, Ty::Unit) =>
        {
            let t = VarId(crate::lower::desugar_var_seed());
            let bind = almide_ir::IrStmt {
                kind: IrStmtKind::Bind { var: t, mutability: Mutability::Let, ty: p.ty.clone(), value: p.clone() },
                span: p.span.clone(),
            };
            let t_ref = IrExpr { kind: IrExprKind::Var { id: t }, ty: p.ty.clone(), span: p.span.clone(), def_id: None };
            let kind = match &value.kind {
                IrExprKind::ResultOk { .. } => IrExprKind::ResultOk { expr: Box::new(t_ref) },
                _ => IrExprKind::ResultErr { expr: Box::new(t_ref) },
            };
            (Some(bind), IrExpr { kind, ..value.clone() })
        }
        _ => (None, value.clone()),
    };
    let Some(reduced) = reduce_known_ctor_match(&ctor, arms, &tail.ty) else { return false };
    let IrExprKind::Block { stmts, expr } = &mut e.kind else { return false };
    stmts.pop();
    stmts.extend(hoisted);
    *expr = Some(Box::new(reduced));
    true
}

fn has_known_ctor_subject(body: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.0 {
                return;
            }
            match &e.kind {
                IrExprKind::Match { subject, .. } if known_ctor(subject).is_some() => self.0 = true,
                IrExprKind::Block { stmts, expr: Some(tail) } => {
                    let bound_ctor = stmts.last().is_some_and(|s| {
                        matches!(&s.kind, almide_ir::IrStmtKind::Bind { value, .. } if known_ctor(value).is_some())
                    });
                    if bound_ctor && matches!(tail.kind, IrExprKind::Match { .. }) {
                        self.0 = true;
                    }
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut s = Scan(false);
    s.visit_expr(body);
    s.0
}

/// Case-of-known-constructor: a `match` whose subject is a `Result` LITERAL
/// (`ok(e)` / `err(e)`) over an inert payload selects its arm statically,
/// so it is `{ let x = e; <that arm> }`. The C-132 err carrier (#2917) makes this
/// shape out of every raise inside a `!` continuation: `err((m, b))!` desugars to
/// `match err((m, b)) { ok(v) => <continuation>, err(x) => err(x) }`, whose dead
/// Ok arm still holds the continuation and walled the heap-result match. The
/// payload is evaluated exactly once on both sides (the subject evaluates it
/// before any arm runs); only a dead arm is removed. An arm that refines the
/// payload, or a guard on the selected arm, declines. Runs in the shared chain.
pub fn desugar_known_ctor_match(body: &IrExpr) -> Option<IrExpr> {
    if !has_known_ctor_subject(body) {
        return None;
    }
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    struct V {
        changed: bool,
    }
    impl IrMutVisitor for V {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            if let IrExprKind::Match { subject, arms } = &e.kind {
                if let Some(r) = reduce_known_ctor_match(subject, arms, &e.ty) {
                    *e = r;
                    self.changed = true;
                }
            } else if reduce_let_bound_known_ctor_match(e) {
                self.changed = true;
            }
        }
    }
    let mut v = V { changed: false };
    let mut out = body.clone();
    v.visit_expr_mut(&mut out);
    v.changed.then_some(out)
}

fn is_unit_read_stmt(s: &almide_ir::IrStmt) -> bool {
    matches!(&s.kind, almide_ir::IrStmtKind::Expr { expr }
        if matches!(expr.ty, Ty::Unit)
            && matches!(expr.kind, IrExprKind::Unit | IrExprKind::Var { .. }))
}

/// Drop every statement that only reads a Unit value — `{ (); ok(()) }` is
/// `ok(())`, and `{ let u = println(..); u; ok(()) }` is `{ let u = println(..);
/// ok(()) }` — and unwrap a block left with no statements. Reading a Unit value
/// has no effect and owns nothing. A Unit effect fn's `()` tail and the `!`
/// desugar's `ok(u) => { u; ok(()) }` arm leave these inside a heap-result `if`
/// arm (#3121), where the arm lowering keys on the concrete tail kind.
pub fn desugar_drop_unit_read_stmts(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.0 {
                return;
            }
            if let IrExprKind::Block { stmts, expr: Some(_) } = &e.kind {
                if stmts.iter().any(is_unit_read_stmt) {
                    self.0 = true;
                    return;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut scan = Scan(false);
    scan.visit_expr(body);
    if !scan.0 {
        return None;
    }
    struct V;
    impl IrMutVisitor for V {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Block { stmts, expr: Some(tail) } = &mut e.kind else { return };
            stmts.retain(|s| !is_unit_read_stmt(s));
            if stmts.is_empty() {
                let t = (**tail).clone();
                *e = t;
            }
        }
    }
    let mut out = body.clone();
    V.visit_expr_mut(&mut out);
    Some(out)
}

fn absorb_unwrap_or_block_operand(e: &mut IrExpr) -> bool {
    let IrExprKind::UnwrapOr { expr, .. } = &mut e.kind else { return false };
    let IrExprKind::Block { stmts, expr: Some(tail) } = &mut expr.kind else { return false };
    if stmts.is_empty() {
        return false;
    }
    let hoisted = std::mem::take(stmts);
    let tail = (**tail).clone();
    **expr = tail;
    let ty = e.ty.clone();
    let span = e.span.clone();
    let inner = std::mem::replace(
        e,
        IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
    );
    *e = IrExpr {
        kind: IrExprKind::Block { stmts: hoisted, expr: Some(Box::new(inner)) },
        ty,
        span,
        def_id: None,
    };
    true
}

fn bind_earlier_call_operands(
    all: &mut [IrExpr],
    bi: usize,
    vt: &mut almide_ir::VarTable,
) -> Option<Vec<almide_ir::IrStmt>> {
    use almide_ir::{IrStmt, IrStmtKind, Mutability};
    let (args, rest) = all.split_at_mut(bi);
    let written = stmts_written_vars(&rest[0]);
    let mut plan = Vec::with_capacity(args.len());
    for a in args.iter() {
        let (reads_written, calls) = part_reads_and_calls(a, &written);
        let bind = match &a.kind {
            IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::Unit => false,
            IrExprKind::Var { .. } => reads_written,
            IrExprKind::Call { .. } | IrExprKind::StringInterp { .. } => true,
            _ if !crate::lower::is_heap_ty(&a.ty) => reads_written || calls,
            _ => return None,
        };
        plan.push(bind);
    }
    let mut binds = Vec::new();
    for (a, bind) in args.iter_mut().zip(plan) {
        if !bind {
            continue;
        }
        let ty = a.ty.clone();
        let span = a.span;
        let var = vt.alloc(almide_base::intern::sym("__arg"), ty.clone(), Mutability::Let, None);
        let value = std::mem::replace(
            a,
            IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None },
        );
        binds.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span });
    }
    Some(binds)
}
