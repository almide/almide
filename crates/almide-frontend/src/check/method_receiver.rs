impl Checker {
    pub(crate) fn method_receiver<'a>(&mut self, callee: &mut ast::Expr, mut args: impl Iterator<Item = &'a ast::Expr>) -> Option<Ty> {
        let ExprKind::Member { object, .. } = &mut callee.kind else { return None };
        if !self.is_value_receiver(object) {
            return None;
        }
        let takes_its_type = |a: &ast::Expr| {
            is_lambda_arg(a) || matches!(&a.kind, ExprKind::Ident { name } if self.fallible_marker_fns.contains(name))
        };
        if !args.any(takes_its_type) {
            return None;
        }
        let ty = self.infer_expr(object);
        Some(super::types::resolve_ty_keeping_literals(&ty, &self.uf))
    }

    fn is_value_receiver(&mut self, object: &ast::Expr) -> bool {
        match &object.kind {
            ExprKind::TypeName { name } if self.env.types.contains_key(name) => false,
            ExprKind::Ident { name } | ExprKind::TypeName { name } => {
                let own = self.current_module_prefix.as_deref().map(|prefix| sym(&format!("{prefix}.{name}")));
                let top_level = [Some(*name), own].into_iter().flatten().any(|key| self.env.top_lets.contains_key(&key));
                self.env.lookup_var(name).is_some()
                    || ((top_level || self.selective_top_let_ty(name).is_some())
                        && self.env.import_table.resolve(name.as_str()).is_none())
            }
            ExprKind::Member { object: owner, field } => {
                if self.resolve_dotted_module(&object.kind).is_some() {
                    return false;
                }
                match &owner.kind {
                    ExprKind::Ident { .. } if !self.is_value_receiver(owner) => !almide_base::names::is_type_side_name(field.as_str()),
                    ExprKind::Ident { .. } => true,
                    _ => self.is_value_receiver(owner),
                }
            }
            _ => true,
        }
    }

    fn method_sig_after_receiver(&mut self, receiver: &Ty, method: &Sym) -> (Option<crate::types::FnSig>, HashMap<Sym, Ty>) {
        let mut bindings = HashMap::new();
        let concrete = resolve_ty(receiver, &self.uf);
        let Some(mut sig) = self.method_sig(&concrete, method).filter(|sig| !sig.params.is_empty()) else {
            return (None, bindings);
        };
        let (_, first) = sig.params.remove(0);
        let apart = self.caller_letters_apart_from(&sig);
        Self::unify_apart(&first, receiver, &apart, &mut bindings);
        (Some(sig), bindings)
    }

    pub(crate) fn method_sig(&mut self, receiver: &Ty, method: &Sym) -> Option<crate::types::FnSig> {
        if matches!(self.resolve_field_type(receiver, method), Ty::Fn { .. }) {
            return None;
        }
        if let Some(module) = builtin_module_for_type(receiver) {
            let key = sym(&format!("{module}.{method}"));
            if let Some(sig) = self.env.functions.get(&key).cloned().or_else(|| crate::stdlib::lookup_sig(module, method)) {
                return Some(sig);
            }
        }
        let by_type = self.resolve_type_name(receiver)
            .and_then(|name| crate::canonicalize::registration::convention_fn_key(&self.env, &name, method));
        let by_module = match receiver {
            Ty::Named(name, _) => name.as_str().rsplit_once('.').map(|(module, _)| sym(&format!("{module}.{method}"))),
            _ => None,
        };
        by_type.into_iter().chain([*method]).chain(by_module).find_map(|key| self.env.functions.get(&key).cloned())
    }
}
