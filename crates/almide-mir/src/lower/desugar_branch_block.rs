fn desugar_nested_branch_block_arm(
    body: &IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else { return None };
    let mut changed = false;
    let new_stmts: Vec<IrStmt> = stmts
        .iter()
        .map(|s| match &s.kind {
            IrStmtKind::Bind { var, mutability, ty, value } => {
                match desugar_lambda_let_branches(value) {
                    Some(nv) => {
                        changed = true;
                        IrStmt {
                            kind: IrStmtKind::Bind {
                                var: *var,
                                mutability: *mutability,
                                ty: ty.clone(),
                                value: nv,
                            },
                            span: s.span,
                        }
                    }
                    None => s.clone(),
                }
            }
            IrStmtKind::Expr { expr } if branch_stmt_arms_normalize_in_place(expr) => {
                match desugar_nested_branch_arms(expr, next_var, layouts) {
                    Some(expr) => {
                        changed = true;
                        IrStmt { kind: IrStmtKind::Expr { expr }, span: s.span }
                    }
                    None => s.clone(),
                }
            }
            _ => s.clone(),
        })
        .collect();
    let nt = tail.as_deref().and_then(|t| desugar_heap_branches_inner(t, next_var, layouts));
    if nt.is_some() {
        changed = true;
    }
    if !changed {
        return None;
    }
    Some(IrExpr {
        kind: IrExprKind::Block {
            stmts: new_stmts,
            expr: nt.map(Box::new).or_else(|| tail.clone()),
        },
        ty: body.ty.clone(),
        span: body.span,
        def_id: body.def_id,
    })
}

fn branch_stmt_arms_normalize_in_place(expr: &IrExpr) -> bool {
    matches!(expr.kind, IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. })
        && !propagates_outside_lambdas(expr)
}

fn propagates_outside_lambdas(e: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct P(bool);
    impl IrVisitor for P {
        fn visit_expr(&mut self, e: &IrExpr) {
            match e.kind {
                IrExprKind::Lambda { .. } => {}
                IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } => self.0 = true,
                _ => walk_expr(self, e),
            }
        }
    }
    let mut p = P(false);
    p.visit_expr(e);
    p.0
}

