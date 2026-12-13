fn list_first_subject_var(subject: &IrExpr) -> Option<(VarId, Ty)> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } =
        &subject.kind
    else {
        return None;
    };
    if module.as_str() != "list" || func.as_str() != "first" || args.len() != 1 {
        return None;
    }
    let IrExprKind::Var { id } = &args[0].kind else { return None };
    Some((*id, subject.ty.clone()))
}

fn every_self_call_advances_by_one(fn_name: &str, body: &IrExpr, ci: usize, cs_var: VarId) -> bool {
    use almide_ir::visit::IrVisitor;
    struct W<'a> {
        fn_name: &'a str,
        ci: usize,
        cs_var: VarId,
        ok: bool,
        any: bool,
    }
    impl W<'_> {
        fn is_drop1(&self, e: &IrExpr) -> bool {
            matches!(&e.kind, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                if module.as_str() == "list" && func.as_str() == "drop" && args.len() == 2
                    && matches!(&args[0].kind, IrExprKind::Var { id } if *id == self.cs_var)
                    && matches!(&args[1].kind, IrExprKind::LitInt { value: 1 }))
        }
    }
    impl IrVisitor for W<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind {
                if name.as_str() == self.fn_name {
                    self.any = true;
                    if self.ci >= args.len() || !self.is_drop1(&args[self.ci]) {
                        self.ok = false;
                    }
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut w = W { fn_name, ci, cs_var, ok: true, any: false };
    w.visit_expr(body);
    w.ok && w.any
}

#[allow(clippy::type_complexity)]
fn split_option_match_arms(
    arms: &[almide_ir::IrMatchArm],
) -> Option<(&IrExpr, (&IrExpr, Option<(VarId, Ty)>))> {
    use almide_ir::IrPattern;
    let mut none_body: Option<&IrExpr> = None;
    let mut some_body: Option<(&IrExpr, Option<(VarId, Ty)>)> = None;
    for arm in arms {
        if arm.guard.is_some() {
            return None;
        }
        match &arm.pattern {
            IrPattern::None | IrPattern::Wildcard if none_body.is_none() => {
                none_body = Some(&arm.body)
            }
            IrPattern::Some { inner } if some_body.is_none() => {
                let bind = match inner.as_ref() {
                    IrPattern::Bind { var, ty } => Some((*var, ty.clone())),
                    IrPattern::Wildcard => None,
                    _ => return None,
                };
                some_body = Some((&arm.body, bind));
            }
            _ => return None,
        }
    }
    Some((none_body?, some_body?))
}

fn retarget_module_call_to_len(subject: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Call { target: CallTarget::Module { module, def_id, .. }, args, type_args } =
        &subject.kind
    else {
        return None;
    };
    Some(tco_ir(
        IrExprKind::Call {
            target: CallTarget::Module {
                module: *module,
                func: almide_lang::intern::sym("len"),
                def_id: *def_id,
            },
            args: args.clone(),
            type_args: type_args.clone(),
        },
        Ty::Int,
    ))
}

fn try_list_iter_rewrite(
    fn_name: &str,
    body: &IrExpr,
    params: &[almide_ir::IrParam],
    fresh: u32,
) -> Option<(IrExpr, VarId, usize)> {
    let IrExprKind::Match { subject, arms } = &body.kind else { return None };
    if arms.len() != 2 {
        return None;
    }
    let (cs_var, first_ty) = list_first_subject_var(subject)?;
    let ci = params.iter().position(|p| p.var == cs_var)?;
    if !is_heap_ty(&params[ci].ty) {
        return None;
    }
    if !every_self_call_advances_by_one(fn_name, body, ci, cs_var) {
        return None;
    }
    let (none_body, (some_body, ch_bind)) = split_option_match_arms(arms)?;
    let idx = VarId(fresh);
    let elem_ty = match &first_ty {
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a) if a.len() == 1 => {
            a[0].clone()
        }
        _ => return None,
    };
    let len_call = retarget_module_call_to_len(subject)?;
    let cond = tco_ir(
        IrExprKind::BinOp {
            op: almide_ir::BinOp::Lt,
            left: Box::new(tco_ir(IrExprKind::Var { id: idx }, Ty::Int)),
            right: Box::new(len_call),
        },
        Ty::Bool,
    );
    let mut then_stmts: Vec<IrStmt> = Vec::new();
    if let Some((ch_var, ch_ty)) = ch_bind {
        let elem = tco_ir(
            IrExprKind::IndexAccess {
                object: Box::new(tco_ir(IrExprKind::Var { id: cs_var }, params[ci].ty.clone())),
                index: Box::new(tco_ir(IrExprKind::Var { id: idx }, Ty::Int)),
            },
            elem_ty,
        );
        then_stmts.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: ch_var,
                mutability: almide_ir::Mutability::Let,
                ty: ch_ty,
                value: elem,
            },
            span: None,
        });
    }
    let then_expr = tco_ir(
        IrExprKind::Block { stmts: then_stmts, expr: Some(Box::new(some_body.clone())) },
        body.ty.clone(),
    );
    let new_body = tco_ir(
        IrExprKind::If {
            cond: Box::new(cond),
            then: Box::new(then_expr),
            else_: Box::new(none_body.clone()),
        },
        body.ty.clone(),
    );
    Some((new_body, idx, ci))
}

