fn parse_slot_index(name: &str) -> Result<usize, LowerError> {
    name.strip_prefix("_slot_")
        .and_then(|rest| rest.parse::<usize>().ok())
        .ok_or_else(|| LowerError::UnexpectedNode(format!("unknown bare symbol `{name}`")))
}

fn list_elem_ty(ty: &Ty) -> Option<Ty> {
    ty.inner().cloned()
}

fn is_matrix_ty(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(
        ty,
        Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _)
    )
}

pub(crate) fn inline_let_split_matrix_chain(expr: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: Some(trailing) } = &expr.kind else {
        return None;
    };
    if stmts.is_empty() {
        return None;
    }
    if !is_matrix_callish(trailing) {
        return None;
    }

    let mut current: IrExpr = (**trailing).clone();
    let bind_vars: Vec<VarId> = collect_bind_vars(stmts)?;

    for stmt in stmts.iter().rev() {
        let IrStmtKind::Bind { var, value, .. } = &stmt.kind else {
            return None;
        };
        if !is_matrix_callish(value) {
            return None;
        }
        if !is_used_exactly_once(&current, *var) {
            return None;
        }
        let value_inlined = inline_let_split_matrix_chain(value)
            .unwrap_or_else(|| value.clone());
        current = substitute_var_in_expr(&current, *var, &value_inlined);
    }

    for v in bind_vars {
        if expr_references_var(&current, v) {
            return None;
        }
    }
    Some(current)
}

fn collect_bind_vars(stmts: &[almide_ir::IrStmt]) -> Option<Vec<VarId>> {
    stmts.iter().map(|s| match &s.kind {
        IrStmtKind::Bind { var, .. } => Some(*var),
        _ => None,
    }).collect()
}

fn is_matrix_callish(expr: &IrExpr) -> bool {
    matches!(
        &expr.kind,
        IrExprKind::Call { target: CallTarget::Module { module, .. }, .. }
            if module.as_str() == "matrix"
    )
}

fn is_used_exactly_once(expr: &IrExpr, target: VarId) -> bool {
    count_var_refs(expr, target) == 1
}

fn expr_references_var(expr: &IrExpr, target: VarId) -> bool {
    count_var_refs(expr, target) > 0
}

fn count_var_refs(expr: &IrExpr, target: VarId) -> usize {
    use almide_ir::{walk_expr, IrVisitor, IrStmt};
    struct Counter { target: VarId, count: usize }
    impl IrVisitor for Counter {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                if *id == self.target { self.count += 1; }
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            almide_ir::walk_stmt(self, s);
        }
    }
    let mut c = Counter { target, count: 0 };
    c.visit_expr(expr);
    c.count
}

fn lambda_ret_ty(expr: &IrExpr) -> Option<Ty> {
    match &expr.ty {
        Ty::Fn { ret, .. } => Some((**ret).clone()),
        _ => None,
    }
}

fn fresh_sym(vt: &VarTable) -> Sym {
    sym(&format!("__egg_v{}", vt.len()))
}

fn build_identity_lambda(elem_ty: Ty, vt: &mut VarTable) -> IrExpr {
    let name = fresh_sym(vt);
    let var = vt.alloc(name, elem_ty.clone(), Mutability::Let, None);
    IrExpr {
        kind: IrExprKind::Lambda {
            params: vec![(var, elem_ty.clone())],
            body: Box::new(IrExpr {
                kind: IrExprKind::Var { id: var },
                ty: elem_ty.clone(),
                span: None, def_id: None,
            }),
            lambda_id: None,
        },
        ty: Ty::Fn {
            params: vec![elem_ty.clone()],
            ret: Box::new(elem_ty),
                is_effect: false,
        },
        span: None, def_id: None,
    }
}

fn compose_lambdas_fresh(
    f: &IrExpr,
    g: &IrExpr,
    vt: &mut VarTable,
) -> Result<IrExpr, LowerError> {
    let (f_param_id, f_param_ty, f_body) = unary_lambda_parts(f)?;
    let (g_param_id, _g_param_ty, g_body) = unary_lambda_parts(g)?;

    let name = fresh_sym(vt);
    let fresh = vt.alloc(name, f_param_ty.clone(), Mutability::Let, None);
    let fresh_var = IrExpr {
        kind: IrExprKind::Var { id: fresh },
        ty: f_param_ty.clone(),
        span: None, def_id: None,
    };
    let f_body_fresh = substitute_var_in_expr(f_body, f_param_id, &fresh_var);
    let composed_body = substitute_var_in_expr(g_body, g_param_id, &f_body_fresh);

    let ret_ty = lambda_ret_ty(g).unwrap_or_else(|| composed_body.ty.clone());

    Ok(IrExpr {
        kind: IrExprKind::Lambda {
            params: vec![(fresh, f_param_ty.clone())],
            body: Box::new(composed_body),
            lambda_id: None,
        },
        ty: Ty::Fn {
            params: vec![f_param_ty],
            ret: Box::new(ret_ty),
                is_effect: false,
        },
        span: None, def_id: None,
    })
}

