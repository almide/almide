pub(crate) fn range_counting_vars(body: &IrExpr) -> HashMap<VarId, IrExpr> {
    use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
    #[derive(Default)]
    struct Scan {
        cand: HashMap<VarId, IrExpr>,
        disqualified: std::collections::HashSet<VarId>,
        head_read: std::collections::HashSet<VarId>,
    }
    impl Scan {
        fn disqualify_reads(&mut self, e: &IrExpr) {
            struct Reads<'a>(&'a mut std::collections::HashSet<VarId>);
            impl IrVisitor for Reads<'_> {
                fn visit_expr(&mut self, e: &IrExpr) {
                    if let IrExprKind::Var { id } = &e.kind {
                        self.0.insert(*id);
                    }
                    walk_expr(self, e);
                }
            }
            Reads(&mut self.disqualified).visit_expr(e);
        }
    }
    impl IrVisitor for Scan {
        fn visit_stmt(&mut self, stmt: &IrStmt) {
            match &stmt.kind {
                IrStmtKind::Bind { var, value, .. } => {
                    if matches!(&value.kind, IrExprKind::Range { start, .. }
                        if matches!(start.kind, IrExprKind::LitInt { .. }))
                    {
                        if self.cand.insert(*var, value.clone()).is_some() {
                            self.disqualified.insert(*var);
                        }
                    }
                    walk_stmt(self, stmt);
                }
                IrStmtKind::Assign { var, .. } => {
                    self.disqualified.insert(*var);
                    walk_stmt(self, stmt);
                }
                _ => walk_stmt(self, stmt),
            }
        }
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::ForIn { var_tuple, iterable, body, .. } = &e.kind {
                let head_ok = var_tuple.is_none()
                    && matches!(&iterable.kind, IrExprKind::Var { .. });
                match (&iterable.kind, head_ok) {
                    (IrExprKind::Var { id }, true) => {
                        self.head_read.insert(*id);
                    }
                    _ => self.disqualify_reads(iterable),
                }
                for s in body {
                    self.visit_stmt(s);
                }
                return;
            }
            if let IrExprKind::Var { id } = &e.kind {
                self.disqualified.insert(*id);
            }
            walk_expr(self, e);
        }
    }
    let mut s = Scan::default();
    s.visit_expr(body);
    s.cand.retain(|v, _| !s.disqualified.contains(v) && s.head_read.contains(v));
    s.cand
}
