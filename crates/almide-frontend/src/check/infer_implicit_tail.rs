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

    pub(crate) fn queue_discarded_values(&mut self, expr: &ast::Expr) {
        let mut leaves = Vec::new();
        Self::tail_leaves(expr, &mut leaves);
        for leaf in leaves {
            if self.called_for_its_effect(leaf) {
                continue;
            }
            if let (Some(ty), Some(span)) = (self.type_map.get(&leaf.id).cloned(), leaf.span) {
                self.deferred_discarded_values.push((ty, span));
            }
        }
    }

    fn called_for_its_effect(&self, e: &ast::Expr) -> bool {
        match &e.kind {
            ExprKind::Paren { expr } | ExprKind::Unwrap { expr, .. } => self.called_for_its_effect(expr),
            ExprKind::Pipe { right, .. } => match &right.kind {
                ExprKind::Call { callee, .. } => self.callee_declared_for_effect(callee),
                _ => self.callee_declared_for_effect(right),
            },
            ExprKind::Call { callee, .. } => self.callee_declared_for_effect(callee),
            _ => false,
        }
    }

    fn callee_declared_for_effect(&self, callee: &ast::Expr) -> bool {
        let for_effect = |sig: &crate::types::FnSig| sig.is_effect || !sig.mut_params.is_empty();
        match &callee.kind {
            ExprKind::Ident { name, .. } if self.env.lookup_var(name).is_some() => {
                let t = self.env.lookup_var(name).map(|t| resolve_ty(t, &self.uf));
                matches!(t, Some(Ty::Fn { is_effect: true, .. }) | Some(Ty::Unknown) | Some(Ty::TypeVar(_)))
            }
            ExprKind::Member { object, field } if self.object_shadowed_by_local(object) || !matches!(object.kind, ExprKind::Ident { .. }) => {
                let Some(obj_ty) = self.type_map.get(&object.id).map(|t| resolve_ty(t, &self.uf)) else { return true };
                let mut sigs: Vec<crate::types::FnSig> = Vec::new();
                if let Some(m) = super::builtin_calls::builtin_module_for_type(&obj_ty) {
                    sigs.extend(crate::stdlib::lookup_sig(m, field.as_str()));
                }
                if let Some(t) = self.resolve_type_name(&obj_ty)
                    && let Some(key) = crate::canonicalize::registration::convention_fn_key(&self.env, &t, field.as_str())
                {
                    sigs.extend(self.env.functions.get(&key).cloned());
                }
                sigs.extend(self.env.functions.get(&sym(field.as_str())).cloned());
                if let Ty::Record { fields } = self.env.resolve_named(&obj_ty)
                    && let Some((_, Ty::Fn { is_effect, .. })) = fields.iter().find(|(n, _)| n == field)
                {
                    return *is_effect;
                }
                sigs.is_empty() || sigs.iter().any(for_effect)
            }
            ExprKind::Ident { .. } | ExprKind::Member { .. } => self.lookup_call_sig(callee).is_none_or(|s| for_effect(&s)),
            ExprKind::TypeName { .. } => false,
            _ => match self.type_map.get(&callee.id).map(|t| resolve_ty(t, &self.uf)) {
                Some(Ty::Fn { is_effect, .. }) => is_effect,
                _ => true,
            },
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
