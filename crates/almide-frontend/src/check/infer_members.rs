impl Checker {
    pub(crate) fn object_shadowed_by_local(&self, object: &ast::Expr) -> bool {
        matches!(&object.kind, ExprKind::Ident { name, .. } if self.env.lookup_var(name).is_some())
    }

    fn infer_expr_member(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Member { object, field, .. } = &mut expr.kind else { unreachable!("infer_expr_member called on the wrong ExprKind") };
        let member_span = self.current_span;
        if !self.object_shadowed_by_local(object)
            && let Some(ty) = self.infer_module_qualified_member(object, field)
        {
            return ty;
        }
        let obj_ty = self.infer_expr(object);
        let concrete = resolve_ty(&obj_ty, &self.uf);
        self.reject_foreign_opaque_record(&concrete, &format!("read field '{}' of", field));
        let field_ty = self.resolve_field_type(&obj_ty, field);
        if matches!(field_ty, Ty::Unknown) {
            self.report_unknown_member(object, field, &concrete, member_span);
        }
        field_ty
    }

    pub(crate) fn reject_foreign_opaque_record(&mut self, ty: &Ty, doing: &str) {
        let Some((bare, owner)) = self.foreign_opaque_record(ty) else { return };
        let msg = format!("cannot {} opaque type '{}' outside its module '{}'", doing, bare, owner);
        self.emit_opaque_e033(msg, &bare, owner);
    }

    pub(crate) fn foreign_opaque_record(&self, ty: &Ty) -> Option<(String, Sym)> {
        let Ty::Named(n, _) = ty else { return None };
        let n = &self.opaque_check_target(*n);
        let bare = n.as_str().rsplit('.').next().unwrap_or(n.as_str()).to_string();
        if let Some(found) = self.foreign_user_opaque_record(*n, &bare) {
            return found;
        }
        let owner = self.env.opaque_records.get(&sym(&bare)).copied()?;
        if n.as_str() != bare && n.as_str() != format!("{owner}.{bare}") {
            return None;
        }
        if self.current_module_prefix.as_deref() == Some(owner.as_str()) {
            return None;
        }
        if self.current_module_prefix.is_none() && self.env.entry_bundled_module == Some(owner) {
            return None;
        }
        Some((bare, owner))
    }

    fn foreign_user_opaque_record(&self, n: Sym, bare: &str) -> Option<Option<(String, Sym)>> {
        let (owner, vis) = match self.env.opaque_user_records.get(&n) {
            Some(found) => *found,
            None if !n.as_str().contains('.') && self.env.prefixed_bare_aliases.contains(&n) => {
                if let Some(c) = self.current_module_prefix.as_deref()
                    && (self.env.opaque_records.get(&n).is_some_and(|o| o.as_str() == c)
                        || self.env.types.contains_key(&sym(&format!("{c}.{bare}"))))
                    && !self.env.opaque_user_records.contains_key(&sym(&format!("{c}.{bare}")))
                {
                    return None;
                }
                if let Some(c) = self.current_module_prefix.as_deref()
                    && let Some(own) = self.env.opaque_user_records.get(&sym(&format!("{c}.{bare}")))
                {
                    let (owner, vis) = *own;
                    return Some(if self.user_opaque_visible_here(owner, vis) { None } else { Some((bare.to_string(), owner)) });
                }
                let mut hits: Vec<(Sym, crate::ast::Visibility)> = self.env.opaque_user_records.iter()
                    .filter(|(k, _)| k.as_str().rsplit('.').next() == Some(bare))
                    .map(|(_, v)| *v)
                    .collect();
                hits.sort_by(|x, y| x.0.as_str().cmp(y.0.as_str()));
                let first = *hits.first()?;
                if hits.len() > 1 {
                    return Some(hits.into_iter().find(|(owner, vis)| !self.user_opaque_visible_here(*owner, *vis))
                        .map(|(owner, _)| (bare.to_string(), owner)));
                }
                first
            }
            None => return None,
        };
        Some(if self.user_opaque_visible_here(owner, vis) { None } else { Some((bare.to_string(), owner)) })
    }

    fn user_opaque_visible_here(&self, owner: Sym, vis: crate::ast::Visibility) -> bool {
        let caller = self.current_module_prefix.clone();
        let pkg_of = |m: Option<&str>| self.env.package_of(m);
        match vis {
            crate::ast::Visibility::Public => true,
            crate::ast::Visibility::Local => caller.as_deref() == Some(owner.as_str()),
            crate::ast::Visibility::Mod => pkg_of(caller.as_deref()) == pkg_of(Some(owner.as_str())),
        }
    }

    pub(crate) fn opaque_crossing(&self, expected: &Ty, actual: &Ty) -> Option<(Ty, bool)> {
        self.opaque_crossing_at(expected, actual, 0)
    }

    fn opaque_crossing_at(&self, expected: &Ty, actual: &Ty, depth: usize) -> Option<(Ty, bool)> {
        let e = resolve_ty(expected, &self.uf);
        let a = resolve_ty(actual, &self.uf);
        if depth > 32 {
            if e == a {
                return None;
            }
            return self.foreign_opaque_below(&a).map(|t| (t, true))
                .or_else(|| self.foreign_opaque_below(&e).map(|t| (t, false)));
        }
        let open = |t: &Ty| matches!(t, Ty::TypeVar(_) | Ty::Unknown);
        let fo_e = self.foreign_opaque_record(&e);
        let fo_a = self.foreign_opaque_record(&a);
        if fo_e.is_some() || fo_a.is_some() {
            if open(&e) || open(&a) {
                return None;
            }
            let same = matches!((&e, &a), (Ty::Named(ne, _), Ty::Named(na, _))
                if self.opaque_check_target(*ne) == self.opaque_check_target(*na)
                    || fo_e.as_ref().zip(fo_a.as_ref()).is_some_and(|(x, y)| x == y));
            let other = if fo_a.is_some() { &e } else { &a };
            let record_shaped = |t: &Ty| matches!(t, Ty::Record { .. } | Ty::OpenRecord { .. });
            let other_is_record = record_shaped(other)
                || (matches!(other, Ty::Named(..)) && record_shaped(&self.env.resolve_named(other)));
            if !same && other_is_record {
                return Some(if fo_a.is_some() { (a.clone(), true) } else { (e.clone(), false) });
            }
        }
        let next = depth + 1;
        match (&e, &a) {
            (Ty::Named(ne, ea), Ty::Named(na, aa)) if ne == na && ea.len() == aa.len() => {
                ea.iter().zip(aa.iter()).find_map(|(x, y)| self.opaque_crossing_at(x, y, next))
            }
            (Ty::Applied(ei, ea), Ty::Applied(ai, aa)) if ei == ai && ea.len() == aa.len() => {
                ea.iter().zip(aa.iter()).find_map(|(x, y)| self.opaque_crossing_at(x, y, next))
            }
            (Ty::Tuple(ea), Ty::Tuple(aa))
                if ea.len() == aa.len() =>
            {
                ea.iter().zip(aa.iter()).find_map(|(x, y)| self.opaque_crossing_at(x, y, next))
            }
            (Ty::Fn { params: ep, ret: er, .. }, Ty::Fn { params: ap, ret: ar, .. }) if ep.len() == ap.len() => {
                ep.iter().zip(ap.iter()).find_map(|(x, y)| self.opaque_crossing_at(y, x, next))
                    .or_else(|| self.opaque_crossing_at(er, ar, next))
            }
            (Ty::Record { fields: ef } | Ty::OpenRecord { fields: ef }, Ty::Record { fields: af } | Ty::OpenRecord { fields: af }) => {
                ef.iter().find_map(|(n, et)| af.iter().find(|(m, _)| m == n).and_then(|(_, at)| self.opaque_crossing_at(et, at, next)))
            }
            _ => None,
        }
    }

    fn foreign_opaque_below(&self, ty: &Ty) -> Option<Ty> {
        let mut stack = vec![resolve_ty(ty, &self.uf)];
        while let Some(t) = stack.pop() {
            if self.foreign_opaque_record(&t).is_some() {
                return Some(t);
            }
            stack.extend(t.children().into_iter().map(|c| resolve_ty(c, &self.uf)));
        }
        None
    }

    pub(crate) fn reject_opaque_crossing(&mut self, opaque: &Ty, reading: bool) {
        let Some((bare, owner)) = self.foreign_opaque_record(opaque) else { return };
        let msg = if reading {
            format!("cannot use opaque type '{}' as another record type outside its module '{}'", bare, owner)
        } else {
            format!("cannot use another record type as opaque type '{}' outside its module '{}'", bare, owner)
        };
        self.emit_opaque_e033(msg, &bare, owner);
    }

    fn emit_opaque_e033(&mut self, msg: String, bare: &str, owner: Sym) {
        let line = self.current_span.map(|s| s.line);
        if self.diagnostics.iter().any(|d| d.message == msg && d.line == line) {
            return;
        }
        let named = self.opaque_entry_fns(owner.as_str(), bare);
        let hint = if named.is_empty() {
            format!("'{}' is opaque outside `{}`: build and read it through that module's public API", bare, owner)
        } else {
            let list: Vec<String> = named.iter().map(|f| format!("`{owner}.{f}`")).collect();
            format!("'{}' is opaque: build and read it with the `{}` module's fns ({})", bare, owner, list.join(", "))
        };
        self.emit(super::err(msg, hint, format!("opaque type {}", bare)).with_code("E033"));
    }

    fn opaque_entry_fns(&self, owner: &str, bare: &str) -> Vec<String> {
        let qualified = format!("{owner}.{bare}");
        let is_it = |t: &Ty| matches!(t, Ty::Named(n, _) if n.as_str() == bare || n.as_str() == qualified);
        let prefix = format!("{owner}.");
        let bundled: Vec<(String, almide_lang::types::FnSig)> = crate::bundled_sigs::module_fn_names(owner)
            .into_iter()
            .filter(|f| !self.env.functions.contains_key(&almide_base::intern::sym(&format!("{owner}.{f}"))))
            .filter_map(|f| crate::bundled_sigs::lookup(owner, f).map(|sig| (f.to_string(), sig)))
            .collect();
        let mut fns: Vec<(&str, &almide_lang::types::FnSig)> = self
            .env
            .functions
            .iter()
            .filter_map(|(k, sig)| Some((k.as_str().strip_prefix(prefix.as_str())?, sig)))
            .chain(bundled.iter().map(|(f, sig)| (f.as_str(), sig)))
            .filter(|(name, _)| !name.contains('.') && !name.starts_with("__"))
            .collect();
        fns.sort_by(|a, b| a.0.cmp(b.0));
        let builder = fns
            .iter()
            .filter(|(_, sig)| is_it(&sig.ret) && !sig.params.iter().any(|(_, t)| is_it(t)))
            .min_by_key(|(name, sig)| (sig.params.len(), *name));
        let reads = |sig: &almide_lang::types::FnSig| -> Option<u8> {
            let [(_, p @ Ty::Named(_, args))] = sig.params.as_slice() else { return None };
            let a = args.first().filter(|_| is_it(p))?;
            match &sig.ret {
                Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, e) if e.first() == Some(a) => Some(0),
                r if r == a => Some(1),
                _ => None,
            }
        };
        let ranked: Vec<(u8, &(&str, &almide_lang::types::FnSig))> =
            fns.iter().filter_map(|f| reads(f.1).map(|rank| (rank, f))).collect();
        let best = ranked.iter().map(|(rank, _)| *rank).min();
        let top: Vec<_> = ranked.iter().filter(|(rank, _)| Some(*rank) == best).collect();
        let reader = match top.as_slice() {
            [(_, f)] => Some(*f),
            _ => None,
        };
        builder.into_iter().chain(reader).map(|(name, _)| name.to_string()).collect()
    }

    fn opaque_check_target(&self, n: Sym) -> Sym {
        let mut cur = n;
        for _ in 0..16 {
            match self.env.types.get(&cur) {
                Some(Ty::Named(next, _)) if *next != cur => cur = *next,
                _ => break,
            }
        }
        cur
    }

    fn infer_module_qualified_member(
        &mut self,
        object: &mut ast::Expr,
        field: &almide_base::intern::Sym,
    ) -> Option<Ty> {
        if let ExprKind::Ident { name: mod_name, .. } = &object.kind {
            self.reject_dead_try_spelling(mod_name, field, object.id, object.span, None);
            self.reject_user_prim(mod_name, field, object.span);
            self.reject_unopted_memory_unsafe_member(mod_name, field, object.span);
            if let Some(sig) = crate::stdlib::lookup_sig(mod_name, field) {
                self.record_purity_ref(super::pure_attr::PurityCallee::Stdlib(*mod_name, *field), object.span);
                self.type_map.insert(object.id, Ty::Unit);
                self.env.import_table.mark_used(mod_name);
                self.reject_mut_param_fn_value(&format!("{}.{}", mod_name, field), &sig, false);
                return Some(self.instantiated_fn_value_ty(&format!("{}.{}", mod_name, field), &sig));
            }
            let resolved_mod_name = self.env.import_table.resolve(mod_name)
                .map(|s| s.to_string())
                .unwrap_or_else(|| mod_name.to_string());
            let key = format!("{}.{}", resolved_mod_name, field);
            if let Some(sig) = self.env.functions.get(&sym(&key)).cloned() {
                self.check_fn_visibility(&resolved_mod_name, field.as_str(), &key);
                self.record_purity_ref(super::pure_attr::PurityCallee::User(sym(&key)), object.span);
                self.type_map.insert(object.id, Ty::Unit);
                self.env.import_table.mark_used(mod_name);
                self.reject_mut_param_fn_value(&format!("{}.{}", mod_name, field), &sig, true);
                return Some(self.instantiated_fn_value_ty(&format!("{}.{}", mod_name, field), &sig));
            }
            if let Some(let_ty) = self.env.top_lets.get(&sym(&key)).cloned() {
                super::debug_trace("ALMIDE_TOPLET_DEBUG", || format!("reader: key={} -> {:?}", key, let_ty));
                self.type_map.insert(object.id, Ty::Unit);
                self.env.import_table.mark_used(mod_name);
                return Some(let_ty);
            }
            let resolved_mod = self.env.import_table.resolve(mod_name)
                .unwrap_or(sym(mod_name));
            if let Some((type_name, case)) = self.env.lookup_ctor_owned(&sym(field), resolved_mod.as_str()) {
                if let Some(qualified) = self.env.module_type_key(resolved_mod.as_str(), type_name.as_str()) {
                    self.type_map.insert(object.id, Ty::Unit);
                    self.env.import_table.mark_used(mod_name);
                    let qual_ty = sym(&qualified);
                    return Some(match &case.payload {
                        VariantPayload::Tuple(_) => self.ctor_fn_value_ty(&case, &qualified, qual_ty),
                        VariantPayload::Unit | VariantPayload::Record(_) => {
                            let generic_args = self.instantiate_type_generics(&qualified);
                            Ty::Named(qual_ty, generic_args.into())
                        }
                    });
                }
            }
        }
        None
    }

    fn report_unknown_member(
        &mut self,
        object: &ast::Expr,
        field: &almide_base::intern::Sym,
        concrete: &Ty,
        member_span: Option<crate::ast::Span>,
    ) {
        self.report_missing_record_field(object, field, concrete, member_span);
        self.suggest_stdlib_for_member(object, field, concrete, member_span);
    }

    fn report_missing_record_field(
        &mut self,
        object: &ast::Expr,
        field: &almide_base::intern::Sym,
        concrete: &Ty,
        member_span: Option<crate::ast::Span>,
    ) {
    if let Ty::Applied(crate::types::TypeConstructorId::Option, args) = &concrete {
        let inner_display = args.first().map(|t| t.display()).unwrap_or_else(|| "T".to_string());
        let mut diag = super::err(
            format!("field access '.{}' on {} — the value is optional", field, concrete.display()),
            format!("Use optional chaining: `?.{f}` yields Option[field type] ({inner} may be absent). \
                     To unwrap first: `?? fallback`, or `match` on some/none.", f = field, inner = inner_display),
            format!("field access .{}", field),
        ).with_code("E013");
        if let (Some(span), Some(obj_src)) = (member_span, object.span.and_then(|s| self.source_slice(s))) {
            diag = diag.with_suggested_fix(
                span.line, span.col, span.end_col,
                format!("{}?.{}", obj_src, field),
            );
        }
        self.emit(diag);
        return;
    }
    let record_shape = self.env.resolve_named(&concrete);
    if let Ty::Record { fields } = &record_shape {
        let available = fields.iter().map(|(n, _)| n.as_str()).collect::<Vec<_>>().join(", ");
        let suggestion = almide_base::diagnostic::suggest(
            field, fields.iter().map(|(n, _)| n.as_str()));
        let hint = match &suggestion {
            Some(close) => format!("Did you mean `{}`? Available fields: {}", close, available),
            None => format!("Available fields: {}", available),
        };
        let hint = match self.call_spelling_hint(concrete, field) {
            Some(call) => format!("{call} {hint}"),
            None => format!("{}{}", hint, self.stdlib_shadow_note(concrete).unwrap_or_default()),
        };
        let mut diag = super::err(
            format!("no field '{}' on {}", field, concrete.display()),
            hint,
            format!("field access .{}", field),
        ).with_code("E013");
        if let (Some(close), Some(span)) = (&suggestion, member_span) {
            if let Some(obj_src) = object.span.and_then(|s| self.source_slice(s)) {
                diag = diag.with_suggested_fix(
                    span.line, span.col, span.end_col,
                    format!("{}.{}", obj_src, close),
                );
            }
        }
        self.emit(diag);
        return;
    }
    let handled_elsewhere = matches!(&concrete,
        Ty::Applied(crate::types::TypeConstructorId::List, _) | Ty::String);
    let opaque = concrete.any_child_recursive(&super::types::is_undecided)
        || *concrete == Ty::Never
        || matches!(&record_shape, Ty::OpenRecord { .. });
    if !handled_elsewhere && !opaque {
        let hint = match concrete {
            Ty::TypeVar(parameter) => format!(
                "`{parameter}` is a type parameter. Declare the field it must have, with the field's own type: `{parameter}: {{ {field}: String, .. }}`"
            ),
            _ => self.case_spelling_hint(object, field).or_else(|| self.call_spelling_hint(concrete, field)).unwrap_or_else(|| format!(
                "Almide values outside records have no fields. Use the type's stdlib module functions instead.{}",
                self.stdlib_shadow_note(concrete).unwrap_or_default()
            )),
        };
        let diag = super::err(
            format!("no field '{}' on {} — the type has no fields", field, concrete.display()),
            hint,
            format!("field access .{}", field),
        ).with_code("E013");
        self.emit_unless_unknown_type(concrete, diag);
    }
    }

    fn call_spelling(&mut self, receiver: &Ty, field: &almide_base::intern::Sym) -> Option<String> {
        let rest = self.method_sig(receiver, field)?.params.len().saturating_sub(1);
        Some(format!(".{field}({})", if rest == 0 { "" } else { "..." }))
    }

    fn call_spelling_hint(&mut self, receiver: &Ty, field: &almide_base::intern::Sym) -> Option<String> {
        let call = self.call_spelling(receiver, field)?;
        Some(format!("`{field}` is a function: call it with parentheses, `{call}`. A callback goes inside them."))
    }

    fn case_spelling_hint(&self, object: &ast::Expr, field: &almide_base::intern::Sym) -> Option<String> {
        let ExprKind::TypeName { name } = &object.kind else { return None };
        let (owner, _) = self.env.lookup_ctor_in(field, self.current_module_prefix.as_deref())?;
        (owner == *name).then(|| format!("A case is written by its name alone: `{field}`."))
    }

    fn stdlib_shadow_note(&self, concrete: &Ty) -> Option<String> {
        let Ty::Named(n, _) = concrete else { return None };
        let owner = almide_lang::stdlib_info::stdlib_owned_type_owner(n.as_str())?;
        let mut shadows: Vec<&str> = self.env.types.keys()
            .map(|k| k.as_str())
            .filter(|k| k.rsplit_once('.').is_some_and(|(p, base)| {
                base == n.as_str() && !almide_lang::stdlib_info::is_bundled_module(p)
            }))
            .collect();
        shadows.sort_unstable();
        let shadow = shadows.first()?;
        Some(format!(
            " Here `{n}` is the `{owner}` module's type, not your `type {n}` (which is `{shadow}`): \
             a same-name declaration never rebinds a stdlib type, so read this value through \
             `{owner}.*` — or rename your type to keep the two apart."
        ))
    }

    fn suggest_stdlib_for_member(
        &mut self,
        object: &ast::Expr,
        field: &almide_base::intern::Sym,
        concrete: &Ty,
        member_span: Option<crate::ast::Span>,
    ) {
    let module_and_subs: Option<(&str, &[MemberRewrite])> = match &concrete {
        Ty::Applied(TypeConstructorId::List, _) => Some(("list", LIST_MEMBER_REWRITES)),
        Ty::String => Some(("string", STRING_MEMBER_REWRITES)),
        _ => None,
    };
    if let Some((module, subs)) = module_and_subs {
        let matched = subs.iter().find(|r| r.field == field.as_str());
        let hint = if matched.is_some() {
            format!(
                "Almide values have no fields — use the `{m}` stdlib module. No method-call or field-access syntax is supported.",
                m = module
            )
        } else if let Some(call) = self.call_spelling_hint(concrete, field) {
            call
        } else {
            format!(
                "Almide values have no fields. Use `{m}.<fn>(x)` (or `x |> {m}.<fn>`) — see docs/stdlib/{m}.md for available functions.",
                m = module
            )
        };
        let mut diag = super::err(
            format!("no field '{}' on {}", field, module),
            hint,
            format!("field access .{}", field),
        ).with_code("E013");
        if let Some(rule) = matched {
            let rewrite = object.span
                .and_then(|s| self.source_slice(s))
                .and_then(|obj_src| {
                    let span = member_span?;
                    let args = rule.args_tpl.replace("{0}", &obj_src);
                    Some((span, format!("{}{}", rule.fn_name, args)))
                });
            if let Some((span, snippet)) = rewrite {
                diag = if rule.applicability.is_machine_applicable() {
                    diag.with_machine_fix(span.line, span.col, span.end_col, snippet)
                } else {
                    diag.with_suggested_fix(span.line, span.col, span.end_col, snippet)
                };
            } else {
                let display = format!(
                    "{}{}{}",
                    rule.fn_name,
                    rule.args_tpl.replace("{0}", "xs"),
                    rule.display_suffix,
                );
                diag = diag.with_try(display);
            }
        }
        self.emit(diag);
    }
    }

    fn infer_expr_tuple_index(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::TupleIndex { object, index, .. } = &mut expr.kind else { unreachable!("infer_expr_tuple_index called on the wrong ExprKind") };
                let obj_ty = self.infer_expr(object);
                if let Ty::Tuple(elems) = &obj_ty {
                    if *index < elems.len() { return elems[*index].clone(); }
                }
                let concrete = self.opened(&obj_ty);
                match &concrete {
                    Ty::Tuple(elems) if *index < elems.len() => elems[*index].clone(),
                    Ty::Tuple(elems) => {
                        self.emit(
                            super::err(
                                format!(
                                    "tuple index .{index} is out of range for {} (valid: .0 through .{})",
                                    resolve_ty(&concrete, &self.uf).display(),
                                    elems.len() - 1
                                ),
                                format!("the tuple has {} element(s)", elems.len()),
                                "tuple index",
                            )
                            .with_code("E045"),
                        );
                        Ty::Unknown
                    }
                    Ty::TypeVar(name) if name.starts_with('?') => {
                        let result = self.fresh_var();
                        self.deferred_tuple_indices.push((obj_ty, *index, result.clone()));
                        result
                    }
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.emit(
                            super::err(
                                format!("tuple index .{index} on non-tuple type {}", resolve_ty(other, &self.uf).display()),
                                "only tuple values support positional .k access",
                                "tuple index",
                            )
                            .with_code("E045"),
                        );
                        Ty::Unknown
                    }
                }
    }

    fn infer_expr_optional_chain(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::OptionalChain { expr: inner, field, .. } = &mut expr.kind else { unreachable!("infer_expr_optional_chain called on the wrong ExprKind") };
                let t = self.infer_expr(inner);
                let resolved = resolve_ty(&t, &self.uf);
                let inner_ty = if let Some(ty) = self.opened(&t).option_inner() {
                    self.opened(&ty)
                } else if super::types::is_undecided(&resolved) {
                    return self.fresh_var();
                } else {
                    let hint = if resolved.is_result() {
                        "'?.' is Option-only. For a Result, convert first: `r?` turns \
                         Result into Option (err → none), so `r?.field` becomes \
                         `(r?)?.field`; or unwrap with `?? fallback` / `match` / `!` \
                         (effect fn) and access the field directly."
                    } else {
                        "Use '?.' only on Option[T] values"
                    };
                    self.emit(super::err(
                        format!("operator '?.' requires Option type but got {}", resolved.display()),
                        hint,
                        "operator ?.",
                    ).with_code("E055"));
                    return Ty::Unknown;
                };
                match &inner_ty {
                    Ty::Record { fields } | Ty::OpenRecord { fields } => {
                        if let Some((_, field_ty)) = fields.iter().find(|(n, _)| n == field) {
                            Ty::option(field_ty.clone())
                        } else {
                            self.emit(super::err(
                                format!("field '{}' not found on type {}", field, resolve_ty(&inner_ty, &self.uf).display()),
                                "Check the field name",
                                format!("field {}", field),
                            ));
                            Ty::Unknown
                        }
                    }
                    _ => {
                        let field_ty = self.resolve_field_type(&inner_ty, field);
                        if !matches!(field_ty, Ty::Unknown) {
                            Ty::option(field_ty)
                        } else {
                            let hint = match self.call_spelling(&inner_ty, field) {
                                Some(call) => format!("`?.` reads a field. To call a function on the value inside, write `.map((v) => v{call})`"),
                                None => "Optional chaining requires a record type inside Option".to_string(),
                            };
                            self.emit(super::err(
                                format!("cannot access field '{}' on type {}", field, resolve_ty(&inner_ty, &self.uf).display()),
                                hint,
                                format!("field {}", field),
                            ).with_code("E013"));
                            Ty::Unknown
                        }
                    }
                }
    }
}
