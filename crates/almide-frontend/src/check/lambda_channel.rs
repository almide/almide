use super::{Checker, err};
use super::types::resolve_ty;
use crate::ast::Span;
use crate::types::{Ty, TypeConstructorId, VariantPayload};
use almide_base::intern::Sym;

#[derive(Clone, Debug)]
pub(crate) enum OperandErr {
    Declared(Ty),
    ImplicitString(&'static str),
    Returned(Ty),
    Deferred(Ty),
}

#[derive(Clone, Debug)]
pub(crate) struct Operand {
    pub err: OperandErr,
    pub span: Option<Span>,
    /// `span` is the operand's own span (not the enclosing statement's), so
    /// a fix-it may rewrite it.
    pub exact: bool,
}

#[derive(Clone, Debug)]
pub(crate) struct Channel {
    pub eps: Ty,
    pub operands: Vec<Operand>,
    pub owner: Option<Sym>,
    /// Where a typed ε came from, when the checker saw it cheaply: the typed
    /// slot the lambda was passed to, or the enclosing fn's `)!` (D3-1).
    pub source: Option<String>,
    /// The value each `guard` / `guard let` else returns from the lambda, and
    /// where it stands: held to the lambda's result when it closes (#5223).
    pub elses: Vec<(Ty, Option<Span>)>,
}

#[derive(Default, Debug, Clone)]
pub(crate) struct LambdaChannels {
    open: Vec<Channel>,
    defaults: Vec<(Ty, Ty)>,
    closed: Vec<Channel>,
    pending_source: Option<String>,
}

enum Now {
    Err { ty: Ty, returned: bool },
    Implicit(&'static str),
    Open,
}

impl Checker {
    pub(super) fn open_lambda_channel(&mut self, eps: Ty) {
        let owner = self.current_fn.as_ref().map(|f| f.0);
        let source = self.lambda_channels.pending_source.take();
        self.lambda_channels.open.push(Channel { eps, operands: Vec::new(), owner, source, elses: Vec::new() });
    }

    pub(super) fn swap_pending_lambda_source(&mut self, slot: Option<String>) -> Option<String> {
        std::mem::replace(&mut self.lambda_channels.pending_source, slot)
    }

    pub(super) fn record_lambda_operand(&mut self, err: OperandErr, span: Option<Span>) {
        let exact = span.is_some();
        let span = span.or(self.current_span);
        if let Some(ch) = self.lambda_channels.open.last_mut() {
            ch.operands.push(Operand { err, span, exact });
        }
    }

    pub(super) fn note_fn_bang_channel_source(&mut self, operand: &Ty) {
        let Some(fn_err) = self.bang_channel_err_ty() else { return };
        if matches!(fn_err, Ty::String | Ty::Unknown) || super::types::is_inference_var(&fn_err).is_some() {
            return;
        }
        let Ty::Applied(TypeConstructorId::Result, args) = resolve_ty(operand, &self.uf) else { return };
        let Some(e) = args.get(1).map(|e| resolve_ty(e, &self.uf)) else { return };
        if super::types::is_inference_var(&e).is_none() {
            return;
        }
        for ch in &mut self.lambda_channels.closed {
            if ch.source.is_none() && resolve_ty(&ch.eps, &self.uf) == e {
                ch.source = Some("the enclosing fn's error type, which the call's `!` propagates into".to_string());
            }
        }
    }

    pub(super) fn record_lambda_else(&mut self, ty: Ty) {
        let span = self.current_span;
        if let Some(ch) = self.lambda_channels.open.last_mut() {
            ch.elses.push((ty, span));
        }
    }

    pub(super) fn check_lambda_elses(&mut self, ret: &Ty, fallible_ok: Option<&Ty>) {
        let Some(elses) = self.lambda_channels.open.last_mut().map(|ch| std::mem::take(&mut ch.elses)) else { return };
        let saved = self.current_span;
        for (ty, span) in elses {
            let (ret, fallible_ok) = (resolve_ty(ret, &self.uf), fallible_ok.map(|ok| resolve_ty(ok, &self.uf)));
            let now = resolve_ty(&ty, &self.uf);
            if now == Ty::Never {
                continue;
            }
            self.current_span = span;
            match (fallible_ok, &now) {
                (Some(ok), Ty::Applied(TypeConstructorId::Result, args)) => {
                    if let Some(else_ok) = args.first() {
                        self.constrain(ok, else_ok.clone(), "guard else");
                    }
                }
                (Some(ok), _) => self.constrain(ok, now, "guard else"),
                (None, _) => self.constrain(ret, now, "guard else"),
            }
        }
        self.current_span = saved;
    }

