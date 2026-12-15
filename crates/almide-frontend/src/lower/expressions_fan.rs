fn lower_fan_bounded_call(
    ctx: &mut LowerCtx,
    expr: &ast::Expr,
    span: Option<ast::Span>,
) -> (IrExpr, IrExpr) {
    let ast::ExprKind::FanBounded { budget, body } = &expr.kind else { unreachable!() };
    let budget_ir = lower_expr(ctx, budget);
    let verdict = ctx.mk(IrExprKind::RuntimeCall {
        symbol: sym("almide_rt_prim_budget_exhausted"), args: vec![],
    }, Ty::Int, span);
    let call = outline_metered_arm(ctx, budget_ir, body, span);
    (call, verdict)
}

fn lower_fan_timeout_call(
    ctx: &mut LowerCtx,
    expr: &ast::Expr,
    span: Option<ast::Span>,
) -> (IrExpr, IrExpr) {
    let ast::ExprKind::FanTimeout { deadline, body } = &expr.kind else { unreachable!() };
    let deadline_ir = lower_expr(ctx, deadline);
    let verdict = ctx.mk(IrExprKind::RuntimeCall {
        symbol: sym("almide_rt_prim_timeout_hit"), args: vec![],
    }, Ty::Int, span);
    let call = outline_metered_arm_with(
        ctx, deadline_ir, body, span,
        "almide_rt_prim_timeout_enter", "almide_rt_prim_timeout_exit",
    );
    (call, verdict)
}

fn outline_ir_as_fn(
    ctx: &mut LowerCtx,
    body: IrExpr,
    fn_prefix: &str,
    span: Option<ast::Span>,
) -> IrExpr {
    use almide_ir::{CallTarget, IrFunction, IrParam, IrVisibility, Mutability, ParamBorrow};
    let ret_ty = body.ty.clone();
    ctx.bounded_counter += 1;
    let fn_name = format!("{fn_prefix}_{}", ctx.bounded_counter);
    let mut body = body;
    let free = almide_ir::free_vars::free_vars(&body, &std::collections::HashSet::new());
    let mut params = Vec::with_capacity(free.len());
    let mut call_args = Vec::with_capacity(free.len());
    for fv in free {
        let info = ctx.var_table.get(fv);
        let (fv_ty, fv_name) = (info.ty.clone(), info.name);
        let pv = ctx.var_table.alloc_like(fv, fv_ty.clone(), Mutability::Let);
        let pv_expr = ctx.mk(IrExprKind::Var { id: pv }, fv_ty.clone(), span);
        body = almide_ir::substitute::substitute_var_in_expr(&body, fv, &pv_expr);
        params.push(IrParam {
            var: pv, ty: fv_ty.clone(), name: fv_name,
            borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![],
        });
        call_args.push(ctx.mk(IrExprKind::Var { id: fv }, fv_ty, span));
    }
    ctx.synthesized_fns.push(IrFunction {
        name: sym(&fn_name),
        params,
        ret_ty: ret_ty.clone(),
        body,
        is_effect: false,
        is_test: false,
        generics: None,
        extern_attrs: vec![],
        export_attrs: vec![],
        attrs: vec![],
        visibility: IrVisibility::Private,
        doc: None,
        blank_lines_before: 0,
        def_id: None,
        module_origin: None,
        mutated_params: Vec::new(), // fresh-fn: lifted lambda, lambda params cannot be mut
    });
    ctx.mk(IrExprKind::Call {
        target: CallTarget::Named { name: sym(&fn_name) },
        args: call_args,
        type_args: vec![],
    }, ret_ty, span)
}

fn outline_metered_arm(
    ctx: &mut LowerCtx,
    budget_arg: IrExpr,
    body: &ast::Expr,
    span: Option<ast::Span>,
) -> IrExpr {
    outline_metered_arm_with(
        ctx, budget_arg, body, span,
        "almide_rt_prim_budget_enter", "almide_rt_prim_budget_exit",
    )
}

fn outline_metered_arm_with(
    ctx: &mut LowerCtx,
    budget_arg: IrExpr,
    body: &ast::Expr,
    span: Option<ast::Span>,
    enter_sym: &str,
    exit_sym: &str,
) -> IrExpr {
    let body_ir = {
        let b = lower_body(ctx, body);
        match b.kind {
            IrExprKind::Block { stmts, expr: Some(e) } if stmts.is_empty() => *e,
            kind => IrExpr { kind, ty: b.ty, span: b.span, def_id: b.def_id },
        }
    };
    outline_metered_arm_ir(ctx, budget_arg, body_ir, span, enter_sym, exit_sym)
}

