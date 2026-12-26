pub(crate) fn desugar_stmt_value_nested_unwrap(
    body: &IrExpr,
    next_var: &mut u32,
) -> Option<IrExpr> {
    if !has_candidate_unwrap(body) {
        return None;
    }
    let mut out = body.clone();
    if nested_unwrap_rewrite_expr(&mut out, next_var) {
        return Some(out);
    }
    if matches!(&out.kind, almide_ir::IrExprKind::Lambda { .. }) {
        return None;
    }
    if let Some((bind, span)) = take_innermost_scalar_unwrap(&mut out, next_var) {
        let tail = out;
        let ty = tail.ty.clone();
        let tspan = tail.span.clone();
        return Some(IrExpr {
            kind: almide_ir::IrExprKind::Block {
                stmts: vec![almide_ir::IrStmt { kind: bind, span }],
                expr: Some(Box::new(tail)),
            },
            ty,
            span: tspan,
            def_id: None,
        });
    }
    None
}

fn nested_unwrap_rewrite_expr(e: &mut IrExpr, next_var: &mut u32) -> bool {
    use almide_ir::IrExprKind;
    match &mut e.kind {
        IrExprKind::Block { stmts, expr } => {
            if nested_unwrap_rewrite_stmts(stmts, next_var) {
                return true;
            }
            if let Some(t) = expr {
                if nested_unwrap_rewrite_expr(t, next_var) {
                    return true;
                }
                if let Some((bind, span)) = take_innermost_scalar_unwrap(t, next_var) {
                    stmts.push(almide_ir::IrStmt { kind: bind, span });
                    return true;
                }
            }
            false
        }
        IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => {
            nested_unwrap_rewrite_stmts(body, next_var)
        }
        IrExprKind::If { cond, then, else_ } => {
            nested_unwrap_rewrite_expr(cond, next_var)
                || nested_unwrap_rewrite_expr(then, next_var)
                || nested_unwrap_rewrite_expr(else_, next_var)
        }
        IrExprKind::Match { subject, arms } => {
            if nested_unwrap_rewrite_expr(subject, next_var) {
                return true;
            }
            for a in arms.iter_mut() {
                if nested_unwrap_rewrite_expr(&mut a.body, next_var) {
                    return true;
                }
            }
            false
        }
        _ => false,
    }
}

fn nested_unwrap_rewrite_stmts(
    stmts: &mut Vec<almide_ir::IrStmt>,
    next_var: &mut u32,
) -> bool {
    use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, Mutability, VarId};
    for i in 0..stmts.len() {
        let (root_ok, value) = match &mut stmts[i].kind {
            IrStmtKind::Bind { value, .. } => (false, Some(value)),
            IrStmtKind::Assign { value, .. } => (true, Some(value)),
            IrStmtKind::Expr { expr } => {
                if nested_unwrap_rewrite_expr(expr, next_var) {
                    return true;
                }
                if matches!(expr.kind, IrExprKind::Call { .. }) {
                    if let Some((bind, span)) = take_innermost_scalar_unwrap(expr, next_var) {
                        stmts.insert(i, IrStmt { kind: bind, span });
                        return true;
                    }
                }
                (false, None)
            }
            _ => (false, None),
        };
        let Some(value) = value else { continue };
        if nested_unwrap_rewrite_expr(value, next_var) {
            return true;
        }
        if factor_branch_unwrap(value) {
            return true;
        }
        if crate::lower::owned_tco_slots()
            && matches!(value.kind, IrExprKind::If { .. } | IrExprKind::Match { .. })
            && hoist_unwrap_in_branch_value(value, next_var) {
            return true;
        }
        let at_root = matches!(&value.kind, IrExprKind::Unwrap { .. });
        if at_root && !root_ok {
            let IrExprKind::Unwrap { expr: inner } = &mut value.kind else { unreachable!() };
            if let Some(u) = take_innermost_scalar_unwrap(inner, next_var) {
                let (bind, span) = u;
                stmts.insert(i, IrStmt { kind: bind, span });
                return true;
            }
            continue;
        }
        if let Some((bind, span)) = take_innermost_scalar_unwrap(value, next_var) {
            stmts.insert(i, IrStmt { kind: bind, span });
            return true;
        }
        if at_root && root_ok {
            let ty = value.ty.clone();
            let span = value.span.clone();
            let var = VarId(*next_var);
            *next_var += 1;
            let unwrap_expr = std::mem::replace(
                value,
                IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span: span.clone(), def_id: None },
            );
            stmts.insert(
                i,
                IrStmt {
                    kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: unwrap_expr },
                    span,
                },
            );
            return true;
        }
    }
    false
}