fn compose_predicates_fresh(
    p: &IrExpr,
    q: &IrExpr,
    vt: &mut VarTable,
) -> Result<IrExpr, LowerError> {
    let (p_param_id, p_param_ty, p_body) = unary_lambda_parts(p)?;
    let (q_param_id, _q_param_ty, q_body) = unary_lambda_parts(q)?;

    let name = fresh_sym(vt);
    let fresh = vt.alloc(name, p_param_ty.clone(), Mutability::Let, None);
    let fresh_var = IrExpr {
        kind: IrExprKind::Var { id: fresh },
        ty: p_param_ty.clone(),
        span: None, def_id: None,
    };
    let p_body_fresh = substitute_var_in_expr(p_body, p_param_id, &fresh_var);
    let q_body_fresh = substitute_var_in_expr(q_body, q_param_id, &fresh_var);

    let and_body = IrExpr {
        kind: IrExprKind::BinOp {
            op: BinOp::And,
            left: Box::new(p_body_fresh),
            right: Box::new(q_body_fresh),
        },
        ty: Ty::Bool,
        span: None, def_id: None,
    };

    Ok(IrExpr {
        kind: IrExprKind::Lambda {
            params: vec![(fresh, p_param_ty.clone())],
            body: Box::new(and_body),
            lambda_id: None,
        },
        ty: Ty::Fn {
            params: vec![p_param_ty],
            ret: Box::new(Ty::Bool),
                is_effect: false,
        },
        span: None, def_id: None,
    })
}

fn unary_lambda_parts(expr: &IrExpr) -> Result<(VarId, Ty, &IrExpr), LowerError> {
    let IrExprKind::Lambda { params, body, .. } = &expr.kind else {
        return Err(LowerError::NotUnaryLambda);
    };
    let [(id, ty)] = params.as_slice() else {
        return Err(LowerError::NotUnaryLambda);
    };
    Ok((*id, ty.clone(), body.as_ref()))
}

fn binary_lambda_parts(
    expr: &IrExpr,
) -> Result<(VarId, Ty, VarId, Ty, &IrExpr), LowerError> {
    let IrExprKind::Lambda { params, body, .. } = &expr.kind else {
        return Err(LowerError::NotUnaryLambda);
    };
    let [(a_id, a_ty), (b_id, b_ty)] = params.as_slice() else {
        return Err(LowerError::NotUnaryLambda);
    };
    Ok((*a_id, a_ty.clone(), *b_id, b_ty.clone(), body.as_ref()))
}

fn distinct_elem_binder(
    acc_id: VarId,
    elem_id: VarId,
    elem_ty: &Ty,
    body: &IrExpr,
    vt: &mut VarTable,
) -> (VarId, IrExpr) {
    if vt.get(elem_id).name != vt.get(acc_id).name {
        return (elem_id, body.clone());
    }
    let fresh = vt.alloc(fresh_sym(vt), elem_ty.clone(), Mutability::Let, None);
    let fresh_ref = IrExpr {
        kind: IrExprKind::Var { id: fresh },
        ty: elem_ty.clone(),
        span: None,
        def_id: None,
    };
    (fresh, substitute_var_in_expr(body, elem_id, &fresh_ref))
}

fn compose_map_into_fold_fresh(
    f: &IrExpr,
    g: &IrExpr,
    vt: &mut VarTable,
) -> Result<IrExpr, LowerError> {
    let (f_param_id, f_param_ty, f_body) = unary_lambda_parts(f)?;
    let (g_acc_id, g_acc_ty, g_elem_id, _g_elem_ty, g_body) = binary_lambda_parts(g)?;

    let (f_param_id, f_body) =
        distinct_elem_binder(g_acc_id, f_param_id, &f_param_ty, f_body, vt);
    let composed_body = substitute_var_in_expr(g_body, g_elem_id, &f_body);
    let ret_ty = composed_body.ty.clone();
    Ok(IrExpr {
        kind: IrExprKind::Lambda {
            params: vec![
                (g_acc_id, g_acc_ty.clone()),
                (f_param_id, f_param_ty.clone()),
            ],
            body: Box::new(composed_body),
            lambda_id: None,
        },
        ty: Ty::Fn {
            params: vec![g_acc_ty, f_param_ty],
            ret: Box::new(ret_ty),
                is_effect: false,
        },
        span: None, def_id: None,
    })
}