fn loop_uw_node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn loop_uw_err_arm(ef: VarId, ev: VarId, err_ty: &Ty, x_ty: &Ty, nv: &mut u32) -> almide_ir::IrMatchArm {
    let x = VarId(*nv);
    *nv += 1;
    let set_flag = IrStmt {
        kind: IrStmtKind::Assign {
            var: ef,
            value: loop_uw_node(IrExprKind::LitBool { value: true }, Ty::Bool),
        },
        span: None,
    };
    let owned = if x_ty == err_ty {
        loop_uw_node(
            IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                left: Box::new(loop_uw_node(IrExprKind::Var { id: x }, err_ty.clone())),
                right: Box::new(loop_uw_node(
                    IrExprKind::LitStr { value: String::new() },
                    Ty::String,
                )),
            },
            err_ty.clone(),
        )
    } else {
        loop_uw_err_conversion(x, x_ty, err_ty).expect("admitted by loop_uw_err_admits")
    };
    let set_val = IrStmt {
        kind: IrStmtKind::Assign { var: ev, value: owned },
        span: None,
    };
    almide_ir::IrMatchArm {
        pattern: almide_ir::IrPattern::Err {
            inner: Box::new(almide_ir::IrPattern::Bind { var: x, ty: x_ty.clone() }),
        },
        guard: None,
        body: loop_uw_node(
            IrExprKind::Block { stmts: vec![set_flag, set_val], expr: None },
            Ty::Unit,
        ),
    }
}

fn loop_uw_err_conversion(x: VarId, x_ty: &Ty, err_ty: &Ty) -> Option<IrExpr> {
    if !matches!(err_ty, Ty::String) || !is_heap_ty(x_ty) {
        return None;
    }
    let at = loop_uw_node(IrExprKind::Unit, Ty::Unit);
    let_unwrap_err_payload(&at, x, x_ty, err_ty)
}

fn loop_uw_err_admits(inner: &IrExpr, err_ty: &Ty) -> Option<Ty> {
    let x_ty = inner.ty.result_err_ty()?;
    if &x_ty == err_ty || loop_uw_err_conversion(VarId(0), &x_ty, err_ty).is_some() {
        Some(x_ty)
    } else {
        None
    }
}

fn loop_uw_unwrap_stmt(s: &IrStmt, err_ty: &Ty) -> Option<(almide_ir::IrPattern, IrExpr, Ty)> {
    use almide_lang::types::constructor::TypeConstructorId;
    let (ok_pat, inner): (almide_ir::IrPattern, IrExpr) = match &s.kind {
        IrStmtKind::Bind { var, ty, value, .. } => match &value.kind {
            IrExprKind::Unwrap { expr } => {
                (almide_ir::IrPattern::Bind { var: *var, ty: ty.clone() }, (**expr).clone())
            }
            _ => return None,
        },
        IrStmtKind::Expr { expr } => match &expr.kind {
            IrExprKind::Unwrap { expr: inner } => {
                (almide_ir::IrPattern::Wildcard, (**inner).clone())
            }
            _ => return None,
        },
        _ => return None,
    };
    match &inner.ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => {
            let x_ty = loop_uw_err_admits(&inner, err_ty)?;
            Some((ok_pat, inner, x_ty))
        }
        _ => None,
    }
}

fn loop_uw_split_destructure(s: &IrStmt, nv: &mut u32) -> Option<[IrStmt; 2]> {
    let IrStmtKind::BindDestructure { pattern, value } = &s.kind else { return None };
    if !matches!(value.kind, IrExprKind::Unwrap { .. }) {
        return None;
    }
    let tmp = VarId(*nv);
    *nv += 1;
    let bind = IrStmtKind::Bind {
        var: tmp,
        mutability: almide_ir::Mutability::Let,
        ty: value.ty.clone(),
        value: value.clone(),
    };
    let payload = loop_uw_node(IrExprKind::Var { id: tmp }, value.ty.clone());
    let destructure = IrStmtKind::BindDestructure { pattern: pattern.clone(), value: payload };
    Some([bind, destructure].map(|kind| IrStmt { kind, span: s.span }))
}

