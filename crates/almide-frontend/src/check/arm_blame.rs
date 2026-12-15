use almide_lang::ast::{self, ExprKind};
use crate::types::{Ty, TypeConstructorId};
use super::Checker;
use super::types::{resolve_ty, Constraint, FixHint, TailExpect, UnionFind};

impl TailExpect {
    fn accepts(&self, t: &Ty, uf: &UnionFind) -> bool {
        let want = resolve_ty(&self.ty, uf);
        let got = resolve_ty(t, uf);
        if want.compatible(&got) {
            return true;
        }
        if !self.effect_body {
            return false;
        }
        match (&want, &got) {
            (Ty::Applied(TypeConstructorId::Result, w), g) if w.len() == 2 => {
                !g.is_result() && w[0].compatible(g)
            }
            (w, Ty::Applied(TypeConstructorId::Result, g)) if g.len() == 2 => w.compatible(&g[0]),
            _ => false,
        }
    }
}

pub(super) fn value_leaf_span(e: &ast::Expr) -> Option<ast::Span> {
    match &e.kind {
        ExprKind::Block { expr: Some(tail), .. } => value_leaf_span(tail).or(e.span),
        _ => e.span,
    }
}

pub(super) fn tail_report_span(e: &ast::Expr) -> Option<ast::Span> {
    match &e.kind {
        ExprKind::Block { expr: Some(tail), .. } => tail_report_span(tail),
        ExprKind::Block { expr: None, .. } => None,
        ExprKind::Match { arms, .. } => arms
            .iter()
            .map(|a| &a.body)
            .find(|b| !matches!(b.kind, ExprKind::Err { .. }))
            .map_or(e.span, |b| tail_report_span(b).or(b.span)),
        ExprKind::If { then, .. } => tail_report_span(then).or(then.span),
        _ => e.span,
    }
}

impl Checker {
    pub(super) fn pick_join_anchor(&self, expect: Option<&TailExpect>, types: &[Ty]) -> (usize, Option<Ty>) {
        let Some(expect) = expect else { return (0, None) };
        let Some(first) = types.first() else { return (0, None) };
        let declared = Some(resolve_ty(&expect.ty, &self.uf));
        if expect.accepts(first, &self.uf) {
            return (0, declared);
        }
        match types.iter().skip(1).position(|t| expect.accepts(t, &self.uf)) {
            Some(i) => (i + 1, declared),
            None => (0, None),
        }
    }

    pub(super) fn expect_takes_result(&self, expect: Option<&TailExpect>) -> bool {
        expect.is_some_and(|e| resolve_ty(&e.ty, &self.uf).is_result())
    }

    pub(super) fn lift_mixed_tail_peers(&self, expect: Option<&TailExpect>, tys: &[Ty]) -> Option<Vec<Ty>> {
        let expect = expect.filter(|e| e.effect_body)?;
        let Ty::Applied(TypeConstructorId::Result, want) = resolve_ty(&expect.ty, &self.uf) else { return None };
        if want.len() != 2 {
            return None;
        }
        let resolved: Vec<Ty> = tys.iter().map(|t| resolve_ty(t, &self.uf)).collect();
        let liftable = |t: &Ty| {
            !t.is_result()
                && !matches!(t, Ty::Never | Ty::Unknown)
                && super::types::is_inference_var(t).is_none()
        };
        if !resolved.iter().any(Ty::is_result) || !resolved.iter().any(liftable) {
            return None;
        }
        Some(
            tys.iter()
                .zip(&resolved)
                .map(|(t, r)| if liftable(r) { Ty::result(t.clone(), want[1].clone()) } else { t.clone() })
                .collect(),
        )
    }

    pub(super) fn wrapped_unbanged_call(&self, body: &ast::Expr) -> Option<(ast::Span, String)> {
        if !self.env.can_call_effect || self.env.lambda_depth > 0 {
            return None;
        }
        let inner = match &body.kind {
            ExprKind::Block { expr: Some(tail), .. } => return self.wrapped_unbanged_call(tail),
            ExprKind::Ok { expr } | ExprKind::Some { expr } => expr,
            _ => return None,
        };
        if !matches!(inner.kind, ExprKind::Call { .. }) {
            return None;
        }
        let ty = resolve_ty(self.type_map.get(&inner.id)?, &self.uf);
        if !ty.is_result() {
            return None;
        }
        let span = inner.span?;
        let text = self.source_slice(span).filter(|t| !t.contains('\n')).unwrap_or_else(|| call_text(inner));
        Some((span, text))
    }

    pub(super) fn constrain_peer(
        &mut self,
        anchor: (&Ty, Option<ast::Span>),
        peer: (&Ty, Option<ast::Span>),
        context: &str,
        hint: Option<FixHint>,
    ) {
        self.unify_infer(anchor.0, peer.0);
        self.constraints.push(Constraint {
            expected: anchor.0.clone(),
            actual: peer.0.clone(),
            context: context.into(),
            span: peer.1.or(self.current_span),
            fix_hint: hint,
            letters: self.letters.clone(),
        });
    }

    pub(super) fn arm_blame_report(
        &self,
        c: &Constraint,
        exp: &Ty,
        act: &Ty,
    ) -> Option<(String, Option<String>, Option<ast::Span>)> {
        let Some(FixHint::ArmBlame { anchor, declared, bang, real }) = &c.fix_hint else { return None };
        let what = if c.context == "match arm" { "arm" } else { "branch" };
        let at = anchor.map(|s| format!(" at line {}", s.line)).unwrap_or_default();
        let (shown_exp, act, tail) = match declared {
            Some(d) => (
                d.clone(),
                self.with_slot_defaults(&resolve_ty(real, &self.uf)),
                format!(" — {} is the declared return type, and the {what}{at} produces it", d.display()),
            ),
            None => (
                exp.clone(),
                act.clone(),
                format!(" — the {}{at} fixed the type to {}", if what == "arm" { "first arm" } else { "`then` branch" }, exp.display()),
            ),
        };
        let headline = format!(
            "type mismatch in {}: expected {} but got {}{}",
            c.context, shown_exp.display(), act.display(), tail
        );
        let bang = bang.as_ref().filter(|_| nests_expected(&shown_exp, &act));
        let hint = bang.map(|(_, call)| {
            format!(
                "add `!` to `{call}`: without it the call's own Result is wrapped a second time. \
                 Propagation is explicit (ADR-0008) — `{call}!` unwraps the value and returns the error"
            )
        });
        Some((headline, hint, bang.map(|(s, _)| *s)))
    }
}

fn call_text(call: &ast::Expr) -> String {
    fn callee(e: &ast::Expr) -> Option<String> {
        match &e.kind {
            ExprKind::Ident { name } => Some(name.to_string()),
            ExprKind::Member { object, field } => Some(format!("{}.{}", callee(object)?, field)),
            _ => None,
        }
    }
    let ExprKind::Call { callee: f, args, .. } = &call.kind else { return "the call".into() };
    let name = callee(f).unwrap_or_else(|| "f".into());
    if args.is_empty() { format!("{name}()") } else { format!("{name}(..)") }
}

fn nests_expected(exp: &Ty, act: &Ty) -> bool {
    match (exp, act) {
        (Ty::Applied(e, ea), Ty::Applied(a, aa)) if e == a && !ea.is_empty() && !aa.is_empty() => {
            aa[0].is_result() && !ea[0].is_result() || nests_expected(&ea[0], &aa[0])
        }
        _ => false,
    }
}
