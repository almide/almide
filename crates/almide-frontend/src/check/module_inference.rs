impl Checker {
    fn validate_after_solve(&mut self, program: &ast::Program) {
        self.validate_map_key_types();
        self.validate_result_interpolations();
        let new_generic_calls = self.generic_calls.len();
        self.validate_interp_instantiations();
        self.validate_key_instantiations();
        self.validate_polymorphic_recursion(new_generic_calls);
        self.validate_ord_elem_types();
        self.validate_eq_operand_types();
        self.validate_eq_instantiations();
        self.validate_opaque_spreads();
        self.validate_eq_operand_pairs();
        self.validate_operands();
        self.validate_indexes();
        self.validate_unknown_named_types();
        self.validate_empty_collection_elements();
        self.validate_literal_patterns();
        self.validate_ctor_patterns();
        self.validate_int_overflow_literals();
        self.validate_float_overflow_literals();
        self.validate_numeric_narrowing();
        self.validate_unresolved_binding_types();
        self.report_holes();
        self.validate_type_param_inference();
        self.validate_input_sinks();
        self.validate_deferred_protocol_bounds();
        self.validate_implicit_propagation();
        self.lint_error_surface(program);
        self.check_bounded_profile(program);
        self.check_concurrent_var_reach(program);
        self.check_abort_sites(program);
        self.check_regex_literals(program);
        self.check_body_rules(program);
        self.check_store_rules(program);
        self.check_media_ownership(program);
        self.check_scoped(program);
        self.check_pure_attrs(program);
        self.record_outside_guarantee(program);
        self.check_lent_region_escapes(program);
        self.check_bytes_surface(program);
        self.check_buf_ownership(program);
    }

    /// Type-check a module's declarations. Populates type_map for all expressions.
    /// Temporarily registers unprefixed declarations for intra-module resolution,
    /// then cleans them up.
    pub fn infer_module(&mut self, prog: &mut ast::Program, module_name: &str) {
        let _phase = almide_base::profile::phase_scope(almide_base::profile::Phase::Check);
        let saved_mutable = (std::mem::take(&mut self.env.mutable_vars), std::mem::take(&mut self.env.mutable_decl));
        self.note_extern_fns(prog, Some(module_name));
        self.refresh_top_lets(prog, toplet_order::TopLetScope::Module(module_name));
        let saved_constraints = std::mem::take(&mut self.constraints);
        let saved_slot_defaults = std::mem::take(&mut self.result_slot_defaults);
        let saved_uf = std::mem::replace(&mut self.uf, UnionFind::new());
        self.type_map.clear();
        let saved_value_callees = std::mem::take(&mut self.value_callees);

        let self_name = self.env.self_module_name.map(|s| s.to_string());
        let import_table_name = self_name.as_deref().unwrap_or(module_name);
        let saved_import_table = std::mem::replace(&mut self.env.import_table, ImportTable::new());
        let (mod_table, diags) = build_import_table(prog, Some(import_table_name), &self.env.user_modules);
        self.env.import_table = mod_table;
        self.env.admit_selected_vars();
        self.diagnostics.extend(diags);
        let file = self.source_file.clone();
        crate::dialect_check::check_regrouped_coalesce(prog, file.as_deref(), &mut self.diagnostics);
        self.check_top_let_shapes(&prog.decls);
        crate::canonicalize::resolve::register_scoped_bare_type_keys(&mut self.env, Some(module_name));

        let snapshot = self.env.snapshot_keys(&prog.decls);
        crate::canonicalize::resolve::register_alias_type_keys(&mut self.env);
        let saved_alias_owner = self.env.alias_owner_module.replace(sym(module_name));
        crate::canonicalize::registration::register_decls(
            &mut self.env, &mut self.diagnostics, &prog.decls, None,
        );
        self.env.alias_owner_module = saved_alias_owner;
        let saved_body_module = self.env.body_module.replace(sym(module_name));
        let refreshed = toplet_order::concrete_top_lets(&self.env, &prog.decls, Some(module_name));
        toplet_order::adopt_top_lets(&mut self.env, refreshed);

        let saved_prefix = std::mem::replace(
            &mut self.current_module_prefix,
            Some(module_name.to_string()),
        );
        self.validate_protocol_refs(prog);
        self.validate_type_spellings(prog);
        self.validate_alias_cycles(&prog.decls);
        self.body_diag_start = self.diagnostics.len();
        self.reject_user_prim_import(&prog.imports);
        let saved_top_effect_aliases = self.collect_top_effect_aliases(&prog.decls);
        for decl in prog.decls.iter_mut() { self.check_decl(decl); }
        self.env.top_effect_aliases = saved_top_effect_aliases;
        self.solve_constraints();
        self.resolve_deferred_tuple_indices();
        self.flush_pending_toplet_tys();
        resolve_type_map(&mut self.type_map, &self.uf);
        self.report_type_budget_hit(None);
        self.validate_after_solve(prog);
        self.report_type_budget_hit(None);
        self.current_module_prefix = saved_prefix;
        self.env.body_module = saved_body_module;

        self.constraints = saved_constraints;
        self.result_slot_defaults = saved_slot_defaults;
        self.uf = saved_uf;
        self.value_callees = saved_value_callees;
        (self.env.mutable_vars, self.env.mutable_decl) = saved_mutable;
        self.env.import_table = saved_import_table;
        self.env.restore_keys(snapshot);
    }

    /// #785: re-infer ONLY this module's top-level `let`s so `env.top_lets`
    /// carries fully inferred types BEFORE the entry program is checked.
    /// The CLI drivers run `infer_program` (where every cross-module reader
    /// lives) before the `infer_module` loop, so without this pre-pass a
    /// reader sees the registration-time seed — `Unknown` for any
    /// non-literal initializer (`let K = neg_two()`). Same isolation
    /// bracket as `infer_module`; decls are cloned so the module AST stays
    /// pristine for the real inference later.
    pub fn refresh_module_top_lets(&mut self, prog: &ast::Program, module_name: &str) {
        self.note_extern_fns(prog, Some(module_name));
        let saved_mutable = (self.env.mutable_vars.clone(), self.env.mutable_decl.clone());
        self.refresh_top_lets(prog, toplet_order::TopLetScope::Module(module_name));
        (self.env.mutable_vars, self.env.mutable_decl) = saved_mutable;
    }

    fn refresh_top_lets(&mut self, prog: &ast::Program, scope: toplet_order::TopLetScope<'_>) {
        let module_name = scope.module_name();
        if !prog.decls.iter().any(|d| matches!(d, ast::Decl::TopLet { .. })) {
            return;
        }
        let saved_constraints = std::mem::take(&mut self.constraints);
        let saved_slot_defaults = std::mem::take(&mut self.result_slot_defaults);
        let saved_uf = std::mem::replace(&mut self.uf, UnionFind::new());
        let saved_type_map = std::mem::take(&mut self.type_map);
        let saved_diag_len = self.diagnostics.len();
        let saved_literal_patterns = self.deferred_literal_patterns.len();
        let saved_index_checks = self.deferred_index_checks.len();
        let saved_ctor_patterns = self.deferred_ctor_patterns.len();
        let saved_holes = self.deferred_holes.len();
        let saved_deferred_lens = (
            self.deferred_tuple_indices.len(),
            self.deferred_field_accesses.len(),
            self.deferred_map_key_checks.len(),
            self.deferred_ord_elem_checks.len(),
            self.deferred_unknown_type_checks.len(),
            self.deferred_empty_collection_checks.len(),
            self.deferred_int_overflow_checks.len(),
            self.deferred_unresolved_binding_checks.len(),
            self.deferred_numeric_narrowing_checks.len(),
            self.deferred_float_overflow_checks.len(),
            self.deferred_implicit_prop_checks.len(),
            self.deferred_result_interp_checks.len(),
            self.deferred_generic_calls.len(),
            self.deferred_eq_checks.len(),
            self.deferred_cascade_diags.len(),
            self.deferred_type_param_checks.len(),
            self.deferred_input_sink_checks.len(),
            self.deferred_protocol_bounds.len(),
            self.deferred_opaque_spreads.len(),
            self.deferred_eq_pair_checks.len(),
            self.deferred_operand_checks.len(),
        );

        let self_name = self.env.self_module_name.map(|s| s.to_string());
        let import_table_name = self_name.as_deref().unwrap_or(module_name);
        let saved_import_table = std::mem::replace(&mut self.env.import_table, ImportTable::new());
        let (mod_table, _diags) = build_import_table(prog, Some(import_table_name), &self.env.user_modules);
        self.env.import_table = mod_table;

        let snapshot = self.env.snapshot_keys(&prog.decls);
        crate::canonicalize::resolve::register_alias_type_keys(&mut self.env);
        let saved_alias_owner = self.env.alias_owner_module.replace(sym(module_name));
        crate::canonicalize::registration::register_decls(
            &mut self.env, &mut Vec::new(), &prog.decls, None,
        );
        self.env.alias_owner_module = saved_alias_owner;
        let saved_prefix = std::mem::replace(
            &mut self.current_module_prefix,
            Some(module_name.to_string()),
        );
        let saved_body_module = self.env.body_module.replace(sym(module_name));
        for i in toplet_order::toplet_check_order(&prog.decls) {
            let mut d = prog.decls[i].clone();
            self.check_decl(&mut d);
        }
        self.solve_constraints();
        self.flush_pending_toplet_tys();
        self.current_module_prefix = saved_prefix;
        self.env.body_module = saved_body_module;
        let refreshed = toplet_order::concrete_top_lets(&self.env, &prog.decls, None);

        self.constraints = saved_constraints;
        self.result_slot_defaults = saved_slot_defaults;
        self.uf = saved_uf;
        self.type_map = saved_type_map;
        self.env.import_table = saved_import_table;
        self.env.restore_keys(snapshot);
        self.diagnostics.truncate(saved_diag_len);
        self.deferred_literal_patterns.truncate(saved_literal_patterns);
        self.deferred_ctor_patterns.truncate(saved_ctor_patterns);
        self.deferred_tuple_indices.truncate(saved_deferred_lens.0);
        self.deferred_field_accesses.truncate(saved_deferred_lens.1);
        self.deferred_map_key_checks.truncate(saved_deferred_lens.2);
        self.deferred_ord_elem_checks.truncate(saved_deferred_lens.3);
        self.deferred_unknown_type_checks.truncate(saved_deferred_lens.4);
        self.deferred_empty_collection_checks.truncate(saved_deferred_lens.5);
        self.deferred_int_overflow_checks.truncate(saved_deferred_lens.6);
        self.deferred_unresolved_binding_checks.truncate(saved_deferred_lens.7);
        self.deferred_holes.truncate(saved_holes);
        self.deferred_numeric_narrowing_checks.truncate(saved_deferred_lens.8);
        self.deferred_float_overflow_checks.truncate(saved_deferred_lens.9);
        self.deferred_implicit_prop_checks.truncate(saved_deferred_lens.10);
        self.deferred_result_interp_checks.truncate(saved_deferred_lens.11);
        self.deferred_generic_calls.truncate(saved_deferred_lens.12);
        self.deferred_eq_checks.truncate(saved_deferred_lens.13);
        self.deferred_cascade_diags.truncate(saved_deferred_lens.14);
        self.deferred_type_param_checks.truncate(saved_deferred_lens.15);
        self.deferred_input_sink_checks.truncate(saved_deferred_lens.16);
        self.deferred_protocol_bounds.truncate(saved_deferred_lens.17);
        self.deferred_opaque_spreads.truncate(saved_deferred_lens.18);
        self.deferred_eq_pair_checks.truncate(saved_deferred_lens.19);
        self.deferred_operand_checks.truncate(saved_deferred_lens.20);
        self.deferred_index_checks.truncate(saved_index_checks);
        if matches!(scope, toplet_order::TopLetScope::Entry) {
            toplet_order::adopt_top_lets(&mut self.env, toplet_order::unqualify_entry(refreshed));
        }
    }

    fn flush_pending_toplet_tys(&mut self) {
        for (key, ity) in std::mem::take(&mut self.pending_toplet_tys) {
            let existing = self.env.top_lets.get(&key);
            let stale = match existing {
                None => true,
                Some(t) => t.contains_unknown() || t.contains_typevar(),
            };
            if !stale {
                continue;
            }
            let r = resolve_ty(&ity, &self.uf);
            if !r.contains_unknown() && !r.contains_typevar() {
                self.env.top_lets.insert(key, r);
            }
        }
    }

    fn constrain_effect_body(&mut self, name: &str, ret_ty: &Ty, body_ty: Ty, body: &ast::Expr) {
        let body_resolved = resolve_ty(&body_ty, &self.uf);
        if self.env.auto_unwrap {
            if ret_ty.is_result() {
                self.unqueue_implicit_prop_leaves(body);
            } else {
                let must_use = resolve_ty(ret_ty, &self.uf) == Ty::Unit;
                self.queue_implicit_prop_leaves(body, "of this fn's tail value", must_use);
            }
        }
        if let Ty::Applied(crate::types::TypeConstructorId::Result, args) = ret_ty {
            if args.len() >= 1 {
                let ok = &args[0];
                if body_resolved.is_result() {
                    self.constrain(ret_ty.clone(), body_ty, format!("fn '{}'", name));
                } else {
                    self.constrain(ok.clone(), body_ty, format!("fn '{}'", name));
                }
                return;
            }
        }
        if let Ty::Applied(crate::types::TypeConstructorId::Result, ref args) = body_resolved {
            if args.len() == 2
                && let Some(e) = self.bang_channel_err_ty()
            {
                self.constrain(Ty::result(ret_ty.clone(), e), body_ty, format!("fn '{}'", name));
                return;
            }
            if args.len() >= 1 {
                self.constrain(ret_ty.clone(), args[0].clone(), format!("fn '{}'", name));
                return;
            }
        }
        self.constrain(ret_ty.clone(), body_ty, format!("fn '{}'", name));
    }

    fn check_return_width(
        &mut self,
        name: &str,
        ret_ty: &Ty,
        body_ty: &Ty,
        _body: &ast::Expr,
        is_effect: bool,
    ) {
        let rr = resolve_ty(ret_ty, &self.uf);
        let mut rb = resolve_ty(body_ty, &self.uf);
        if is_effect && !rr.is_result() {
            if let Ty::Applied(crate::types::TypeConstructorId::Result, args) = rb.clone() {
                if let Some(ok) = args.first() { rb = resolve_ty(ok, &self.uf); }
            }
        }
        if is_narrow_sized(&rb) && is_canonical_peer_of(&rb, &rr) {
            self.emit(err(
                format!(
                    "fn '{}' declares -> {} but its body is a {} value — \
                     explicit widening required (e.g. `int.from_{}(...)`)",
                    name, rr.display(), rb.display(), rb.display().to_lowercase()
                ),
                "Widen the value at the return: `int.from(x)` \
                 (`float.from(x)` for the float widths).",
                format!("fn '{}'", name),
            ).with_code("E001"));
        }
    }

    fn check_never_return(&mut self, name: &str, ret_ty: &Ty, body_ty: &Ty, is_effect: bool) {
        if resolve_ty(ret_ty, &self.uf) != Ty::Never {
            return;
        }
        let mut rb = resolve_ty(body_ty, &self.uf);
        if is_effect {
            if let Ty::Applied(crate::types::TypeConstructorId::Result, args) = rb.clone() {
                if let Some(ok) = args.first() { rb = resolve_ty(ok, &self.uf); }
            }
        }
        if rb == Ty::Never || rb.contains_unknown() || rb.contains_typevar() {
            return;
        }
        self.emit(err(
            format!(
                "fn '{}' declares -> Never but its body can complete with a {} value",
                name, rb.display()
            ),
            "A `-> Never` fn must not return: end its body in `panic(..)`, \
             `process.exit(..)` or a call to another `-> Never` fn — or declare \
             the type the body actually yields (e.g. `-> Unit`).",
            format!("fn '{}'", name),
        ).with_code("E001"));
    }

    fn check_fn_decl(&mut self, name: &str, decl: FnToCheck<'_>) {
        let FnToCheck { params, return_type, body, effect, generics, span: decl_span } = decl;
        self.env.push_scope();
        let outer_mutable = self.env.mutable_vars.clone();
        let outer_mutable_decl = self.env.mutable_decl.clone();
        let outer_params = std::mem::take(&mut self.env.param_vars);
        let shadowed_generics = self.enter_generics(generics);
        let receiver_ty = name
            .split_once('.')
            .map(|(ty_name, _)| self.resolve_type_expr(&ast::TypeExpr::Simple { name: sym(ty_name) }));
        for (i, p) in params.iter_mut().enumerate() {
            let ty = if i == 0 && p.name.as_str() == "self"
                && matches!(&p.ty, ast::TypeExpr::Simple { name: tn } if tn.as_str() == "Self")
            {
                receiver_ty.clone().unwrap_or_else(|| self.resolve_type_expr(&p.ty))
            } else {
                self.resolve_type_expr(&p.ty)
            };
            self.deferred_unknown_type_checks.push((
                ty.clone(), decl_span.or(self.current_span), format!("parameter '{}'", p.name),
            ));
            self.env.define_var(&p.name, ty.clone());
            self.env.param_vars.insert(sym(&p.name));
            if p.is_mut {
                self.env.mutable_vars.insert(sym(&p.name));
                self.env.mutable_decl.insert(sym(&p.name), crate::type_env::MutableDecl::Param);
            }
            if let Some(ref mut default_expr) = p.default {
                self.expect_expr(default_expr, &ty);
                let dty = self.infer_expr(default_expr);
                self.record_int_literal_context(default_expr, &ty);
                self.constrain(ty, dty, format!("default arg '{}'", p.name));
            }
        }
        let ret_ty = self.resolve_type_expr(return_type);
        self.deferred_unknown_type_checks.push((
            ret_ty.clone(), decl_span.or(self.current_span), format!("return type of '{}'", name),
        ));
        let prev = (self.env.current_ret.take(), self.env.can_call_effect, self.env.auto_unwrap, self.env.lambda_depth);
        let is_effect = effect.unwrap_or(false);
        self.env.current_ret = Some(ret_ty.clone());
        self.env.can_call_effect = is_effect;
        self.env.auto_unwrap = is_effect;
        self.env.lambda_depth = 0;
        let prev_fn = self.current_fn.replace((
            self.fn_decl_key(name),
            generics.as_ref().map(|gs| gs.iter().map(|g| sym(&g.name)).collect()).unwrap_or_default(),
        ));
        let letters = generics.iter().flatten()
            .filter(|g| matches!(self.env.types.get(&g.name), Some(Ty::TypeVar(n)) if *n == g.name))
            .map(|g| (g.name, self.env.structural_bounds.get(&g.name).cloned()))
            .collect();
        let outer_letters = std::mem::replace(&mut self.letters, std::sync::Arc::new(letters));
        self.expect_lambda(body, &ret_ty);
        self.lambda_expect.clear();
        self.call_expect.clear();
        self.qq_fallback_expect.clear();
        self.expect_expr(body, &ret_ty);
        let fallible_marker = matches!(return_type, ast::TypeExpr::Generic { name: g, .. } if g.as_str() == "!");
        self.tail_expect = Some(types::TailExpect {
            ty: ret_ty.clone(),
            effect_body: effect.unwrap_or(false) || fallible_marker,
        });
        let body_ity = self.infer_expr(body);
        self.current_fn = prev_fn;
        self.check_return_width(name, &ret_ty, &body_ity, body, is_effect);
        if is_effect && !ret_ty.is_result() {
            self.record_int_literal_context(body, &Ty::result(ret_ty.clone(), Ty::String));
        }
        self.record_int_literal_context(body, &ret_ty);
        if (fallible_marker || is_effect)
            && let Ty::Applied(crate::types::TypeConstructorId::Result, args) = &ret_ty
            && args.len() == 2
        {
            self.record_int_literal_context(body, &args[0]);
        }
        let saved_span = self.current_span;
        self.current_span = arm_blame::tail_report_span(body).or(saved_span);
        self.check_never_return(name, &ret_ty, &body_ity, is_effect);
        if effect.unwrap_or(false) || fallible_marker {
            self.constrain_effect_body(name, &ret_ty, body_ity, body);
        } else {
            let hint = trailing_let_name(body).map(FixHint::LastLetName);
            self.constrain_with_hint(ret_ty, body_ity, format!("fn '{}'", name), hint);
        }
        self.current_span = saved_span;
        self.letters = outer_letters;
        self.env.current_ret = prev.0; self.env.can_call_effect = prev.1; self.env.auto_unwrap = prev.2; self.env.lambda_depth = prev.3;
        self.exit_generics(generics, shadowed_generics);
        self.env.mutable_vars = outer_mutable;
        self.env.mutable_decl = outer_mutable_decl;
        self.env.param_vars = outer_params;
        self.env.pop_scope();
    }

    fn check_decl(&mut self, decl: &mut ast::Decl) {
        if let ast::Decl::Fn { name, params, return_type, extern_attrs, attrs, span, .. } = &*decl
            && !extern_attrs.is_empty()
        {
            let sig = extern_abi_check::ExternSig { name: name.as_str(), params, return_type, span: *span };
            self.reject_extern_c_types(sig, extern_attrs, attrs);
        }
        if let ast::Decl::Fn { name, params, return_type, extern_attrs, export_attrs, attrs, span, .. } = &*decl
            && extern_attrs.is_empty()
        {
            let sig = extern_abi_check::ExternSig { name: name.as_str(), params, return_type, span: *span };
            self.check_export_c_regions(sig, export_attrs, attrs);
        }
        match decl {
            ast::Decl::Fn { name, params, body: None, extern_attrs, attrs, span, .. } => {
                self.reject_user_intrinsic(name.as_str(), attrs, extern_attrs, params, *span);
                let declared_extern = !extern_attrs.is_empty()
                    || attrs.iter().any(|a| a.name.as_str() == "intrinsic");
                if !declared_extern {
                    let mut d = crate::check::err(
                        format!("fn '{}' has no body", name),
                        format!(
                            "Write the body after '=': `fn {}(...) -> T = expr` (or `= {{ ... }}`). Only @extern / @intrinsic declarations may omit it",
                            name
                        ),
                        format!("fn {}", name),
                    )
                    .with_code("E057");
                    if let Some(sp) = span {
                        d.line = Some(sp.line);
                        d.col = Some(sp.col);
                    }
                    self.emit(d);
                }
            }
            ast::Decl::Fn { name, params, return_type, body: Some(body), effect, generics, attrs, extern_attrs, span, .. } => {
                self.reject_user_intrinsic(name.as_str(), attrs, extern_attrs, params, *span);
                let declared = matches!(body.kind, ast::ExprKind::Hole)
                    && (!extern_attrs.is_empty() || attrs.iter().any(|a| a.name.as_str() == "intrinsic"));
                let outer_stub = std::mem::replace(&mut self.declared_stub_body, declared);
                self.check_fn_decl(name, FnToCheck {
                    params, return_type, body, effect, generics, span: *span,
                });
                self.declared_stub_body = outer_stub;
            }
            ast::Decl::Test { body, where_clauses, .. } => {
                self.check_decl_test(body, where_clauses);
            }
            ast::Decl::TestWhereDef { clauses, .. } => {
                let wcs = clauses.clone();
                for wc in &wcs { self.infer_test_where_inner(wc); }
            }
            ast::Decl::TopLet { name, ty, value, mutable, .. } => {
                self.check_decl_top_let(name, ty, value, *mutable);
            }
            ast::Decl::Type { name, ty, span, .. } => {
                infer_default_exprs(self, ty);
                let key = self
                    .current_module_prefix
                    .as_deref()
                    .map(|pfx| sym(&format!("{}.{}", pfx, name)))
                    .filter(|k| self.env.types.contains_key(k))
                    .unwrap_or_else(|| sym(name));
                if let Some(t) = self.env.types.get(&key).cloned() {
                    self.deferred_unknown_type_checks.push((
                        t,
                        *span,
                        format!("type declaration '{}'", name),
                    ));
                }
            }
            _ => {}
        }
    }

    fn check_decl_test(&mut self, body: &mut ast::Expr, where_clauses: &Vec<ast::TestWhere>) {
        let wcs = where_clauses.clone();
        self.env.push_scope();
        let outer_mutable = self.env.mutable_vars.clone();
        let outer_mutable_decl = self.env.mutable_decl.clone();
        let prev_call = self.env.can_call_effect; self.env.can_call_effect = true;
        let prev_test = self.env.in_test_block; self.env.in_test_block = true;
        let mut seen_binds = std::collections::HashMap::new();
        for wc in &wcs { self.infer_test_where_collect(wc, &mut seen_binds); }
        self.infer_expr(body);
        self.env.in_test_block = prev_test;
        self.env.can_call_effect = prev_call;
        self.env.mutable_vars = outer_mutable;
        self.env.mutable_decl = outer_mutable_decl;
        self.env.pop_scope();
    }

    fn check_decl_top_let(&mut self, name: &Sym, ty: &Option<ast::TypeExpr>, value: &mut ast::Expr, mutable: bool) {
        if mutable {
            self.env.mutable_vars.insert(sym(name));
            self.env.mutable_decl.insert(sym(name), crate::type_env::MutableDecl::TopLevel);
        }
        if let Some(te) = ty {
            let declared = self.resolve_type_expr(te);
            self.expect_expr(value, &declared);
        }
        let ity = self.infer_expr(value);
        if let Some(te) = ty {
            let declared = self.resolve_type_expr(te);
            self.record_int_literal_context(value, &declared);
            self.constrain(declared, ity.clone(), format!("top let {}", name));
        }
        let resolved = resolve_ty(&ity, &self.uf);
        let prefixed_key = self.current_module_prefix.as_ref()
            .map(|p| sym(&format!("{}.{}", p, name)));
        debug_trace("ALMIDE_TOPLET_DEBUG", || format!(
            "refresh: name={} prefix={:?} resolved={:?} existing_prefixed={:?}",
            name, self.current_module_prefix, resolved,
            prefixed_key.as_ref().map(|k| self.env.top_lets.get(k))));
        let partial = |t: Option<&Ty>| t.is_none_or(|t| t.contains_unknown() || t.contains_typevar());
        let concrete = !resolved.contains_unknown() && !resolved.contains_typevar();
        if let Some(k) = prefixed_key {
            if partial(self.env.top_lets.get(&k)) && (concrete || self.env.top_lets.get(&k).is_none_or(|t| matches!(t, Ty::Unknown))) {
                self.env.top_lets.insert(k, resolved.clone());
            }
            self.pending_toplet_tys.push((k, ity.clone()));
        }
        if partial(self.env.top_lets.get(&sym(name))) && (concrete || self.env.top_lets.get(&sym(name)).is_none_or(|t| matches!(t, Ty::Unknown))) {
            self.env.top_lets.insert(sym(name), resolved);
        }
        self.pending_toplet_tys.push((sym(name), ity));
    }

    fn infer_test_where_inner(&mut self, wc: &ast::TestWhere) {
        let mut seen = std::collections::HashMap::new();
        self.infer_test_where_collect(wc, &mut seen);
    }

    fn infer_test_where_collect(
        &mut self,
        wc: &ast::TestWhere,
        seen: &mut std::collections::HashMap<Sym, Ty>,
    ) {
        match wc {
            ast::TestWhere::Bind { name, value } => {
                let mut val = value.clone();
                let ty = self.infer_expr(&mut val);
                self.unify_where_override_with_fn_sig(&[*name], &ty);
                if let Some(prev) = seen.get(name) {
                    let prev = prev.clone();
                    self.unify_infer(&prev, &ty);
                } else {
                    seen.insert(*name, ty.clone());
                }
                let resolved = resolve_ty(&ty, &self.uf);
                self.env.define_var(name.as_str(), resolved);
            }
            ast::TestWhere::Override { path, value } => {
                let mut v = value.clone();
                let ty = self.infer_expr(&mut v);
                self.unify_where_override_with_fn_sig(path, &ty);
                let resolved = resolve_ty(&ty, &self.uf);
                let override_name = format!("__where_{}", path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("_"));
                self.env.define_var(&override_name, resolved);
            }
            ast::TestWhere::CallResponse { target, params, response } => {
                let target_name = match target.as_slice() {
                    [only] => *only,
                    _ => sym(&target.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".")),
                };
                let sig_params: Vec<Ty> = self.env.functions.get(&target_name)
                    .map(|sig| sig.params.iter().map(|(_, t)| t.clone()).collect())
                    .unwrap_or_default();
                let param_vars: Vec<_> = params.iter().filter_map(|pat| {
                    if let ast::Pattern::Ident { name } = pat { Some(*name) } else { None }
                }).collect();
                let param_tys: Vec<_> = param_vars.iter().enumerate().map(|(i, pname)| {
                    let ty = sig_params.get(i).cloned().unwrap_or_else(|| self.fresh_var());
                    self.env.define_var(pname.as_str(), ty.clone());
                    ty
                }).collect();
                let mut r = response.clone();
                let ret_ty = self.infer_expr(&mut r);
                let ret_resolved = resolve_ty(&ret_ty, &self.uf);
                let fn_ty = Ty::Fn { is_effect: false, params: param_tys, ret: Box::new(ret_resolved) };
                let override_name = format!("__where_{}", target.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("_"));
                self.env.define_var(&override_name, fn_ty);
            }
            ast::TestWhere::Case { bindings, .. } => {
                for b in bindings { self.infer_test_where_collect(b, seen); }
            }
        }
    }

    fn unify_where_override_with_fn_sig(&mut self, path: &[Sym], value_ty: &Ty) {
        let name = if path.len() == 1 {
            path[0]
        } else {
            sym(&path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."))
        };
        let Some(sig) = self.env.functions.get(&name) else { return };
        let sig_ty = Ty::Fn {
            is_effect: false ,
            params: sig.params.iter().map(|(_, t)| t.clone()).collect(),
            ret: Box::new(sig.ret.clone()),
        };
        let mut typevars = Vec::new();
        TypeEnv::collect_typevars(&sig_ty, &mut typevars);
        if !typevars.is_empty() { return; }
        self.unify_infer(&sig_ty, value_ty);
    }
}
