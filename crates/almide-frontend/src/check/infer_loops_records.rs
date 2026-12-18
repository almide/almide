impl Checker {
    fn infer_for_in(
        &mut self,
        var: &str,
        var_tuple: &Option<Vec<almide_base::intern::Sym>>,
        iterable: &mut Box<ast::Expr>,
        body: &mut Vec<ast::Stmt>,
    ) -> Ty {
        let iterable_is_empty_list = matches!(&iterable.kind,
            ExprKind::List { elements, .. } if elements.is_empty());
        let iter_ty = self.infer_expr(iterable);
        if iterable_is_empty_list {
            if let Some(last) = self.deferred_empty_collection_checks.last_mut() {
                last.kind = super::EmptyCollectionKind::ForInEmpty;
            }
        }
        self.env.push_scope();
        let iter_resolved = self.opened(&iter_ty);
        let elem_ty = match &iter_resolved {
            Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => args[0].clone(),
            Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 => Ty::Tuple(vec![args[0].clone(), args[1].clone()].into()),
            Ty::Never => Ty::Unknown,
            other if super::types::is_undecided(other) => Ty::Unknown,
            other => {
                let hint = match other {
                    Ty::Applied(TypeConstructorId::Set, _) => "Take the elements as a list with `set.to_list(...)`: `for x in set.to_list(s) { ... }`",
                    Ty::String => "Take the characters as a list with `string.to_list(...)`: `for c in string.to_list(s) { ... }`",
                    _ => "Iterate a collection: a List (`for x in xs`), a range (`for i in 0...n`), or a Map (`for (k, v) in m`)",
                };
                self.emit(super::err(
                    format!("`for` cannot iterate `{}` — the loop head must be a List or a Map", resolve_ty(other, &self.uf).display()),
                    hint.to_string(),
                    "for loop head".to_string()).with_code("E059"));
                Ty::Unknown
            }
        };
        self.bind_for_in_var(var, var_tuple, elem_ty);
        self.check_stmts_scoped(body, None);
        self.env.pop_scope();
        Ty::Unit
    }

    fn bind_for_in_var(&mut self, var: &str, var_tuple: &Option<Vec<almide_base::intern::Sym>>, elem_ty: Ty) {
        if let Some(names) = var_tuple {
            if let Ty::Tuple(tys) = &elem_ty {
                for (i, n) in names.iter().enumerate() {
                    self.env.define_var(n, tys.get(i).cloned().unwrap_or(Ty::Unknown));
                }
            } else {
                for n in names { self.env.define_var(n, Ty::Unknown); }
            }
        } else {
            self.env.define_var(var, elem_ty);
        }
    }

    pub(crate) fn check_collection_element_types(&mut self, ty: &Ty) {
        let resolved = resolve_ty(ty, &self.uf);
        if let Some((msg, hint)) = invalid_collection_type(&resolved) {
            self.emit(super::err(msg, hint, "collection element type").with_code("E016"));
        }
    }

    pub(crate) fn register_empty_collection(&mut self, ty: Ty, kind: super::EmptyCollectionKind) {
        self.deferred_empty_collection_checks.push(super::EmptyCollectionSite {
            ty,
            kind,
            span: self.current_span,
        });
    }

    fn normalize_ctor_paren_call(&mut self, expr: &mut ast::Expr) -> bool {
        let ExprKind::Call { callee, args, named_args, .. } = &expr.kind else { return false };
        let n = match &callee.kind {
            ExprKind::TypeName { name } => *name,
            ExprKind::Member { object, field }
                if almide_base::names::is_type_side_name(field.as_str()) =>
            {
                let ExprKind::Ident { name: obj, .. } = &object.kind else { return false };
                sym(&format!("{}.{}", obj, field))
            }
            _ => return false,
        };
        let ctor_payload_record = self.env.lookup_ctor_written(n.as_str(), self.current_module_prefix.as_deref())
            .map(|(_, case)| matches!(case.payload, crate::types::VariantPayload::Record(_)));
        let is_record_type = ctor_payload_record.is_none() && {
            let key = match n.as_str().rsplit_once('.') {
                Some((written, bare)) => match self.env.import_table.resolve(written) {
                    Some(module) => sym(&format!("{}.{}", module.as_str(), bare)),
                    None => sym(n.as_str()),
                },
                None => crate::canonicalize::resolve::canonical_user_type_sym(
                    n.as_str(), &self.env.types, self.current_module_prefix.as_deref(),
                ).unwrap_or(n),
            };
            matches!(self.env.resolve_named(&Ty::Named(key, Default::default())), Ty::Record { .. } | Ty::OpenRecord { .. })
        };
        if ctor_payload_record == Some(true) || is_record_type {
            if !args.is_empty() {
                self.emit(super::err(
                    format!("'{}' takes named fields, not positional arguments", n),
                    format!("Name every field: `{}(field: value, ...)` or `{} {{ field: value, ... }}`", n, n),
                    format!("constructor {}(...)", n),
                ).with_code("E021"));
                return false;
            }
            let ExprKind::Call { named_args, .. } = std::mem::replace(&mut expr.kind, ExprKind::Unit) else { unreachable!() };
            let fields = named_args.into_iter()
                .map(|(fname, value)| ast::FieldInit { name: fname, value })
                .collect();
            expr.kind = ExprKind::Record { name: Some(n), fields };
            return true;
        }
        if ctor_payload_record == Some(false) && !named_args.is_empty() {
            self.emit(super::err(
                format!("constructor '{}' takes positional arguments, not named ones", n),
                format!("Drop the names: `{}(value, ...)`", n),
                format!("constructor {}(...)", n),
            ).with_code("E021"));
        }
        false
    }

    fn validate_record_fields(
        &mut self,
        type_label: &str,
        given: &[ast::FieldInit],
        decl_fields: &[(Sym, Ty)],
        closed: bool,
        defaults: &std::collections::HashSet<Sym>,
    ) {
        let mut seen: std::collections::HashSet<Sym> = std::collections::HashSet::new();
        for f in given {
            if !seen.insert(f.name) {
                self.emit(super::err(
                    format!("field '{}' given more than once in '{}' construction", f.name, type_label),
                    "Remove the duplicate field",
                    format!("record literal {}", type_label),
                ).with_code("E021"));
            }
        }
        if !closed { return; }
        let available = || decl_fields.iter().map(|(d, _)| d.as_str()).collect::<Vec<_>>().join(", ");
        for f in given {
            if !decl_fields.iter().any(|(d, _)| *d == f.name) {
                self.emit(super::err(
                    format!("'{}' has no field '{}'", type_label, f.name),
                    format!("Available fields: {}", available()),
                    format!("record literal {}", type_label),
                ).with_code("E021"));
            }
        }
        for (d, _) in decl_fields {
            if !given.iter().any(|f| f.name == *d) && !defaults.contains(d) {
                self.emit(super::err(
                    format!("missing field '{}' in '{}' construction", d, type_label),
                    format!("Provide it: `{} {{ {}: ..., ... }}` (fields without defaults are required)", type_label, d),
                    format!("record literal {}", type_label),
                ).with_code("E021"));
            }
        }
    }

    pub(crate) fn rhs_keeps_result_shape(value: &almide_lang::ast::Expr) -> bool {
        use almide_lang::ast::ExprKind;
        fn is_ctor(e: &almide_lang::ast::Expr) -> bool {
            matches!(&e.kind, ExprKind::Ok { .. } | ExprKind::Err { .. })
        }
        match &value.kind {
            ExprKind::If { then, else_, .. } => is_ctor(then) && is_ctor(else_),
            ExprKind::Match { arms, .. } => {
                !arms.is_empty() && arms.iter().all(|a| is_ctor(&a.body))
            }
            _ => false,
        }
    }

    fn effect_unwrap_rhs_warned(&mut self, t: Ty, value: &ast::Expr, what: &'static str, mechanical: bool, target_keeps_result: bool) -> Ty {
        if self.implicit_prop_reportable() {
            if target_keeps_result {
                if Self::is_branching(value) {
                    self.unqueue_implicit_prop_leaves(value);
                }
            } else if Self::is_branching(value) {
                self.queue_implicit_prop_leaves(value, what, false);
            } else {
                let mechanical = mechanical && self.env.lambda_depth == 0;
                self.deferred_implicit_prop_checks.push((t.clone(), value.span, what, mechanical, false));
            }
        }
        self.effect_unwrap_rhs(t, target_keeps_result)
    }

    pub(crate) fn implicit_prop_reportable(&self) -> bool {
        self.env.auto_unwrap || (self.env.lambda_depth > 0 && self.env.can_call_effect)
    }

    fn effect_unwrap_rhs(&self, t: Ty, target_keeps_result: bool) -> Ty {
        if self.implicit_prop_reportable() && !target_keeps_result {
            match t {
                Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 =>
                    args.into_iter().next().unwrap_or(Ty::Unknown),
                other => other,
            }
        } else { t }
    }

    pub(crate) fn pin_int_literal_context(&mut self, id: almide_lang::ast::ExprId, ty: &Ty) {
        if let Some(site) = self.deferred_int_overflow_checks.iter_mut().find(|s| s.expr_id == id) {
            if site.context_ty.is_none() {
                site.context_ty = Some(ty.clone());
            }
        }
    }

    fn annotated_element_ty(declared: &Ty) -> Option<Ty> {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        let Ty::Applied(TC::List | TC::Set, args) = declared else { return None };
        let [elem] = args.as_slice() else { return None };
        matches!(elem,
            Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Tuple(_) | Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Named(..)
            | Ty::Applied(TC::List | TC::Set, _)
        ).then(|| elem.clone())
    }

    fn annotated_component_tys<'a>(
        declared: &Ty,
        value: &'a ast::Expr,
    ) -> Option<Vec<(&'a ast::Expr, Ty)>> {
        match (&value.kind, declared) {
            (ExprKind::Tuple { elements, .. }, Ty::Tuple(tys)) if elements.len() == tys.len() => {
                Some(elements.iter().zip(tys.iter().cloned()).collect())
            }
            (ExprKind::Record { fields, .. }, Ty::Record { fields: decl } | Ty::OpenRecord { fields: decl }) => {
                Some(fields.iter().filter_map(|f| {
                    decl.iter()
                        .find(|(n, _)| *n == f.name)
                        .map(|(_, t)| (&f.value, t.clone()))
                }).collect())
            }
            _ => None,
        }
    }

    pub(crate) fn record_int_literal_context(&mut self, value: &ast::Expr, declared: &Ty) {
        if self.record_int_literal_through(value, declared) {
            return;
        }
        let structural = self.env.resolve_named(declared);
        if let Some(parts) = Self::annotated_component_tys(&structural, value) {
            for (part, ty) in parts {
                self.record_int_literal_context(part, &ty);
            }
            return;
        }
        self.record_int_literal_leaf(value, declared);
    }

    fn record_int_literal_through(&mut self, value: &ast::Expr, declared: &Ty) -> bool {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        match &value.kind {
            ExprKind::Paren { expr } => self.record_int_literal_context(expr, declared),
            ExprKind::If { then, else_, .. } => {
                self.record_int_literal_context(then, declared);
                self.record_int_literal_context(else_, declared);
            }
            ExprKind::Match { arms, .. } => {
                for arm in arms {
                    self.record_int_literal_context(&arm.body, declared);
                }
            }
            ExprKind::Block { expr: Some(tail), .. } => {
                self.record_int_literal_context(tail, declared)
            }
            ExprKind::Some { expr } | ExprKind::Ok { expr } | ExprKind::Err { expr } => {
                self.record_int_literal_carrier(value, expr, declared)
            }
            ExprKind::Lambda { body, .. } => {
                if let Ty::Fn { ret, is_effect: false, .. } = declared {
                    self.record_int_literal_context(body, ret);
                }
            }
            ExprKind::MapLiteral { entries } => {
                let Ty::Applied(TC::Map, args) = declared else { return false };
                let [k_ty, v_ty] = args.as_slice() else { return false };
                for (k, v) in entries {
                    self.record_int_literal_context(k, k_ty);
                    self.record_int_literal_context(v, v_ty);
                }
            }
            ExprKind::List { elements, .. } => {
                let Some(elem_ty) = Self::annotated_element_ty(declared) else { return false };
                for e in elements {
                    self.record_int_literal_context(e, &elem_ty);
                }
            }
            _ => return false,
        }
        true
    }

    fn record_int_literal_carrier(&mut self, value: &ast::Expr, payload: &ast::Expr, declared: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        let slot = match (&value.kind, declared) {
            (ExprKind::Some { .. }, Ty::Applied(TC::Option, a)) if a.len() == 1 => a.first(),
            (ExprKind::Ok { .. }, Ty::Applied(TC::Result, a)) if a.len() == 2 => a.first(),
            (ExprKind::Err { .. }, Ty::Applied(TC::Result, a)) if a.len() == 2 => a.get(1),
            _ => None,
        };
        if let Some(slot) = slot.cloned() {
            self.record_int_literal_context(payload, &slot);
        }
    }

    fn record_int_literal_leaf(&mut self, value: &ast::Expr, declared: &Ty) {
        if let Some((fid, _v)) = super::float_literal_chain(value) {
            if let Some(site) =
                self.deferred_float_overflow_checks.iter_mut().find(|s| s.expr_id == fid)
            {
                site.context_ty = Some(declared.clone());
            }
        }
        let Some((id, raw, negated)) = super::int_literal_chain(value) else { return };
        if let Some(site) = self.deferred_int_overflow_checks.iter_mut().find(|s| s.expr_id == id) {
            site.context_ty = Some(declared.clone());
            return;
        }
        if !matches!(declared, Ty::Int | Ty::Unknown | Ty::TypeVar(_)) {
            self.deferred_int_overflow_checks.push(super::IntOverflowSite {
                expr_id: id,
                raw,
                negated,
                context_ty: Some(declared.clone()),
                span: value.span,
            });
        }
    }
    fn resolve_module_call(&mut self, object: &ast::Expr, field: &str) -> Option<String> {
        if let ExprKind::Ident { name: module, .. } = &object.kind {
            self.reject_user_prim(module, &sym(field), object.span);
            self.reject_unopted_memory_unsafe_member(module, &sym(field), object.span);
            if let Some(canonical) = self.env.import_table.resolve(module) {
                self.env.import_table.mark_used(module);
                let key = format!("{}.{}", canonical, field);
                self.check_fn_visibility(&canonical, field, &key);
                return Some(key);
            }
            let key = format!("{}.{}", module, field);
            if self.env.functions.contains_key(&sym(&key)) {
                return Some(key);
            }
        }
        if let Some(dotted) = self.env.import_table.resolve_dotted_path(&object.kind) {
            let key = format!("{}.{}", dotted, field);
            if self.env.functions.contains_key(&sym(&key)) {
                let last_seg = dotted.rsplit('.').next().unwrap_or(&dotted);
                self.emit(super::err(
                    format!("dot-chain submodule access is no longer supported"),
                    format!("Add `import {}` and call `{}.{}()` instead", dotted, last_seg, field),
                    format!("call to {}.{}", dotted, field),
                ));
                return Some(key);
            }
        }
        if let ExprKind::TypeName { name: type_name, .. } = &object.kind {
            let key = format!("{}.{}", type_name, field);
            if self.env.functions.contains_key(&sym(&key)) {
                return Some(key);
            }
        }
        None
    }

    pub(super) fn check_key_visibility(&mut self, key: &str) {
        let k = sym(key);
        if !self.env.fn_visibility.contains_key(&k) {
            return;
        }
        let owner = self.env.fn_decl_spans.get(&k).and_then(|s| s.module).map(|m| m.to_string());
        let Some(owner) = owner.or_else(|| key.rsplit_once('.').map(|(m, _)| m.to_string())) else {
            return;
        };
        let field = key.strip_prefix(&format!("{owner}.")).unwrap_or(key).to_string();
        self.check_fn_visibility(&owner, &field, key);
    }

    pub(super) fn check_fn_visibility(&mut self, callee_module: &str, field: &str, key: &str) {
        let vis = match self.env.fn_visibility.get(&sym(key)) {
            Some(v) => *v,
            None => return,
        };
        let caller = self.current_module_prefix.clone();
        let pkg_of = |m: Option<&str>| self.env.package_of(m);
        match vis {
            ast::Visibility::Public => return,
            ast::Visibility::Local => {
                if caller.as_deref() == Some(callee_module) {
                    return;
                }
            }
            ast::Visibility::Mod => {
                if pkg_of(caller.as_deref()) == pkg_of(Some(callee_module)) {
                    return;
                }
            }
        }
        let (kind, scope_hint) = match vis {
            ast::Visibility::Mod => (
                "mod fn",
                "accessible only within the same project",
            ),
            ast::Visibility::Local => (
                "local fn",
                "accessible only within the same file",
            ),
            ast::Visibility::Public => return,
        };
        self.emit(super::err(
            format!("function '{}.{}' is not accessible", callee_module, field),
            format!("'{}' is declared as `{}` ({})", field, kind, scope_hint),
            format!("call to {}.{}", callee_module, field),
        ).with_code("E420"));
    }
}
