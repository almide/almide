#[derive(Debug, Clone)]
pub(crate) struct InterpSite {
    pub ty: Ty,
    pub span: Option<crate::ast::Span>,
    /// The segment is a CALL in an effect-fn body: the #1123 implicit-
    /// propagation check owns its Result, so the debug-form warning stays
    /// quiet — the string-form rejection still applies to its value.
    pub auto_unwrap_call: bool,
    /// The enclosing fn (its resolution key) and that fn's generics, when
    /// the segment sits inside a generic fn body.
    pub in_fn: Option<(Sym, Vec<Sym>)>,
}

#[derive(Debug, Clone)]
pub(crate) struct DeferredGenericCall {
    pub callee: Sym,
    pub bindings: std::collections::HashMap<Sym, Ty>,
    pub span: Option<crate::ast::Span>,
    /// The generic fn the call sits inside, when it does — its bindings
    /// may then name that fn's rigid generics, and the callee's
    /// requirements transfer to it.
    pub caller: Option<Sym>,
    /// The whole call's span (`span` is where the checker stood when the
    /// call resolved — its last argument), for E114's anchor.
    pub call_span: Option<crate::ast::Span>,
}

#[derive(Debug, Clone)]
pub(crate) struct GenericCall {
    pub callee: Sym,
    pub bindings: std::collections::HashMap<Sym, Ty>,
    pub site: InterpLoc,
    pub caller: Option<Sym>,
    pub call_span: Option<crate::ast::Span>,
}

#[derive(Debug, Clone)]
pub(crate) struct InterpReq {
    pub ty: Ty,
    /// The `${…}` segment the requirement comes from.
    pub origin: InterpLoc,
    /// The calls the requirement travelled through to reach this fn,
    /// innermost first: `wrap` calling `show(u)` inherits show's
    /// requirement via that call.
    pub via: Vec<InterpLoc>,
}

#[derive(Debug, Clone)]
pub(crate) struct InterpLoc {
    pub file: Option<String>,
    pub span: Option<crate::ast::Span>,
    /// What the location is, for the message (`` `show` ``'s segment, a
    /// call to `wrap`).
    pub label: String,
}

pub(crate) struct StringFormGap {
    /// "a Bytes value", "a `List[(Int) -> Int]` value — it holds a function value".
    pub what: String,
    pub hint: &'static str,
}

const BYTES_HINT: &str = "Interpolate what you mean: `${bytes.to_list(b)}` for the octets, \
     `${bytes.to_string_lossy(b)}` for UTF-8 text, or \
     `${int.to_string(bytes.len(b))}` for the length.";
const UNIT_HINT: &str = "A Unit carries nothing to print. Drop the segment, or interpolate the \
     value you meant — a `println` or other Unit-returning call has no text.";
const MATRIX_HINT: &str = "Interpolate what you mean: `${matrix.to_lists(m)}` for the rows, or \
     `${matrix.rows(m)}x${matrix.cols(m)}` for the shape.";
const RAWPTR_HINT: &str = "A Handle is an opaque foreign token with no stable text. Interpolate \
     what the foreign library reports about it, or a name for it.";
const FN_HINT: &str = "A function value has no text. Call it and interpolate the result \
     (`${f(x)}`), or interpolate a name for it.";
const HOLDS_HINT: &str = "Interpolate the printable parts instead — map the function values \
     away first (`list.map(fs, (f) => f(0))`), or pick the fields that are data.";

fn is_rigid_generic(t: &Ty) -> bool {
    matches!(t, Ty::TypeVar(n) if !n.as_str().starts_with('?'))
}

fn mentions_rigid_generic(ty: &Ty) -> bool {
    ty.any_child_recursive(&is_rigid_generic)
}

fn mentions_unresolved(ty: &Ty) -> bool {
    ty.any_child_recursive(&|t| matches!(t, Ty::Unknown) || matches!(t, Ty::TypeVar(n) if n.as_str().starts_with('?')))
}

impl Checker {
    pub(crate) fn fn_decl_key(&self, name: &str) -> Sym {
        match &self.current_module_prefix {
            Some(p) => sym(&format!("{p}.{name}")),
            None => sym(name),
        }
    }