fn is_atomic_arg(a: &IrExpr) -> bool {
    matches!(
        a.kind,
        IrExprKind::Var { .. }
            | IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::Unit
    )
}

fn outline_metered_arm_ir(
    ctx: &mut LowerCtx,
    budget_arg: IrExpr,
    body_ir: IrExpr,
    span: Option<ast::Span>,
    enter_sym: &str,
    exit_sym: &str,
) -> IrExpr {
    use almide_ir::{CallTarget, IrFunction, IrParam, IrStmt, IrStmtKind, IrVisibility, Mutability, ParamBorrow};
    let body_ty = body_ir.ty.clone();
    let budget_ir = budget_arg;
    let body_ir = match body_ir.kind {
        IrExprKind::Block { stmts, expr: None } if body_ty == Ty::Unit => {
            let unit = ctx.mk(IrExprKind::Unit, Ty::Unit, span);
            IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(unit)) }, ..body_ir }
        }
        _ => body_ir,
    };

    let mk_rt = |ctx: &LowerCtx, name: &str, args: Vec<IrExpr>| -> IrExpr {
        ctx.mk(IrExprKind::RuntimeCall { symbol: sym(name), args }, Ty::Int, span)
    };

    ctx.bounded_counter += 1;
    let fn_name = format!("{}{}", almide_ir::runtime_use::METERED_REGION_PREFIX, ctx.bounded_counter);

    let budget_param = ctx.var_table.alloc(sym("__b_budget"), Ty::Int, Mutability::Let, span);
    let mut params = vec![IrParam {
        var: budget_param, ty: Ty::Int, name: sym("__b_budget"),
        borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![],
    }];
    let mut tail_args: Vec<IrExpr> = Vec::new();
    let mut atomic_params = std::collections::HashSet::new();
    let mut body = match body_ir.kind {
        IrExprKind::Call { target, args: body_args, type_args } => {
            let mut inner_args: Vec<IrExpr> = Vec::with_capacity(body_args.len());
            for (i, a) in body_args.into_iter().enumerate() {
                if !is_atomic_arg(&a) {
                    inner_args.push(a);
                    continue;
                }
                let pname = format!("__b_a{i}");
                let pv = ctx.var_table.alloc(sym(&pname), a.ty.clone(), Mutability::Let, span);
                params.push(IrParam {
                    var: pv, ty: a.ty.clone(), name: sym(&pname),
                    borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![],
                });
                atomic_params.insert(pv);
                inner_args.push(ctx.mk(IrExprKind::Var { id: pv }, a.ty.clone(), span));
                tail_args.push(a);
            }
            ctx.mk(IrExprKind::Call { target, args: inner_args, type_args }, body_ty.clone(), span)
        }
        kind => IrExpr { kind, ty: body_ty.clone(), span, def_id: None },
    };
    for fv in almide_ir::free_vars::free_vars(&body, &atomic_params) {
        let info = ctx.var_table.get(fv);
        let (fv_ty, fv_name) = (info.ty.clone(), info.name);
        let pv = ctx.var_table.alloc_like(fv, fv_ty.clone(), Mutability::Let);
        let pv_expr = ctx.mk(IrExprKind::Var { id: pv }, fv_ty.clone(), span);
        body = almide_ir::substitute::substitute_var_in_expr(&body, fv, &pv_expr);
        params.push(IrParam {
            var: pv, ty: fv_ty.clone(), name: fv_name,
            borrow: ParamBorrow::Own, is_mut: false, open_record: None, default: None, attrs: vec![],
        });
        tail_args.push(ctx.mk(IrExprKind::Var { id: fv }, fv_ty, span));
    }
    let (metered_body, call_tail_args) = (body, tail_args);

    let saved_var = ctx.var_table.alloc(sym("__b_saved"), Ty::Int, Mutability::Let, span);
    let val_var = ctx.var_table.alloc(sym("__b_val"), body_ty.clone(), Mutability::Let, span);
    let exit_var = ctx.var_table.alloc(sym("__b_exit"), Ty::Int, Mutability::Let, span);
    let stmts = vec![
        IrStmt { kind: IrStmtKind::Bind {
            var: saved_var, mutability: Mutability::Let, ty: Ty::Int,
            value: mk_rt(ctx, enter_sym,
                vec![ctx.mk(IrExprKind::Var { id: budget_param }, Ty::Int, span)]),
        }, span },
        IrStmt { kind: IrStmtKind::Bind {
            var: val_var, mutability: Mutability::Let, ty: body_ty.clone(),
            value: metered_body,
        }, span },
        IrStmt { kind: IrStmtKind::Bind {
            var: exit_var, mutability: Mutability::Let, ty: Ty::Int,
            value: mk_rt(ctx, exit_sym,
                vec![ctx.mk(IrExprKind::Var { id: saved_var }, Ty::Int, span)]),
        }, span },
    ];
    let fn_body = ctx.mk(IrExprKind::Block {
        stmts,
        expr: Some(Box::new(ctx.mk(IrExprKind::Var { id: val_var }, body_ty.clone(), span))),
    }, body_ty.clone(), span);

    ctx.synthesized_fns.push(IrFunction {
        name: sym(&fn_name),
        params,
        ret_ty: body_ty.clone(),
        body: fn_body,
        is_effect: false,
        is_test: false,
        generics: None,
        extern_attrs: vec![],
        export_attrs: vec![],
        attrs: vec![],
        visibility: IrVisibility::Private,
        doc: None,
        blank_lines_before: 0,
        def_id: None,
        module_origin: None,
        mutated_params: Vec::new(), // fresh-fn: lifted lambda, lambda params cannot be mut
    });

    let mut call_args = vec![budget_ir];
    call_args.extend(call_tail_args);
    ctx.mk(IrExprKind::Call {
        target: CallTarget::Named { name: sym(&fn_name) },
        args: call_args,
        type_args: vec![],
    }, body_ty, span)
}

