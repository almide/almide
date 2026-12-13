#[derive(Debug, Clone)]
pub(crate) struct TypeParamSite {
    /// The callee as written at the call (`tag`, `util.tag`).
    pub callee: String,
    /// The callee's type parameters in declaration order, each with the type
    /// it was instantiated to at this call (inference vars intact).
    pub generics: Vec<(Sym, Ty)>,
    /// The argument types at the call (inference vars intact).
    pub args: Vec<Ty>,
    pub span: Option<ast::Span>,
}

impl Checker {
    pub(crate) fn defer_type_param_check(
        &mut self, name: &str, generics: &[Sym], bindings: &HashMap<Sym, Ty>, args: &[Ty],
    ) {
        if generics.is_empty() {
            return;
        }
        let generics = generics.iter()
            .map(|g| (*g, bindings.get(g).cloned().unwrap_or(Ty::Unknown)))
            .collect();
        let span = self.call_span_hint.or(self.current_span);
        self.deferred_type_param_checks.push(TypeParamSite {
            callee: name.to_string(), generics, args: args.to_vec(), span,
        });
    }

    fn validate_type_param_inference(&mut self) {
        let checks = std::mem::take(&mut self.deferred_type_param_checks);
        let mut reported: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
        for site in checks {
            let resolved: Vec<(Sym, Ty)> = site.generics.iter()
                .map(|(g, t)| (*g, resolve_ty(t, &self.uf)))
                .collect();
            let args: Vec<Ty> = site.args.iter().map(|t| resolve_ty(t, &self.uf)).collect();
            let stuck: Vec<Sym> = resolved.iter()
                .filter(|(_, t)| Self::undetermined_by_args(t, &args))
                .map(|(g, _)| *g)
                .collect();
            if stuck.is_empty() || self.error_reported_within(site.span) {
                continue;
            }
            let key = site.span.map(|s| (s.line, s.col)).unwrap_or((0, 0));
            if !reported.insert(key) {
                continue;
            }
            self.emit_uninferable_type_param(&site, &resolved, &stuck);
        }
    }

    fn undetermined_by_args(t: &Ty, args: &[Ty]) -> bool {
        let Ty::TypeVar(n) = t else { return false };
        if !n.as_str().starts_with('?') {
            return false;
        }
        let holds = |u: &Ty| u == t || matches!(u, Ty::Unknown);
        !args.iter().any(|a| holds(a) || a.any_child_recursive(&holds))
    }

    fn error_reported_within(&self, span: Option<ast::Span>) -> bool {
        let Some(s) = span else { return false };
        let end = s.end_col.max(s.col + 1);
        self.diagnostics.iter().any(|d| {
            matches!(d.level, almide_base::diagnostic::Level::Error)
                && d.line == Some(s.line)
                && d.col.is_some_and(|c| c >= s.col && c < end)
        })
    }

    fn call_with_type_args(&self, site: &TypeParamSite, type_args: &str) -> Option<(ast::Span, String)> {
        let s = site.span.filter(|s| s.end_col > s.col)?;
        let text = self.source_slice(s)?;
        let rest = text.strip_prefix(site.callee.as_str())?;
        rest.starts_with('(').then(|| (s, format!("{}[{}]{}", site.callee, type_args, rest)))
    }

    fn emit_uninferable_type_param(&mut self, site: &TypeParamSite, resolved: &[(Sym, Ty)], stuck: &[Sym]) {
        let names = stuck.iter().map(|g| format!("`{}`", g.as_str())).collect::<Vec<_>>().join(", ");
        let noun = if stuck.len() == 1 { "the type parameter" } else { "the type parameters" };
        let example_args = resolved.iter()
            .map(|(_, t)| fill_example_ty(t).display())
            .collect::<Vec<_>>()
            .join(", ");
        let example = format!("{}[{}](...)", site.callee, example_args);
        let hint = format!(
            "Nothing at this call determines {names}: no argument's type mentions it and \
             the call's result does not pin it. Name it at the call, e.g. `{example}`, or \
             drop it from `{callee}`'s declaration if the signature never uses it. An \
             undetermined type parameter is never silently defaulted (Almide follows \
             Rust/Swift; cf. Rust E0282).",
            callee = site.callee,
        );
        let mut diag = err(
            format!("cannot infer type of {} {} declared on the function `{}`", noun, names, site.callee),
            hint,
            format!("call to {}()", site.callee),
        ).with_code("E025");
        diag = match self.call_with_type_args(site, &example_args) {
            Some((s, fixed)) => diag.with_suggested_fix(s.line, s.col, s.end_col, fixed),
            None => diag.with_try(example),
        };
        if let Some(s) = site.span {
            diag.file = self.source_file.clone();
            diag.line = Some(s.line);
            diag.col = Some(s.col);
            if s.end_col > s.col { diag.end_col = Some(s.end_col); }
        }
        self.diagnostics.push(diag);
    }
}