    pub(crate) fn generic_call_key(&self, name: &str, qualified_via_direct: Option<&str>) -> Option<Sym> {
        let key = if let Some(q) = qualified_via_direct {
            q.to_string()
        } else if let Some((module, func)) = name.split_once('.') {
            match self.env.import_table.resolve(module) {
                Some(canonical) => format!("{}.{}", canonical.as_str(), func),
                None => name.to_string(),
            }
        } else if let Some(p) = &self.current_module_prefix {
            let own = format!("{p}.{name}");
            if self.env.functions.contains_key(&sym(&own)) { own } else { name.to_string() }
        } else {
            name.to_string()
        };
        if let Some((module, _)) = key.rsplit_once('.') {
            let table = &self.env.import_table;
            let user_import = table.aliases.contains_key(&sym(module)) && !table.stdlib.contains(&sym(module));
            if crate::stdlib::is_stdlib_module(module) && !user_import {
                return None;
            }
        }
        Some(sym(&key))
    }

    pub(crate) fn string_form_gap(&self, ty: &Ty) -> Option<StringFormGap> {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        let gap = |what: String, hint: &'static str| Some(StringFormGap { what, hint });
        match ty {
            Ty::Bytes => gap("a Bytes value".into(), BYTES_HINT),
            Ty::Unit => gap("a Unit value".into(), UNIT_HINT),
            Ty::Matrix | Ty::Applied(TC::Matrix, _) => gap("a Matrix value".into(), MATRIX_HINT),
            Ty::RawPtr => gap("a Handle".into(), RAWPTR_HINT),
            Ty::Fn { .. } => gap("a function value".into(), FN_HINT),
            Ty::Named(name, _) => {
                if self.declares_repr(*name) {
                    return None;
                }
                if let Some(target) = self.newtype_target(*name)
                    && let Some(g) = self.string_form_gap(&target)
                {
                    return gap(
                        format!("`{}` wraps {} — {}", name.as_str(), target.display(), g.what),
                        g.hint,
                    );
                }
                let leaf = self.unprintable_leaf_in(ty, &mut Vec::new())?;
                gap(format!("a `{}` value — it holds {leaf}", ty.display()), HOLDS_HINT)
            }
            _ => {
                let leaf = self.unprintable_leaf_in(ty, &mut Vec::new())?;
                gap(format!("a `{}` value — it holds {leaf}", ty.display()), HOLDS_HINT)
            }
        }
    }

    fn declares_repr(&self, name: Sym) -> bool {
        crate::canonicalize::registration::declared_convention_key(&self.env, name.as_str(), "repr").is_some()
    }