    pub(super) fn close_lambda_channel(&mut self, fallible: bool) {
        let Some(ch) = self.lambda_channels.open.pop() else { return };
        if !fallible {
            return;
        }
        let mut unresolved = false;
        let mut errs: Vec<Ty> = Vec::new();
        for op in &ch.operands {
            match self.operand_now(&op.err) {
                Now::Err { ty, .. } if matches!(ty, Ty::Unknown) => unresolved = true,
                Now::Err { ty, .. } if super::types::is_inference_var(&ty).is_some() => {
                    unresolved = true;
                    self.unify_infer(&ty, &ch.eps);
                }
                Now::Err { ty, .. } => errs.push(ty),
                Now::Implicit(_) => errs.push(Ty::String),
                Now::Open => unresolved = true,
            }
        }
        let join = match errs.split_first() {
            Some((first, rest)) if !unresolved && rest.iter().all(|e| e == first) => first.clone(),
            _ => Ty::String,
        };
        if super::types::is_inference_var(&resolve_ty(&ch.eps, &self.uf)).is_some() {
            self.lambda_channels.defaults.push((ch.eps.clone(), join));
        }
        self.record_decided_erasures(&ch);
        self.lambda_channels.closed.push(ch);
    }

    fn operand_now(&self, err: &OperandErr) -> Now {
        match err {
            OperandErr::Declared(e) => Now::Err { ty: resolve_ty(e, &self.uf), returned: false },
            OperandErr::Returned(e) => Now::Err { ty: resolve_ty(e, &self.uf), returned: true },
            OperandErr::ImplicitString(what) => Now::Implicit(what),
            OperandErr::Deferred(op) => match resolve_ty(op, &self.uf) {
                Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
                    Now::Err { ty: resolve_ty(&args[1], &self.uf), returned: false }
                }
                Ty::Applied(TypeConstructorId::Option, _) => Now::Implicit("an `Option`'s `none`"),
                _ => Now::Open,
            },
        }
    }

    fn record_decided_erasures(&mut self, ch: &Channel) {
        if resolve_ty(&ch.eps, &self.uf) != Ty::String {
            return;
        }
        for op in &ch.operands {
            if let OperandErr::Declared(e) | OperandErr::Returned(e) = &op.err {
                let e = resolve_ty(e, &self.uf);
                if !matches!(e, Ty::String | Ty::Unknown) && super::types::is_inference_var(&e).is_none() {
                    self.lambda_err_erasures.push((e, op.span, ch.owner));
                }
            }
        }
    }

    pub(super) fn lambda_channel_defaults(&self) -> &[(Ty, Ty)] {
        &self.lambda_channels.defaults
    }

    pub(super) fn apply_lambda_channel_defaults(&mut self) {
        for (eps, join) in std::mem::take(&mut self.lambda_channels.defaults) {
            if super::types::is_inference_var(&resolve_ty(&eps, &self.uf)).is_some() {
                self.unify_infer(&eps, &join);
            }
        }
    }

    pub(super) fn judge_lambda_channels(&mut self) {
        for ch in std::mem::take(&mut self.lambda_channels.closed) {
            let eps = resolve_ty(&ch.eps, &self.uf);
            if matches!(eps, Ty::String | Ty::Unknown) || super::types::is_inference_var(&eps).is_some() {
                continue;
            }
            let mut agreeing: Option<Span> = None;
            let mut odd: Vec<(&Operand, Now)> = Vec::new();
            for op in &ch.operands {
                match self.operand_now(&op.err) {
                    Now::Err { ty, .. } if matches!(ty, Ty::Unknown) => {}
                    Now::Err { ty, returned } => {
                        if self.unify_infer(&eps, &ty) {
                            agreeing = agreeing.or(op.span);
                        } else {
                            odd.push((op, Now::Err { ty, returned }));
                        }
                    }
                    Now::Implicit(what) => odd.push((op, Now::Implicit(what))),
                    Now::Open => {}
                }
            }
            for (op, now) in odd {
                self.report_lambda_channel_mismatch(&eps, &ch, op, &now, agreeing);
            }
        }
    }

    pub(super) fn record_lambda_returned_err(&mut self, else_ty: &Ty, else_is_ok: bool, span: Option<Span>) {
        if self.env.lambda_depth == 0 || else_is_ok {
            return;
        }
        if let Ty::Applied(TypeConstructorId::Result, args) = resolve_ty(else_ty, &self.uf)
            && args.len() == 2
        {
            self.record_lambda_operand(OperandErr::Returned(args[1].clone()), span);
        }
    }

