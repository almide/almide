#[derive(Debug, Clone)]
pub(crate) struct EqSite {
    pub ty: Ty,
    pub span: Option<crate::ast::Span>,
    pub what: String,
    /// The enclosing GENERIC fn's key, when the site is inside one.
    pub in_fn: Option<Sym>,
    /// The compare is a generic (structural) one: a stdlib fn's equality
    /// bound on its parameter.
    pub generic_compare: bool,
}

impl Checker {
    pub(crate) fn generic_fn_key(&self) -> Option<Sym> {
        self.current_fn.as_ref().filter(|(_, gs)| !gs.is_empty()).map(|(k, _)| *k)
    }

    fn record_eq_requirement(&mut self, site: &EqSite, resolved: &Ty) {
        if !mentions_rigid_generic(resolved) {
            return;
        }
        if let Some(fn_key) = site.in_fn {
            let origin = InterpLoc {
                file: self.source_file.clone(),
                span: site.span,
                label: format!("`{}`", fn_key.as_str()),
            };
            self.eq_reqs.entry(fn_key).or_default().push(InterpReq { ty: resolved.clone(), origin, via: Vec::new() });
        }
    }

    fn generic_compare_secret_diag(&self, site: &EqSite, resolved: &Ty) -> Option<Diagnostic> {
        if !site.generic_compare || !crate::secret_type::holds_secret(&self.env, resolved) {
            return None;
        }
        let mut diag = err(
            format!("{} cannot compare '{}': its compare is generic and structural, and a Secret compares only in constant time at a concrete `==`", site.what, resolved.display()),
            "Compare what the secrets hold, explicitly: `secret.reveal(a) == secret.reveal(b)`, or write the \
             `==` on the concrete Secret[String] / Secret[Bytes], which is constant time.",
            site.what.clone(),
        ).with_code("E103");
        if let Some(s) = site.span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        Some(diag)
    }

    fn validate_eq_instantiations(&mut self) {
        propagate_reqs(&self.generic_calls, &mut self.eq_reqs);
        let mut found: Vec<(GenericCall, InterpReq, Ty)> = Vec::new();
        let mut no_eq: Vec<(GenericCall, InterpReq, Ty)> = Vec::new();
        for call in &self.generic_calls {
            let Some(reqs) = self.eq_reqs.get(&call.callee) else { continue };
            for req in reqs {
                let t = crate::types::substitute(&req.ty, &call.bindings);
                if mentions_rigid_generic(&t) || mentions_unresolved(&t) {
                    continue;
                }
                if !self.env.is_eq(&t) {
                    no_eq.push((call.clone(), req.clone(), t));
                } else if crate::secret_type::holds_secret(&self.env, &t) {
                    found.push((call.clone(), req.clone(), t));
                }
            }
        }
        for (call, req, concrete) in found {
            self.report_eq_instantiation(&call, &req, &concrete);
        }
        for (call, req, concrete) in no_eq {
            self.report_no_eq_instantiation(&call, &req, &concrete);
        }
    }

    fn report_no_eq_instantiation(&mut self, call: &GenericCall, req: &InterpReq, concrete: &Ty) {
        let key = (
            call.site.file.clone().unwrap_or_default(),
            call.site.span.map_or(0, |s| s.line),
            call.site.span.map_or(0, |s| s.col),
            String::from("E016"),
            0,
            0,
        );
        if !self.eq_reported.insert(key) {
            return;
        }
        let mut diag = err(
            format!(
                "type '{}' has no equality — {} compares it (it contains a function)",
                concrete.display(),
                call.site.label,
            ),
            concat!(
                "Function values have no equality, so neither does a Result, Option, list, tuple, ",
                "record or variant that holds one. Compare what you can observe instead, or use a ",
                "`_by` form with a key that has equality.",
            )
            .to_string(),
            format!("call to {}", call.site.label),
        ).with_code("E016");
        let _ = req;
        diag.file = call.site.file.clone();
        if let Some(s) = call.site.span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        self.diagnostics.push(diag);
    }

    fn report_eq_instantiation(&mut self, call: &GenericCall, req: &InterpReq, concrete: &Ty) {
        let key = (
            call.site.file.clone().unwrap_or_default(),
            call.site.span.map_or(0, |s| s.line),
            call.site.span.map_or(0, |s| s.col),
            req.origin.file.clone().unwrap_or_default(),
            req.origin.span.map_or(0, |s| s.line),
            req.origin.span.map_or(0, |s| s.col),
        );
        if !self.eq_reported.insert(key) {
            return;
        }
        let here = |loc: &InterpLoc| loc.file == self.source_file;
        let anchor = std::iter::once(&call.site)
            .chain(req.via.iter())
            .chain(std::iter::once(&req.origin))
            .find(|l| here(l))
            .unwrap_or(&call.site)
            .clone();
        let loc_text = |loc: &InterpLoc| -> String {
            let pos = loc.span.map(|s| format!("{}:{}", s.line, s.col)).unwrap_or_default();
            if here(loc) { format!("line {pos}") } else { format!("{}:{pos}", loc.file.clone().unwrap_or_default()) }
        };
        let via_text = if req.via.is_empty() {
            String::new()
        } else {
            let hops: Vec<String> = req.via.iter().map(|v| format!("{} at {}", v.label, loc_text(v))).collect();
            format!(", through {}", hops.join(", "))
        };
        let mut diag = err(
            format!(
                "{} compares a value of type `{}` with `==` at {}; the call to {} at {}{} makes it `{}` — a generic `==` is structural, and a Secret compares only in constant time at a concrete `==`",
                req.origin.label,
                req.ty.display(),
                loc_text(&req.origin),
                call.site.label,
                loc_text(&call.site),
                via_text,
                concrete.display(),
            ),
            "Compare what the secrets hold, explicitly: `secret.reveal(a) == secret.reveal(b)`, or write the \
             `==` on the concrete Secret[String] / Secret[Bytes] (constant time) instead of through a generic fn.",
            format!("call to {}", call.site.label),
        ).with_code("E103");
        diag.file = anchor.file.clone();
        if let Some(s) = anchor.span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        for other in std::iter::once(&req.origin).chain(std::iter::once(&call.site)) {
            if here(other)
                && other.span != anchor.span
                && let Some(s) = other.span
            {
                diag = diag.with_secondary(s.line, Some(s.col), if other.span == req.origin.span { "the compare" } else { "the call" });
            }
        }
        self.diagnostics.push(diag);
    }

