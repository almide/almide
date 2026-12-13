use std::collections::HashSet;
use crate::ast::{self, ExprKind};
use crate::types::Ty;
use super::Checker;
use super::types::resolve_ty;

#[derive(Clone, Default)]
pub(crate) struct EffectOptionCalls(HashSet<(usize, usize)>);

impl Checker {
    pub(crate) fn note_effect_option_call(&mut self) {
        if let Some(s) = self.inferring_span() {
            self.effect_option_calls.0.insert((s.line, s.col));
        }
    }

    pub(super) fn report_qq_missing_bang(&mut self, inner: &ast::Expr, fallback: &ast::Expr, resolved: &Ty, ft: &Ty) -> Option<Ty> {
        let mut call = inner;
        while let ExprKind::Paren { expr } = &call.kind {
            call = expr;
        }
        let span = call.span?;
        let ExprKind::Call { callee, .. } = &call.kind else { return None };
        if !self.effect_option_calls.0.contains(&(span.line, span.col)) {
            return None;
        }
        let option = resolved.result_ok_ty()?;
        let payload = option.option_inner()?;
        let ft = resolve_ty(ft, &self.uf);
        if matches!(ft, Ty::Unknown | Ty::Never | Ty::TypeVar(_)) || ft.compatible(&option) || !payload.compatible(&ft) {
            return None;
        }
        let callee = callee.span.and_then(|s| self.source_slice(s)).unwrap_or_else(|| "the callee".to_string());
        let call_text = self.source_slice(span)
            .filter(|t| t.starts_with(callee.as_str()) && t.ends_with(')') && Self::fix_anchor_ends_expression(t));
        let fallback_text = fallback.span.and_then(|s| self.source_slice(s))
            .filter(|t| Self::fix_anchor_ends_expression(t) || (t.len() > 1 && t.starts_with('"') && t.ends_with('"')))
            .unwrap_or_else(|| "fallback".to_string());
        let call_shown = call_text.clone().unwrap_or_else(|| format!("{callee}(..)"));
        let hint = format!(
            "`{callee}` is an effect fn (its call is `{}`): propagate its error with `!` before `??` — `{call_shown}! ?? {fallback_text}`",
            resolved.display()
        );
        let mut diag = super::err(
            format!("type mismatch in ?? fallback: expected {} but got {}", option.display(), ft.display()),
            hint,
            "?? fallback",
        ).with_code("E001");
        if call_text.is_some() && self.env.auto_unwrap && self.env.lambda_depth == 0 {
            diag = diag.with_machine_fix(span.line, span.end_col, span.end_col, "!");
        }
        let saved = self.current_span;
        self.current_span = fallback.span.or(saved);
        self.emit(diag);
        self.current_span = saved;
        Some(payload)
    }
}