fn lower_fan_race_fold(
    ctx: &mut LowerCtx,
    expr: &ast::Expr,
    span: Option<ast::Span>,
) -> (Vec<almide_ir::IrStmt>, almide_ir::VarId, almide_ir::VarId, Ty, bool) {
    use almide_ir::{IrStmt, IrStmtKind, Mutability, VarId};
    let ast::ExprKind::FanRace { budget, arms } = &expr.kind else { unreachable!() };

    let mk_rt = |ctx: &LowerCtx, name: &str| -> IrExpr {
        ctx.mk(IrExprKind::RuntimeCall { symbol: sym(name), args: vec![] }, Ty::Int, span)
    };
    let mk_var = |ctx: &LowerCtx, id: VarId, ty: Ty| -> IrExpr {
        ctx.mk(IrExprKind::Var { id }, ty, span)
    };
    let mk_int = |ctx: &LowerCtx, v: i64| -> IrExpr {
        ctx.mk(IrExprKind::LitInt { value: v }, Ty::Int, span)
    };
    let mk_if_int = |ctx: &LowerCtx, c: IrExpr, t: IrExpr, e: IrExpr, ty: Ty| -> IrExpr {
        ctx.mk(IrExprKind::If { cond: Box::new(c), then: Box::new(t), else_: Box::new(e) }, ty, span)
    };
    let mk_cmp = |ctx: &LowerCtx, op: almide_ir::BinOp, l: IrExpr, r: IrExpr| -> IrExpr {
        ctx.mk(IrExprKind::BinOp { op, left: Box::new(l), right: Box::new(r) }, Ty::Bool, span)
    };
    let bind = |ctx: &mut LowerCtx, name: &str, ty: Ty, value: IrExpr| -> (VarId, IrStmt) {
        let v = ctx.var_table.alloc(sym(name), ty.clone(), Mutability::Let, span);
        (v, IrStmt { kind: IrStmtKind::Bind { var: v, mutability: Mutability::Let, ty, value }, span })
    };

    let mut stmts: Vec<IrStmt> = Vec::new();
    let budget_ir = match budget {
        Some(b) => lower_expr(ctx, b),
        None => mk_int(ctx, i64::MAX),
    };
    let (bv, st) = bind(ctx, "__r_budget", Ty::Int, budget_ir);
    stmts.push(st);

    let any_result_arm = arms.iter().any(|a| {
        matches!(ctx.expr_ty(a), Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, _))
    });
    let winner_ty = match ctx.expr_ty(expr) {
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a) if a.len() == 2 => a[0].clone(),
        _ => Ty::Unknown,
    };
    let slotted = any_result_arm && race_slotted(&winner_ty);
    let mut arm_ty = Ty::Unknown;
    let mut ok_var: Option<VarId> = None;
    let mut bs_var: Option<VarId> = None;
    let mut val_var: Option<VarId> = None;

    for (i, arm) in arms.iter().enumerate() {
        let call = outline_metered_arm(ctx, mk_var(ctx, bv, Ty::Int), arm, span);
        let call_ty = call.ty.clone();
        use almide_lang::types::constructor::TypeConstructorId;
        let res_elem = match &call_ty {
            Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => Some(a[0].clone()),
            _ => None,
        };
        arm_ty = res_elem.clone().unwrap_or_else(|| call_ty.clone());

        let (vi, exi, spi, arm_ok) = if res_elem.is_some() {
            let (ri, st) = bind(ctx, &format!("__r_r{i}"), call_ty.clone(), call);
            stmts.push(st);
            let ex = mk_rt(ctx, "almide_rt_prim_budget_exhausted");
            let (exi, st) = bind(ctx, &format!("__r_ex{i}"), Ty::Int, ex);
            stmts.push(st);
            let sp = mk_rt(ctx, "almide_rt_prim_budget_spend");
            let (spi, st) = bind(ctx, &format!("__r_sp{i}"), Ty::Int, sp);
            stmts.push(st);
            use almide_ir::{IrMatchArm, IrPattern};
            let subj = mk_var(ctx, ri, call_ty.clone());
            let one = mk_int(ctx, 1);
            let zero = mk_int(ctx, 0);
            let m_ok = ctx.mk(IrExprKind::Match {
                subject: Box::new(subj),
                arms: vec![
                    IrMatchArm {
                        pattern: IrPattern::Ok { inner: Box::new(IrPattern::Wildcard) },
                        guard: None,
                        body: one,
                    },
                    IrMatchArm {
                        pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) },
                        guard: None,
                        body: zero,
                    },
                ],
            }, Ty::Int, span);
            let (oki, st) = bind(ctx, &format!("__r_isok{i}"), Ty::Int, m_ok);
            stmts.push(st);
            if slotted {
                (ri, exi, spi, Some(oki))
            } else {
                let elem = arm_ty.clone();
                let payload = ctx.var_table.alloc(sym("__r_okv"), elem.clone(), Mutability::Let, span);
                let payload_body = mk_var(ctx, payload, elem.clone());
                let zero = race_zero(ctx, &elem, span).expect("race_slotted = false implies a zero");
                let m_val = ctx.mk(IrExprKind::Match {
                    subject: Box::new(mk_var(ctx, ri, call_ty.clone())),
                    arms: vec![
                        IrMatchArm {
                            pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: payload, ty: elem.clone() }) },
                            guard: None,
                            body: payload_body,
                        },
                        IrMatchArm { pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) }, guard: None, body: zero },
                    ],
                }, elem.clone(), span);
                let (vi, st) = bind(ctx, &format!("__r_v{i}"), elem, m_val);
                stmts.push(st);
                (vi, exi, spi, Some(oki))
            }
        } else {
            let (vi, st) = bind(ctx, &format!("__r_v{i}"), arm_ty.clone(), call);
            stmts.push(st);
            let ex = mk_rt(ctx, "almide_rt_prim_budget_exhausted");
            let (exi, st) = bind(ctx, &format!("__r_ex{i}"), Ty::Int, ex);
            stmts.push(st);
            let sp = mk_rt(ctx, "almide_rt_prim_budget_spend");
            let (spi, st) = bind(ctx, &format!("__r_sp{i}"), Ty::Int, sp);
            stmts.push(st);
            (vi, exi, spi, None)
        };

        let slot_ty = if slotted { Ty::result(arm_ty.clone(), Ty::String) } else { arm_ty.clone() };
        let slot_val = |ctx: &LowerCtx| -> IrExpr {
            if !slotted {
                mk_var(ctx, vi, arm_ty.clone())
            } else if arm_ok.is_some() {
                mk_var(ctx, vi, slot_ty.clone())
            } else {
                ctx.mk(IrExprKind::ResultOk { expr: Box::new(mk_var(ctx, vi, arm_ty.clone())) }, slot_ty.clone(), span)
            }
        };
        let within = mk_cmp(ctx, almide_ir::BinOp::Eq, mk_var(ctx, exi, Ty::Int), mk_int(ctx, 0));
        let cand = match arm_ok {
            None => within,
            Some(oki) => {
                let ok_flag = mk_if_int(ctx, within, mk_var(ctx, oki, Ty::Int), mk_int(ctx, 0), Ty::Int);
                let (ci, st) = bind(ctx, &format!("__r_cand{i}"), Ty::Int, ok_flag);
                stmts.push(st);
                mk_cmp(ctx, almide_ir::BinOp::Eq, mk_var(ctx, ci, Ty::Int), mk_int(ctx, 1))
            }
        };
        match (ok_var, bs_var, val_var) {
            (None, None, None) => {
                let cand2 = cand.clone();
                let (ok0, st) = bind(ctx, "__r_ok0", Ty::Int,
                    mk_if_int(ctx, cand, mk_int(ctx, 1), mk_int(ctx, 0), Ty::Int));
                stmts.push(st);
                let val0 = if slotted {
                    let empty = ctx.mk(IrExprKind::LitStr { value: String::new() }, Ty::String, span);
                    let no_slot = ctx.mk(IrExprKind::ResultErr { expr: Box::new(empty) }, slot_ty.clone(), span);
                    let v0 = slot_val(ctx);
                    let (val0, st) = bind(ctx, "__r_val0", slot_ty.clone(),
                        mk_if_int(ctx, cand2, v0, no_slot, slot_ty.clone()));
                    stmts.push(st);
                    val0
                } else {
                    vi
                };
                ok_var = Some(ok0);
                bs_var = Some(spi);
                val_var = Some(val0);
            }
            (Some(ok_p), Some(bs_p), Some(val_p)) => {
                let no_winner = mk_cmp(ctx, almide_ir::BinOp::Eq, mk_var(ctx, ok_p, Ty::Int), mk_int(ctx, 0));
                let (nw, st) = bind(ctx, &format!("__r_nw{i}"), Ty::Int,
                    mk_if_int(ctx, no_winner, mk_int(ctx, 1), mk_int(ctx, 0), Ty::Int));
                stmts.push(st);
                let cheaper = mk_cmp(ctx, almide_ir::BinOp::Lt, mk_var(ctx, spi, Ty::Int), mk_var(ctx, bs_p, Ty::Int));
                let (ch, st) = bind(ctx, &format!("__r_ch{i}"), Ty::Int,
                    mk_if_int(ctx, cheaper, mk_int(ctx, 1), mk_int(ctx, 0), Ty::Int));
                stmts.push(st);
                let ab = ctx.mk(IrExprKind::BinOp {
                    op: almide_ir::BinOp::MulInt,
                    left: Box::new(mk_var(ctx, nw, Ty::Int)),
                    right: Box::new(mk_var(ctx, ch, Ty::Int)),
                }, Ty::Int, span);
                let a_plus_b = ctx.mk(IrExprKind::BinOp {
                    op: almide_ir::BinOp::AddInt,
                    left: Box::new(mk_var(ctx, nw, Ty::Int)),
                    right: Box::new(mk_var(ctx, ch, Ty::Int)),
                }, Ty::Int, span);
                let inner = ctx.mk(IrExprKind::BinOp {
                    op: almide_ir::BinOp::SubInt,
                    left: Box::new(a_plus_b),
                    right: Box::new(ab),
                }, Ty::Int, span);
                let (bet, st) = bind(ctx, &format!("__r_bet{i}"), Ty::Int,
                    mk_if_int(ctx, cand, inner, mk_int(ctx, 0), Ty::Int));
                stmts.push(st);
                let is_bet = mk_cmp(ctx, almide_ir::BinOp::Eq, mk_var(ctx, bet, Ty::Int), mk_int(ctx, 1));
                let (ok_n, st) = bind(ctx, &format!("__r_ok{i}"), Ty::Int,
                    mk_if_int(ctx, is_bet.clone(), mk_int(ctx, 1), mk_var(ctx, ok_p, Ty::Int), Ty::Int));
                stmts.push(st);
                let (bs_n, st) = bind(ctx, &format!("__r_bs{i}"), Ty::Int,
                    mk_if_int(ctx, is_bet.clone(), mk_var(ctx, spi, Ty::Int), mk_var(ctx, bs_p, Ty::Int), Ty::Int));
                stmts.push(st);
                let vn = slot_val(ctx);
                let (val_n, st) = bind(ctx, &format!("__r_val{i}"), slot_ty.clone(),
                    mk_if_int(ctx, is_bet, vn, mk_var(ctx, val_p, slot_ty.clone()), slot_ty.clone()));
                stmts.push(st);
                ok_var = Some(ok_n);
                bs_var = Some(bs_n);
                val_var = Some(val_n);
            }
            _ => unreachable!(),
        }
    }
    let (Some(ok_var), Some(val_var)) = (ok_var, val_var) else { unreachable!("fan.race lowered with no arms") };
    (stmts, ok_var, val_var, arm_ty, slotted)
}

