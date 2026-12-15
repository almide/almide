impl Checker {
    pub(crate) fn tail_leaves<'e>(expr: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
        match &expr.kind {
            ExprKind::Paren { expr } => Self::tail_leaves(expr, out),
            ExprKind::Block { expr: Some(tail), .. } => Self::tail_leaves(tail, out),
            ExprKind::Block { expr: None, .. } => {}
            ExprKind::If { then, else_, .. } => {
                Self::tail_leaves(then, out);
                Self::tail_leaves(else_, out);
            }
            ExprKind::Match { arms, .. } => {
                for arm in arms {
                    Self::tail_leaves(&arm.body, out);
                }
            }
            _ => out.push(expr),
        }
    }

    fn operand_call_leaves<'e>(expr: &'e ast::Expr, out: &mut Vec<&'e ast::Expr>) {
        match &expr.kind {
            ExprKind::Paren { expr } => Self::operand_call_leaves(expr, out),
            ExprKind::Binary { left, right, .. } => {
                Self::operand_call_leaves(left, out);
                Self::operand_call_leaves(right, out);
            }
            ExprKind::Unary { operand, .. } => Self::operand_call_leaves(operand, out),
            ExprKind::Call { .. } => out.push(expr),
            _ => {}
        }
    }

    fn is_branching(expr: &ast::Expr) -> bool {
        let mut leaves = Vec::new();
        Self::tail_leaves(expr, &mut leaves);
        !matches!(leaves.as_slice(), [only] if std::ptr::eq(*only, expr))
    }

    pub(crate) fn queue_implicit_prop_leaves(&mut self, expr: &ast::Expr, what: &'static str, must_use: bool) {
        let mut leaves = Vec::new();
        Self::tail_leaves(expr, &mut leaves);
        let operators: Vec<&ast::Expr> = leaves.iter().copied()
            .filter(|leaf| matches!(leaf.kind, ExprKind::Binary { .. } | ExprKind::Unary { .. }))
            .collect();
        for operator in operators {
            Self::operand_call_leaves(operator, &mut leaves);
        }
        let bang_legal = self.env.auto_unwrap || self.env.in_test_block;
        for leaf in leaves {
            if matches!(leaf.kind, ExprKind::Ok { .. } | ExprKind::Err { .. }) {
                continue;
            }
            let Some(ty) = self.type_map.get(&leaf.id).cloned() else { continue };
            let mechanical = matches!(leaf.kind, ExprKind::Call { .. }) && bang_legal;
            self.deferred_implicit_prop_checks.push((ty, leaf.span, what, mechanical, must_use));
        }
    }

    pub(crate) fn unqueue_implicit_prop_leaves(&mut self, expr: &ast::Expr) {
        let mut leaves = Vec::new();
        Self::tail_leaves(expr, &mut leaves);
        let spans: Vec<ast::Span> = leaves.iter().filter_map(|l| l.span).collect();
        self.deferred_implicit_prop_checks
            .retain(|(_, span, ..)| !span.is_some_and(|s| spans.contains(&s)));
    }
}
