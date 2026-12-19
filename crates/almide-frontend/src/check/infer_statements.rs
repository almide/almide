impl Checker {
    pub(crate) fn check_stmt(&mut self, stmt: &mut ast::Stmt) {
        match stmt {
            ast::Stmt::Let { .. } => self.check_stmt_let(stmt),
            ast::Stmt::Var { .. } => self.check_stmt_var(stmt),
            ast::Stmt::LetDestructure { pattern, value, .. } => {
                let val_ty = self.infer_expr(value);
                let val_resolved = super::types::resolve_ty_keeping_records(&val_ty, &self.uf);
                self.bind_pattern(pattern, &val_resolved);
            }
            ast::Stmt::Assign { .. } => self.check_stmt_assign(stmt),
            ast::Stmt::IndexAssign { .. } => self.check_stmt_index_assign(stmt),
            ast::Stmt::FieldAssign { .. } => self.check_stmt_field_assign(stmt),
            ast::Stmt::Guard { cond, else_, .. } => self.check_stmt_guard(cond, else_),
            ast::Stmt::GuardLet { .. } => self.check_stmt_guard_let(stmt),
            ast::Stmt::Expr { expr, .. } => {
                let t = self.infer_expr(expr);
                self.queue_implicit_prop_leaves(expr, "of this statement's result", true);
                self.queue_discarded_values(expr);
                self.deferred_unresolved_binding_checks.push(super::UnresolvedBindingSite {
                    ty: resolve_ty(&t, &self.uf), name: None, span: expr.span,
                });
            }
            ast::Stmt::Comment { .. } | ast::Stmt::Error { .. } => {}
        }
    }

    fn check_stmt_guard(&mut self, cond: &mut ast::Expr, else_: &mut ast::Expr) {
        let cty = self.infer_expr(cond);
        self.constrain(Ty::Bool, cty, "guard condition");
        let ety = self.infer_expr(else_);
        self.record_lambda_returned_err(&ety, matches!(else_.kind, ast::ExprKind::Ok { .. }), else_.span);
        self.check_else_fits_return(else_, ety, true);
    }

    fn check_else_fits_return(&mut self, else_: &mut ast::Expr, ety: Ty, report_implicit_prop: bool) {
        if ends_in_loop_ctl(else_) {
            return;
        }
        if self.env.lambda_depth != 0 {
            self.record_lambda_else(ety);
            return;
        }
        let Some(ret) = self.env.current_ret.clone() else { return };
        let er = resolve_ty(&ety, &self.uf);
        if er == Ty::Never {
            return;
        }
        if report_implicit_prop && self.env.auto_unwrap {
            if ret.is_result() {
                self.unqueue_implicit_prop_leaves(else_);
            } else {
                let must_use = resolve_ty(&ret, &self.uf) == Ty::Unit;
                self.queue_implicit_prop_leaves(else_, "of this guard's else value", must_use);
            }
        }
        self.constrain_guard_else(ret, ety, er);
    }

    fn constrain_guard_else(&mut self, ret: Ty, ety: Ty, er: Ty) {
        let lifted_effect = self.env.can_call_effect
            && !matches!(ret, Ty::Applied(crate::types::TypeConstructorId::Result, _));
        if !lifted_effect {
            self.constrain(ret, ety, "guard else".to_string());
            return;
        }
        match er {
            Ty::Applied(crate::types::TypeConstructorId::Result, ref args) if args.len() == 2 => {
                match self.bang_channel_err_ty() {
                    Some(e) => self.constrain(Ty::result(ret, e), er.clone(), "guard else".to_string()),
                    None => self.constrain(ret, args[0].clone(), "guard else".to_string()),
                }
            }
            Ty::Applied(crate::types::TypeConstructorId::Result, ref args) if !args.is_empty() => {
                self.constrain(ret, args[0].clone(), "guard else".to_string())
            }
            Ty::Applied(crate::types::TypeConstructorId::Result, _) => {}
            _ => self.constrain(ret, ety, "guard else".to_string()),
        }
    }

    fn let_call_fix_hint(&self, value: &ast::Expr) -> Option<super::types::FixHint> {
        let ast::ExprKind::Call { .. } = &value.kind else { return None };
        Some(super::types::FixHint::LetCallValue {
            span: value.span?,
            can_propagate: self.env.auto_unwrap && self.env.lambda_depth == 0,
        })
    }

    fn check_stmt_let(&mut self, stmt: &mut ast::Stmt) {
        let ast::Stmt::Let { name, ty, value, span } = stmt else { unreachable!() };
        if let Some(te) = ty.as_ref() {
            let declared = self.resolve_type_expr(te);
            if matches!(resolve_ty(&declared, &self.uf), Ty::Fn { is_effect: true, .. }) {
                self.expect_lambda(value, &declared);
            }
            self.expect_expr(value, &declared);
            self.expect_annotated_value(&declared);
        }
        let binds_lambda = matches!(value.kind, ast::ExprKind::Lambda { .. });
        if binds_lambda {
            self.lambdas_being_bound.push(*name);
        }
        let val_ty = self.infer_expr(value);
        if binds_lambda {
            self.lambdas_being_bound.pop();
        }
        self.record_purity_binding(name.as_str(), value);
        let effect_target = self.effect_alias_target(value, ty.as_ref());
        let final_ty = if let Some(te) = ty {
            let declared = self.resolve_type_expr(te);
            self.deferred_unknown_type_checks.push((
                declared.clone(), *span, format!("let '{}'", name),
            ));
            self.record_int_literal_context(value, &declared);
            self.deferred_numeric_narrowing_checks.push(super::NumericNarrowingSite {
                expected: declared.clone(), actual: val_ty.clone(),
                context: format!("let '{}'", name), span: value.span,
            });
            let call_hint = self.let_call_fix_hint(value);
            self.constrain_with_hint(declared.clone(), val_ty, format!("let {}", name), call_hint);
            declared
        } else if let Some(deferred) = self.deferred_record_literal(&val_ty) {
            deferred
        } else {
            let t = self.unannotated_binding_ty(&val_ty);
            let unwrapped = self.effect_unwrap_rhs_warned(t, value, "of this binding's value", matches!(value.kind, ast::ExprKind::Call { .. }), name == "_"
                || self.env.skip_auto_unwrap_for.contains(&sym(name))
                || Self::rhs_keeps_result_shape(value));
            self.deferred_unresolved_binding_checks.push(super::UnresolvedBindingSite {
                ty: unwrapped.clone(), name: Some(name.to_string()), span: value.span,
            });
            unwrapped
        };
        if let Some(s) = span {
            self.env.var_decl_locs.insert(sym(name), (s.line, s.col));
        }
        self.check_collection_element_types(&final_ty);
        self.env.define_var(name, final_ty);
        if let Some(vs) = value.span {
            self.env.record_let_origin(name, vs);
        }
        if let Some(target) = effect_target {
            self.env.record_effect_alias(name, target);
        }
    }

    fn expect_annotated_value(&mut self, declared: &Ty) {
        self.tail_expect = Some(super::types::TailExpect { ty: declared.clone(), effect_body: false });
    }

    pub(crate) fn effect_alias_target(&mut self, value: &ast::Expr, ty: Option<&ast::TypeExpr>) -> Option<Sym> {
        let target = self.effect_fn_value_target(value)?;
        let declared_effect = ty.is_some_and(|te| {
            let declared = self.resolve_type_expr(te);
            matches!(resolve_ty(&declared, &self.uf), Ty::Fn { is_effect: true, .. })
        });
        if declared_effect { None } else { Some(target) }
    }

    pub(crate) fn collect_top_effect_aliases(&mut self, decls: &[ast::Decl]) -> std::collections::HashMap<Sym, Sym> {
        let saved = std::mem::take(&mut self.env.top_effect_aliases);
        loop {
            let before = self.env.top_effect_aliases.len();
            for decl in decls {
                let ast::Decl::TopLet { name, ty, value, .. } = decl else { continue };
                if self.env.top_effect_aliases.contains_key(name) {
                    continue;
                }
                if let Some(target) = self.effect_alias_target(value, ty.as_ref()) {
                    self.env.top_effect_aliases.insert(*name, target);
                }
            }
            if self.env.top_effect_aliases.len() == before {
                return saved;
            }
        }
    }

    fn check_stmt_var(&mut self, stmt: &mut ast::Stmt) {
        let ast::Stmt::Var { name, ty, value, span } = stmt else { unreachable!() };
        if let Some(te) = ty.as_ref() {
            let declared = self.resolve_type_expr(te);
            self.expect_expr(value, &declared);
            self.expect_annotated_value(&declared);
        }
        let val_ty = self.infer_expr(value);
        self.record_purity_binding(name.as_str(), value);
        let effect_target = self.effect_alias_target(value, ty.as_ref());
        let final_ty = if let Some(te) = ty {
            let declared = self.resolve_type_expr(te);
            self.deferred_unknown_type_checks.push((
                declared.clone(), *span, format!("var '{}'", name),
            ));
            self.record_int_literal_context(value, &declared);
            self.deferred_numeric_narrowing_checks.push(super::NumericNarrowingSite {
                expected: declared.clone(), actual: val_ty.clone(),
                context: format!("var '{}'", name), span: value.span,
            });
            let call_hint = self.let_call_fix_hint(value);
            self.constrain_with_hint(declared.clone(), val_ty, format!("let {}", name), call_hint);
            declared
        } else {
            let t = self.unannotated_binding_ty(&val_ty);
            let unwrapped = self.effect_unwrap_rhs_warned(t, value, "of this binding's value", matches!(value.kind, ast::ExprKind::Call { .. }), name == "_"
                || self.env.skip_auto_unwrap_for.contains(&sym(name))
                || Self::rhs_keeps_result_shape(value));
            self.deferred_unresolved_binding_checks.push(super::UnresolvedBindingSite {
                ty: unwrapped.clone(), name: Some(name.to_string()), span: value.span,
            });
            unwrapped
        };
        if let Some(s) = span {
            self.env.var_decl_locs.insert(sym(name), (s.line, s.col));
        }
        self.check_collection_element_types(&final_ty);
        self.env.define_var(name, final_ty);
        self.env.mutable_vars.insert(sym(name));
        self.env.mutable_decl.insert(sym(name), crate::type_env::MutableDecl::Local { lambda_depth: self.env.lambda_depth });
        if let Some(target) = effect_target {
            self.env.record_effect_alias(name, target);
        }
    }

    fn check_stmt_assign(&mut self, stmt: &mut ast::Stmt) {
        let ast::Stmt::Assign { name, value, .. } = stmt else { unreachable!() };
        if let Some(target) = self.assign_target_ty(name) {
            self.expect_expr(value, &target);
        }
        let val_ty = self.infer_expr(value);
        self.record_purity_binding(name.as_str(), value);
        if let Some(target) = self.effect_fn_value_target(value)
            && self.env.lookup_var(name).is_some_and(|t| !matches!(resolve_ty(t, &self.uf), Ty::Fn { is_effect: true, .. }))
        {
            self.env.record_effect_alias(name, target);
        }
        self.check_stmt_assign_unify(name, &val_ty, value);
        self.check_stmt_assign_immutable(name);
        self.check_closure_escape(name.as_str(), format!("{} = ...", name));
    }

    fn check_stmt_assign_unify(&mut self, name: &Sym, val_ty: &Ty, value: &ast::Expr) {
        if let Some(var_ty) = self.assign_target_ty(name) {
            self.unify_assigned_value(name.as_str(), var_ty, val_ty, value);
        }
    }

    fn assign_target_ty(&self, name: &Sym) -> Option<Ty> {
        self.env.lookup_var(name).cloned()
            .or_else(|| self.env.top_lets.get(&sym(name)).cloned())
    }

    fn infer_place_indexes(&mut self, path: &mut [ast::PlaceStep]) {
        for index in path.iter_mut().filter_map(ast::PlaceStep::index_mut) {
            self.infer_expr(index);
        }
    }

    fn expect_into_place(
        &mut self,
        target: &Sym,
        path: &[ast::PlaceStep],
        value: &ast::Expr,
        slot: impl FnOnce(&mut Checker, &Ty) -> Ty,
    ) {
        let mut holds_lambda = false;
        ast::visit_expr(value, &mut |e| holds_lambda |= matches!(e.kind, ast::ExprKind::Lambda { .. }));
        if !holds_lambda {
            return;
        }
        let marks = (self.diagnostics.len(), self.deferred_index_checks.len());
        let held = self.place_ty(target, path);
        self.diagnostics.truncate(marks.0);
        self.deferred_index_checks.truncate(marks.1);
        if let Some(held) = held {
            let expected = slot(self, &held);
            self.expect_expr(value, &expected);
        }
    }

    fn place_ty(&mut self, target: &Sym, path: &[ast::PlaceStep]) -> Option<Ty> {
        let (mut ty, path) = match self.module_place(target, path.first().and_then(ast::PlaceStep::field)) {
            Some(key) => (self.env.top_lets.get(&key)?.clone(), &path[1..]),
            None => (self.assign_target_ty(target)?, path),
        };
        for (at, step) in path.iter().enumerate() {
            let step = match step {
                ast::PlaceStep::Field(step) => step,
                ast::PlaceStep::Index(index) => {
                    ty = self.slot_ty(&ty, index, &Self::place_label(target, &path[..at]))?;
                    continue;
                }
            };
            self.reject_foreign_opaque_record(&resolve_ty(&ty, &self.uf), &format!("write through field '{}' of", step));
            let next = self.resolve_field_type(&ty, step.as_str());
            if matches!(resolve_ty(&next, &self.uf), Ty::Unknown) {
                self.report_assign_missing_field(&ty, step);
                return None;
            }
            ty = next;
        }
        Some(ty)
    }

    fn slot_ty(&mut self, container: &Ty, index: &ast::Expr, label: &str) -> Option<Ty> {
        let shown = resolve_ty(container, &self.uf);
        let hint = match self.env.resolve_named(&self.opened(container)) {
            Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
                self.record_index(container, index, matches!(index.kind, ast::ExprKind::Range { .. }));
                return args.into_iter().next();
            }
            Ty::Unknown => return None,
            Ty::Applied(TypeConstructorId::Map, _) => format!(
                "A key may be absent, so there may be nothing to write into. Take the value out, change it and store it back: \
                 `match {label}[key] {{ some(old) => {{ var new = old; ...; {label}[key] = new }}, none => () }}`"
            ),
            _ => "Only a `List` element can be written through: `xs[i].field = v`, `grid[i][j] = v`".to_string(),
        };
        self.emit(super::err(
            format!("cannot write through `{label}[...]`: `{label}` is {}", shown.display()),
            hint,
            format!("assignment through {label}[...]"),
        ).with_code("E131"));
        None
    }

    fn report_assign_missing_field(&mut self, obj_ty: &Ty, field: &Sym) {
        let concrete = resolve_ty(obj_ty, &self.uf);
        let Ty::Record { fields } = self.env.resolve_named(&concrete) else { return };
        let available = fields.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
        let hint = match almide_base::diagnostic::suggest(field, fields.iter().map(|(n, _)| n.as_str())) {
            Some(close) => format!("Did you mean `{}`? Available fields: {}", close, available),
            None => format!("Available fields: {}", available),
        };
        self.emit(super::err(
            format!("no field '{}' on {}", field, concrete.display()),
            hint,
            format!("assignment to .{}", field),
        ).with_code("E013"));
    }

    fn place_label(target: &Sym, path: &[ast::PlaceStep]) -> String {
        path.iter().fold(target.to_string(), |label, step| match step {
            ast::PlaceStep::Field(name) => format!("{label}.{name}"),
            ast::PlaceStep::Index(_) => format!("{label}[...]"),
        })
    }

    fn check_stmt_field_assign(&mut self, stmt: &mut ast::Stmt) {
        let ast::Stmt::FieldAssign { target, path, field, value, .. } = stmt else { unreachable!() };
        self.infer_place_indexes(path);
        self.expect_into_place(target, path, value, |checker, held| checker.resolve_field_type(held, field.as_str()));
        let val_ty = self.infer_expr(value);
        let shape = format!("{}.{} = ...", Self::place_label(target, path), field);
        if path.is_empty() && let Some(key) = self.module_place(target, Some(field)) {
            self.check_module_place_mutable(target, field, key, shape);
            if let Some(var_ty) = self.env.top_lets.get(&key).cloned() {
                self.unify_assigned_value(&format!("{}.{}", target, field), var_ty, &val_ty, value);
            }
            return;
        }
        self.check_place_root_mutable(target, path, shape);
        let Some(obj_ty) = self.place_ty(target, path) else { return };
        self.reject_foreign_opaque_record(&resolve_ty(&obj_ty, &self.uf), &format!("assign field '{}' of", field));
        let field_ty = self.resolve_field_type(&obj_ty, field.as_str());
        if matches!(resolve_ty(&field_ty, &self.uf), Ty::Unknown) {
            self.report_assign_missing_field(&obj_ty, field);
            return;
        }
        let label = format!("{}.{}", Self::place_label(target, path), field);
        self.unify_assigned_value(&label, field_ty, &val_ty, value);
    }

    fn unify_index_assign(&mut self, target: &Sym, path: &[ast::PlaceStep], key: (&ast::Expr, Ty), val: (&ast::Expr, &Ty)) {
        let ((index, idx_ty), (value, val_ty)) = (key, val);
        let Some(container) = self.place_ty(target, path) else { return };
        self.record_index(&container, index, true);
        let resolved = self.env.resolve_named(&self.opened(&container));
        let label = format!("{}[...]", Self::place_label(target, path));
        match &resolved {
            Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
                self.unify_assigned_value(&label, args[0].clone(), val_ty, value);
            }
            Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 => {
                self.record_int_literal_context(index, &resolve_ty(&args[0], &self.uf));
                self.constrain(args[0].clone(), idx_ty, format!("key of {}", label));
                self.unify_assigned_value(&label, args[1].clone(), val_ty, value);
            }
            _ => {}
        }
    }

    fn unify_assigned_value(&mut self, name: &str, var_ty: Ty, val_ty: &Ty, value: &ast::Expr) {
        let var_ty = &var_ty;
        self.record_int_literal_context(value, &resolve_ty(var_ty, &self.uf));
        let val_resolved = resolve_ty(val_ty, &self.uf);
        let var_resolved = self.env.resolve_named(&resolve_ty(var_ty, &self.uf));
        if matches!(val_resolved, Ty::Unit) && !matches!(var_resolved, Ty::Unit | Ty::Unknown) {
            let rebuild = match &var_resolved {
                Ty::Applied(TypeConstructorId::List, _) => Some(format!("{0} = {0} + [<item>]", name)),
                Ty::String => Some(format!("{0} = {0} + \"<suffix>\"", name)),
                _ => None,
            };
            let snippet = match &rebuild {
                Some(rb) => format!(
                    "// the mutator already updates '{n}' in place — drop the `{n} =` and call it as a statement:\n<mutator>({n}, ...)\n// or rebuild a fresh value:\n{rb}",
                    n = name,
                ),
                None => format!(
                    "// the mutator already updates '{n}' in place — drop the `{n} =` and call it as a statement:\n<mutator>({n}, ...)",
                    n = name,
                ),
            };
            let hint = match &rebuild {
                Some(rb) => format!(
                    "the right-hand side returns Unit (an in-place mutator). Call it as a \
                     statement instead of assigning its result, or rebuild '{}' with a \
                     value-returning expression like `{}`",
                    name, rb
                ),
                None => format!(
                    "the right-hand side returns Unit (an in-place mutator). Call it as a \
                     statement instead of assigning its result — '{}' is already mutated in place",
                    name
                ),
            };
            self.emit(super::err(
                format!("cannot assign a Unit value to '{}'", name),
                hint,
                format!("{} = ...", name),
            ).with_code("E001").with_try(snippet));
        } else {
            let mechanical = matches!(value.kind, ast::ExprKind::Call { .. });
            let unwrapped = self.effect_unwrap_rhs_warned(val_resolved.clone(), value, "of this assignment's value", mechanical, var_resolved.is_result());
            let constrain_val = if unwrapped != val_resolved { unwrapped } else { val_ty.clone() };
            self.constrain(var_ty.clone(), constrain_val, format!("assign {}", name));
        }
    }

    fn check_stmt_assign_immutable(&mut self, name: &Sym) {
        let known_top_let = self.env.top_lets.contains_key(&sym(name))
            || self
                .current_module_prefix
                .as_deref()
                .is_some_and(|pfx| self.env.top_lets.contains_key(&sym(&format!("{}.{}", pfx, name))));
        if self.env.lookup_var(name).is_none()
            && known_top_let
            && !self.env.mutable_vars.contains(&sym(name))
        {
            let mut diag = crate::check::err(
                format!("cannot reassign immutable binding '{}'", name),
                format!("'{0}' is a module-level `let`. Declare it `var {0} = ...` to make it assignable", name),
                format!("{} = ...", name),
            ).with_code("E009");
            if let Some(&(line, col)) = self.env.var_decl_locs.get(&sym(name)) {
                diag = diag.with_secondary(line, Some(col), format!("'{}' declared here", name));
            }
            self.emit(diag);
            return;
        }
        if self.env.lookup_var(name).is_none() && !known_top_let {
            let hint = if self.env.types.contains_key(&sym(name)) {
                format!("'{}' names a TYPE — a type is not an assignable binding. Declare a variable: `var {0}_v = ...`", name)
            } else {
                format!("No `let`/`var` named '{}' is in scope to assign to. Declare it first: `var {0} = ...`", name)
            };
            self.emit(crate::check::err(
                format!("cannot assign to undefined binding '{}'", name),
                hint,
                format!("{} = ...", name),
            ).with_code("E003"));
            return;
        }
        if self.env.lookup_var(name).is_some() && !self.env.mutable_vars.contains(&sym(name)) {
            let is_param = self.env.param_vars.contains(&sym(name));
            let hint = if is_param {
                format!("'{}' is a function parameter (immutable). Use a local copy: var {0}_ = {0}", name)
            } else {
                format!("Use 'var {0} = ...' instead of 'let {0} = ...' to declare a mutable variable", name)
            };
            let snippet = if is_param {
                format!("// '{n}' is a parameter — make a mutable copy:\nvar {n}_ = {n}\n// ...then reassign {n}_ instead of {n}", n = name)
            } else {
                format!("// let {n} = ...  →  var {n} = ...\nvar {n} = <initial value>", n = name)
            };
            let mut diag = super::err(
                format!("cannot reassign immutable binding '{}'", name),
                hint, format!("{} = ...", name)).with_code("E009").with_try(snippet);
            if let Some(&(line, col)) = self.env.var_decl_locs.get(&sym(name)) {
                diag = diag.with_secondary(line, Some(col), format!("'{}' declared here", name));
            }
            self.emit(diag);
        }
    }

    fn check_place_root_mutable(&mut self, target: &Sym, path: &[ast::PlaceStep], shape: String) {
        if let Some(first) = path.first().and_then(ast::PlaceStep::field)
            && let Some(key) = self.module_place(target, Some(first))
        {
            return self.check_module_place_mutable(target, first, key, shape);
        }
        self.check_closure_escape(target.as_str(), shape.clone());
        let is_known_binding = self.env.lookup_var(target.as_str()).is_some()
            || self.env.top_lets.contains_key(&sym(target.as_str()));
        if is_known_binding && !self.env.mutable_vars.contains(target) {
            let mut diag = super::err(
                format!("cannot mutate immutable binding '{}'", target),
                format!("Use 'var {} = ...' to declare a mutable variable", target),
                shape).with_code("E009");
            if let Some(&(line, col)) = self.env.var_decl_locs.get(target) {
                diag = diag.with_secondary(line, Some(col), format!("'{}' declared here", target));
            }
            self.emit(diag);
        }
    }

    fn check_stmt_index_assign(&mut self, stmt: &mut ast::Stmt) {
        let ast::Stmt::IndexAssign { target, path, index, value, .. } = stmt else { unreachable!() };
        self.infer_place_indexes(path);
        let idx_ty = self.infer_expr(index);
        self.expect_into_place(target, path, value, |checker, held| match checker.env.resolve_named(&checker.opened(held)) {
            Ty::Applied(TypeConstructorId::List | TypeConstructorId::Map, args) => args.last().cloned().unwrap_or(Ty::Unknown),
            _ => Ty::Unknown,
        });
        let val_ty = self.infer_expr(value);
        self.unify_index_assign(target, path, (index, idx_ty), (value, &val_ty));
        let shape = format!("{}[...] = ...", Self::place_label(target, path));
        self.check_place_root_mutable(target, path, shape);
    }

    fn default_else_slots_to_lifted_channel(&mut self, else_: &ast::Expr) {
        if self.env.lambda_depth != 0 || !self.env.can_call_effect {
            return;
        }
        let Some(ret) = self.env.current_ret.clone().filter(|r| !r.is_result()) else { return };
        let mut leaves = Vec::new();
        Self::tail_leaves(else_, &mut leaves);
        for leaf in leaves {
            if !matches!(leaf.kind, ast::ExprKind::Ok { .. } | ast::ExprKind::Err { .. }) {
                continue;
            }
            if let Some(Ty::Applied(TypeConstructorId::Result, args)) = self.type_map.get(&leaf.id).cloned()
                && args.len() == 2
            {
                self.result_slot_defaults.push((args[0].clone(), ret.clone()));
                self.result_slot_defaults.push((args[1].clone(), Ty::String));
            }
        }
    }

    fn check_stmt_guard_let(&mut self, stmt: &mut ast::Stmt) {
        let ast::Stmt::GuardLet { name, scrutinee, else_, mutable, shorthand, fail, span } = stmt else { unreachable!() };
        let kw = if *mutable { "guard var" } else { "guard let" };
        let scrut_ty = self.infer_expr(scrutinee);
        let resolved = self.opened(&scrut_ty);
        let bound_ty = match &resolved {
            Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => {
                args[0].clone()
            }
            Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
                args[0].clone()
            }
            Ty::Unknown => Ty::Unknown,
            other if *shorthand => {
                self.emit(super::err(
                    format!("`{kw} {name} else …` needs `{name}` to be an Option or Result, found `{}`", resolve_ty(other, &self.uf).display()),
                    format!("the shorthand rebinds `{name}` to the payload of an Option/Result binding; `{name}` already holds a plain value, so use it directly (drop the `{kw}`)"),
                    "guard let scrutinee".to_string(),
                ).with_code("E001"));
                Ty::Unknown
            }
            other => {
                self.emit(super::err(
                    format!("`guard let` requires an Option or Result, found `{}`", resolve_ty(other, &self.uf).display()),
                    "bind the inner value of an Option/Result: `guard let v = some_option else { return }`".to_string(),
                    "guard let scrutinee".to_string(),
                ).with_code("E001"));
                Ty::Unknown
            }
        };
        if let Some(pat) = fail.as_ref() {
            self.env.push_scope();
            let wrong_side = match (&resolved, pat) {
                (Ty::Applied(TypeConstructorId::Option, _), ast::Pattern::Err { .. }) => Some(("an Option", "none =>")),
                (Ty::Applied(TypeConstructorId::Result, _), ast::Pattern::None) => Some(("a Result", "err(e) =>")),
                _ => None,
            };
            match wrong_side {
                Some((what, arm)) => self.emit(super::err(
                    format!("this `{kw}` unwraps {what}, so its failure arm is `{arm}`"),
                    format!("write `else {arm} …` (or the plain `else …`) for {what}"),
                    "guard let failure arm".to_string(),
                ).with_code("E001")),
                None => self.bind_pattern(pat, &resolved),
            }
        }
        let ety = self.infer_expr(else_);
        if fail.is_some() {
            self.env.pop_scope();
        }
        self.default_else_slots_to_lifted_channel(else_);
        self.record_lambda_returned_err(&ety, matches!(else_.kind, ast::ExprKind::Ok { .. }), else_.span);
        self.check_else_fits_return(else_, ety, false);
        self.env.define_var(name, bound_ty);
        if *mutable {
            if let Some(s) = span {
                self.env.var_decl_locs.insert(sym(name), (s.line, s.col));
            }
            self.env.mutable_vars.insert(sym(name));
            self.env.mutable_decl.insert(sym(name), crate::type_env::MutableDecl::Local { lambda_depth: self.env.lambda_depth });
        }
    }

}

include!("infer_patterns.rs");
include!("infer_module_place.rs");
include!("infer_closure_escape.rs");
include!("infer_plus_op.rs");

fn ends_in_loop_ctl(e: &ast::Expr) -> bool {
    match &e.kind {
        ast::ExprKind::Break | ast::ExprKind::Continue => true,
        ast::ExprKind::Block { expr: Some(tail), .. } => ends_in_loop_ctl(tail),
        ast::ExprKind::Block { stmts, expr: None } => matches!(
            stmts.last(),
            Some(ast::Stmt::Expr { expr, .. }) if ends_in_loop_ctl(expr)
        ),
        _ => false,
    }
}