fn expr_has_value_exit(e: &IrExpr, vx: Option<(VarId, VarId, &Ty)>) -> bool {
    let Some((_, _, ret_ty)) = vx else { return false };
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct S<'a> {
        ret_ty: &'a Ty,
        found: bool,
    }
    impl IrVisitor for S<'_> {
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Guard { else_, .. } = &s.kind {
                if else_.ty == *self.ret_ty {
                    self.found = true;
                }
            }
            almide_ir::visit::walk_stmt(self, s);
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::If { else_, .. } = &e.kind {
                if else_.ty == *self.ret_ty && e.ty == Ty::Unit {
                    self.found = true;
                }
            }
            if matches!(&e.kind, IrExprKind::ForIn { .. } | IrExprKind::While { .. }) {
                return;
            }
            walk_expr(self, e);
        }
    }
    let mut s = S { ret_ty, found: false };
    s.visit_expr(e);
    s.found
}

#[derive(Copy, Clone)]
struct UwEnv<'a> {
    ef: VarId,
    ev: VarId,
    err_ty: &'a Ty,
    vx: Option<(VarId, VarId, &'a Ty)>,
}

enum UwStep {
    Rewritten(IrExpr),
    Decline,
    NotHere,
}

fn loop_uw_rewrite(e: &IrExpr, env: UwEnv<'_>, nv: &mut u32) -> Option<IrExpr> {
    if !expr_has_unwrap(e) && !expr_has_value_exit(e, env.vx) {
        return Some(e.clone());
    }
    if let Some(bound) = desugar_callarg_unwrap(e, nv) {
        return loop_uw_rewrite(&bound, env, nv);
    }
    match &e.kind {
        IrExprKind::Block { stmts, expr: tail } => loop_uw_rewrite_block(stmts, tail, env, nv),
        IrExprKind::If { cond, then, else_ } => {
            if expr_has_unwrap(cond) {
                return None;
            }
            match loop_uw_if_value_exit(e, (cond.as_ref(), then.as_ref(), else_.as_ref()), env, nv) {
                UwStep::Rewritten(out) => return Some(out),
                UwStep::Decline => return None,
                UwStep::NotHere => {}
            }
            let nt = loop_uw_rewrite(then, env, nv)?;
            let ne = loop_uw_rewrite(else_, env, nv)?;
            Some(loop_uw_node(
                IrExprKind::If { cond: cond.clone(), then: Box::new(nt), else_: Box::new(ne) },
                e.ty.clone(),
            ))
        }
        IrExprKind::Match { subject, arms } => {
            loop_uw_rewrite_match(subject, arms, e.ty.clone(), env, nv)
        }
        IrExprKind::Unwrap { expr } => loop_uw_trailing_unwrap(expr, env, nv),
        _ => None,
    }
}

fn loop_uw_rewrite_match(
    subject: &IrExpr,
    arms: &[almide_ir::IrMatchArm],
    ty: Ty,
    env: UwEnv<'_>,
    nv: &mut u32,
) -> Option<IrExpr> {
    if expr_has_unwrap(subject) {
        return None;
    }
    let mut new_arms = Vec::with_capacity(arms.len());
    for a in arms {
        if a.guard.as_ref().is_some_and(expr_has_unwrap) {
            return None;
        }
        let nb = loop_uw_rewrite(&a.body, env, nv)?;
        new_arms.push(almide_ir::IrMatchArm {
            pattern: a.pattern.clone(),
            guard: a.guard.clone(),
            body: nb,
        });
    }
    Some(loop_uw_node(
        IrExprKind::Match { subject: Box::new(subject.clone()), arms: new_arms },
        ty,
    ))
}

