/// Desugar a STATEMENT/let-bind effect-`!` (`Unwrap`) into a NESTED-MATCH continuation — the standard
/// monadic do-desugar — so a CAN-ERR effect-`!` propagates without a mid-function early-return (which the
/// v1 MIR has no Op for):
///
///   { before; let x = f()!; after }  →  { before; match f() { err(e) => err(e), ok(x) => { after } } }
///   { before;     f()!    ; after }  →  { before; match f() { err(e) => err(e), ok(_) => { after } } }
///
/// The continuation (`after`) nests in the Ok-arm; the Err-arm reconstructs `err(e)` at the enclosing
/// fn's `Result[_, String]` type. The fn's tail becomes the (nested) match, which the EXISTING
/// heap-result-`match` tail lowering already handles — VERIFIED to byte-match for scalar/String/Value/
/// record Ok (porta.start's every shape). Call-count-INVARIANT (`f()` appears once before and after; the
/// continuation nests in ONE arm — no duplication; `err(e)` is a constructor, not a call), so `mir == ir`
/// holds without the count gate re-running it. Only a TOP-LEVEL stmt `!` (a `let x = f()!` Bind value or
/// a bare `f()!` Expr stmt); a tail `f()!` is the fn's return (tail.rs pass-through), and a `!` nested in
/// an operand is handled by `desugar_callarg_unwrap`. Closes the porta.start / dojo effect-monad wall
/// WITHOUT the major Return-op subsystem.
pub fn desugar_effect_unwrap(
    body: &IrExpr,
    unit_main: bool,
    ret_is_result: bool,
    _layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let mut next_var = crate::lower::desugar_var_seed();
    desugar_effect_unwrap_inner(body, &mut next_var, unit_main, ret_is_result)
}

struct VarUse<'a> {
    var: VarId,
    found: &'a mut bool,
}
impl almide_ir::visit::IrVisitor for VarUse<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if matches!(&e.kind, IrExprKind::Var { id } if *id == self.var) {
            *self.found = true;
        }
        almide_ir::visit::walk_expr(self, e);
    }
}

fn desugar_effect_unwrap_inner(
    body: &IrExpr,
    next_var: &mut u32,
    unit_main: bool,
    ret_is_result: bool,
) -> Option<IrExpr> {
    
    use almide_lang::types::Ty;
    if matches!(&body.kind, IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } if matches!(expr.kind, IrExprKind::Block { .. })) {
        let mut normalized = body.clone();
        if absorb_constructor_block(&mut normalized) {
            return desugar_effect_unwrap_inner(&normalized, next_var, unit_main, ret_is_result)
                .or(Some(normalized));
        }
    }
    if let Some(rewritten) = hoist_for_in_head_unwrap(body, next_var) {
        return desugar_effect_unwrap_inner(&rewritten, next_var, unit_main, ret_is_result)
            .or(Some(rewritten));
    }
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        if unit_main || matches!(&body.kind, IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. }) {
            return desugar_tail_effect_unwrap(body, next_var, unit_main, ret_is_result);
        }
        return None;
    };
    for (i, s) in stmts.iter().enumerate() {
        let Some((inner, ok_pat)) = stmt_effect_unwrap_target(s) else { continue };
        let ok_pat = normalize_unit_discard(ok_pat, &stmts[i + 1..], tail.as_deref());
        if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a) = &inner.ty {
            if a.len() != 1 {
                continue;
            }
        }
        if crate::lower::bang_return_probe() {
            continue;
        }
        let mut rest = stmts[i + 1..].to_vec();
        let ok_pat = if matches!(&s.kind, IrStmtKind::Bind { mutability: almide_ir::Mutability::Var, .. }) {
            mutable_unwrap_binding(ok_pat, &mut rest, next_var, s.span)
        } else { ok_pat };
        let cont = IrExpr {
            kind: IrExprKind::Block { stmts: rest, expr: tail.clone() },
            ty: body.ty.clone(),
            span: body.span,
            def_id: body.def_id,
        };
        let cont =
            desugar_effect_unwrap_inner(&cont, next_var, unit_main, ret_is_result).unwrap_or(cont);
        let Some(m) = build_unwrap_match(inner, ok_pat, cont, body, next_var, unit_main) else {
            continue;
        };
        return Some(IrExpr {
            kind: IrExprKind::Block { stmts: stmts[..i].to_vec(), expr: Some(Box::new(m)) },
            ty: body.ty.clone(),
            span: body.span,
            def_id: body.def_id,
        });
    }
    if unit_main {
        if let Some(r) = desugar_unit_main_block_loops(body, next_var, ret_is_result) {
            return Some(r);
        }
    }
    if let Some(t) = tail.as_deref() {
        if let Some(nt) = desugar_tail_effect_unwrap(t, next_var, unit_main, ret_is_result) {
            return Some(IrExpr {
                kind: IrExprKind::Block { stmts: stmts.clone(), expr: Some(Box::new(nt)) },
                ty: body.ty.clone(),
                span: body.span,
                def_id: body.def_id,
            });
        }
    }
    None
}

