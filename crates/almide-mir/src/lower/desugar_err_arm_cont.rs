// An `err(..)` arm of a `let`-bound match on the fn-body tail chain (#4640),
// on the certified native render. include!-spliced from mod_c_tail.rs.
//
// The checker joins a match arm written `err(e)` as `Never`: in
// `let x = match s { some(v) => v, none => err("no x") }` the second arm is an
// early return of the enclosing fn. On the fn-body tail chain that return is
// expressible with no new control flow, as `desugar_fn_body_guards` does for
// `guard`: the rest of the block moves into the one arm that continues.
//
// ```text
// { s1; let x = match s { p => v, q => err(e) }; rest; tail }
//   ≡  { s1; match s { p => { let x = v; rest; tail }, q => err(e) } }
// ```
//
// Exact because the continuation of a fn-tail bind is the fn tail, and only
// when exactly one arm continues (the rest is moved, never copied). Nothing
// is allocated: the earlier `!` form of the same match built an `ok(v)` block
// per call and ran slower than the standard codegen. The rewrite recurses
// into the continuation and into tail `if`/`match` arms, never into loops,
// nested statements or lambdas, whose `err(..)` arm leaves a different scope.
//
// The same match written as a call argument on that chain is bound by a `let`
// first, with the arguments to its left, in their order (#5252):
//
// ```text
// f(a(), match s { p => v, q => err(e) })
//   ≡  { let t0 = a(); let t1 = match s { p => v, q => err(e) }; f(t0, t1) }
// ```

/// Restructure the fn-tail err-arm binds of `body`, a fn declared `ret`.
pub(crate) fn desugar_err_arm_continuations(body: &IrExpr, ret: &Ty) -> Option<IrExpr> {
    if !crate::lower::owned_tco_slots() || !ret.is_result() {
        return None;
    }
    let mut changed = false;
    let out = err_arm_tail(body.clone(), ret, &mut changed);
    changed.then_some(out)
}

fn err_arm_tail(e: IrExpr, ret: &Ty, changed: &mut bool) -> IrExpr {
    // A tail typed other than the declared Result (a lifted effect fn's
    // payload-typed tail) has no `err(..)` value of its own type.
    if e.ty != *ret {
        return e;
    }
    let IrExpr { kind, ty, span, def_id } = e;
    let kind = match kind {
        IrExprKind::Block { stmts, expr } => return err_arm_block(stmts, expr, IrExpr { kind: IrExprKind::Unit, ty, span, def_id }, ret, changed),
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond,
            then: Box::new(err_arm_tail(*then, ret, changed)),
            else_: Box::new(err_arm_tail(*else_, ret, changed)),
        },
        IrExprKind::Match { subject, arms } => IrExprKind::Match {
            subject,
            arms: arms
                .into_iter()
                .map(|a| almide_ir::IrMatchArm { body: err_arm_tail(a.body, ret, changed), ..a })
                .collect(),
        },
        other => {
            let mut e = IrExpr { kind: other, ty, span, def_id };
            let mut binds = Vec::new();
            bind_err_arm_args(&mut e, &mut binds);
            if binds.is_empty() {
                return e;
            }
            let shell = IrExpr { kind: IrExprKind::Unit, ..e.clone() };
            return err_arm_block(binds, Some(Box::new(e)), shell, ret, changed);
        }
    };
    IrExpr { kind, ty, span, def_id }
}

/// `e` is a match whose `err(..)` arm leaves the fn, or evaluates one as a call
/// argument, an operand or an `ok(..)` payload.
fn holds_err_arm_match(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Match { .. } => continuing_arm(&e.ty, e).is_some(),
        IrExprKind::Call { target: CallTarget::Named { .. } | CallTarget::Module { .. }, args, .. } => {
            args.iter().any(holds_err_arm_match)
        }
        // The right side of `and` / `or` runs only sometimes.
        IrExprKind::BinOp { op: almide_ir::BinOp::And | almide_ir::BinOp::Or, .. } => false,
        IrExprKind::BinOp { left, right, .. } => holds_err_arm_match(left) || holds_err_arm_match(right),
        IrExprKind::ResultOk { expr } => holds_err_arm_match(expr),
        _ => false,
    }
}