    fn validate_opaque_spreads(&mut self) {
        for (ty, span, shaped) in std::mem::take(&mut self.deferred_opaque_spreads) {
            let resolved = resolve_ty(&ty, &self.uf);
            let saved = self.current_span;
            self.current_span = span;
            if let Ty::TypeVar(name) = &resolved
                && !shaped.contains(name)
            {
                let msg = format!("cannot spread a value of type parameter '{name}': its fields are not known here");
                let hint = format!(
                    "a spread copies a record's fields, and an instance of '{name}' may be a type whose fields are closed outside its module (an opaque type such as `Secret`): bound it with a record shape, `[{name}: {{ .. }}]`, or take the record type itself"
                );
                self.emit(err(msg, hint, format!("type parameter {name}")).with_code("E122"));
            }
            self.reject_foreign_opaque_record(&resolved, "build a record update of");
            self.current_span = saved;
        }
    }
}

fn propagate_reqs(calls: &[GenericCall], reqs_by_fn: &mut std::collections::HashMap<Sym, Vec<InterpReq>>) {
    if reqs_by_fn.is_empty() {
        return;
    }
    let endless = endlessly_growing_calls(calls);
    loop {
        let mut added: Vec<(Sym, InterpReq)> = Vec::new();
        for (i, call) in calls.iter().enumerate() {
            if endless.contains(&i) {
                continue;
            }
            let Some(caller) = call.caller else { continue };
            let Some(reqs) = reqs_by_fn.get(&call.callee) else { continue };
            for req in reqs {
                let t = crate::types::substitute(&req.ty, &call.bindings);
                if !mentions_rigid_generic(&t) {
                    continue;
                }
                let same = |r: &InterpReq| r.ty == t && r.origin.file == req.origin.file && r.origin.span == req.origin.span;
                let known = reqs_by_fn.get(&caller).is_some_and(|rs| rs.iter().any(same))
                    || added.iter().any(|(c, r)| *c == caller && same(r));
                if known {
                    continue;
                }
                let mut via = vec![call.site.clone()];
                via.extend(req.via.iter().cloned());
                added.push((caller, InterpReq { ty: t, origin: req.origin.clone(), via }));
            }
        }
        if added.is_empty() {
            break;
        }
        for (caller, req) in added {
            reqs_by_fn.entry(caller).or_default().push(req);
        }
    }
}

impl Checker {
    fn validate_eq_operand_types(&mut self) {
        use std::collections::HashSet;
        let mut reported: HashSet<(usize, usize)> = HashSet::new();
        let checks = std::mem::take(&mut self.deferred_eq_checks);
        for site in checks {
            let resolved = resolve_ty(&site.ty, &self.uf);
            self.record_eq_requirement(&site, &resolved);
            let (span, what) = (site.span, site.what.clone());
            if self.env.is_eq(&resolved) {
                if let Some(diag) = self.generic_compare_secret_diag(&site, &resolved) {
                    if span.is_some_and(|s| !reported.insert((s.line, s.col))) {
                        continue;
                    }
                    self.diagnostics.push(diag);
                    continue;
                }
                if let Some(mut diag) = crate::secret_type::secret_eq_diagnostic(&self.env, &resolved, &what) {
                    if span.is_some_and(|s| !reported.insert((s.line, s.col))) {
                        continue;
                    }
                    if let Some(s) = span {
                        diag.line = Some(s.line);
                        diag.col = Some(s.col);
                    }
                    self.diagnostics.push(diag);
                }
                continue;
            }
            if span.is_some_and(|s| !reported.insert((s.line, s.col))) {
                continue;
            }
            let ty_name = resolved.display();
            let mut diag = err(
                format!("type '{}' has no equality — {} cannot compare it (it contains a function)", ty_name, what),
                concat!(
                    "Function values have no equality, so neither does a Result, Option, list, tuple, ",
                    "record or variant that holds one. Compare what you can observe instead: the tag ",
                    "(`result.is_err(r)`, `option.is_some(o)`), the error (`result.to_err_option(r) == some(e)`), ",
                    "or the function's output on a sample input.",
                )
                .to_string(),
                what.clone(),
            ).with_code("E016");
            if let Some(s) = span {
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
    }
}