fn compose_flatmaps_fresh(
    f: &IrExpr,
    g: &IrExpr,
    _vt: &mut VarTable,
) -> Result<IrExpr, LowerError> {
    let (f_param_id, f_param_ty, f_body) = unary_lambda_parts(f)?;
    let g_ty = g.ty.clone();
    let g_ret = lambda_ret_ty(g).unwrap_or_else(|| g_ty.clone());

    let inner_call = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Module {
                module: sym("list"),
                func: sym("flat_map"),
                def_id: None,
            },
            args: vec![f_body.clone(), g.clone()],
            type_args: vec![],
        },
        ty: g_ret.clone(),
        span: None, def_id: None,
    };

    Ok(IrExpr {
        kind: IrExprKind::Lambda {
            params: vec![(f_param_id, f_param_ty.clone())],
            body: Box::new(inner_call),
            lambda_id: None,
        },
        ty: Ty::Fn {
            params: vec![f_param_ty],
            ret: Box::new(g_ret),
                is_effect: false,
        },
        span: None, def_id: None,
    })
}

fn compose_map_filter_fresh(
    f: &IrExpr,
    p: &IrExpr,
    _vt: &mut VarTable,
) -> Result<IrExpr, LowerError> {
    let (f_param_id, f_param_ty, f_body) = unary_lambda_parts(f)?;
    let (p_param_id, _p_param_ty, p_body) = unary_lambda_parts(p)?;

    let p_applied = substitute_var_in_expr(p_body, p_param_id, f_body);
    let result_ty = f_body.ty.clone();
    let composed_body = IrExpr {
        kind: IrExprKind::If {
            cond: Box::new(p_applied),
            then: Box::new(IrExpr {
                kind: IrExprKind::OptionSome { expr: Box::new(f_body.clone()) },
                ty: Ty::option(result_ty.clone()),
                span: None, def_id: None,
            }),
            else_: Box::new(IrExpr {
                kind: IrExprKind::OptionNone,
                ty: Ty::option(result_ty.clone()),
                span: None, def_id: None,
            }),
        },
        ty: Ty::option(result_ty.clone()),
        span: None, def_id: None,
    };

    Ok(IrExpr {
        kind: IrExprKind::Lambda {
            params: vec![(f_param_id, f_param_ty.clone())],
            body: Box::new(composed_body),
            lambda_id: None,
        },
        ty: Ty::Fn {
            params: vec![f_param_ty],
            ret: Box::new(Ty::option(result_ty)),
                is_effect: false,
        },
        span: None, def_id: None,
    })
}

fn compose_filter_map_into_fold_fresh(
    fm: &IrExpr,
    g: &IrExpr,
    vt: &mut VarTable,
) -> Result<IrExpr, LowerError> {
    let (fm_param_id, fm_param_ty, fm_body) = unary_lambda_parts(fm)?;
    let (g_acc_id, g_acc_ty, g_elem_id, g_elem_ty, g_body) = binary_lambda_parts(g)?;

    let (fm_param_fresh, fm_body) =
        distinct_elem_binder(g_acc_id, fm_param_id, &fm_param_ty, fm_body, vt);
    let fm_body = &fm_body;

    let acc_ref = IrExpr {
        kind: IrExprKind::Var { id: g_acc_id },
        ty: g_acc_ty.clone(),
        span: None, def_id: None,
    };

    use almide_ir::{IrMatchArm, IrPattern};
    let some_arm = IrMatchArm {
        pattern: IrPattern::Some {
            inner: Box::new(IrPattern::Bind { var: g_elem_id, ty: g_elem_ty.clone() }),
        },
        guard: None,
        body: g_body.clone(),
    };
    let none_arm = IrMatchArm {
        pattern: IrPattern::None,
        guard: None,
        body: acc_ref,
    };
    let match_expr = IrExpr {
        kind: IrExprKind::Match {
            subject: Box::new(fm_body.clone()),
            arms: vec![some_arm, none_arm],
        },
        ty: g_acc_ty.clone(),
        span: None, def_id: None,
    };

    Ok(IrExpr {
        kind: IrExprKind::Lambda {
            params: vec![
                (g_acc_id, g_acc_ty.clone()),
                (fm_param_fresh, fm_param_ty.clone()),
            ],
            body: Box::new(match_expr),
            lambda_id: None,
        },
        ty: Ty::Fn {
            params: vec![g_acc_ty.clone(), fm_param_ty],
            ret: Box::new(g_acc_ty),
                is_effect: false,
        },
        span: None, def_id: None,
    })
}