    fn report_lambda_channel_mismatch(&mut self, eps: &Ty, ch: &Channel, op: &Operand, now: &Now, agreeing: Option<Span>) {
        let eps_shown = eps.display();
        let (odd_ty, returned, implicit) = match now {
            Now::Err { ty, returned } => (self.with_slot_defaults(ty), *returned, None),
            Now::Implicit(what) => (Ty::String, false, Some(*what)),
            Now::Open => return,
        };
        let odd_shown = odd_ty.display();
        let source = ch.source.as_ref().map(|s| format!(" (from {s})")).unwrap_or_default();
        let at = |s: Option<Span>| s.map(|s| format!(" (line {}, col {})", s.line, s.col)).unwrap_or_default();
        let subject = format!("the callback's error type is `{eps_shown}`{source}");
        let head = if returned {
            "this error cannot leave the callback"
        } else {
            "operator '!' cannot propagate this error"
        };
        let message = match agreeing {
            Some(ok_at) => format!(
                "{head}: {subject}, but the callback's {} fail with different types — `{eps_shown}`{} and `{odd_shown}`{}",
                if returned { "`!`s and `err(..)`s" } else { "`!`s" },
                at(Some(ok_at)),
                at(op.span),
            ),
            None => {
                let what = match (implicit, returned) {
                    (Some(what), _) => what.to_string(),
                    (None, true) => "this `err(..)`".to_string(),
                    (None, false) => "this `Result`".to_string(),
                };
                format!("{head}: {subject}, but {what} fails with `{odd_shown}`")
            }
        };
        let case = self.unique_case_carrying(eps, &odd_ty);
        let case_shown = case.map(|c| c.to_string()).unwrap_or_else(|| "SomeCase".to_string());
        let op_text = op.span.filter(|_| op.exact && implicit.is_none() && !returned).and_then(|s| self.operand_text(s));
        let example = match &op_text {
            Some((text, wrap)) => {
                let converted = format!("{text} |> result.map_err((e) => {case_shown}(e))");
                if *wrap { format!("({converted})!") } else { format!("{converted}!") }
            }
            None => format!("result.map_err((e) => {case_shown}(e))"),
        };
        let fix = if agreeing.is_some() {
            format!("Convert the odd one at its `!` so every `!` in the callback fails with `{eps_shown}`")
        } else {
            "Convert this one at its `!`".to_string()
        };
        let hint = if returned {
            format!(
                "A callback's `err(..)` leaves through the callback's own failure channel, whose error type is \
                 `{eps_shown}`: return a `{eps_shown}` case here instead, e.g. `err({case_shown}(...))`"
            )
        } else if implicit.is_some() {
            format!(
                "A `!` inside a lambda propagates into the lambda's own failure channel, and every `!` in it must fail \
                 with the channel's error type `{eps_shown}` (`!` converts nothing into a typed error). {fix} — turn it \
                 into a `Result[_, {eps_shown}]` first — or handle it here with `match` or `?? default`"
            )
        } else {
            format!(
                "A `!` inside a lambda propagates into the lambda's own failure channel, and every `!` in it must fail \
                 with the channel's error type `{eps_shown}` (`!` converts nothing into a typed error). {fix}: \
                 `{example}` — or handle it here with `match` or `?? default`"
            )
        };
        let saved = self.current_span;
        if op.span.is_some() {
            self.current_span = op.span;
        }
        let mut diag = err(message, hint, if returned { "callback error" } else { "operator !" }).with_code("E022");
        if let (Some(s), Some((text, wrap)), Some(case)) = (op.span.filter(|_| op_text.is_some()), &op_text, case) {
            let converted = format!("{text} |> result.map_err((e) => {case}(e))");
            let replacement = if *wrap { format!("({converted})") } else { converted };
            diag = diag.with_suggested_fix(s.line, s.col, s.end_col, replacement);
        } else if op_text.is_some() {
            diag = diag.with_try(example);
        }
        self.emit(diag);
        self.current_span = saved;
    }

    fn unique_case_carrying(&self, eps: &Ty, err: &Ty) -> Option<Sym> {
        let Ty::Variant { cases, .. } = self.env.resolve_named(eps) else { return None };
        let mut hits = cases.iter().filter(|c| matches!(&c.payload, VariantPayload::Tuple(ts) if ts.len() == 1 && &ts[0] == err));
        let first = hits.next()?;
        if hits.next().is_some() { None } else { Some(first.name) }
    }