fn hoist_for_in_head_unwrap(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    if matches!(&body.kind, IrExprKind::ForIn { iterable, .. }
        if matches!(iterable.kind, IrExprKind::Unwrap { .. } | IrExprKind::Try { .. }))
    {
        let as_block = IrExpr {
            kind: IrExprKind::Block {
                stmts: vec![IrStmt {
                    kind: IrStmtKind::Expr { expr: body.clone() },
                    span: body.span,
                }],
                expr: None,
            },
            ty: body.ty.clone(),
            span: body.span,
            def_id: body.def_id,
        };
        return hoist_for_in_head_unwrap(&as_block, next_var);
    }
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    let is_unwrap_head_for = |e: &IrExpr| {
        matches!(&e.kind, IrExprKind::ForIn { iterable, .. }
            if matches!(iterable.kind, IrExprKind::Unwrap { .. } | IrExprKind::Try { .. }))
    };
    let tail_hit = matches!(tail.as_deref(), Some(t) if is_unwrap_head_for(t));
    let idx = match stmts
        .iter()
        .position(|s| matches!(&s.kind, IrStmtKind::Expr { expr } if is_unwrap_head_for(expr)))
    {
        Some(i) => i,
        None if tail_hit => {
            let t_expr = tail.as_deref().expect("tail_hit implies a tail");
            let mut new_stmts = stmts.clone();
            new_stmts.push(IrStmt {
                kind: IrStmtKind::Expr { expr: t_expr.clone() },
                span: t_expr.span,
            });
            let as_stmts = IrExpr {
                kind: IrExprKind::Block { stmts: new_stmts, expr: None },
                ty: body.ty.clone(),
                span: body.span,
                def_id: body.def_id,
            };
            return hoist_for_in_head_unwrap(&as_stmts, next_var);
        }
        None => return None,
    };
    let IrStmtKind::Expr { expr: for_expr } = &stmts[idx].kind else { unreachable!() };
    let IrExprKind::ForIn { var, var_tuple, iterable, body: loop_body } = &for_expr.kind else {
        unreachable!()
    };
    let t = VarId(*next_var);
    *next_var += 1;
    let bind = IrStmt {
        kind: IrStmtKind::Bind {
            var: t,
            mutability: almide_ir::Mutability::Let,
            ty: iterable.ty.clone(),
            value: (**iterable).clone(),
        },
        span: stmts[idx].span,
    };
    let new_for = IrStmt {
        kind: IrStmtKind::Expr {
            expr: IrExpr {
                kind: IrExprKind::ForIn {
                    var: *var,
                    var_tuple: var_tuple.clone(),
                    iterable: Box::new(IrExpr {
                        kind: IrExprKind::Var { id: t },
                        ty: iterable.ty.clone(),
                        span: iterable.span,
                        def_id: None,
                    }),
                    body: loop_body.clone(),
                },
                ty: for_expr.ty.clone(),
                span: for_expr.span,
                def_id: for_expr.def_id,
            },
        },
        span: stmts[idx].span,
    };
    let mut new_stmts = stmts[..idx].to_vec();
    new_stmts.push(bind);
    new_stmts.push(new_for);
    new_stmts.extend_from_slice(&stmts[idx + 1..]);
    Some(IrExpr {
        kind: IrExprKind::Block { stmts: new_stmts, expr: tail.clone() },
        ty: body.ty.clone(),
        span: body.span,
        def_id: body.def_id,
    })
}

