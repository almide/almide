pub(crate) fn desugar_err_arm_continuations(body: &IrExpr, ret: &Ty) -> Option<IrExpr> {
    if !crate::lower::owned_tco_slots() || !ret.is_result() {
        return None;
    }
    let mut changed = false;
    let out = err_arm_tail(body.clone(), ret, &mut changed);
    changed.then_some(out)
}

fn err_arm_tail(e: IrExpr, ret: &Ty, changed: &mut bool) -> IrExpr {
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

fn holds_err_arm_match(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Match { .. } => continuing_arm(&e.ty, e).is_some(),
        IrExprKind::Call { target: CallTarget::Named { .. } | CallTarget::Module { .. }, args, .. } => {
            args.iter().any(holds_err_arm_match)
        }
        IrExprKind::BinOp { op: almide_ir::BinOp::And | almide_ir::BinOp::Or, .. } => false,
        IrExprKind::BinOp { left, right, .. } => holds_err_arm_match(left) || holds_err_arm_match(right),
        IrExprKind::ResultOk { expr } => holds_err_arm_match(expr),
        _ => false,
    }
}

fn bind_err_arm_args(e: &mut IrExpr, binds: &mut Vec<IrStmt>) {
    if !holds_err_arm_match(e) {
        return;
    }
    let lent = match &e.kind {
        IrExprKind::Call { target, .. } => lent_positions(target),
        _ => Vec::new(),
    };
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
        if i < last && !named && !(lent.contains(&i) && almide_ir::exit_anf::settle_place(a, &mut |index| bind_to_name(index, binds))) {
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

fn bind_to_name(a: &mut IrExpr, binds: &mut Vec<IrStmt>) {
    let var = VarId(crate::lower::desugar_var_seed());
    let name = IrExpr { kind: IrExprKind::Var { id: var }, ty: a.ty.clone(), span: a.span, def_id: None };
    let value = std::mem::replace(a, name);
    binds.push(IrStmt {
        span: value.span,
        kind: IrStmtKind::Bind { var, mutability: almide_ir::Mutability::Let, ty: value.ty.clone(), value },
    });
}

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

fn continuing_arm(ty: &Ty, value: &IrExpr) -> Option<usize> {
    let IrExprKind::Match { arms, .. } = &value.kind else { return None };
    if ty.is_result() || arms.iter().any(|a| a.guard.is_some()) {
        return None;
    }
    let mut cont = arms.iter().enumerate().filter(|(_, a)| !matches!(a.body.kind, IrExprKind::ResultErr { .. }));
    let (k, _) = cont.next()?;
    (cont.next().is_none() && arms.len() > 1).then_some(k)
}
