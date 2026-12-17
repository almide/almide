use super::*;

impl Lower<'_> {
    pub(super) fn copy_out_ref_captures(&mut self, expr: &mut IrExpr) {
        let lambda = match &expr.kind {
            IrExprKind::RcWrap { expr: inner, .. } => inner,
            _ => &*expr,
        };
        let IrExprKind::Lambda { params, body, .. } = &lambda.kind else { return };
        if params.first().is_some_and(|(v, _)| self.ann.borrowed_lambda_params.contains(v)) {
            return;
        }
        let own: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
        let captured: Vec<VarId> = almide_ir::free_vars::free_vars(body, &own).into_iter()
            .filter(|v| self.ref_binders.contains(v) && almide_ir::top_let_storage::clone_free(&self.vt.get(*v).ty))
            .collect();
        if captured.is_empty() {
            return;
        }
        let span = expr.span;
        let mut value = std::mem::replace(expr, mk(IrExprKind::Unit, Ty::Unit, None));
        let lambda = match &mut value.kind {
            IrExprKind::RcWrap { expr: inner, .. } => &mut **inner,
            _ => &mut value,
        };
        let mut stmts = Vec::with_capacity(captured.len());
        for v in captured {
            let ty = self.vt.get(v).ty.clone();
            let copy = self.vt.alloc_like(v, ty.clone(), Mutability::Let);
            if let IrExprKind::Lambda { body, .. } = &mut lambda.kind {
                **body = almide_ir::substitute::substitute_var_in_expr(body, v, &mk(IrExprKind::Var { id: copy }, ty.clone(), span));
            }
            stmts.push(IrStmt {
                kind: IrStmtKind::Bind { var: copy, mutability: Mutability::Let, ty: ty.clone(), value: mk(IrExprKind::Var { id: v }, ty, span) },
                span,
            });
        }
        let ty = value.ty.clone();
        *expr = mk(IrExprKind::Block { stmts, expr: Some(Box::new(value)) }, ty, span);
    }
}