    fn operand_text(&self, s: Span) -> Option<(String, bool)> {
        if s.end_col <= s.col {
            return None;
        }
        let text = self.source_slice(s)?;
        let balanced = |open: char, close: char| text.matches(open).count() == text.matches(close).count();
        if text.trim().is_empty() || !balanced('(', ')') || !balanced('[', ']') || !balanced('{', '}') {
            return None;
        }
        let before = self.source_slice(Span { line: s.line, col: 1, end_col: s.col }).unwrap_or_default();
        let before = before.trim_end();
        let wrap = before.ends_with(['+', '-', '*', '/', '%', '^', '<', '.'])
            || before.ends_with(" not")
            || before == "not";
        Some((text, wrap))
    }
}

pub(super) fn slot_source(name: &Sym, ty: &Ty) -> Option<String> {
    let Ty::Fn { params, ret, is_effect: false } = ty else { return None };
    let Ty::Applied(TypeConstructorId::Result, args) = ret.as_ref() else { return None };
    let [ok, e] = args.as_slice() else { return None };
    if matches!(e, Ty::String | Ty::Unknown | Ty::TypeVar(_)) || e.has_unresolved_deep() {
        return None;
    }
    let ps: Vec<String> = params.iter().map(|p| p.display()).collect();
    Some(format!("the slot `{name}: ({}) -> {}!{}`", ps.join(", "), ok.display(), e.display()))
}

pub(super) fn classify_lambda_operand(op: &Ty, plain_is_effect_call: bool) -> Option<OperandErr> {
    match op {
        Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => Some(OperandErr::Declared(args[1].clone())),
        Ty::Applied(TypeConstructorId::Option, _) => Some(OperandErr::ImplicitString("an `Option`'s `none`")),
        Ty::Unknown => None,
        Ty::TypeVar(_) => Some(OperandErr::Deferred(op.clone())),
        _ if plain_is_effect_call => Some(OperandErr::ImplicitString("an effect fn that does not return `Result`")),
        _ => None,
    }
}

impl Checker {
    pub(super) fn infer_settle_arm_scope(&mut self, arm: &mut crate::ast::Expr) -> Option<Ty> {
        if !propagates_itself(arm) {
            return None;
        }
        let eps = self.fresh_var();
        Some(self.infer_failing_arm(arm, eps, "fan.settle arm"))
    }

    pub(super) fn infer_region_body(&mut self, body: &mut crate::ast::Expr, form: &'static str) -> Ty {
        if !propagates_itself(body) {
            return self.infer_expr(body);
        }
        self.infer_failing_arm(body, Ty::String, form)
    }

    fn infer_failing_arm(&mut self, arm: &mut crate::ast::Expr, eps: Ty, form: &'static str) -> Ty {
        let ok = self.fresh_var();
        let chan = Ty::result(ok.clone(), eps.clone());
        let saved_ret = self.env.lambda_ret.replace(chan.clone());
        let saved_used = std::mem::replace(&mut self.env.lambda_prop_used, false);
        self.env.lambda_depth += 1;
        self.open_lambda_channel(eps);
        let t = self.infer_expr(arm);
        self.env.lambda_depth -= 1;
        let used = std::mem::replace(&mut self.env.lambda_prop_used, saved_used);
        self.env.lambda_ret = saved_ret;
        self.close_lambda_channel(used);
        let body = resolve_ty(&t, &self.uf);
        if body.is_result() {
            self.constrain(chan.clone(), t, form);
        } else if body != Ty::Never {
            self.constrain(ok, t, form);
        }
        chan
    }
}

fn bangs_under(e: &crate::ast::Expr, out: &mut std::collections::HashSet<*const crate::ast::Expr>) {
    crate::ast::visit_expr(e, &mut |d| {
        if matches!(d.kind, crate::ast::ExprKind::Unwrap { .. }) {
            out.insert(d);
        }
    });
}

pub(crate) fn propagates_itself(arm: &crate::ast::Expr) -> bool {
    use crate::ast::{visit_expr, Expr, ExprKind};
    let mut bangs: Vec<*const Expr> = Vec::new();
    let mut nested: std::collections::HashSet<*const Expr> = std::collections::HashSet::new();
    visit_expr(arm, &mut |c| match &c.kind {
        ExprKind::Unwrap { .. } => bangs.push(c),
        ExprKind::Lambda { .. } | ExprKind::Fan { .. } | ExprKind::FanSettle { .. } if !std::ptr::eq(c, arm) => {
            bangs_under(c, &mut nested);
        }
        ExprKind::FanTimeout { body, .. } | ExprKind::FanBounded { body, .. } => bangs_under(body, &mut nested),
        ExprKind::FanRace { arms, .. } => arms.iter().for_each(|a| bangs_under(a, &mut nested)),
        _ => {}
    });
    bangs.iter().any(|b| !nested.contains(b))
}