fn lower_fan_race_map_fold(
    ctx: &mut LowerCtx,
    expr: &ast::Expr,
    span: Option<ast::Span>,
) -> (Vec<almide_ir::IrStmt>, almide_ir::VarId, almide_ir::VarId, Ty, bool) {
    use almide_ir::{IrMatchArm, IrPattern, IrStmt, IrStmtKind, Mutability, VarId};
    use almide_lang::types::constructor::TypeConstructorId;
    let ast::ExprKind::FanRaceMap { budget, list, mapper } = &expr.kind else { unreachable!() };

    let mk_rt = |ctx: &LowerCtx, name: &str| -> IrExpr {
        ctx.mk(IrExprKind::RuntimeCall { symbol: sym(name), args: vec![] }, Ty::Int, span)
    };
    let mk_var = |ctx: &LowerCtx, id: VarId, ty: Ty| -> IrExpr {
        ctx.mk(IrExprKind::Var { id }, ty, span)
    };
    let mk_int = |ctx: &LowerCtx, v: i64| -> IrExpr {
        ctx.mk(IrExprKind::LitInt { value: v }, Ty::Int, span)
    };
    let mk_if = |ctx: &LowerCtx, c: IrExpr, t: IrExpr, e: IrExpr, ty: Ty| -> IrExpr {
        ctx.mk(IrExprKind::If { cond: Box::new(c), then: Box::new(t), else_: Box::new(e) }, ty, span)
    };
    let mk_cmp = |ctx: &LowerCtx, op: almide_ir::BinOp, l: IrExpr, r: IrExpr| -> IrExpr {
        ctx.mk(IrExprKind::BinOp { op, left: Box::new(l), right: Box::new(r) }, Ty::Bool, span)
    };
    let bind = |ctx: &mut LowerCtx, name: &str, m: Mutability, ty: Ty, value: IrExpr| -> (VarId, IrStmt) {
        let v = ctx.var_table.alloc(sym(name), ty.clone(), m, span);
        (v, IrStmt { kind: IrStmtKind::Bind { var: v, mutability: m, ty, value }, span })
    };
    let assign = |v: VarId, value: IrExpr| -> IrStmt {
        IrStmt { kind: IrStmtKind::Assign { var: v, value }, span }
    };

    let list_ir = lower_expr(ctx, list);
    let elem_ty = match &list_ir.ty {
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => a[0].clone(),
        _ => Ty::Unknown,
    };
    let winner_ty = match ctx.expr_ty(expr) {
        Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => a[0].clone(),
        _ => Ty::Unknown,
    };

    let mut stmts: Vec<IrStmt> = Vec::new();
    let budget_ir = match budget {
        Some(b) => lower_expr(ctx, b),
        None => mk_int(ctx, i64::MAX),
    };
    let (bv, st) = bind(ctx, "__rm_budget", Mutability::Let, Ty::Int, budget_ir);
    stmts.push(st);
    let list_ty = list_ir.ty.clone();
    let (xs, st) = bind(ctx, "__rm_xs", Mutability::Let, list_ty.clone(), list_ir);
    stmts.push(st);
    let zero = mk_int(ctx, 0);
    let (okv, st) = bind(ctx, "__rm_ok", Mutability::Var, Ty::Int, zero);
    stmts.push(st);
    let maxs = mk_int(ctx, i64::MAX);
    let (bsv, st) = bind(ctx, "__rm_bs", Mutability::Var, Ty::Int, maxs);
    stmts.push(st);
    let slotted = race_slotted(&winner_ty);
    let slot_ty = if slotted { Ty::result(winner_ty.clone(), Ty::String) } else { winner_ty.clone() };
    let dflt = if slotted {
        let empty = ctx.mk(IrExprKind::LitStr { value: String::new() }, Ty::String, span);
        ctx.mk(IrExprKind::ResultErr { expr: Box::new(empty) }, slot_ty.clone(), span)
    } else {
        race_zero(ctx, &winner_ty, span).expect("race_slotted = false implies a zero")
    };
    let (valv, st) = bind(ctx, "__rm_val", Mutability::Var, slot_ty.clone(), dflt);
    stmts.push(st);

    let ast::ExprKind::Lambda { params, body } = &mapper.kind else {
        unreachable!("FanRaceMap mapper is parser-gated to a 1-param lambda")
    };
    ctx.push_scope();
    let px = ctx.define_var(&params[0].name, elem_ty.clone(), Mutability::Let, span);
    let region_body = lower_body(ctx, body);
    ctx.pop_scope();
    let mapper_ret_ty = region_body.ty.clone();
    let region_call = outline_metered_arm_ir(
        ctx, mk_var(ctx, bv, Ty::Int), region_body, span,
        "almide_rt_prim_budget_enter", "almide_rt_prim_budget_exit",
    );

    let mut arm_stmts: Vec<IrStmt> = Vec::new();
    let (rv, st) = bind(ctx, "__rm_r", Mutability::Let, mapper_ret_ty.clone(), region_call);
    arm_stmts.push(st);
    let ex = mk_rt(ctx, "almide_rt_prim_budget_exhausted");
    let (exv, st) = bind(ctx, "__rm_ex", Mutability::Let, Ty::Int, ex);
    arm_stmts.push(st);
    let sp = mk_rt(ctx, "almide_rt_prim_budget_spend");
    let (spv, st) = bind(ctx, "__rm_sp", Mutability::Let, Ty::Int, sp);
    arm_stmts.push(st);
    let one = mk_int(ctx, 1);
    let zero = mk_int(ctx, 0);
    let subj = mk_var(ctx, rv, mapper_ret_ty.clone());
    let m_ok = ctx.mk(IrExprKind::Match {
        subject: Box::new(subj),
        arms: vec![
            IrMatchArm { pattern: IrPattern::Ok { inner: Box::new(IrPattern::Wildcard) }, guard: None, body: one },
            IrMatchArm { pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) }, guard: None, body: zero },
        ],
    }, Ty::Int, span);
    let (isokv, st) = bind(ctx, "__rm_isok", Mutability::Let, Ty::Int, m_ok);
    arm_stmts.push(st);
    let mk_flag = |ctx: &mut LowerCtx, c: IrExpr| -> IrExpr {
        mk_if(ctx, c, mk_int(ctx, 1), mk_int(ctx, 0), Ty::Int)
    };
    let mk_mul = |ctx: &LowerCtx, l: IrExpr, r: IrExpr| -> IrExpr {
        ctx.mk(IrExprKind::BinOp { op: almide_ir::BinOp::MulInt, left: Box::new(l), right: Box::new(r) }, Ty::Int, span)
    };
    let within = mk_cmp(ctx, almide_ir::BinOp::Eq, mk_var(ctx, exv, Ty::Int), mk_int(ctx, 0));
    let within01 = mk_flag(ctx, within);
    let cand_e = mk_mul(ctx, within01, mk_var(ctx, isokv, Ty::Int));
    let (candv, st) = bind(ctx, "__rm_cand", Mutability::Let, Ty::Int, cand_e);
    arm_stmts.push(st);
    let no_winner = mk_cmp(ctx, almide_ir::BinOp::Eq, mk_var(ctx, okv, Ty::Int), mk_int(ctx, 0));
    let nw01 = mk_flag(ctx, no_winner);
    let (nwv, st) = bind(ctx, "__rm_nw", Mutability::Let, Ty::Int, nw01);
    arm_stmts.push(st);
    let cheaper = mk_cmp(ctx, almide_ir::BinOp::Lt, mk_var(ctx, spv, Ty::Int), mk_var(ctx, bsv, Ty::Int));
    let ch01 = mk_flag(ctx, cheaper);
    let (chv, st) = bind(ctx, "__rm_ch", Mutability::Let, Ty::Int, ch01);
    arm_stmts.push(st);
    let ab = mk_mul(ctx, mk_var(ctx, nwv, Ty::Int), mk_var(ctx, chv, Ty::Int));
    let a_plus_b = ctx.mk(IrExprKind::BinOp {
        op: almide_ir::BinOp::AddInt,
        left: Box::new(mk_var(ctx, nwv, Ty::Int)),
        right: Box::new(mk_var(ctx, chv, Ty::Int)),
    }, Ty::Int, span);
    let or_e = ctx.mk(IrExprKind::BinOp {
        op: almide_ir::BinOp::SubInt,
        left: Box::new(a_plus_b),
        right: Box::new(ab),
    }, Ty::Int, span);
    let bet_e = mk_mul(ctx, mk_var(ctx, candv, Ty::Int), or_e);
    let (betv, st) = bind(ctx, "__rm_bet", Mutability::Let, Ty::Int, bet_e);
    arm_stmts.push(st);
    let m_val = if slotted {
        mk_var(ctx, rv, mapper_ret_ty.clone())
    } else {
        let payload_var = ctx.var_table.alloc(sym("__rm_okv"), winner_ty.clone(), Mutability::Let, span);
        let payload_body = mk_var(ctx, payload_var, winner_ty.clone());
        let pzero = race_zero(ctx, &winner_ty, span).expect("race_slotted = false implies a zero");
        ctx.mk(IrExprKind::Match {
            subject: Box::new(mk_var(ctx, rv, mapper_ret_ty.clone())),
            arms: vec![
                IrMatchArm {
                    pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: payload_var, ty: winner_ty.clone() }) },
                    guard: None, body: payload_body,
                },
                IrMatchArm { pattern: IrPattern::Err { inner: Box::new(IrPattern::Wildcard) }, guard: None, body: pzero },
            ],
        }, winner_ty.clone(), span)
    };
    let win_block = ctx.mk(IrExprKind::Block {
        stmts: vec![
            assign(okv, mk_int(ctx, 1)),
            assign(bsv, mk_var(ctx, spv, Ty::Int)),
            assign(valv, m_val),
        ],
        expr: None,
    }, Ty::Unit, span);
    let unit = ctx.mk(IrExprKind::Unit, Ty::Unit, span);
    let is_bet = mk_cmp(ctx, almide_ir::BinOp::Eq, mk_var(ctx, betv, Ty::Int), mk_int(ctx, 1));
    let take = mk_if(ctx, is_bet, win_block, unit, Ty::Unit);
    arm_stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: take }, span });

    let for_e = ctx.mk(IrExprKind::ForIn {
        var: px,
        var_tuple: None,
        iterable: Box::new(mk_var(ctx, xs, list_ty.clone())),
        body: arm_stmts,
    }, Ty::Unit, span);
    stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: for_e }, span });

    (stmts, okv, valv, winner_ty, slotted)
}