fn factor_branch_unwrap(value: &mut almide_ir::IrExpr) -> bool {
    use almide_ir::{IrExpr, IrExprKind};
    let IrExprKind::If { cond, then, else_ } = &value.kind else { return false };
    let (IrExprKind::Unwrap { expr: a }, IrExprKind::Unwrap { expr: b }) = (&then.kind, &else_.kind) else {
        return false;
    };
    if a.ty != b.ty || then.ty != value.ty || else_.ty != value.ty {
        return false;
    }
    let carrier = IrExpr {
        kind: IrExprKind::If { cond: cond.clone(), then: a.clone(), else_: b.clone() },
        ty: a.ty.clone(),
        span: value.span,
        def_id: None,
    };
    let kind = IrExprKind::Unwrap { expr: Box::new(carrier) };
    *value = IrExpr { kind, ty: value.ty.clone(), span: value.span, def_id: value.def_id };
    true
}

fn hoist_unwrap_in_branch_value(value: &mut almide_ir::IrExpr, next_var: &mut u32) -> bool {
    use almide_ir::{IrExpr, IrExprKind, IrStmt};
    match &mut value.kind {
        IrExprKind::If { then, else_, .. } => {
            hoist_unwrap_in_branch_value(then, next_var) || hoist_unwrap_in_branch_value(else_, next_var)
        }
        IrExprKind::Match { arms, .. } => {
            arms.iter_mut().any(|a| hoist_unwrap_in_branch_value(&mut a.body, next_var))
        }
        IrExprKind::List { .. } | IrExprKind::Tuple { .. } | IrExprKind::Call { .. } => {
            let Some((bind, span)) = take_innermost_scalar_unwrap(value, next_var) else { return false };
            let ty = value.ty.clone();
            let at = value.span;
            let tail = std::mem::replace(value, IrExpr { kind: IrExprKind::Unit, ty: ty.clone(), span: at, def_id: None });
            value.kind = IrExprKind::Block { stmts: vec![IrStmt { kind: bind, span }], expr: Some(Box::new(tail)) };
            true
        }
        _ => false,
    }
}

fn is_hoistable_unwrap(e: &IrExpr) -> bool {
    use almide_ir::IrExprKind;
    matches!(
        &e.kind,
        IrExprKind::Unwrap { expr: inner }
            if matches!(
                    &inner.ty,
                    almide_lang::types::Ty::Applied(
                        almide_lang::types::constructor::TypeConstructorId::Result
                            | almide_lang::types::constructor::TypeConstructorId::Option,
                        _
                    )
                )
    )
}

fn has_candidate_unwrap(body: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
    use almide_ir::{IrExprKind, IrStmt, IrStmtKind};
    struct V(bool);
    impl IrVisitor for V {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.0 || is_hoistable_unwrap(e) {
                self.0 = true;
                return;
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Assign { value, .. } = &s.kind {
                if matches!(value.kind, IrExprKind::Unwrap { .. }) {
                    self.0 = true;
                    return;
                }
            }
            walk_stmt(self, s);
        }
    }
    let mut v = V(false);
    v.visit_expr(body);
    v.0
}

fn take_innermost_scalar_unwrap(
    value: &mut almide_ir::IrExpr,
    next_var: &mut u32,
) -> Option<(almide_ir::IrStmtKind, Option<almide_ir::Span>)> {
    use almide_ir::{IrExpr, IrExprKind, IrStmtKind, Mutability, VarId};

    fn hoist_here(e: &mut IrExpr, next_var: &mut u32) -> (IrStmtKind, Option<almide_ir::Span>) {
        let ty = e.ty.clone();
        let span = e.span.clone();
        let var = VarId(*next_var);
        *next_var += 1;
        let unwrap_expr = std::mem::replace(
            e,
            IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span: span.clone(), def_id: None },
        );
        (IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: unwrap_expr }, span)
    }

    fn search(
        e: &mut IrExpr,
        next_var: &mut u32,
        at_root: bool,
    ) -> Option<(IrStmtKind, Option<almide_ir::Span>)> {
        if !at_root && is_hoistable_unwrap(e) {
            return Some(hoist_here(e, next_var));
        }
        match &mut e.kind {
            IrExprKind::BinOp { op, left, right } => {
                if matches!(op, almide_ir::BinOp::And | almide_ir::BinOp::Or) {
                    return None;
                }
                if let Some(found) = search(left, next_var, false) {
                    return Some(found);
                }
                if !crate::lower::expr_contains_call(left) {
                    return search(right, next_var, false);
                }
                None
            }
            IrExprKind::Call {
                target: almide_ir::CallTarget::Named { .. } | almide_ir::CallTarget::Module { .. },
                args: elements,
                ..
            }
            | IrExprKind::List { elements }
            | IrExprKind::Tuple { elements } => {
                for el in elements.iter_mut() {
                    if let Some(found) = search(el, next_var, false) {
                        return Some(found);
                    }
                    if crate::lower::expr_contains_call(el) {
                        return None;
                    }
                }
                None
            }
            _ => None,
        }
    }

    search(value, next_var, true)
}
