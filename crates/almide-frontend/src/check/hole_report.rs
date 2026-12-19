use almide_base::diagnostic::Diagnostic;
use almide_base::intern::Sym;

use super::types::resolve_ty;
use super::Checker;
use crate::ast;
use crate::types::Ty;

const MAX_LOCALS: usize = 8;

#[derive(Debug, Clone)]
pub(crate) struct HoleSite {
    ty: Ty,
    span: Option<ast::Span>,
    todo: Option<String>,
    locals: Vec<(Sym, Ty)>,
}

fn user_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with("__")
        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn undecided(ty: &Ty) -> bool {
    matches!(ty, Ty::Unknown) || matches!(ty, Ty::TypeVar(n) if n.as_str().starts_with('?'))
}

impl Checker {
    pub(crate) fn record_hole(&mut self, kind: &ast::ExprKind, ty: &Ty, span: Option<ast::Span>) {
        if self.in_bundled_module || self.declared_stub_body {
            return;
        }
        let todo = match kind {
            ast::ExprKind::Todo { message } => Some(message.clone()),
            _ => None,
        };
        let mut seen = std::collections::HashSet::new();
        let mut locals = Vec::new();
        for scope in self.env.scopes.iter().rev() {
            let mut names: Vec<_> = scope.iter()
                .filter(|(n, _)| user_name(n.as_str()) && !seen.contains(*n))
                .map(|(n, t)| (*n, t.clone()))
                .collect();
            names.sort_by(|a, b| a.0.as_str().cmp(b.0.as_str()));
            for (n, _) in &names { seen.insert(*n); }
            locals.extend(names);
        }
        self.deferred_holes.push(HoleSite { ty: ty.clone(), span, todo, locals });
    }

    pub(crate) fn report_holes(&mut self) {
        let sites = std::mem::take(&mut self.deferred_holes);
        let mut reported = std::collections::HashSet::new();
        for site in sites {
            let key = site.span.map(|s| (s.line, s.col));
            if !reported.insert(key) { continue; }
            let diag = self.hole_diagnostic(&site);
            self.diagnostics.push(diag);
        }
    }

    fn hole_diagnostic(&self, site: &HoleSite) -> Diagnostic {
        let ty = resolve_ty(&site.ty, &self.uf);
        let what = match &site.todo {
            Some(msg) => format!("todo({:?})", msg),
            None => "hole `_`".to_string(),
        };
        let wanted = if undecided(&ty) {
            "a value of any type (nothing around it fixes one)".to_string()
        } else {
            format!("a value of type {}", ty.display())
        };
        let locals: Vec<(Sym, Ty)> = site.locals.iter()
            .map(|(n, t)| (*n, resolve_ty(t, &self.uf)))
            .collect();
        let fits: Vec<String> = if undecided(&ty) {
            Vec::new()
        } else {
            locals.iter().filter(|(_, t)| *t == ty).map(|(n, _)| n.to_string()).collect()
        };
        let listed: Vec<String> = locals.iter().take(MAX_LOCALS)
            .map(|(n, t)| if undecided(t) { n.to_string() } else { format!("{}: {}", n, t.display()) })
            .collect();
        let mut hint = String::from("Write the expression this stands for; the program builds, but reaching this point aborts.");
        if !fits.is_empty() {
            hint.push_str(&format!(" Of that type in scope: {}.", fits.join(", ")));
        }
        if !listed.is_empty() {
            let more = locals.len().saturating_sub(MAX_LOCALS);
            hint.push_str(&format!(" In scope: {}", listed.join(", ")));
            if more > 0 { hint.push_str(&format!(" and {} more", more)); }
            hint.push('.');
        }
        let mut diag = Diagnostic::warning(
            format!("unfinished: {} stands for {}", what, wanted),
            hint,
            what,
        ).with_code("E142");
        if let Some(s) = site.span {
            diag.file = self.source_file.clone();
            diag.line = Some(s.line);
            diag.col = Some(s.col);
            if s.end_col > s.col { diag.end_col = Some(s.end_col); }
        }
        diag
    }
}