fn mutable_unwrap_binding(
    pattern: almide_ir::IrPattern,
    rest: &mut Vec<IrStmt>,
    next_var: &mut u32,
    span: Option<almide_base::Span>,
) -> almide_ir::IrPattern {
    use almide_ir::IrPattern;
    let IrPattern::Ok { inner } = &pattern else { return pattern };
    let IrPattern::Bind { var, ty } = inner.as_ref() else { return pattern };
    let payload = VarId(*next_var);
    *next_var += 1;
    rest.insert(0, IrStmt {
        kind: IrStmtKind::Bind {
            var: *var, mutability: almide_ir::Mutability::Var, ty: ty.clone(),
            value: IrExpr { kind: IrExprKind::Var { id: payload }, ty: ty.clone(), span, def_id: None },
        },
        span,
    });
    IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: payload, ty: ty.clone() }) }
}

fn stmt_effect_unwrap_target(s: &IrStmt) -> Option<(IrExpr, almide_ir::IrPattern)> {
    use almide_ir::IrPattern;
    match &s.kind {
        IrStmtKind::Bind { var, ty, value, .. } => match &value.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => Some((
                (**expr).clone(),
                IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: *var, ty: ty.clone() }) },
            )),
            _ => None,
        },
        IrStmtKind::Expr { expr } => match &expr.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => {
                Some(((**expr).clone(), IrPattern::Ok { inner: Box::new(IrPattern::Wildcard) }))
            }
            _ => None,
        },
        _ => None,
    }
}

fn normalize_unit_discard(
    ok_pat: almide_ir::IrPattern,
    rest: &[IrStmt],
    tail: Option<&IrExpr>,
) -> almide_ir::IrPattern {
    use almide_ir::IrPattern;
    use almide_lang::types::Ty;
    match ok_pat {
        IrPattern::Ok { inner: b } => match *b {
            IrPattern::Bind { var, ty: bty }
                if matches!(bty, Ty::Unit)
                    && !rest.iter().any(|s| {
                        let mut f = false;
                        almide_ir::visit::walk_stmt(&mut VarUse { var, found: &mut f }, s);
                        f
                    })
                    && !tail.is_some_and(|t| {
                        let mut f = false;
                        almide_ir::visit::IrVisitor::visit_expr(
                            &mut VarUse { var, found: &mut f },
                            t,
                        );
                        f
                    }) =>
            {
                IrPattern::Ok { inner: Box::new(IrPattern::Wildcard) }
            }
            other => IrPattern::Ok { inner: Box::new(other) },
        },
        p => p,
    }
}

