use crate::ast::{self, ExprKind};
use crate::types::Ty;
use super::Checker;
use super::types::resolve_ty;

pub(super) const GENERIC_HINT: &str = "Mark the calling function as `effect fn`";

#[derive(Clone)]
struct Pending {
    diag: usize,
    at: ast::Span,
    callee: String,
}

#[derive(Clone)]
struct Site {
    diag: usize,
    span: ast::Span,
    ty: Ty,
    file: Option<String>,
}

#[derive(Clone, Default)]
pub(crate) struct IsolationCascade {
    inferring: Option<ast::Span>,
    consumed: Option<ast::Span>,
    pending: Option<Pending>,
    sites: Vec<Site>,
}

pub(crate) struct IsolationFrame {
    inferring: Option<ast::Span>,
    consumed: Option<ast::Span>,
}

fn consumed_operand(kind: &ExprKind) -> Option<&ast::Expr> {
    let mut operand = match kind {
        ExprKind::Unwrap { expr } | ExprKind::Try { expr } | ExprKind::ToOption { expr } => expr,
        ExprKind::UnwrapOr { expr, .. } => expr,
        ExprKind::Match { subject, .. } => subject,
        _ => return None,
    };
    while let ExprKind::Paren { expr } = &operand.kind {
        operand = expr;
    }
    Some(operand)
}

fn within(inner: ast::Span, outer: ast::Span) -> bool {
    inner.line == outer.line && inner.col >= outer.col && inner.col < outer.end_col.max(outer.col + 1)
}

impl Checker {
    pub(crate) fn enter_isolation_frame(&mut self, expr: &ast::Expr) -> IsolationFrame {
        let state = &mut self.isolation_cascade;
        let consumed = match consumed_operand(&expr.kind) {
            Some(operand) => std::mem::replace(&mut state.consumed, operand.span),
            None => state.consumed,
        };
        IsolationFrame { inferring: std::mem::replace(&mut state.inferring, expr.span), consumed }
    }

    pub(crate) fn inferring_span(&self) -> Option<ast::Span> {
        self.isolation_cascade.inferring
    }

    pub(crate) fn defer_isolation_hint(&mut self, diag: usize, callee: &str) {
        let state = &mut self.isolation_cascade;
        state.pending = state.inferring.map(|at| Pending { diag, at, callee: callee.to_string() });
    }

    pub(crate) fn leave_isolation_frame(&mut self, expr: &ast::Expr, ity: &Ty, frame: IsolationFrame) {
        let state = &mut self.isolation_cascade;
        state.inferring = frame.inferring;
        let consumed = std::mem::replace(&mut state.consumed, frame.consumed);
        let ExprKind::Call { args, .. } = &expr.kind else { return };
        let Some(span) = expr.span else { return };
        if state.pending.as_ref().is_none_or(|p| p.at != span) {
            return;
        }
        let Some(p) = state.pending.take() else { return };
        let ty = resolve_ty(ity, &self.uf);
        if !ty.is_result() || consumed == Some(span) {
            return;
        }
        let Some(diag) = self.diagnostics.get_mut(p.diag) else { return };
        if diag.hint == GENERIC_HINT {
            let parens = if args.is_empty() { "()" } else { "(..)" };
            diag.hint = format!(
                "{GENERIC_HINT}, and propagate the call's error with `!`: `{}{parens}!` \
                 (the call's type is `{}`)",
                p.callee, ty.display()
            );
        }
        let file = self.source_file.clone();
        self.isolation_cascade.sites.push(Site { diag: p.diag, span, ty, file });
    }

    pub(super) fn is_isolation_cascade(&self, at: Option<ast::Span>, exp: &Ty, act: &Ty) -> bool {
        let Some(at) = at else { return false };
        if act.result_ok_ty().as_ref() != Some(exp) {
            return false;
        }
        self.isolation_cascade.sites.iter().any(|site| {
            within(at, site.span)
                && site.file == self.source_file
                && self.with_slot_defaults(&resolve_ty(&site.ty, &self.uf)) == *act
                && self.diagnostics.get(site.diag).is_some_and(|d| d.code == Some("E006"))
        })
    }
}