pub(crate) fn convert_option_unwraps_to_result(ctx: &mut LowerCtx, body: &mut IrExpr) {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    struct Rw<'c, 'a> {
        ctx: &'c mut LowerCtx<'a>,
    }
    impl IrMutVisitor for Rw<'_, '_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Unwrap { expr: inner } = &mut e.kind else { return };
            if !inner.ty.is_option() {
                return;
            }
            let inner_ty = inner.ty.clone();
            let payload_ty = inner_ty.option_inner().unwrap_or(Ty::Unknown);
            let result_ty = Ty::result(payload_ty.clone(), Ty::String);
            let span = inner.span.clone();
            let opt = std::mem::replace(
                &mut **inner,
                IrExpr { kind: IrExprKind::OptionNone, ty: inner_ty, span: span.clone(), def_id: None },
            );
            let v = self.ctx.var_table.alloc(sym("__opt_v"), payload_ty.clone(), Mutability::Let, span);
            let some_arm = IrMatchArm {
                pattern: IrPattern::Some { inner: Box::new(IrPattern::Bind { var: v, ty: payload_ty.clone() }) },
                guard: None,
                body: IrExpr {
                    kind: IrExprKind::ResultOk {
                        expr: Box::new(IrExpr { kind: IrExprKind::Var { id: v }, ty: payload_ty, span, def_id: None }),
                    },
                    ty: result_ty.clone(),
                    span,
                    def_id: None,
                },
            };
            let none_arm = IrMatchArm {
                pattern: IrPattern::None,
                guard: None,
                body: IrExpr {
                    kind: IrExprKind::ResultErr {
                        expr: Box::new(IrExpr { kind: IrExprKind::LitStr { value: "none".into() }, ty: Ty::String, span, def_id: None }),
                    },
                    ty: result_ty.clone(),
                    span,
                    def_id: None,
                },
            };
            **inner = IrExpr {
                kind: IrExprKind::Match { subject: Box::new(opt), arms: vec![some_arm, none_arm] },
                ty: result_ty,
                span,
                def_id: None,
            };
        }
    }
    Rw { ctx }.visit_expr_mut(body);
}

pub(crate) fn race_zero(ctx: &LowerCtx, ty: &Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    let kind = match ty {
        Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 => IrExprKind::LitInt { value: 0 },
        Ty::Float | Ty::Float32 | Ty::Float64 => IrExprKind::LitFloat { value: 0.0 },
        Ty::Bool => IrExprKind::LitBool { value: false },
        Ty::String => IrExprKind::LitStr { value: String::new() },
        _ => return None,
    };
    Some(ctx.mk(kind, ty.clone(), span))
}

pub(crate) fn race_slotted(ty: &Ty) -> bool {
    !matches!(
        ty,
        Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float | Ty::Float32 | Ty::Float64 | Ty::Bool | Ty::String
    )
}
