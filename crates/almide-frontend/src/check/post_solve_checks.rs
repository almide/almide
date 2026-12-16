impl Checker {
    fn validate_ctor_patterns(&mut self) {
        for site in std::mem::take(&mut self.deferred_ctor_patterns) {
            let matched = resolve_ty(&site.matched, &self.uf);
            let known = self.env.resolve_named(&matched);
            let scalar_or_shape = self.is_known_non_carrier(&matched)
                || matches!(&known, Ty::TypeVar(n) if !n.as_str().starts_with('?'))
                || (site.record && (known.is_option() || known.is_result()));
            if !scalar_or_shape {
                continue;
            }
            let bare = site.name.as_str().rsplit_once('.').map_or(site.name, |(_, b)| sym(b));
            let owners = self.env.ctor_candidate_types(&bare);
            let hint = match owners.first() {
                Some(owner) => format!("`{}` is a case of `{}`, and the value is {}", site.name, owner, matched.display()),
                None => format!("no type declares a case named `{}`. Write a lowercase name to bind the value, or `_` to match anything", site.name),
            };
            let mut diag = err(
                format!("pattern `{}` is not a case of `{}`", site.shown, matched.display()),
                hint,
                "match pattern".to_string(),
            ).with_code("E048");
            if let Some(s) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
                if s.end_col > s.col { diag.end_col = Some(s.end_col); }
            }
            self.diagnostics.push(diag);
        }
    }

    fn validate_key_instantiations(&mut self) {
        propagate_reqs(&self.generic_calls, &mut self.key_reqs);
        let mut found = Vec::new();
        for call in &self.generic_calls {
            for req in self.key_reqs.get(&call.callee).into_iter().flatten() {
                let key = crate::types::substitute(&req.ty, &call.bindings);
                if !mentions_rigid_generic(&key) && !mentions_unresolved(&key) && !self.env.is_hash(&key) {
                    found.push((call.site.clone(), key));
                }
            }
        }
        for (site, key) in found {
            let at = site.span.map_or((0, 0), |s| (s.line, s.col));
            if !self.operand_reported.insert((site.file.clone(), at.0, at.1, sym("map key"))) {
                continue;
            }
            let name = Self::type_display_name(&key);
            let mut diag = Self::unhashable_key_diag(&self.env, &key, &name, "map key");
            diag.message = format!("{}: {} uses its type parameter as a key", diag.message, site.label);
            diag.file = site.file.clone();
            if let Some(s) = site.span {
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
    }

    fn validate_literal_patterns(&mut self) {
        for site in std::mem::take(&mut self.deferred_literal_patterns) {
            let matched = resolve_ty(&site.matched, &self.uf);
            if types::is_inference_var(&matched).is_some() || matches!(matched, Ty::Unknown | Ty::Never | Ty::Union(_)) {
                continue;
            }
            let known = self.env.resolve_named(&matched);
            let Some((literal, shown)) = literal_pattern_type(&site.literal) else { continue };
            let fits = match literal {
                Ty::Int => int_type_range(&known).is_some(),
                Ty::Float => matches!(known, Ty::Float | Ty::Float32 | Ty::Float64),
                ref other => known == *other,
            };
            if !fits {
                let mut diag = err(
                    format!("type mismatch in match pattern: the value is {} but the literal {} is {}", matched.display(), shown, literal.display()),
                    literal_pattern_hint(&known, &matched, &literal, &shown),
                    format!("pattern {}", shown),
                ).with_code("E001");
                if let Some(s) = site.span {
                    diag.file = self.source_file.clone();
                    diag.line = Some(s.line);
                    diag.col = Some(s.col);
                    if s.end_col > s.col { diag.end_col = Some(s.end_col); }
                }
                self.diagnostics.push(diag);
                continue;
            }
            if let Some((expr_id, raw, negated)) = int_literal_chain(&site.literal) {
                self.deferred_int_overflow_checks.push(IntOverflowSite {
                    expr_id, raw, negated, context_ty: Some(known), span: site.span,
                });
            } else if let Some((expr_id, value)) = float_literal_chain(&site.literal)
                && value.is_finite() && (value as f32).is_infinite()
            {
                self.deferred_float_overflow_checks.push(FloatOverflowSite {
                    expr_id, value, context_ty: Some(known), span: site.span,
                });
            }
        }
    }

    fn validate_ord_elem_types(&mut self) {
        use std::collections::HashSet;
        let mut reported: HashSet<String> = HashSet::new();
        let checks = std::mem::take(&mut self.deferred_ord_elem_checks);
        for (subject_ty, span, fn_name) in checks {
            let elem = resolve_ty(&subject_ty, &self.uf);
            if matches!(elem, Ty::Unknown | Ty::TypeVar(_) | Ty::Float) {
                continue;
            }
            if self.env.is_ord(&elem) {
                continue;
            }
            let ty_name = Self::type_display_name(&elem);
            if !reported.insert(format!("{fn_name}:{ty_name}")) {
                continue;
            }
            let diag = Self::unordered_diag(&ty_name, &fn_name, span);
            self.diagnostics.push(diag);
        }
    }

    pub(crate) fn unordered_diag(ty_name: &str, fn_name: &str, span: Option<crate::ast::Span>) -> Diagnostic {
        let mut diag = err(
            format!("type '{}' has no ordering — cannot be used with {}", ty_name, fn_name),
            concat!(
                "Ordering needs Int, Bool, String or Float, or a tuple/list/Option of those. ",
                "A record or variant orders too \u{2014} by field declaration order, by case ",
                "order \u{2014} but only when it DECLARES the derive: `type T: Ord = { ... }`. ",
                "Map, Set and function values have no order, and a Float INSIDE a compound has ",
                "none either (native's derive cannot order f64; a Matrix and a Value hold Floats) ",
                "\u{2014} compare via an explicit key instead.",
            )
            .to_string(),
            format!("call to {}", fn_name),
        ).with_code("E030");
        if let Some(s) = span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        diag
    }

    fn validate_unknown_named_types(&mut self) {
        use std::collections::HashSet;
        fn collect_named(ty: &Ty, out: &mut Vec<Sym>) {
            match ty {
                Ty::Named(s, args) => {
                    out.push(*s);
                    for a in args { collect_named(a, out); }
                }
                Ty::Applied(_, args) | Ty::Tuple(args) | Ty::Union(args) => {
                    for a in args { collect_named(a, out); }
                }
                Ty::Fn { is_effect: _, params, ret } => {
                    for p in params { collect_named(p, out); }
                    collect_named(ret, out);
                }
                Ty::Record { fields } | Ty::OpenRecord { fields } => {
                    for (_, f) in fields { collect_named(f, out); }
                }
                Ty::Variant { name: _, cases } => {
                    for c in cases {
                        match &c.payload {
                            almide_lang::types::VariantPayload::Tuple(ts) => {
                                for t in ts { collect_named(t, out); }
                            }
                            almide_lang::types::VariantPayload::Record(fs) => {
                                for (_, t) in fs { collect_named(t, out); }
                            }
                            almide_lang::types::VariantPayload::Unit => {}
                        }
                    }
                }
                _ => {}
            }
        }
        let mut reported: HashSet<Sym> = HashSet::new();
        let mut rooted: HashSet<Sym> = HashSet::new();
        let mut roots: Vec<Diagnostic> = Vec::new();
        let checks = std::mem::take(&mut self.deferred_unknown_type_checks);
        let mut arity_seen: HashSet<(Sym, usize)> = HashSet::new();
        for (ty, span, ctx) in checks {
            let resolved = resolve_ty(&ty, &self.uf);
            roots.extend(self.type_arity_diags(&resolved, span, &ctx, &mut arity_seen, &mut rooted));
            let mut names = Vec::new();
            collect_named(&resolved, &mut names);
            for s in names {
                let clock = almide_lang::time_units::TIME_MODULES.iter().any(|(_, t)| *t == s.as_str());
                if s.as_str() == "Value" || clock || self.env.types.contains_key(&s) || rooted.contains(&s) || !reported.insert(s) {
                    continue;
                }
                if self.qualified_type_misses.contains(&s) {
                    rooted.insert(s);
                    continue;
                }
                if let Some(owner) = almide_lang::stdlib_info::runtime_backed_type_owner(s.as_str()) {
                    if self.env.import_table.is_module(owner) {
                        continue;
                    }
                    let mut diag = err(
                        format!("unknown type '{}'", s),
                        format!(
                            "'{}' is the `{owner}` stdlib module's runtime-backed type — \
                             add `import {owner}` and it resolves in annotations",
                            s,
                        ),
                        ctx.clone(),
                    ).with_code("E029").with_try(format!("import {owner}"));
                    if let Some(sp) = span {
                        diag.line = Some(sp.line);
                        diag.col = Some(sp.col);
                    }
                    roots.push(diag);
                    continue;
                }
                rooted.insert(s);
                let diag = if self.env.protocols.contains_key(&s) {
                    let mut d = err(
                        format!("'{}' is a protocol, not a type", s),
                        format!(
                            "A protocol cannot be used as a value type yet (#1589 — no dyn dispatch): a parameter or field cannot hold `any {}`. Take the concrete adopting type instead.",
                            s
                        ),
                        ctx.clone(),
                    ).with_code("E029");
                    if let Some(sp) = span {
                        d.line = Some(sp.line);
                        d.col = Some(sp.col);
                    }
                    d
                } else {
                    self.unknown_type_diag(s.as_str(), span, ctx.clone())
                };
                roots.push(diag);
            }
        }
        let at = self.body_diag_start.min(self.diagnostics.len());
        self.diagnostics.splice(at..at, roots);
        self.release_type_cascade(&rooted);
    }

    fn validate_discarded_values(&mut self) {
        let mut seen = std::collections::HashSet::new();
        for (ty, s) in std::mem::take(&mut self.deferred_discarded_values) {
            let resolved = resolve_ty(&ty, &self.uf);
            if matches!(resolved, Ty::Unit | Ty::Never | Ty::Unknown | Ty::TypeVar(_)) || resolved.is_result() || !seen.insert((s.line, s.col)) {
                continue;
            }
            let shown = resolved.display();
            let hint = match &resolved {
                Ty::Applied(crate::types::TypeConstructorId::List, args) if args.first() == Some(&Ty::Unit) =>
                    "Nothing reads this list of `()`. To run something for each element, write `for x in xs { ... }`; to keep the list, bind it with `let`.".to_string(),
                _ => format!(
                    "Nothing reads this `{shown}`, and the call is not declared `effect` and takes no `mut` parameter, so the statement does nothing. \
                     Use the value (a copy function returns the new value: `m = map.set(m, k, v)`), or discard it on purpose with `let _ = expr` (ADR-0050)."
                ),
            };
            let mut d = err(format!("this statement discards a value of type `{shown}` — the statement does nothing"), hint, "unused value").with_code("E042");
            d.file = self.source_file.clone();
            d.line = Some(s.line);
            d.col = Some(s.col);
            d.end_col = Some(s.end_col);
            self.diagnostics.push(d);
        }
    }

    fn validate_implicit_propagation(&mut self) {
        self.validate_discarded_values();
        let checks = std::mem::take(&mut self.deferred_implicit_prop_checks);
        let mut order: Vec<(usize, usize)> = Vec::new();
        let mut by_span: std::collections::HashMap<(usize, usize), (Ty, ast::Span, &'static str, bool, bool)> =
            std::collections::HashMap::new();
        for (ty, span, what, mechanical, must_use) in checks {
            let resolved = resolve_ty(&ty, &self.uf);
            if !resolved.is_result() {
                continue;
            }
            let Some(s) = span else { continue };
            match by_span.entry((s.line, s.col)) {
                std::collections::hash_map::Entry::Vacant(e) => {
                    order.push((s.line, s.col));
                    e.insert((ty, s, what, mechanical, must_use));
                }
                std::collections::hash_map::Entry::Occupied(mut e) => {
                    if must_use && !e.get().4 {
                        e.get_mut().2 = what;
                        e.get_mut().3 = mechanical;
                        e.get_mut().4 = true;
                    }
                }
            }
        }
        for key in order {
            let Some((_, s, what, mechanical, must_use)) = by_span.remove(&key) else { continue };
            let mut d = if must_use {
                let (discarded, hint) = match what {
                    "of this fn's tail value" => (
                        "the tail of this `-> Unit` effect fn is a Result (an effect call's error channel), and its error propagates implicitly — ADR-0008 spells every propagation",
                        "Write `expr!` to propagate it explicitly (the fn still fails on the error; nothing changes at run time), or `let _ = expr` to discard the error on purpose. Matching on ok/err also consumes it.",
                    ),
                    "of this guard's else value" => (
                        "this guard's else value is a Result (an effect call's error channel) leaving a `-> Unit` fn, and its error propagates implicitly — ADR-0008 spells every propagation",
                        "Write `expr!` to propagate it explicitly (the fn still fails on the error; nothing changes at run time), or `let _ = expr` to discard the error on purpose. Matching on ok/err also consumes it.",
                    ),
                    _ => (
                        "this statement discards a Result — the error would be silently dropped",
                        "Propagate it with `expr!`, or discard it on purpose with `let _ = expr` (the explicit-discard spelling, ADR-0008 D2). Matching on ok/err also consumes it.",
                    ),
                };
                Diagnostic::error(discarded.to_string(), hint, "unused Result").with_code("E042")
            } else {
                Diagnostic::error(
                    format!("implicit propagation {} was removed — this value is a Result (ADR-0008)", what),
                    "The auto-? of the 0.54 deprecation window (E041) is gone: a fallible \
                     call yields a Result VALUE in every position. Write `expr!` to \
                     propagate, or consume the Result as a value (`??`, `?`, match ok/err).",
                    "implicit propagation",
                ).with_code("E041")
            };
            d.file = self.source_file.clone();
            d.line = Some(s.line);
            d.col = Some(s.col);
            d.end_col = Some(s.end_col);
            if mechanical
                && s.end_col > s.col
                && self.source_slice(s).is_some_and(|text| Self::fix_anchor_ends_expression(&text))
            {
                d = d.with_suggested_fix(s.line, s.end_col, s.end_col, "!");
            }
            self.diagnostics.push(d);
        }
    }

    pub(crate) fn fix_anchor_ends_expression(slice: &str) -> bool {
        let s = slice.trim_end();
        if s.is_empty() {
            return false;
        }
        if s.chars().all(|c| c.is_alphanumeric() || c == '_' || c == '.') {
            return !s.ends_with('.');
        }
        if !s.ends_with(')') {
            return false;
        }
        let (mut depth, mut in_str, mut prev) = (0i64, false, '\0');
        for c in s.chars() {
            if in_str {
                if c == '"' && prev != '\\' {
                    in_str = false;
                }
            } else {
                match c {
                    '"' => in_str = true,
                    '(' => depth += 1,
                    ')' => {
                        depth -= 1;
                        if depth < 0 {
                            return false;
                        }
                    }
                    _ => {}
                }
            }
            prev = c;
        }
        depth == 0 && !in_str
    }

    fn validate_map_key_types(&mut self) {
        use std::collections::HashSet;
        let mut reported: HashSet<String> = HashSet::new();
        let checks = std::mem::take(&mut self.deferred_map_key_checks);
        for (key_ty, span, in_fn) in checks {
            let resolved = resolve_ty(&key_ty, &self.uf);
            if let Some(owner) = in_fn && mentions_rigid_generic(&resolved) {
                let origin = InterpLoc { file: self.source_file.clone(), span, label: format!("`{}`", owner.as_str()) };
                self.key_reqs.entry(owner).or_default().push(InterpReq { ty: resolved.clone(), origin, via: Vec::new() });
            }
            if !self.env.is_hash(&resolved) {
                let ty_name = Self::type_display_name(&resolved);
                reported.insert(ty_name.clone());
                let mut diag = Self::unhashable_key_diag(&self.env, &resolved, &ty_name, "map literal");
                if let Some(s) = span {
                    diag.line = Some(s.line);
                    diag.col = Some(s.col);
                }
                self.diagnostics.push(diag);
            }
        }
        let map_keys: Vec<crate::types::Ty> = self.type_map.values()
            .filter_map(|t| match t {
                crate::types::Ty::Applied(almide_lang::types::TypeConstructorId::Map, args) if args.len() == 2 =>
                    Some(args[0].clone()),
                _ => None,
            })
            .collect();
        for key_ty in map_keys {
            let resolved = resolve_ty(&key_ty, &self.uf);
            if matches!(resolved, crate::types::Ty::Unknown | crate::types::Ty::TypeVar(_)) {
                continue;
            }
            if !self.env.is_hash(&resolved) {
                let ty_name = Self::type_display_name(&resolved);
                if reported.insert(ty_name.clone()) {
                    self.diagnostics.push(Self::unhashable_key_diag(&self.env, &resolved, &ty_name, "map key"));
                }
            }
        }
        self.validate_set_elem_types();
    }

    fn unhashable_key_diag(env: &crate::type_env::TypeEnv, resolved: &crate::types::Ty, ty_name: &str, context: &str) -> Diagnostic {
        match env.hash_blocker(resolved) {
            Some("a function") => err(
                format!("type '{}' is not hashable — cannot be used as a Map key", ty_name),
                "A function-typed field anywhere in the key type makes it unusable: closures have no equality or hashing. Closures are fine as `Map` values; only the key must be comparable.".to_string(),
                context.to_string(),
            ).with_code("E016"),
            blocker => err(
                format!("type '{}' is not hashable — cannot be used as a Map key{}", ty_name,
                    blocker.map(|b| format!(" (it contains {})", b)).unwrap_or_default()),
                "Map keys must be hashable. Use String, Int, Bool, or a record/variant with only hashable fields.".to_string(),
                context.to_string(),
            ).with_code("E058"),
        }
    }

    fn literal_number_type(&self, context: &Option<Ty>, literal: almide_lang::ast::ExprId) -> Option<Ty> {
        let number = |t: Option<&Ty>| {
            t.map(|t| resolve_ty(t, &self.uf)).filter(crate::check::solving::is_numeric_scalar)
        };
        let solved = number(self.type_map.get(&literal));
        if solved.as_ref().is_some_and(|t| !matches!(t, Ty::Int | Ty::Float)) {
            return solved;
        }
        number(context.as_ref()).or(solved)
    }

    fn validate_int_overflow_literals(&mut self) {
        let checks = std::mem::take(&mut self.deferred_int_overflow_checks);
        for site in checks {
            let eff = self.literal_number_type(&site.context_ty, site.expr_id)
                .filter(|t| int_type_range(t).is_some())
                .unwrap_or(Ty::Int);
            let hint = match classify_int_literal(&site.raw, &eff, site.negated) {
                LiteralFit::Fits => continue,
                LiteralFit::Sign => format!(
                    "{} is unsigned — it has no negative values at all; drop the '-', \
                     or use the signed {} if the value can go below zero",
                    eff.display(),
                    signed_counterpart(&eff).unwrap_or("Int"),
                ),
                LiteralFit::Magnitude => format!(
                    "{} would silently fold to 0 here; its range is {}, so use a literal \
                     within it, or model larger magnitudes as Float (lossy) or a parsed string",
                    eff.display(),
                    int_type_range(&eff).unwrap_or_else(|| "the type's".to_string()),
                ),
            };
            let shown = if site.negated { format!("-{}", site.raw) } else { site.raw.clone() };
            let mut diag = err(
                format!("integer literal '{}' is out of range for {}", shown, eff.display()),
                hint,
                format!("integer literal {}", shown),
            ).with_code("E024");
            if let Some(s) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
                if s.end_col > s.col { diag.end_col = Some(s.end_col); }
            }
            self.diagnostics.push(diag);
        }
    }

    fn validate_float_overflow_literals(&mut self) {
        let checks = std::mem::take(&mut self.deferred_float_overflow_checks);
        for site in checks {
            let eff = self.literal_number_type(&site.context_ty, site.expr_id);
            if !matches!(eff, Some(Ty::Float32)) {
                continue;
            }
            let mut diag = err(
                format!("float literal '{}' is out of range for Float32", site.value),
                "Float32's finite range is ±3.4028235e38; use a literal within it, \
                 or use Float (f64) for larger magnitudes"
                    .to_string(),
                format!("float literal {}", site.value),
            )
            .with_code("E024");
            if let Some(s) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
                if s.end_col > s.col { diag.end_col = Some(s.end_col); }
            }
            self.diagnostics.push(diag);
        }
    }

    fn validate_numeric_narrowing(&mut self) {
        let checks = std::mem::take(&mut self.deferred_numeric_narrowing_checks);
        for site in checks {
            let expected = resolve_ty(&site.expected, &self.uf);
            let actual = resolve_ty(&site.actual, &self.uf);
            if !crate::check::solving::is_numeric_scalar(&expected)
                || !crate::check::solving::is_numeric_scalar(&actual)
                || !crate::check::builtin_calls::types_mismatch(&expected, &actual)
            {
                continue;
            }
            let mut diag = err(
                format!(
                    "type mismatch in {}: expected {} but got {}",
                    site.context, expected.display(), actual.display()
                ),
                Self::hint_with_conversion("Fix the expression type or change the annotation", &expected, &actual),
                site.context.clone(),
            ).with_code("E001");
            if let Some(s) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
    }

    fn validate_empty_collection_elements(&mut self) {
        let checks = std::mem::take(&mut self.deferred_empty_collection_checks);
        for site in checks {
            let resolved = resolve_ty(&site.ty, &self.uf);
            if !Self::has_unconstrained_element(&resolved) { continue; }
            let EmptyCollectionAdvice { what, fix, try_fix } = empty_collection_advice(site.kind);
            let hint = format!(
                "{}'s element type cannot be inferred here. An empty collection \
                 carries no element to infer from — {}. (Almide follows Rust/Swift: \
                 an undecidable empty collection is an error even if its elements are \
                 never read; it is never silently defaulted.)",
                what, fix,
            );
            let mut diag = err(
                format!("cannot infer the element type of {}", what),
                hint,
                format!("{} with no element-type context", what),
            ).with_code("E018").with_try(try_fix);
            if let Some(s) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
                if s.end_col > s.col { diag.end_col = Some(s.end_col); }
            }
            self.diagnostics.push(diag);
        }
    }

    fn validate_unresolved_binding_types(&mut self) {
        let checks = std::mem::take(&mut self.deferred_unresolved_binding_checks);
        let mut reported: std::collections::HashSet<(Option<u32>, Option<u32>)> = std::collections::HashSet::new();
        let errored: Vec<Ty> = self.errored_slots.iter()
            .map(|v| resolve_ty(v, &self.uf))
            .collect();
        for site in checks {
            let resolved = resolve_ty(&site.ty, &self.uf);
            if matches!(resolved, Ty::Unknown) { continue; }
            let undecidable = resolved.any_child_recursive(&|t: &Ty| match t {
                Ty::Unknown => true,
                Ty::TypeVar(n) => n.as_str().starts_with('?'),
                _ => false,
            });
            if !undecidable { continue; }
            let genuine = resolved.any_child_recursive(&|t: &Ty| match t {
                Ty::Unknown => true,
                Ty::TypeVar(n) => n.as_str().starts_with('?') && !errored.contains(t),
                _ => false,
            });
            if !genuine { continue; }
            let key =(site.span.map(|s| s.line as u32), site.span.map(|s| s.col as u32));
            if !reported.insert(key) { continue; }
            self.emit_unresolved_binding_diagnostic(&site, &resolved);
        }
    }

    fn emit_unresolved_binding_diagnostic(&mut self, site: &UnresolvedBindingSite, resolved: &Ty) {
        let what = match &site.name {
            Some(n) => format!("binding '{}'", n),
            None => "this expression".to_string(),
        };
            let example = fill_example_ty(resolved).display();
            let fix = match &site.name {
                Some(n) => format!(
                    "Annotate the binding with the full type, e.g. `let {}: {} = ...`. \
                     An unconstrained slot (such as the error type of a value that is always `ok(...)`, \
                     reachable only through an un-exercised branch) cannot be inferred and is never \
                     silently defaulted (Almide follows Rust/Swift; cf. Rust E0282).",
                    n, example,
                ),
                None => format!(
                    "Bind the expression to an explicitly-typed `let`, e.g. \
                     `let r: {} = ...`, so the unconstrained slot is pinned. \
                     An unconstrained type slot cannot be inferred and is never silently defaulted \
                     (Almide follows Rust/Swift; cf. Rust E0282).", example),
            };
            let mut diag = err(
                format!("cannot infer a concrete type for {} (type {})", what, resolved.display()),
                fix,
                format!("{} with an unconstrained type", what),
            ).with_code("E025");
            if let Some(n) = &site.name {
                diag = diag.with_try(format!("let {}: {} = ...", n, example));
            }
            if let Some(s) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
                if s.end_col > s.col { diag.end_col = Some(s.end_col); }
            }
            self.diagnostics.push(diag);
    }

    fn has_unconstrained_element(ty: &Ty) -> bool {
        use crate::types::TypeConstructorId as TCI;
        let is_unresolved = |t: &Ty| match t {
            Ty::Unknown => true,
            Ty::TypeVar(n) => n.as_str().starts_with('?'),
            _ => false,
        };
        match ty {
            Ty::Applied(TCI::List, args) | Ty::Applied(TCI::Set, args) if args.len() == 1 =>
                is_unresolved(&args[0]),
            Ty::Applied(TCI::Map, args) if args.len() == 2 =>
                is_unresolved(&args[0]) || is_unresolved(&args[1]),
            _ => false,
        }
    }

    fn type_display_name(ty: &Ty) -> String {
        match ty {
            Ty::Int => "Int".into(),
            Ty::Float => "Float".into(),
            Ty::String => "String".into(),
            Ty::Bool => "Bool".into(),
            Ty::Unit => "Unit".into(),
            Ty::Bytes => "Bytes".into(),
            Ty::Named(name, _) => name.as_str().to_string(),
            Ty::Fn { .. } => "Fn".into(),
            Ty::Applied(crate::types::TypeConstructorId::Map, _) => "Map".into(),
            Ty::Applied(crate::types::TypeConstructorId::List, args) => {
                if let Some(inner) = args.first() {
                    format!("List[{}]", Self::type_display_name(inner))
                } else {
                    "List".into()
                }
            }
            _ => ty.display(),
        }
    }
}