fn loop_uw_rewrite_block(
    stmts: &[IrStmt],
    tail: &Option<Box<IrExpr>>,
    env: UwEnv<'_>,
    nv: &mut u32,
) -> Option<IrExpr> {
    match loop_uw_guard_value_exit(stmts, tail, env, nv) {
        UwStep::Rewritten(out) => return Some(out),
        UwStep::Decline => return None,
        UwStep::NotHere => {}
    }
    match loop_uw_direct_unwrap(stmts, tail, env, nv) {
        UwStep::Rewritten(out) => return Some(out),
        UwStep::Decline => return None,
        UwStep::NotHere => {}
    }
    match loop_uw_branch_stmt_then_rest(stmts, tail, env, nv) {
        UwStep::Rewritten(out) => return Some(out),
        UwStep::Decline => return None,
        UwStep::NotHere => {}
    }
    if let Some(t) = tail {
        if stmts.iter().all(|s| !stmt_has_unwrap(s)) {
            let nt = loop_uw_rewrite(t, env, nv)?;
            return Some(loop_uw_node(
                IrExprKind::Block { stmts: stmts.to_vec(), expr: Some(Box::new(nt)) },
                Ty::Unit,
            ));
        }
        return None;
    }
    let last = stmts.len().checked_sub(1)?;
    if stmts[..last].iter().any(stmt_has_unwrap) {
        return None;
    }
    if let IrStmtKind::Expr { expr } = &stmts[last].kind {
        let ne = loop_uw_rewrite(expr, env, nv)?;
        let mut ns = stmts[..last].to_vec();
        ns.push(IrStmt { kind: IrStmtKind::Expr { expr: ne }, span: stmts[last].span.clone() });
        return Some(loop_uw_node(IrExprKind::Block { stmts: ns, expr: None }, Ty::Unit));
    }
    None
}

fn loop_uw_branch_stmt_then_rest(
    stmts: &[IrStmt],
    tail: &Option<Box<IrExpr>>,
    env: UwEnv<'_>,
    nv: &mut u32,
) -> UwStep {
    let Some(i) = stmts.iter().position(stmt_has_unwrap) else { return UwStep::NotHere };
    if i + 1 == stmts.len() && tail.is_none() {
        return UwStep::NotHere;
    }
    let IrStmtKind::Expr { expr } = &stmts[i].kind else { return UwStep::NotHere };
    let Some(branch) = loop_uw_rewrite(expr, env, nv) else { return UwStep::Decline };
    let rest = loop_uw_node(
        IrExprKind::Block { stmts: stmts[i + 1..].to_vec(), expr: tail.clone() },
        Ty::Unit,
    );
    let Some(rest2) = loop_uw_rewrite(&rest, env, nv) else { return UwStep::Decline };
    let guarded = loop_uw_node(
        IrExprKind::If {
            cond: Box::new(not_exited_cond(env.ef, env.vx.map(|(vf, _, _)| vf))),
            then: Box::new(rest2),
            else_: Box::new(loop_uw_node(IrExprKind::Unit, Ty::Unit)),
        },
        Ty::Unit,
    );
    let mut ns = stmts[..i].to_vec();
    ns.push(IrStmt { kind: IrStmtKind::Expr { expr: branch }, span: stmts[i].span.clone() });
    UwStep::Rewritten(loop_uw_node(
        IrExprKind::Block { stmts: ns, expr: Some(Box::new(guarded)) },
        Ty::Unit,
    ))
}

fn loop_uw_value_exit_block(vf: VarId, vres: VarId, payload: IrExpr) -> IrExpr {
    let set_res = IrStmt { kind: IrStmtKind::Assign { var: vres, value: payload }, span: None };
    let set_flag = IrStmt {
        kind: IrStmtKind::Assign {
            var: vf,
            value: loop_uw_node(IrExprKind::LitBool { value: true }, Ty::Bool),
        },
        span: None,
    };
    loop_uw_node(IrExprKind::Block { stmts: vec![set_res, set_flag], expr: None }, Ty::Unit)
}

fn loop_uw_guard_value_exit(
    stmts: &[IrStmt],
    tail: &Option<Box<IrExpr>>,
    env: UwEnv<'_>,
    nv: &mut u32,
) -> UwStep {
    let Some((vf, vres, ret_ty)) = env.vx else { return UwStep::NotHere };
    for (i, s) in stmts.iter().enumerate() {
        let IrStmtKind::Guard { cond, else_ } = &s.kind else { continue };
        if else_.ty != *ret_ty {
            continue;
        }
        if expr_has_unwrap(cond) || expr_has_unwrap(else_) {
            return UwStep::Decline;
        }
        let payload = match &else_.kind {
            IrExprKind::ResultOk { expr } if !is_heap_ty(&expr.ty) => (**expr).clone(),
            _ => return UwStep::Decline,
        };
        if stmts[..i].iter().any(stmt_has_unwrap) {
            return UwStep::Decline;
        }
        let rest = loop_uw_node(
            IrExprKind::Block { stmts: stmts[i + 1..].to_vec(), expr: tail.clone() },
            Ty::Unit,
        );
        let Some(then_b) = loop_uw_rewrite(&rest, env, nv) else { return UwStep::Decline };
        let ne = loop_uw_value_exit_block(vf, vres, payload);
        let g = loop_uw_node(
            IrExprKind::If {
                cond: Box::new(cond.clone()),
                then: Box::new(then_b),
                else_: Box::new(ne),
            },
            Ty::Unit,
        );
        return UwStep::Rewritten(loop_uw_node(
            IrExprKind::Block { stmts: stmts[..i].to_vec(), expr: Some(Box::new(g)) },
            Ty::Unit,
        ));
    }
    UwStep::NotHere
}

