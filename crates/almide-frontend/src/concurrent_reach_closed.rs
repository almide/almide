use super::{Analyzer, Mode, Scope, SlotKind};
use almide_base::intern::Sym;
use almide_lang::ast::{Expr, Span};

/// One local an `http.serve` app reads.
#[derive(Clone, Debug)]
pub struct ClosureFinding {
    /// The surface whose `@instance_closed` slot it is (`http.serve`).
    pub surface: String,
    /// The user fn the app was passed to when the slot was inferred through
    /// a wrapper (`serve_on(8080, app)`).
    pub wrapper: Option<String>,
    /// The local the app reads.
    pub name: Sym,
    /// The top-level fn whose local it is (None in a `test` block or a
    /// top-level `let`).
    pub owner: Option<Sym>,
    /// The first read of `name` in the app.
    pub span: Option<Span>,
}

impl<'a> Analyzer<'a> {
    pub(super) fn check_served_app(&mut self, app: &'a Expr, kind: &SlotKind, wrapper: Option<&str>, scope: &mut Scope<'a>) {
        let SlotKind::Handler { surface, closed: true } = kind else { return };
        let saved = std::mem::take(&mut self.closure_hits);
        self.walk(app, scope, Mode::Closed { base: scope.len() });
        let hits = std::mem::replace(&mut self.closure_hits, saved);
        for (name, span) in hits {
            self.closure_findings.push(ClosureFinding {
                surface: surface.clone(),
                wrapper: wrapper.map(str::to_string),
                name,
                owner: self.current_fn,
                span,
            });
        }
    }

    pub(super) fn closed_ref(&mut self, name: Sym, span: Option<Span>, scope: &Scope<'a>, base: usize) {
        let Some(pos) = scope.iter().rposition(|(n, _)| *n == name) else { return };
        if pos < base && !self.closure_hits.iter().any(|(n, _)| *n == name) {
            self.closure_hits.push((name, span));
        }
    }
}