fn build_main_die_line(payload: IrExpr, at: &IrExpr, next_var: &mut u32) -> IrExpr {
    use almide_ir::BinOp;
    use almide_lang::types::Ty;
    let m_var = VarId(*next_var);
    *next_var += 1;
    let lit = |v: &str| IrExpr {
        kind: IrExprKind::LitStr { value: v.into() },
        ty: Ty::String,
        span: at.span,
        def_id: None,
    };
    let concat = |a: IrExpr, b: IrExpr| IrExpr {
        kind: IrExprKind::BinOp { op: BinOp::ConcatStr, left: Box::new(a), right: Box::new(b) },
        ty: Ty::String,
        span: at.span,
        def_id: None,
    };
    let line = concat(concat(lit("Error: "), payload), lit("\n"));
    let m_ref = IrExpr {
        kind: IrExprKind::Var { id: m_var },
        ty: Ty::String,
        span: at.span,
        def_id: None,
    };
    let h_var = VarId(*next_var);
    *next_var += 1;
    let handle_call = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module {
                module: almide_lang::intern::sym("prim"),
                func: almide_lang::intern::sym("handle"),
                def_id: None,
            },
            args: vec![m_ref],
            type_args: Vec::new(),
        },
        ty: Ty::Int,
        span: at.span,
        def_id: None,
    };
    let h_ref =
        IrExpr { kind: IrExprKind::Var { id: h_var }, ty: Ty::Int, span: at.span, def_id: None };
    let die_call = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module {
                module: almide_lang::intern::sym("prim"),
                func: almide_lang::intern::sym("die"),
                def_id: None,
            },
            args: vec![h_ref],
            type_args: Vec::new(),
        },
        ty: Ty::Unit,
        span: at.span,
        def_id: None,
    };
    IrExpr {
        kind: IrExprKind::Block {
            stmts: vec![
                IrStmt {
                    kind: IrStmtKind::Bind {
                        var: m_var,
                        ty: Ty::String,
                        value: line,
                        mutability: almide_ir::Mutability::Let,
                    },
                    span: at.span,
                },
                IrStmt {
                    kind: IrStmtKind::Bind {
                        var: h_var,
                        ty: Ty::Int,
                        value: handle_call,
                        mutability: almide_ir::Mutability::Let,
                    },
                    span: at.span,
                },
            ],
            expr: Some(Box::new(die_call)),
        },
        ty: Ty::Unit,
        span: at.span,
        def_id: at.def_id,
    }
}

/// UNIT-MAIN auto-? residue: the FRONTEND builds `match f() { ok(v) => …, err(e) => err(e) }`
/// directly (no `Unwrap` node reaches the MIR desugar), and in the VOID main the `err(e)` arm
/// value is DISCARDED — the failure path silently exited 0 (v0: `Error: <msg>` + exit 1).
/// Rewrite every bare-`ResultErr` arm body under a UNIT-typed match to the same die block the
/// `!` desugar builds. Sound: a user cannot type-check `err(e)` as a Unit match arm, so every
/// such arm IS the auto-? artifact (main's early error return). Gated to main by the caller.
pub fn desugar_unit_main_err_arms(body: &IrExpr) -> Option<IrExpr> {
    use almide_ir::{walk_expr_mut, IrMutVisitor};
    use almide_lang::types::Ty;
    struct Rw {
        next_var: u32,
        changed: bool,
    }
    impl IrMutVisitor for Rw {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Match { arms, .. } = &mut e.kind else { return };
            if !matches!(e.ty, Ty::Unit) {
                return;
            }
            for arm in arms.iter_mut() {
                if let IrExprKind::ResultErr { expr } = &arm.body.kind {
                    if matches!(expr.ty, Ty::String) {
                        let payload = (**expr).clone();
                        let at = arm.body.clone();
                        arm.body = build_main_die_line(payload, &at, &mut self.next_var);
                        self.changed = true;
                    }
                }
            }
        }
    }
    let mut rw = Rw { next_var: crate::lower::desugar_var_seed(), changed: false };
    let mut out = body.clone();
    rw.visit_expr_mut(&mut out);
    rw.changed.then_some(out)
}

fn build_main_die(msg: IrExpr, body: &IrExpr) -> IrExpr {
    use almide_lang::intern::sym;
    use almide_lang::types::Ty;
    let handle = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: sym("prim"), func: sym("handle"), def_id: None },
            args: vec![msg],
            type_args: Vec::new(),
        },
        ty: Ty::Int,
        span: body.span,
        def_id: None,
    };
    IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module { module: sym("prim"), func: sym("die"), def_id: None },
            args: vec![handle],
            type_args: Vec::new(),
        },
        ty: Ty::Unit,
        span: body.span,
        def_id: None,
    }
}

