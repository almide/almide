impl Checker {
    pub(super) fn check_call_target_member(
        &mut self,
        object: &mut ast::Expr,
        field: &mut Sym,
        args: &[ast::Expr],
        arg_tys: &[Ty],
        callee_span_snapshot: Option<ast::Span>,
    ) -> Ty {
        self.arg_spans = args.iter().map(|a| a.span).collect();
        let known_receiver = self.known_receiver.take();
        let type_args = self.member_call_type_args.take();
        let shadowed_by_local = self.object_shadowed_by_local(object);
        self.shadowed_receiver = None;
        if shadowed_by_local
            && let ExprKind::Ident { name, .. } = &object.kind
            && self.env.import_table.resolve(name.as_str()).is_some()
        {
            self.shadowed_receiver = Some(*name);
        }
        if !shadowed_by_local
            && let ExprKind::Ident { name: mod_name, .. } = &object.kind
        {
            self.reject_dead_try_spelling(mod_name, field, object.id, object.span, Some(args));
            self.reject_user_prim(mod_name, field, object.span);
            self.reject_unopted_memory_unsafe_member(mod_name, field, object.span);
        }
        let prev = self.callee_span_hint.take();
        self.callee_span_hint = callee_span_snapshot;
        self.member_call_type_args = type_args;
        let resolved = if shadowed_by_local {
            None
        } else {
            self.resolve_static_member(object, field, arg_tys)
        };
        self.member_call_type_args = None;
        self.callee_span_hint = prev;
        if let Some(result) = resolved {
            let arg_refs: Vec<&ast::Expr> = args.iter().collect();
            self.validate_mut_args(&format!("{}.{}", if let ExprKind::Ident { name, .. } = &object.kind { name.as_str() } else { "?" }, field), &arg_refs);
            return result;
        }
        if !shadowed_by_local
            && let ExprKind::Ident { name, .. } = &object.kind
            && self.env.import_table.resolve(name.as_str()).is_none()
            && crate::removed_spellings::lookup(&format!("{}.{}", name, field)).is_some()
        {
            let full = format!("{}.{}", name, field);
            let prev = self.callee_span_hint.take();
            self.callee_span_hint = callee_span_snapshot;
            let ty = self.emit_unresolved_call_diagnostic(&full, arg_tys);
            self.callee_span_hint = prev;
            return ty;
        }
        let obj_ty = match known_receiver {
            Some(ty) => ty,
            None => self.infer_expr(object),
        };
        let obj_concrete = resolve_ty(&obj_ty, &self.uf);
        if let Some(ty) = self.check_call_target_record_field(&obj_concrete, field, arg_tys) {
            return ty;
        }
        let builtin_module = builtin_module_for_type(&obj_concrete);
        if !self.env.in_test_block
            && let Some(module) = builtin_module.filter(|m| almide_lang::fallible_hofs::is_fallible_hof(m, field.as_str()))
            && self.passes_failing_callback(args, module, field.as_str(), 1)
        {
            *field = sym(&format!("__fallible_{}", field.as_str()));
        }
        let field = field.clone();
        if let Some(ty) = self.check_call_target_builtin_ufcs(builtin_module, &field, &obj_ty, arg_tys, object, args, callee_span_snapshot) {
            return ty;
        }
        if let Some(ty) = self.check_call_target_convention(&obj_concrete, &field, &obj_ty, arg_tys) {
            self.validate_ufcs_mut_args(&field, object, args);
            return ty;
        }
        if let Some(ty) = self.check_call_target_typevar_protocol(&obj_concrete, &field, arg_tys) {
            self.validate_ufcs_mut_args(&field, object, args);
            return ty;
        }
        if self.env.functions.contains_key(&sym(&field)) {
            let mut all_args = vec![obj_ty];
            all_args.extend(arg_tys.iter().cloned());
            let ty = self.check_named_call(&field, &all_args);
            self.validate_ufcs_mut_args(&field, object, args);
            return ty;
        }
        if let Some(ty) = self.check_call_target_cross_module_ufcs(&obj_concrete, &field, &obj_ty, arg_tys) {
            self.validate_ufcs_mut_args(&field, object, args);
            return ty;
        }
        if let Some(ty) = self.check_call_target_e002_hint(builtin_module, &field, object) {
            return ty;
        }
        if self.undeclared_type_name(&obj_concrete).is_some() {
            return Ty::Unknown;
        }
        if field == "encode" && self.reject_secret_encode(&obj_concrete) {
            return Ty::Named(sym("Value"), Default::default());
        }
        if let Ty::Named(n, _) = &obj_concrete
            && let Some(hint) = self.missing_codec_direction_hint(*n, field.as_str())
        {
            self.emit(super::err(
                format!("undefined method '{}' on {}", field, obj_concrete.display()),
                hint,
                format!("method call .{}()", field),
            ).with_code("E002"));
            return Ty::Unknown;
        }
        if matches!(&obj_concrete, Ty::Named(..) | Ty::Record { .. }) && !obj_concrete.contains_typevar() {
            let type_name = obj_concrete.display();
            self.emit(super::err(
                format!("undefined method '{}' on {}", field, type_name),
                format!("No function `{f}` takes a {t} receiver: UFCS resolves `x.{f}(…)` to `{f}(x, …)`. \
                         Define `fn {f}({t}, …)`, or call the intended module function directly.",
                    f = field, t = type_name),
                format!("method call .{}()", field),
            ).with_code("E002"));
            return Ty::Unknown;
        }
        let ret = self.fresh_var();
        self.constrain(obj_ty, Ty::Fn { is_effect: false, params: arg_tys.to_vec(), ret: Box::new(ret.clone()) }, "method call");
        ret
    }
    fn check_call_target_record_field(&mut self, obj_concrete: &Ty, field: &Sym, arg_tys: &[Ty]) -> Option<Ty> {
        let field_ty = self.resolve_field_type(obj_concrete, field);
        if let Ty::Fn { is_effect, params, ret } = &field_ty {
            if arg_tys.len() != params.len() {
                self.emit(super::err(
                    format!("field '{}' expects {} argument(s) but got {}", field, params.len(), arg_tys.len()),
                    "Check the number of arguments", format!("call to .{}()", field)).with_code("E004"));
            }
            for (aty, pty) in arg_tys.iter().zip(params.iter()) {
                self.constrain(pty.clone(), aty.clone(), format!("call to .{}()", field));
            }
            if *is_effect {
                if !self.env.can_call_effect {
                    self.emit(super::err(
                        format!("cannot call effect function field `.{}` from a pure context", field),
                        "Mark the enclosing function as `effect fn`".to_string(),
                        format!("call to .{}()", field)).with_code("E006"));
                }
                return Some(Ty::result(ret.as_ref().clone(), Ty::String));
            }
            return Some(ret.as_ref().clone());
        }
        None
    }
    fn validate_ufcs_mut_args(&mut self, name: &str, object: &ast::Expr, args: &[ast::Expr]) {
        let mut arg_refs: Vec<&ast::Expr> = Vec::with_capacity(args.len() + 1);
        arg_refs.push(object);
        arg_refs.extend(args.iter());
        self.validate_mut_args(name, &arg_refs);
    }

    #[allow(clippy::too_many_arguments)]
    fn check_call_target_builtin_ufcs(&mut self, builtin_module: Option<&str>, field: &Sym, obj_ty: &Ty, arg_tys: &[Ty], object: &ast::Expr, arg_exprs: &[ast::Expr], callee_span: Option<ast::Span>) -> Option<Ty> {
        let module = builtin_module?;
        let key = format!("{}.{}", module, field);
        if self.env.functions.contains_key(&sym(&key))
            || crate::stdlib::resolve_ufcs_candidates(field).contains(&module)
            || almide_lang::fallible_hofs::is_fallible_carrier(module, field)
        {
            let method_span = callee_span.and_then(|s| {
                let start = s.end_col.checked_sub(field.as_str().chars().count())?;
                (start >= s.col).then_some(ast::Span { col: start, ..s })
            });
            self.warn_if_deprecated_method(module, field.as_str(), method_span);
            self.reject_unopted_memory_unsafe(module, field.as_str(), method_span.or(callee_span));
            let mut all_args = vec![obj_ty.clone()];
            all_args.extend(arg_tys.iter().cloned());
            let ty = self.check_named_call(&key, &all_args);
            self.validate_ufcs_mut_args(&key, object, arg_exprs);
            return Some(ty);
        }
        None
    }
    fn check_call_target_convention(&mut self, obj_concrete: &Ty, field: &Sym, obj_ty: &Ty, arg_tys: &[Ty]) -> Option<Ty> {
        let type_name_opt = self.resolve_type_name(obj_concrete);
        if let Some(type_name) = type_name_opt {
            if let Some(key) = crate::canonicalize::registration::convention_fn_key(&self.env, &type_name, field) {
                let qualified = format!("{type_name}.{field}");
                self.check_key_visibility(key.as_str());
                if qualified != key.as_str() && !self.env.fn_visibility.contains_key(&key) {
                    self.check_key_visibility(&qualified);
                }
                let mut all_args = vec![obj_ty.clone()];
                all_args.extend(arg_tys.iter().cloned());
                return Some(self.check_named_call(&key.to_string(), &all_args));
            }
        }
        None
    }
    fn check_call_target_typevar_protocol(&mut self, obj_concrete: &Ty, field: &Sym, arg_tys: &[Ty]) -> Option<Ty> {
        if let Ty::TypeVar(tv) = obj_concrete {
            if let Some(proto_names) = self.env.generic_protocol_bounds.get(tv).cloned() {
                for proto_name in &proto_names {
                    if let Some(proto_def) = self.env.protocols.get(proto_name).cloned() {
                        if let Some(method_sig) = proto_def.methods.iter().find(|m| m.name == *field) {
                            self.last_mut_params = method_sig.mut_params.clone();
                            self.last_own_params = vec![];
                            let args = self.env.generic_protocol_bound_args.get(&(*tv, *proto_name)).cloned()
                                .filter(|a| a.len() == proto_def.generics.len())
                                .unwrap_or_else(|| vec![Ty::Unknown; proto_def.generics.len()]);
                            let bindings: HashMap<Sym, Ty> = proto_def.generics.iter().copied().zip(args).collect();
                            let ret = self.substitute_self_in_ty(&crate::types::substitute(&method_sig.ret, &bindings), obj_concrete);
                            let wanted = method_sig.params.len().saturating_sub(1);
                            if arg_tys.len() != wanted {
                                self.emit(super::err(
                                    format!("{}.{}() expects {} argument(s) but got {}", proto_name, field, wanted, arg_tys.len()),
                                    "Check the number of arguments", format!("method call .{}()", field)).with_code("E004"));
                            }
                            for ((pname, pty), aty) in method_sig.params.iter().skip(1).zip(arg_tys.iter()) {
                                let expected = self.substitute_self_in_ty(&crate::types::substitute(pty, &bindings), obj_concrete);
                                if expected.contains_unknown() { continue; }
                                self.constrain(expected, aty.clone(), format!("argument '{}' of {}.{}", pname, proto_name, field));
                            }
                            if method_sig.is_effect {
                                self.check_effect_isolation_via_bound(&format!("{}.{}", proto_name, field));
                            }
                            if method_sig.is_effect && !ret.is_result() {
                                return Some(Ty::result(ret, Ty::String));
                            }
                            return Some(ret);
                        }
                    }
                }
            }
        }
        None
    }
    fn check_call_target_cross_module_ufcs(&mut self, obj_concrete: &Ty, field: &Sym, obj_ty: &Ty, arg_tys: &[Ty]) -> Option<Ty> {
        let cross_type_name = match obj_concrete {
            Ty::Named(n, _) => Some(n.to_string()),
            _ => None,
        };
        if let Some(type_name) = cross_type_name {
            let defining_module = match type_name.rsplit_once('.') {
                Some((m, _)) => Some(m.to_string()),
                None => self.env.types.keys()
                    .find(|k| {
                        let s = k.as_str();
                        s.ends_with(&format!(".{}", type_name))
                            && s.len() > type_name.len() + 1
                    })
                    .map(|k| k.as_str()[..k.as_str().len() - type_name.len() - 1].to_string()),
            };
            if let Some(module) = defining_module {
                let key = format!("{}.{}", module, field);
                if self.env.functions.contains_key(&sym(&key)) {
                    self.check_fn_visibility(&module, field.as_str(), &key);
                    let mut all_args = vec![obj_ty.clone()];
                    all_args.extend(arg_tys.iter().cloned());
                    return Some(self.check_named_call(&key, &all_args));
                }
            }
        }
        None
    }
    fn check_call_target_e002_hint(&mut self, builtin_module: Option<&str>, field: &Sym, object: &ast::Expr) -> Option<Ty> {
        let module = builtin_module?;
        if module == "int" && almide_lang::time_units::unit_factor(field.as_str()).is_some() {
            self.emit(super::err(
                format!("ambiguous time unit '.{}()': the unit does not name a clock", field),
                format!(
                    "Write the clock module explicitly: compute.{f}(n) for a deterministic \
                     compute budget (fan.bounded / fan.min), or duration.{f}(n) for \
                     wall-clock time",
                    f = field
                ),
                format!("method call .{}()", field),
            ).with_code("E002"));
            return Some(Ty::Unknown);
        }
        if field == "encode" && self.reject_secret_encode(&Ty::Named(almide_base::intern::sym(module), Default::default())) {
            return Some(Ty::Named(almide_base::intern::sym("Value"), Default::default()));
        }
        let module_funcs = crate::stdlib::module_functions_current(module);
        let removal = crate::removed_spellings::lookup(&format!("{}.{}", module, field));
        let suggestion = if removal.is_some() {
            None
        } else {
            almide_base::diagnostic::suggest(field, module_funcs.iter().copied())
        };
        let hint = if let Some(r) = removal {
            format!(
                "Almide doesn't use method-call syntax, and there is no `{m}.{field}` either: {repair}",
                m = module, field = field, repair = crate::removed_spellings::hint(r)
            )
        } else if let Some(close) = &suggestion {
            format!(
                "Almide doesn't use method-call syntax. Write `{m}.{close}(x)` (or `x |> {m}.{close}`). Method syntax `x.{field}()` is not supported.",
                m = module, close = close, field = field
            )
        } else {
            format!(
                "Almide doesn't use method-call syntax. Write `{m}.<fn>(x)` (or `x |> {m}.<fn>`) — there is no method `{field}` on `{m}`. Run `almide explain E002` for examples.",
                m = module, field = field
            )
        };
        let shadow = self.shadowed_receiver.filter(|r| *r != almide_base::intern::sym(module));
        let hint = match shadow {
            None => hint,
            Some(receiver) => {
                let r = receiver.as_str();
                let module_has_it = crate::stdlib::module_functions_all(r)
                    .iter()
                    .any(|f| *f == field.as_str());
                let meant = if module_has_it {
                    format!(" You probably meant the module's `{r}.{field}`, which exists.")
                } else {
                    String::new()
                };
                format!(
                    "`{r}` here is your local binding, not the `{r}` module — a local wins over a \
                     module of the same name in member position too. So this asks for a method \
                     `{field}` on the local's type ({module}), and there is none.{meant} Rename the \
                     binding, then call `{r}.{field}(..)` on it"
                )
            }
        };
        let mut diag = super::err(
            format!("undefined method '{}' on {}", field, module),
            hint,
            format!("method call .{}()", field)
        ).with_code("E002");
        if let Some(receiver) = shadow {
            if let Some(span) = self.env.let_origin(receiver.as_str()) {
                diag = diag.with_secondary(span.line, Some(1),
                    format!("`{}` bound here", receiver.as_str()));
            }
        }
        if let Some(span) = self.call_span_hint {
            if let Some(file) = &self.source_file {
                diag.file = Some(file.clone());
            }
            diag.line = Some(span.line);
            diag.col = Some(span.col);
            if span.end_col > span.col {
                diag.end_col = Some(span.end_col);
            }
        }
        if let Some(close) = suggestion.filter(|_| shadow.is_none()) {
            let rewrite = object.span
                .and_then(|s| self.source_slice(s))
                .and_then(|obj_src| {
                    let call_span = self.call_span_hint?;
                    Some((call_span, format!("{}.{}({})", module, close, obj_src)))
                });
            if let Some((call_span, snippet)) = rewrite {
                diag = diag.with_suggested_fix(
                    call_span.line, call_span.col, call_span.end_col,
                    snippet,
                );
            } else {
                diag = diag.with_try(format!(
                    "// x.{field}()  →  {m}.{close}(x)\n{m}.{close}(x)",
                    m = module, close = close, field = field
                ));
            }
        }
        self.emit(diag);
        Some(Ty::Unknown)
    }
    fn check_type_name_call(&mut self, name: &str, arg_tys: &[Ty]) -> Ty {
        if let Some((type_name, case)) =
            self.env.lookup_ctor_in(&sym(name), self.current_module_prefix.as_deref())
        {
            self.check_type_name_variant_ctor(name, arg_tys, type_name, &case)
        } else if let Some(key) = self.env.opaque_alias_key(name, self.current_module_prefix.as_deref()) {
            self.check_type_name_opaque_alias(name, key, arg_tys)
        } else {
            let hint = match name {
                "Float" => "A type is not a conversion: `float.from(n)` from an Int, `float.parse(s)!` from a String".to_string(),
                "Int" => "A type is not a conversion: `int.from(x)` from a Float, `int.parse(s)!` from a String".to_string(),
                "String" => "A type is not a conversion: write the value in a string, `\"${x}\"`".to_string(),
                _ => format!("No type, variant constructor, or opaque alias named '{}' is in scope. Check the spelling or add the missing import.", name),
            };
            self.emit(super::err(
                format!("unknown type or constructor '{}' in call position", name),
                hint,
                format!("call to {}()", name),
            ).with_code("E003"));
            Ty::Named(sym(name), Default::default())
        }
    }

    fn check_type_name_variant_ctor(&mut self, name: &str, arg_tys: &[Ty], type_name: Sym, case: &crate::types::VariantCase) -> Ty {
        self.report_ambiguous_ctor(name);
        self.check_positional_ctor_call(name, case, arg_tys, type_name.as_str(), type_name)
    }

    fn check_type_name_opaque_alias(&mut self, name: &str, key: Sym, arg_tys: &[Ty]) -> Ty {
        let target_ty = self.env.opaque_alias_targets.get(&key).cloned().unwrap_or(Ty::Unknown);
        let vis = self.env.opaque_alias_visibility.get(&key).copied()
            .unwrap_or(ast::Visibility::Local);
        if !matches!(vis, ast::Visibility::Public) {
            let defining_module = self.env.opaque_alias_module.get(&key)
                .cloned().flatten();
            let current_module = self.current_module_prefix.as_ref().map(|p| sym(p))
                .or(self.env.self_module_name);
            let allowed = match (&defining_module, &current_module) {
                (None, None) => true,
                (Some(def), Some(cur)) => def == cur,
                _ => false,
            };
            if !allowed {
                self.emit(super::err(
                    format!("cannot construct opaque type '{}' outside its defining module", name),
                    format!("Use the module's public API to create '{}' values", name),
                    format!("constructor {}()", name),
                ).with_code("E033"));
            }
        }
        if arg_tys.len() != 1 {
            self.emit(super::err(
                format!("{}() takes exactly 1 argument but got {}", name, arg_tys.len()),
                "Opaque type constructor wraps a single value",
                format!("constructor {}()", name),
            ).with_code("E004"));
        } else {
            self.constrain(target_ty, arg_tys[0].clone(), format!("constructor {}()", name));
        }
        Ty::Named(key, Default::default())
    }
    pub(crate) fn resolve_type_name(&self, ty: &Ty) -> Option<String> {
        match ty {
            Ty::Named(name, _) => Some(name.to_string()),
            Ty::Record { .. } | Ty::Variant { .. } => {
                self.env.types.iter().find_map(|(name, def)| {
                    (def == ty && almide_base::names::is_type_side_name(name.as_str())).then(|| name.to_string())
                })
            }
            _ => None,
        }
    }
    fn resolve_type_name_for_protocol(&self, ty: &Ty) -> Option<Sym> {
        match ty {
            Ty::Named(name, _) => Some(*name),
            Ty::Record { .. } | Ty::Variant { .. } => {
                self.env.types.iter().find_map(|(name, def)| {
                    (def == ty && almide_base::names::is_type_side_name(name.as_str())).then_some(*name)
                })
            }
            Ty::TypeVar(_) | Ty::Unknown => None,
            _ => Self::primitive_protocol_type_name(ty),
        }
    }

    fn primitive_protocol_type_name(ty: &Ty) -> Option<Sym> {
        match ty {
            Ty::Int => Some(sym("Int")),
            Ty::Float => Some(sym("Float")),
            Ty::Int8 => Some(sym("Int8")),
            Ty::Int16 => Some(sym("Int16")),
            Ty::Int32 => Some(sym("Int32")),
            Ty::UInt8 => Some(sym("UInt8")),
            Ty::UInt16 => Some(sym("UInt16")),
            Ty::UInt32 => Some(sym("UInt32")),
            Ty::UInt64 => Some(sym("UInt64")),
            Ty::Int64 => Some(sym("Int64")),
            Ty::Float32 => Some(sym("Float32")),
            Ty::Float64 => Some(sym("Float64")),
            Ty::String => Some(sym("String")),
            Ty::Bool => Some(sym("Bool")),
            Ty::Bytes => Some(sym("Bytes")),
            Ty::Matrix => Some(sym("Matrix")),
            Ty::Unit => Some(sym("Unit")),
            _ => None,
        }
    }
}