/// Bind every err-arm match `e` evaluates as an argument to a fresh `let` in
/// `binds`, and before it each argument to its left that is not a name or a
/// literal, so everything still runs left to right. `e` reads the names. A
/// match that writes a variable is left: a name to its left would be read
/// after the write.
fn bind_err_arm_args(e: &mut IrExpr, binds: &mut Vec<IrStmt>) {
    if !holds_err_arm_match(e) {
        return;
    }
    let mut args: Vec<&mut IrExpr> = match &mut e.kind {
        IrExprKind::ResultOk { expr } => vec![&mut **expr],
        IrExprKind::Call { args, .. } => args.iter_mut().collect(),
        IrExprKind::BinOp { left, right, .. } => vec![&mut **left, &mut **right],
        _ => return,
    };
    let Some(last) = args.iter().rposition(|a| holds_err_arm_match(a)) else { return };
    if args[..=last].iter().any(|a| !stmts_written_vars(a).is_empty()) {
        return;
    }
    for (i, a) in args[..=last].iter_mut().enumerate() {
        bind_err_arm_arg(a, binds);
        let named = matches!(
            a.kind,
            IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
                | IrExprKind::LitBool { .. } | IrExprKind::LitStr { .. } | IrExprKind::Unit
                | IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. }
        );
        if i < last && !named {
            bind_to_name(a, binds);
        }
    }
}

fn bind_err_arm_arg(a: &mut IrExpr, binds: &mut Vec<IrStmt>) {
    if continuing_arm(&a.ty, a).is_some() {
        bind_to_name(a, binds);
    } else if holds_err_arm_match(a) {
        bind_err_arm_args(a, binds);
    }
}

/// `let t = a` in `binds`; `a` becomes `t`.
fn bind_to_name(a: &mut IrExpr, binds: &mut Vec<IrStmt>) {
    let var = VarId(crate::lower::desugar_var_seed());
    let name = IrExpr { kind: IrExprKind::Var { id: var }, ty: a.ty.clone(), span: a.span, def_id: None };
    let value = std::mem::replace(a, name);
    binds.push(IrStmt {
        span: value.span,
        kind: IrStmtKind::Bind { var, mutability: almide_ir::Mutability::Let, ty: value.ty.clone(), value },
    });
}

/// One fn-tail block (`shell` carries its type, span and def id).
fn err_arm_block(stmts: Vec<IrStmt>, expr: Option<Box<IrExpr>>, shell: IrExpr, ret: &Ty, changed: &mut bool) -> IrExpr {
    let block = |stmts, expr| IrExpr { kind: IrExprKind::Block { stmts, expr }, ..shell.clone() };
    let mut before = Vec::with_capacity(stmts.len());
    let mut named = Vec::with_capacity(stmts.len());
    for mut stmt in stmts {
        if let IrStmtKind::Bind { value, .. } | IrStmtKind::Expr { expr: value } = &mut stmt.kind {
            bind_err_arm_args(value, &mut named);
        }
        named.push(stmt);
    }
    let mut iter = named.into_iter();
    while let Some(stmt) = iter.next() {
        let arm = if let IrStmtKind::Bind { ty, value, .. } = &stmt.kind { continuing_arm(ty, value) } else { None };
        let Some(k) = arm else {
            before.push(stmt);
            continue;
        };
        let IrStmtKind::Bind { var, mutability, ty: bind_ty, value } = stmt.kind else { unreachable!() };
        let IrExprKind::Match { subject, arms } = value.kind else { unreachable!() };
        *changed = true;
        let rest: Vec<IrStmt> = iter.collect();
        let arms = arms
            .into_iter()
            .enumerate()
            .map(|(i, a)| {
                let body = if i == k {
                    let bind = IrStmt {
                        kind: IrStmtKind::Bind { var, mutability, ty: bind_ty.clone(), value: a.body },
                        span: stmt.span,
                    };
                    let cont = block(std::iter::once(bind).chain(rest.iter().cloned()).collect(), expr.clone());
                    err_arm_tail(cont, ret, changed)
                } else {
                    // The `err(..)` arm, now the block's own value.
                    IrExpr { ty: ret.clone(), ..a.body }
                };
                almide_ir::IrMatchArm { body, ..a }
            })
            .collect();
        let matched = IrExpr {
            kind: IrExprKind::Match { subject, arms },
            ty: ret.clone(),
            span: value.span,
            def_id: None,
        };
        return block(before, Some(Box::new(matched)));
    }
    let expr = expr.map(|t| Box::new(err_arm_tail(*t, ret, changed)));
    block(before, expr)
}

/// The index of the one arm that continues, when `value`, read at type `ty`, is
/// a non-Result guard-free match whose every other arm is a bare `err(..)`.
fn continuing_arm(ty: &Ty, value: &IrExpr) -> Option<usize> {
    let IrExprKind::Match { arms, .. } = &value.kind else { return None };
    if ty.is_result() || arms.iter().any(|a| a.guard.is_some()) {
        return None;
    }
    let mut cont = arms.iter().enumerate().filter(|(_, a)| !matches!(a.body.kind, IrExprKind::ResultErr { .. }));
    let (k, _) = cont.next()?;
    (cont.next().is_none() && arms.len() > 1).then_some(k)
}