fn build_option_unwrap_match(
    inner: IrExpr,
    ok_pat: almide_ir::IrPattern,
    cont: IrExpr,
    body: &IrExpr,
    unit_main: bool,
) -> IrExpr {
    use almide_ir::{IrMatchArm, IrPattern};
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
        let none_body = if unit_main {
            build_main_die(
                IrExpr {
                    kind: IrExprKind::LitStr { value: "Error: none\n".into() },
                    ty: Ty::String,
                    span: body.span,
                    def_id: None,
                },
                body,
            )
        } else if matches!(&body.ty, Ty::Applied(TypeConstructorId::Option, _)) {
            IrExpr {
                kind: IrExprKind::OptionNone,
                ty: body.ty.clone(),
                span: body.span,
                def_id: body.def_id,
            }
        } else {
            IrExpr {
                kind: IrExprKind::ResultErr {
                    expr: Box::new(IrExpr {
                        kind: IrExprKind::LitStr { value: "none".into() },
                        ty: Ty::String,
                        span: body.span,
                        def_id: None,
                    }),
                },
                ty: body.ty.clone(),
                span: body.span,
                def_id: body.def_id,
            }
        };
        let none_arm = IrMatchArm { pattern: IrPattern::None, guard: None, body: none_body };
        let some_pat = match ok_pat {
            IrPattern::Ok { inner } => IrPattern::Some { inner },
            other => other,
        };
        let some_arm = IrMatchArm { pattern: some_pat, guard: None, body: cont };
    IrExpr {
        kind: IrExprKind::Match { subject: Box::new(inner), arms: vec![none_arm, some_arm] },
        ty: body.ty.clone(),
        span: body.span,
        def_id: body.def_id,
    }
}

fn build_unwrap_match(
    inner: IrExpr,
    ok_pat: almide_ir::IrPattern,
    cont: IrExpr,
    body: &IrExpr,
    next_var: &mut u32,
    unit_main: bool,
) -> Option<IrExpr> {
    use almide_ir::{IrMatchArm, IrPattern};
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    if matches!(&inner.ty, Ty::Applied(TypeConstructorId::Option, _)) {
        return Some(build_option_unwrap_match(inner, ok_pat, cont, body, unit_main));
    }
    let e_var = VarId(*next_var);
    *next_var += 1;
    let inner_err_ty = match &inner.ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => a[1].clone(),
        _ => Ty::String,
    };
    let fn_err_ty = match &body.ty {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => a[1].clone(),
        _ => Ty::String,
    };
    let e_ref = IrExpr {
        kind: IrExprKind::Var { id: e_var },
        ty: inner_err_ty.clone(),
        span: body.span,
        def_id: None,
    };
    let payload = if inner_err_ty == fn_err_ty {
        e_ref
    } else if matches!(&inner_err_ty,
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(a[0], Ty::String))
        && matches!(fn_err_ty, Ty::String)
    {
        IrExpr {
            kind: IrExprKind::Call {
                target: almide_ir::CallTarget::Module {
                    module: almide_lang::intern::sym("list"),
                    func: almide_lang::intern::sym("__join_string"),
                    def_id: None,
                },
                args: vec![
                    e_ref,
                    IrExpr {
                        kind: IrExprKind::LitStr { value: ", ".into() },
                        ty: Ty::String,
                        span: body.span,
                        def_id: None,
                    },
                ],
                type_args: vec![],
            },
            ty: Ty::String,
            span: body.span,
            def_id: None,
        }
    } else if matches!(fn_err_ty, Ty::String) {
        erased_err_text(e_ref)
    } else {
        return None;
    };
    let err_body = if unit_main {
        build_main_die_line(payload, body, next_var)
    } else {
        IrExpr {
            kind: IrExprKind::ResultErr { expr: Box::new(payload) },
            ty: body.ty.clone(),
            span: body.span,
            def_id: body.def_id,
        }
    };
    let err_arm = IrMatchArm {
        pattern: IrPattern::Err {
            inner: Box::new(IrPattern::Bind { var: e_var, ty: inner_err_ty }),
        },
        guard: None,
        body: err_body,
    };
    let ok_arm = IrMatchArm { pattern: ok_pat, guard: None, body: cont };
    Some(IrExpr {
        kind: IrExprKind::Match { subject: Box::new(inner), arms: vec![err_arm, ok_arm] },
        ty: body.ty.clone(),
        span: body.span,
        def_id: body.def_id,
    })
}

include!("desugar_unwrap_tail.rs");
