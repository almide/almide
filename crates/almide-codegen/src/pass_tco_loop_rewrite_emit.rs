fn emit_tail_call_replacement(args: Vec<IrExpr>, f: &TailFrame<'_>) -> IrExpr {
    let TailFrame { params, temps, dec_params, owned_params, borrowed_params, .. } = *f;
    let mut stmts: Vec<IrStmt> = Vec::new();

    let identity_carry: Vec<bool> = args.iter().enumerate().map(|(i, arg)| {
        carried_var(arg) == Some(params[i].0)
    }).collect();

    let args: Vec<Option<IrExpr>> = args.into_iter().enumerate().map(|(i, arg)| {
        if identity_carry[i] { return None; }
        Some(if borrowed_params.contains(&i) { arg } else { strip_borrow(arg) })
    }).collect();

    let (moved, moved_sources) = movable_accumulators(&args, params, &identity_carry, owned_params);

    let mut args: Vec<(usize, Option<IrExpr>)> = args.into_iter().enumerate().collect();
    args.sort_by_key(|(_, a)| !a.as_ref().is_some_and(|a| almide_ir::top_let_storage::clone_free(&a.ty) && reads_only(a)));
    for (i, arg) in args {
        let Some(arg) = arg else { continue };
        let (tmp_var, tmp_ty) = &temps[i];
        let value = move_either_way_sources(wrap_owned_reads_except(arg, owned_params, &moved), &moved_sources);
        stmts.push(IrStmt {
            kind: IrStmtKind::Bind {
                var: *tmp_var,
                mutability: Mutability::Let,
                ty: tmp_ty.clone(),
                value,
            },
            span: None,
        });
    }

    for p in dec_params {
        stmts.push(IrStmt { kind: IrStmtKind::RcDec { var: *p }, span: None });
    }

    for (i, (param_var, _)) in params.iter().enumerate() {
        if identity_carry[i] { continue; }
        let (tmp_var, tmp_ty) = &temps[i];
        stmts.push(IrStmt {
            kind: IrStmtKind::Assign {
                var: *param_var,
                value: IrExpr {
                    kind: IrExprKind::Var { id: *tmp_var },
                    ty: tmp_ty.clone(),
                    span: None, def_id: None,
                },
            },
            span: None,
        });
    }

    let continue_expr = IrExpr {
        kind: IrExprKind::Continue,
        ty: Ty::Unit,
        span: None, def_id: None,
    };

    IrExpr {
        kind: IrExprKind::Block {
            stmts,
            expr: Some(Box::new(continue_expr)),
        },
        ty: Ty::Unit,
        span: None, def_id: None,
    }
}

fn emit_base_case(expr: IrExpr, result_var: VarId, dec_params: &[VarId], owned_params: &HashSet<VarId>) -> IrExpr {
    let result_is_heap = tco_is_heap(&expr.ty);

    let mut census: HashMap<VarId, OwnedReadCensus> = HashMap::new();
    census_owned_reads(&expr, owned_params, false, &mut census);
    let moved_by = |pred: fn(&OwnedReadCensus) -> bool| -> HashSet<VarId> {
        owned_params.iter().copied().filter(|p| census.get(p).is_some_and(pred)).collect()
    };
    let expr = wrap_owned_reads_except(expr, owned_params, &moved_by(OwnedReadCensus::only_bare));
    let expr = move_either_way_sources(expr, &moved_by(OwnedReadCensus::only_source));

    let assign = IrStmt {
        kind: IrStmtKind::Assign {
            var: result_var,
            value: expr,
        },
        span: None,
    };

    let mut stmts = vec![assign];
    if !result_is_heap {
        for p in dec_params {
            stmts.push(IrStmt { kind: IrStmtKind::RcDec { var: *p }, span: None });
        }
    }

    let break_expr = IrExpr {
        kind: IrExprKind::Break,
        ty: Ty::Unit,
        span: None, def_id: None,
    };

    IrExpr {
        kind: IrExprKind::Block {
            stmts,
            expr: Some(Box::new(break_expr)),
        },
        ty: Ty::Unit,
        span: None, def_id: None,
    }
}

include!("pass_tco_owned_reads.rs");

fn reads_only(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitBool { .. } | IrExprKind::Unit => true,
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => reads_only(object),
        IrExprKind::Deref { expr } | IrExprKind::Borrow { expr, mutable: false, .. } | IrExprKind::Clone { expr } => reads_only(expr),
        IrExprKind::UnOp { operand, .. } => reads_only(operand),
        IrExprKind::BinOp { op, left, right } => !matches!(
            op,
            BinOp::DivInt | BinOp::ModInt | BinOp::DivFloat | BinOp::ModFloat | BinOp::PowInt | BinOp::PowFloat
        ) && matches!(
            op,
            BinOp::AddInt | BinOp::SubInt | BinOp::MulInt | BinOp::AddFloat | BinOp::SubFloat | BinOp::MulFloat
                | BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Gt | BinOp::Lte | BinOp::Gte | BinOp::And | BinOp::Or
        ) && reads_only(left) && reads_only(right),
        _ => false,
    }
}