fn literal_pattern_type(literal: &crate::ast::Expr) -> Option<(Ty, String)> {
    match &literal.kind {
        ast::ExprKind::Int { raw, .. } => Some((Ty::Int, raw.clone())),
        ast::ExprKind::Float { value, .. } => Some((Ty::Float, format!("{value:?}"))),
        ast::ExprKind::String { value, .. } => Some((Ty::String, format!("{value:?}"))),
        ast::ExprKind::Bool { value, .. } => Some((Ty::Bool, value.to_string())),
        ast::ExprKind::Paren { expr } => literal_pattern_type(expr),
        ast::ExprKind::Unary { op, operand } if op.as_str() == "-" =>
            literal_pattern_type(operand).map(|(ty, shown)| (ty, format!("-{shown}"))),
        _ => None,
    }
}

fn literal_pattern_hint(known: &Ty, matched: &Ty, literal: &Ty, shown: &str) -> String {
    match (known, literal) {
        (Ty::Float | Ty::Float32 | Ty::Float64, Ty::Int) if shown.trim_start_matches('-').bytes().all(|b| b.is_ascii_digit()) =>
            format!("Write `{shown}.0`. A pattern literal is compared with the value as it is, and nothing converts between Int and Float implicitly"),
        (Ty::String, _) => format!("Write `\"{}\"` to match that text", shown.trim_matches('"')),
        (Ty::Bool, _) => "Write `true` or `false`".to_string(),
        _ => format!("Write a pattern of type {}: a binder (`x`), `_`, or one of its own values", matched.display()),
    }
}