fn loop_uw_direct_unwrap(
    stmts: &[IrStmt],
    tail: &Option<Box<IrExpr>>,
    env: UwEnv<'_>,
    nv: &mut u32,
) -> UwStep {
    for (i, s) in stmts.iter().enumerate() {
        if let Some(split) = loop_uw_split_destructure(s, nv) {
            let stmts = [&stmts[..i], &split[..], &stmts[i + 1..]].concat();
            return loop_uw_direct_unwrap(&stmts, tail, env, nv);
        }
        if let Some(stmts) = loop_uw_bound_branch_continuation(stmts, i, tail) {
            if stmts[..i].iter().any(stmt_has_unwrap) {
                return UwStep::Decline;
            }
            return match loop_uw_rewrite_block(&stmts, &None, env, nv) {
                Some(out) => UwStep::Rewritten(out),
                None => UwStep::Decline,
            };
        }
        let Some((ok_pat, inner, x_ty)) = loop_uw_unwrap_stmt(s, env.err_ty) else { continue };
        if stmts[..i].iter().any(stmt_has_unwrap) {
            return UwStep::Decline;
        }
        let rest = loop_uw_node(
            IrExprKind::Block { stmts: stmts[i + 1..].to_vec(), expr: tail.clone() },
            Ty::Unit,
        );
        let Some(rest2) = loop_uw_rewrite(&rest, env, nv) else { return UwStep::Decline };
        let ok_arm = almide_ir::IrMatchArm {
            pattern: almide_ir::IrPattern::Ok { inner: Box::new(ok_pat) },
            guard: None,
            body: rest2,
        };
        let err_arm = loop_uw_err_arm(env.ef, env.ev, env.err_ty, &x_ty, nv);
        let m = loop_uw_node(
            IrExprKind::Match { subject: Box::new(inner), arms: vec![ok_arm, err_arm] },
            Ty::Unit,
        );
        return UwStep::Rewritten(loop_uw_node(
            IrExprKind::Block { stmts: stmts[..i].to_vec(), expr: Some(Box::new(m)) },
            Ty::Unit,
        ));
    }
    UwStep::NotHere
}

fn loop_uw_if_value_exit(
    e: &IrExpr,
    parts: (&IrExpr, &IrExpr, &IrExpr),
    env: UwEnv<'_>,
    nv: &mut u32,
) -> UwStep {
    let (cond, then, else_) = parts;
    let Some((vf, vres, ret_ty)) = env.vx else { return UwStep::NotHere };
    if else_.ty != *ret_ty || e.ty != Ty::Unit || expr_has_unwrap(else_) {
        return UwStep::NotHere;
    }
    let payload = match &else_.kind {
        IrExprKind::ResultOk { expr } if !is_heap_ty(&expr.ty) => (**expr).clone(),
        _ => return UwStep::Decline,
    };
    let Some(nt) = loop_uw_rewrite(then, env, nv) else { return UwStep::Decline };
    let ne = loop_uw_value_exit_block(vf, vres, payload);
    UwStep::Rewritten(loop_uw_node(
        IrExprKind::If { cond: Box::new(cond.clone()), then: Box::new(nt), else_: Box::new(ne) },
        Ty::Unit,
    ))
}

fn loop_uw_trailing_unwrap(expr: &IrExpr, env: UwEnv<'_>, nv: &mut u32) -> Option<IrExpr> {
    use almide_lang::types::constructor::TypeConstructorId;
    if expr_has_unwrap(expr) {
        return None;
    }
    let x_ty = match &expr.ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => loop_uw_err_admits(expr, env.err_ty)?,
        _ => return None,
    };
    let ok_arm = almide_ir::IrMatchArm {
        pattern: almide_ir::IrPattern::Ok { inner: Box::new(almide_ir::IrPattern::Wildcard) },
        guard: None,
        body: loop_uw_node(IrExprKind::Unit, Ty::Unit),
    };
    let err_arm = loop_uw_err_arm(env.ef, env.ev, env.err_ty, &x_ty, nv);
    Some(loop_uw_node(
        IrExprKind::Match { subject: Box::new(expr.clone()), arms: vec![ok_arm, err_arm] },
        Ty::Unit,
    ))
}