    fn newtype_target(&self, name: Sym) -> Option<Ty> {
        if let Some(t) = self.env.opaque_alias_targets.get(&name) {
            return Some(t.clone());
        }
        match self.env.types.get(&name)? {
            Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. } => None,
            Ty::Named(inner, _) if *inner == name => None,
            t => Some(t.clone()),
        }
    }

    fn unprintable_leaf_in(&self, ty: &Ty, visiting: &mut Vec<Sym>) -> Option<String> {
        match ty {
            Ty::Fn { .. } => Some("a function value".to_string()),
            Ty::RawPtr => Some("a Handle".to_string()),
            Ty::Applied(_, args) | Ty::Tuple(args) | Ty::Union(args) => {
                args.iter().find_map(|a| self.unprintable_leaf_in(a, visiting))
            }
            Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().find_map(|(n, t)| {
                self.unprintable_leaf_in(t, visiting).map(|l| format!("{l} (field `{n}`)"))
            }),
            Ty::Variant { cases, .. } => cases.iter().find_map(|c| {
                let payload: Vec<&Ty> = match &c.payload {
                    crate::types::VariantPayload::Unit => Vec::new(),
                    crate::types::VariantPayload::Tuple(ts) => ts.iter().collect(),
                    crate::types::VariantPayload::Record(fs) => fs.iter().map(|(_, t)| t).collect(),
                };
                payload.iter().find_map(|t| self.unprintable_leaf_in(t, visiting))
                    .map(|l| format!("{l} (case `{}`)", c.name))
            }),
            Ty::Named(name, args) => {
                if self.declares_repr(*name) {
                    return None;
                }
                if let Some(l) = args.iter().find_map(|a| self.unprintable_leaf_in(a, visiting)) {
                    return Some(l);
                }
                if visiting.contains(name) {
                    return None;
                }
                let def = self.env.types.get(name).cloned()?;
                visiting.push(*name);
                let found = self.unprintable_leaf_in(&def, visiting).map(|l| format!("{l} of `{name}`"));
                visiting.pop();
                found
            }
            _ => None,
        }
    }

    fn validate_result_interpolations(&mut self) {
        let sites = std::mem::take(&mut self.deferred_result_interp_checks);
        for site in sites {
            let resolved = resolve_ty(&site.ty, &self.uf);
            if mentions_rigid_generic(&resolved) {
                if let Some((fn_key, _)) = site.in_fn.as_ref().filter(|(_, gs)| !gs.is_empty()) {
                    let origin = InterpLoc {
                        file: self.source_file.clone(),
                        span: site.span,
                        label: format!("`{}`", fn_key.as_str()),
                    };
                    self.interp_reqs.entry(*fn_key).or_default().push(InterpReq { ty: resolved, origin, via: Vec::new() });
                }
                continue;
            }
            if mentions_unresolved(&resolved) {
                continue;
            }
            if let Some(gap) = self.string_form_gap(&resolved) {
                let mut diag = err(
                    format!("{} has no defined string form — it cannot be interpolated", gap.what),
                    gap.hint.to_string(),
                    "string interpolation".to_string(),
                ).with_code("E089");
                if let Some(s) = site.span {
                    diag.file = self.source_file.clone();
                    diag.line = Some(s.line);
                    diag.col = Some(s.col);
                }
                self.diagnostics.push(diag);
                continue;
            }
            if site.auto_unwrap_call || !resolved.is_result() {
                continue;
            }
            let mut diag = Diagnostic::warning(
                format!("interpolating a {} prints its debug form (ok(…)/err(…))", resolved.display()),
                "If you meant the payload, unwrap first: `?? fallback` supplies a default, \
                 `match` handles ok/err, `!` propagates in an effect fn body. Interpolate \
                 the Result itself only for debug output",
                "string interpolation",
            );
            if let Some(s) = site.span {
                diag.file = self.source_file.clone();
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
    }

    fn validate_interp_instantiations(&mut self) {
        let file = self.source_file.clone();
        for call in std::mem::take(&mut self.deferred_generic_calls) {
            let bindings = call.bindings.iter()
                .map(|(g, t)| (*g, resolve_ty(t, &self.uf)))
                .collect();
            self.generic_calls.push(GenericCall {
                callee: call.callee,
                bindings,
                site: InterpLoc { file: file.clone(), span: call.span, label: format!("`{}`", call.callee.as_str()) },
                caller: call.caller,
                call_span: call.call_span,
            });
        }
        self.propagate_interp_reqs();

        let mut found: Vec<(GenericCall, InterpReq, Ty, StringFormGap)> = Vec::new();
        for call in &self.generic_calls {
            let Some(reqs) = self.interp_reqs.get(&call.callee) else { continue };
            for req in reqs {
                let t = crate::types::substitute(&req.ty, &call.bindings);
                if mentions_rigid_generic(&t) || mentions_unresolved(&t) {
                    continue;
                }
                if let Some(gap) = self.string_form_gap(&t) {
                    found.push((call.clone(), req.clone(), t, gap));
                }
            }
        }
        for (call, req, concrete, gap) in found {
            self.report_interp_instantiation(&call, &req, &concrete, &gap);
        }
    }

    fn propagate_interp_reqs(&mut self) {
        propagate_reqs(&self.generic_calls, &mut self.interp_reqs);
    }

    fn report_interp_instantiation(&mut self, call: &GenericCall, req: &InterpReq, concrete: &Ty, gap: &StringFormGap) {
        let key = (
            call.site.file.clone().unwrap_or_default(),
            call.site.span.map_or(0, |s| s.line),
            call.site.span.map_or(0, |s| s.col),
            req.origin.file.clone().unwrap_or_default(),
            req.origin.span.map_or(0, |s| s.line),
            req.origin.span.map_or(0, |s| s.col),
        );
        if !self.interp_reported.insert(key) {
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
                "{} interpolates a value of type `{}` at {}; the call to {} at {}{} makes it `{}` — {} has no defined string form — it cannot be interpolated",
                req.origin.label,
                req.ty.display(),
                loc_text(&req.origin),
                call.site.label,
                loc_text(&call.site),
                via_text,
                concrete.display(),
                gap.what,
            ),
            gap.hint.to_string(),
            format!("call to {}", call.site.label),
        ).with_code("E089");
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
                diag = diag.with_secondary(s.line, Some(s.col), if other.span == req.origin.span { "the segment" } else { "the call" });
            }
        }
        self.diagnostics.push(diag);
    }
}
