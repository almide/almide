use crate::types::Ty;
use super::Checker;
use super::err;
use super::types::{is_inference_var, resolve_ty, resolve_ty_keeping_literals, FixHint, IfArm};

impl Checker {
    pub(super) fn solve_constraints(&mut self) {
        let constraints = std::mem::take(&mut self.constraints);
        self.errored_slots.clear();
        let outside = self.letters.clone();
        for c in &constraints {
            self.letters = c.letters.clone();
            if !self.unify_infer(&c.expected, &c.actual) {
                self.note_errored_slots(c);
                self.report_constraint_mismatch(c);
            }
            if super::types::take_type_budget_hit() {
                self.report_type_budget_at(c.span, None);
            }
        }
        self.letters = outside;
        self.join_operands_found_late();
        self.apply_lambda_channel_defaults();
        for (slot, declared) in std::mem::take(&mut self.result_slot_defaults) {
            if is_inference_var(&resolve_ty(&slot, &self.uf)).is_some() {
                self.unify_infer(&slot, &declared);
            }
        }
        self.judge_lambda_channels();
    }

    pub(super) fn with_slot_defaults(&self, t: &Ty) -> Ty {
        let lambda_defaults = self.lambda_channel_defaults();
        if self.result_slot_defaults.is_empty() && lambda_defaults.is_empty() {
            return t.clone();
        }
        let bindings: std::collections::HashMap<_, _> = self.result_slot_defaults.iter().chain(lambda_defaults.iter())
            .filter_map(|(slot, declared)| match resolve_ty(slot, &self.uf) {
                Ty::TypeVar(v) if is_inference_var(&Ty::TypeVar(v)).is_some() => Some((v, declared.clone())),
                _ => None,
            })
            .collect();
        if bindings.is_empty() { t.clone() } else { crate::types::substitute(t, &bindings) }
    }

    fn note_errored_slots(&mut self, c: &super::types::Constraint) {
        for side in [&c.expected, &c.actual] {
            collect_inference_vars(&resolve_ty(side, &self.uf), &mut self.errored_slots);
        }
    }

    fn report_constraint_mismatch(&mut self, c: &super::types::Constraint) {
        let exp = self.with_slot_defaults(&resolve_ty(&c.expected, &self.uf));
        let act = self.with_slot_defaults(&resolve_ty(&c.actual, &self.uf));
        if exp == Ty::Unknown || act == Ty::Unknown {
            return;
        }
        if self.is_isolation_cascade(c.span, &exp, &act) {
            return;
        }
        if self.report_erased_err_arm(c, &exp) {
            return;
        }
        if let Some((opaque, reading)) = self.opaque_crossing(&exp, &act) {
            let saved_span = self.current_span;
            if c.span.is_some() {
                self.current_span = c.span;
            }
            self.reject_opaque_crossing(&opaque, reading);
            self.current_span = saved_span;
            return;
        }
        let unwrap = let_call_unwrap(c.fix_hint.as_ref(), &exp, &act);
        let clash = builtin_named_decl_clash(&exp, &act);
        let hint = match unwrap.map(|_| unwrap_first_hint(&act))
            .or_else(|| clash.as_deref().map(builtin_named_decl_hint))
            .or_else(|| fallible_callback_shape_hint(&exp, &act))
            .or_else(|| arity_shape_hint(&exp, &act))
            .or_else(|| self.encode_into_hint(&exp, &act))
            .or_else(|| self.anonymous_record_hint(&exp, &act))
            .or_else(|| bare_value_for_option_hint(&exp, &act))
        {
            Some(h) => h,
            None => Self::hint_with_conversion(mismatch_hint(&c.context), &exp, &act),
        };
        let try_snippet = unit_leak_snippet(&c.context, &exp, &act, c.fix_hint.as_ref()).filter(|_| clash.is_none());
        let saved_span = self.current_span;
        if c.span.is_some() {
            self.current_span = c.span;
        }
        let blame = self.arm_blame_report(c, &exp, &act);
        let (message, hint, bang) = match blame {
            Some((headline, bang_hint, bang)) => (headline, bang_hint.unwrap_or(hint), bang),
            None => (mismatch_message(&c.context, &exp, &act), hint, None),
        };
        let mut diag = err(message, hint, c.context.clone())
            .with_code("E001");
        if let Some(span) = bang {
            diag = self.attach_bang_repair(diag, span);
        }
        if let Some(snippet) = try_snippet {
            diag = diag.with_try(snippet);
        }
        if let Some((span, true)) = unwrap {
            diag = self.attach_bang_repair(diag, span);
        }
        self.emit(diag);
        self.current_span = saved_span;
    }

    fn report_erased_err_arm(&mut self, c: &super::types::Constraint, exp: &Ty) -> bool {
        let Some(FixHint::ErrArmErased { erased, at }) = &c.fix_hint else { return false };
        let erased = resolve_ty(erased, &self.uf);
        let Some((_, slot)) = exp.inner2() else { return false };
        if *slot != erased {
            return false;
        }
        let erased = erased.display();
        let at = at.map(|s| format!(" (line {}, col {})", s.line, s.col)).unwrap_or_default();
        let saved_span = self.current_span;
        if c.span.is_some() {
            self.current_span = c.span;
        }
        self.emit(err(
            format!(
                "this `err(..)` arm passes a `String` where the match's error type is `{erased}`: the callback's `!`{at} \
                 turned its `{erased}` error into `String` — a `!` inside a lambda propagates into the lambda's own \
                 failure channel, which is `String` here because not everything in the callback fails with `{erased}`"
            ),
            format!(
                "A callback fails with `{erased}` when every `!` in it, and its `Result` result if it has one, fails \
                 with `{erased}`. Convert the odd one inside the callback (`result.map_err((e) => SomeCase(e))` before \
                 its `!`), or convert the `String` in this arm: `err(s) => err(SomeCase(s))`."
            ),
            c.context.clone(),
        ).with_code("E022"));
        self.current_span = saved_span;
        true
    }

    fn attach_bang_repair(&self, diag: almide_base::diagnostic::Diagnostic, s: crate::ast::Span) -> almide_base::diagnostic::Diagnostic {
        let anchored = s.end_col > s.col
            && self.source_slice(s).is_some_and(|text| Self::fix_anchor_ends_expression(&text));
        if !anchored {
            return diag;
        }
        if self.effect_call_spans.contains(&(s.line, s.col, s.end_col)) {
            diag.with_machine_fix(s.line, s.end_col, s.end_col, "!")
        } else {
            diag.with_suggested_fix(s.line, s.end_col, s.end_col, "!")
        }
    }

    pub(crate) fn number_literal(&mut self, ty: Ty) -> Ty {
        Ty::TypeVar(almide_base::intern::sym(&format!("?{}", self.uf.fresh_number_literal(ty))))
    }

    pub(crate) fn is_number_literal(&self, ty: &Ty) -> bool {
        is_inference_var(ty).is_some_and(|v| self.uf.is_number_literal(v.0))
    }

    pub(crate) fn unannotated_binding_ty(&self, value: &Ty) -> Ty {
        let written = resolve_ty_keeping_literals(value, &self.uf);
        if matches!(written, Ty::Fn { .. }) { written } else { super::types::resolve_ty_keeping_records(value, &self.uf) }
    }

    pub(crate) fn opened(&self, ty: &Ty) -> Ty {
        let kept = super::types::resolve_ty_keeping_records(ty, &self.uf);
        let Some(id) = is_inference_var(&kept) else { return kept };
        match self.uf.resolve(id.0) {
            Some(bound) if self.is_open_record_literal(id.0) => super::types::resolve_ty_keeping_records(bound, &self.uf),
            _ => kept,
        }
    }

    pub(crate) fn literal_beside_open(&self, a: &Ty, b: &Ty) -> Option<Ty> {
        let open = |t: &Ty| matches!(resolve_ty(t, &self.uf), Ty::TypeVar(_));
        match (self.is_number_literal(a), self.is_number_literal(b)) {
            (true, false) if open(b) => Some(b.clone()),
            (false, true) if open(a) => Some(a.clone()),
            _ => None,
        }
    }

    pub(crate) fn join_number_literals(&mut self, a: &Ty, b: &Ty) {
        let open = |t: &Ty| matches!(resolve_ty(t, &self.uf), Ty::TypeVar(_) | Ty::Unknown);
        if open(a) || open(b) {
            self.open_operands.push((a.clone(), b.clone()));
        } else if self.is_number_literal(a) || self.is_number_literal(b) {
            self.unify_infer(a, b);
        }
    }

    fn keep_if_apart(&mut self, id: u32, existing: Ty, (found, found_is_expected): (&Ty, bool)) -> bool {
        let agree = if found_is_expected { self.unify_infer(found, &existing) } else { self.unify_infer(&existing, found) };
        if !agree {
            self.uf.bind(id, existing);
        }
        agree
    }

    fn unify_number_literal(&mut self, id: u32, literal: &Ty, other: &Ty) -> bool {
        if let Some(peer) = is_inference_var(other) {
            match self.uf.resolve(peer.0).cloned() {
                None => {
                    self.uf.union(id, peer.0);
                    return true;
                }
                Some(bound) if self.uf.is_number_literal(peer.0) => {
                    if bound == *literal {
                        self.uf.union(id, peer.0);
                        return true;
                    }
                    return false;
                }
                Some(bound) => return self.unify_number_literal(id, literal, &bound),
            }
        }
        let resolved = resolve_ty_keeping_literals(other, &self.uf);
        if resolved != *other && is_inference_var(&resolved).is_some() {
            return self.unify_number_literal(id, literal, &resolved);
        }
        if adopts_width(literal, &resolved) {
            self.uf.settle_number_literal(id, resolved);
            return true;
        }
        self.unify_infer(literal, &resolved)
    }

    pub(crate) fn unify_infer(&mut self, a: &Ty, b: &Ty) -> bool {
        for (side, other) in [(a, b), (b, a)] {
            if let Some(v) = is_inference_var(side)
                && self.uf.is_number_literal(v.0)
                && let Some(literal) = self.uf.resolve(v.0).cloned()
            {
                if let Some(peer) = is_inference_var(other)
                    && self.uf.find(peer.0) == self.uf.find(v.0)
                {
                    return true;
                }
                return self.unify_number_literal(v.0, &literal, other);
            }
        }
        match (is_inference_var(a), is_inference_var(b)) {
            (Some(ia), Some(ib)) => {
                if self.uf.is_record_literal(ia.0) || self.uf.is_record_literal(ib.0) {
                    return self.union_record_literal(ia.0, ib.0);
                }
                if self.uf.find(ia.0) != self.uf.find(ib.0)
                    && let (Some(x), Some(y)) = (self.uf.resolve(ia.0).cloned(), self.uf.resolve(ib.0).cloned())
                    && !self.unify_infer(&x, &y)
                {
                    return false;
                }
                self.uf.union(ia.0, ib.0);
                true
            }
            (Some(ia), None) if self.uf.is_record_literal(ia.0) => {
                let b_resolved = resolve_ty_keeping_literals(b, &self.uf);
                self.unify_record_literal(ia.0, b_resolved, false)
            }
            (None, Some(ib)) if self.uf.is_record_literal(ib.0) => {
                let a_resolved = resolve_ty_keeping_literals(a, &self.uf);
                self.unify_record_literal(ib.0, a_resolved, true)
            }
            (Some(ia), None) => {
                let b_resolved = resolve_ty_keeping_literals(b, &self.uf);
                if !self.uf.occurs(ia.0, &b_resolved) {
                    if let Some(existing) = self.uf.bind(ia.0, b_resolved.clone()) {
                        return self.keep_if_apart(ia.0, existing, (&b_resolved, false));
                    }
                }
                true
            }
            (None, Some(ib)) => {
                let a_resolved = resolve_ty_keeping_literals(a, &self.uf);
                if !self.uf.occurs(ib.0, &a_resolved) {
                    if let Some(existing) = self.uf.bind(ib.0, a_resolved.clone()) {
                        return self.keep_if_apart(ib.0, existing, (&a_resolved, true));
                    }
                }
                true
            }
            (None, None) => {
                let a_resolved = resolve_ty_keeping_literals(a, &self.uf);
                let b_resolved = resolve_ty_keeping_literals(b, &self.uf);
                if a_resolved == b_resolved {
                    return true;
                }
                self.unify_structural(&a_resolved, &b_resolved)
            }
        }
    }

    fn unify_record_literal(&mut self, id: u32, other: Ty, literal_is_actual: bool) -> bool {
        let literal_shape = self.uf.resolve(id).is_none_or(super::types::is_structural_record);
        if literal_shape {
            self.reject_foreign_opaque_record(&other, "build a literal of");
        }
        let Some(existing) = self.uf.resolve(id).cloned() else {
            self.uf.bind(id, other);
            return true;
        };
        if literal_shape && self.foreign_opaque_record(&other).is_some() {
            return true;
        }
        let shape = if literal_shape { self.record_shape_of(&other) } else { other.clone() };
        let ok = if literal_is_actual {
            self.unify_infer(&shape, &existing)
        } else {
            self.unify_infer(&existing, &shape)
        };
        if ok && literal_shape && matches!(other, Ty::Record { .. }) && !self.uf.occurs(id, &other) {
            self.uf.settle_record_literal(id, other);
            return true;
        }
        if ok
            && super::types::is_structural_record(&existing)
            && matches!(other, Ty::Named(..))
            && super::types::is_structural_record(&self.env.resolve_named(&other))
        {
            self.uf.bind(id, other);
        }
        ok
    }

    pub(crate) fn deferred_record_literal(&self, ty: &Ty) -> Option<Ty> {
        let id = is_inference_var(ty)?;
        self.is_open_record_literal(id.0).then(|| ty.clone())
    }

    fn union_record_literal(&mut self, a: u32, b: u32) -> bool {
        if self.uf.find(a) == self.uf.find(b) {
            return true;
        }
        let (ba, bb) = (self.uf.resolve(a).cloned(), self.uf.resolve(b).cloned());
        let (a_open, b_open) = (self.is_open_record_literal(a), self.is_open_record_literal(b));
        self.uf.union(a, b);
        match (ba, bb) {
            (Some(x), Some(y)) => {
                let x = if b_open { self.record_shape_of(&x) } else { x };
                let y = if a_open { self.record_shape_of(&y) } else { y };
                self.unify_infer(&x, &y)
            }
            _ => true,
        }
    }

    fn is_open_record_literal(&self, id: u32) -> bool {
        self.uf.is_record_literal(id) && self.uf.resolve(id).is_some_and(super::types::is_structural_record)
    }

    fn record_shape_of(&self, ty: &Ty) -> Ty {
        if !matches!(ty, Ty::Named(..)) || self.foreign_opaque_record(ty).is_some() {
            return ty.clone();
        }
        let shape = self.env.resolve_named(ty);
        if super::types::is_structural_record(&shape) { shape } else { ty.clone() }
    }

    pub(crate) fn join_record_literals(&mut self, a: &Ty, b: &Ty) {
        let holds_literal = |t: &Ty| {
            let mut vars = Vec::new();
            collect_inference_vars(&resolve_ty_keeping_literals(t, &self.uf), &mut vars);
            vars.iter().filter_map(is_inference_var).any(|v| self.is_open_record_literal(v.0))
        };
        if holds_literal(a) || holds_literal(b) {
            self.unify_infer(a, b);
        }
    }

    fn unify_structural(&mut self, a: &Ty, b: &Ty) -> bool {
        if *a == Ty::Unknown || *b == Ty::Unknown { return true; }
        if matches!((a, b), (Ty::Buf | Ty::Span, Ty::Bytes) | (Ty::Bytes, Ty::Buf | Ty::Span) | (Ty::Buf, Ty::Span) | (Ty::Span, Ty::Buf)) {
            return self.in_byte_owner_module();
        }
        if let Some(out) = self.unify_type_parameter(a, b) { return out; }
        if let Some(out) = self.unify_composite(a, b) { return out; }
        if let Some(out) = self.unify_record_like(a, b) { return out; }
        if let Some(out) = self.unify_nominal(a, b) { return out; }
        if let Some(out) = self.unify_const_carrier(a, b) { return out; }
        if is_numeric_scalar(a) && is_numeric_scalar(b) {
            return same_number_type(a, b);
        }
        a.compatible(b)
    }

    fn unify_type_parameter(&self, expected: &Ty, actual: &Ty) -> Option<bool> {
        let scoped = |t: &Ty| match t {
            Ty::TypeVar(n) => self.letters.get(n),
            _ => None,
        };
        if *expected == Ty::Never || *actual == Ty::Never {
            return None;
        }
        let open = |t: &Ty| matches!(t, Ty::TypeVar(n) if !self.letters.contains_key(n));
        match (scoped(expected), scoped(actual)) {
            (None, None) => None,
            _ if open(expected) || open(actual) => None,
            (None, Some(Some(shape))) => {
                let view = self.env.resolve_named(expected);
                Some(matches!(view, Ty::OpenRecord { .. }) && view.compatible(shape))
            }
            _ => Some(false),
        }
    }

    fn unify_composite(&mut self, a: &Ty, b: &Ty) -> Option<bool> {
        Some(match (a, b) {
            (Ty::Applied(id1, args1), Ty::Applied(id2, args2)) if id1 == id2 && args1.len() == args2.len() => {
                args1.iter().zip(args2.iter()).all(|(x, y)| self.unify_infer(x, y))
            }
            (Ty::Tuple(a), Ty::Tuple(b)) if a.len() == b.len() =>
                a.iter().zip(b.iter()).all(|(x, y)| self.unify_infer(x, y)),
            (Ty::Fn { is_effect: ae, params: ap, ret: ar }, Ty::Fn { is_effect: be, params: bp, ret: br }) if ap.len() == bp.len() => {
                if !ap.iter().zip(bp.iter()).all(|(x, y)| self.unify_infer(x, y)) {
                    return Some(false);
                }
                let carrier_ok = |me: &mut Self, slot_ret: &Ty, other_ret: &Ty| -> bool {
                    match resolve_ty(other_ret, &me.uf) {
                        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, args)
                            if args.len() == 2 && matches!(resolve_ty(&args[1], &me.uf), Ty::String) =>
                        {
                            me.unify_infer(slot_ret, &args[0])
                        }
                        _ => false,
                    }
                };
                if *ae && !*be && carrier_ok(self, ar, br) {
                    return Some(true);
                }
                if *be && !*ae && carrier_ok(self, br, ar) {
                    return Some(true);
                }
                self.unify_infer(ar, br)
            }
            _ => return None,
        })
    }

    fn unify_record_like(&mut self, a: &Ty, b: &Ty) -> Option<bool> {
        Some(match (a, b) {
            (Ty::Record { fields: fa }, Ty::Record { fields: fb }) => {
                fa.len() == fb.len() && fa.iter().all(|(n, t)| fb.iter().any(|(n2, t2)| n == n2 && self.unify_infer(t, t2)))
            }
            (Ty::OpenRecord { fields: req, .. }, Ty::Record { fields: actual })
            | (Ty::OpenRecord { fields: req, .. }, Ty::OpenRecord { fields: actual, .. }) => {
                req.iter().all(|(n, t)| actual.iter().any(|(n2, t2)| n == n2 && self.unify_infer(t, t2)))
            }
            _ => return None,
        })
    }

    fn unify_nominal(&mut self, a: &Ty, b: &Ty) -> Option<bool> {
        Some(match (a, b) {
            (Ty::Named(na, args_a), Ty::Named(nb, args_b)) if na == nb => {
                args_a.len() == args_b.len()
                    && args_a.iter().zip(args_b.iter()).all(|(ta, tb)| self.unify_infer(ta, tb))
                    || (args_a.is_empty() || args_b.is_empty())
            }
            (Ty::Named(..), _) | (_, Ty::Named(..)) if self.opaque_crossing(a, b).is_some() => false,
            (Ty::Named(na, _), Ty::Named(nb, _)) => self.unify_distinct_nominals(a, b, *na, *nb),
            (Ty::Named(_, _), _) => {
                let resolved = self.env.resolve_named(a);
                if declared_beside_anonymous(&resolved, b) { false }
                else if resolved != *a { self.unify_infer(&resolved, b) }
                else if self.opaque_against_record(a, b) { false }
                else { a.compatible(b) }
            }
            (_, Ty::Named(_, _)) => {
                let resolved = self.env.resolve_named(b);
                if declared_beside_anonymous(&resolved, a) { false }
                else if resolved != *b { self.unify_infer(a, &resolved) }
                else if self.opaque_against_record(b, a) { false }
                else { a.compatible(b) }
            }
            _ => return None,
        })
    }

    fn encode_into_hint(&self, exp: &Ty, act: &Ty) -> Option<String> {
        let Ty::Named(n, _) = act else { return None };
        let key = crate::canonicalize::registration::convention_fn_key(&self.env, n.as_str(), "encode")?;
        let sig = self.env.functions.get(&key)?;
        (sig.ret == *exp).then(|| {
            let bare = n.as_str().rsplit('.').next().unwrap_or(n.as_str());
            format!("'{bare}' is not a {} — its `encode` builds one: pass `x.encode()`", exp.display())
        })
    }

    fn anonymous_record_hint(&self, exp: &Ty, act: &Ty) -> Option<String> {
        let (named, shape, declared_expected) = match (exp, act) {
            (Ty::Named(..), Ty::Record { .. }) => (exp, act, true),
            (Ty::Record { .. }, Ty::Named(..)) => (act, exp, false),
            _ => {
                let (es, as_) = (exp.children(), act.children());
                if es.len() != as_.len() || std::mem::discriminant(exp) != std::mem::discriminant(act) {
                    return None;
                }
                return es.into_iter().zip(as_).find_map(|(e, a)| self.anonymous_record_hint(e, a));
            }
        };
        let declared = self.env.resolve_named(named);
        if !declared_beside_anonymous(&declared, shape) {
            return None;
        }
        if let (Ty::Record { fields: df }, Ty::Record { fields: sf }) = (&declared, shape)
            && let Some(inner) = df.iter().find_map(|(n, d)| {
                let (_, s) = sf.iter().find(|(m, _)| m == n)?;
                if declared_expected { self.anonymous_record_hint(d, s) } else { self.anonymous_record_hint(s, d) }
            })
        {
            return Some(inner);
        }
        let (name, written) = (named.display(), shape.display());
        let open = written.strip_suffix(" }").map_or_else(|| written.clone(), |head| format!("{head}, .. }}"));
        Some(if declared_expected {
            format!("`{name}` is a declared record and `{written}` is a type of its own — build the value as `{name} {{ .. }}`, or annotate it `{name}`")
        } else {
            format!("`{name}` is a declared record and `{written}` is a type of its own — write `{name}` in the type, or `{open}` to take any record with these fields")
        })
    }

    fn opaque_against_record(&self, named: &Ty, other: &Ty) -> bool {
        let Ty::Named(n, _) = named else { return false };
        matches!(other, Ty::Record { .. } | Ty::OpenRecord { .. })
            && !n.as_str().contains('.')
            && almide_lang::stdlib_info::stdlib_owned_type_owner(n.as_str()).is_some()
    }

    fn unify_distinct_nominals(
        &mut self,
        a: &Ty,
        b: &Ty,
        na: almide_base::intern::Sym,
        nb: almide_base::intern::Sym,
    ) -> bool {
        if almide_lang::stdlib_info::stdlib_type_vs_user_shadow(na.as_str(), nb.as_str()) {
            return false;
        }
        let key = if na.as_str() <= nb.as_str() { (na, nb) } else { (nb, na) };
        if !self.unify_named_in_progress.insert(key) {
            return true;
        }
        let ra = self.env.resolve_named(a);
        let rb = self.env.resolve_named(b);
        let out = if distinct_declared_records(&self.env, (na, &ra), (nb, &rb)) {
            false
        } else if ra != *a || rb != *b {
            self.unify_infer(&ra, &rb)
        } else {
            a.compatible(b)
        };
        self.unify_named_in_progress.remove(&key);
        out
    }

    fn unify_const_carrier(&mut self, a: &Ty, b: &Ty) -> Option<bool> {
        Some(match (a, b) {
            (Ty::ConstParam { ty, .. }, other) | (other, Ty::ConstParam { ty, .. }) => {
                self.unify_infer(ty, other)
            }
            (Ty::ConstValue { ty, .. }, other) | (other, Ty::ConstValue { ty, .. }) => {
                self.unify_infer(ty, other)
            }
            _ => return None,
        })
    }
}

pub(crate) fn declared_beside_anonymous(declared: &Ty, other: &Ty) -> bool {
    matches!((declared, other), (Ty::Record { .. }, Ty::Record { .. }))
}

pub(crate) fn distinct_declared_records(env: &crate::types::TypeEnv, a: (almide_base::intern::Sym, &Ty), b: (almide_base::intern::Sym, &Ty)) -> bool {
    let bare = |n: almide_base::intern::Sym| n.as_str().rsplit('.').next().unwrap_or_default().to_string();
    matches!((a.1, b.1), (Ty::Record { .. }, Ty::Record { .. }))
        && (bare(a.0) != bare(b.0) || matches!((record_owner(env, a.0), record_owner(env, b.0)), (Some(x), Some(y)) if x != y))
}

fn record_owner(env: &crate::types::TypeEnv, name: almide_base::intern::Sym) -> Option<String> {
    use crate::canonicalize::resolve::{ROOT_TYPE_SCOPE, entry_own_type_key};
    if let Some((module, _)) = name.as_str().rsplit_once('.') {
        return Some(module.to_string());
    }
    match env.body_module {
        Some(module) => env.types.contains_key(&almide_base::intern::sym(&format!("{module}.{name}"))).then(|| module.to_string()),
        None => env.types.contains_key(&entry_own_type_key(name.as_str())).then(|| ROOT_TYPE_SCOPE.to_string()),
    }
}

pub(crate) fn collect_inference_vars(t: &Ty, out: &mut Vec<Ty>) {
    if !t.has_infer_var() {
        return;
    }
    if is_inference_var(t).is_some() {
        out.push(t.clone());
    }
    for child in t.children() {
        collect_inference_vars(child, out);
    }
}

fn same_number_type(a: &Ty, b: &Ty) -> bool {
    a == b
        || matches!(
            (a, b),
            (Ty::Int, Ty::Int64) | (Ty::Int64, Ty::Int) | (Ty::Float, Ty::Float64) | (Ty::Float64, Ty::Float)
        )
}

fn adopts_width(literal: &Ty, slot: &Ty) -> bool {
    match literal {
        Ty::Int => matches!(
            slot,
            Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        ),
        Ty::Float => matches!(slot, Ty::Float | Ty::Float32 | Ty::Float64),
        _ => false,
    }
}

pub(crate) fn is_numeric_scalar(t: &Ty) -> bool {
    matches!(
        t,
        Ty::Int | Ty::Float
            | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float32 | Ty::Float64
    )
}

fn fallible_callback_shape_hint(expected: &Ty, actual: &Ty) -> Option<String> {
    use crate::types::TypeConstructorId as C;
    let Ty::Applied(C::Result, exp_args) = expected else { return None };
    let exp_ok = exp_args.first()?;
    let (act_ctor, act_args) = match actual {
        Ty::Applied(c, args) if matches!(c, C::List | C::Set | C::Option) => (c, args),
        _ => return None,
    };
    if !act_args.first()?.is_result() {
        return None;
    }
    match exp_ok {
        Ty::Applied(c, _) if c == act_ctor => {}
        _ => return None,
    }
    Some(format!(
        "The callback is FALLIBLE, so its Result stayed INSIDE the container \
         instead of the traversal itself becoming fallible. These HOFs accept \
         a fallible callback natively (first-err short-circuit): {}, and the fs \
         streaming walkers (fs.fold_lines / fs.for_each_line). Either traverse \
         with one of them, or handle the error inside the callback \
         (`?? fallback`, or match on ok/err). Transparency for user HOFs is \
         #1108 Phase 2b-iii.",
        almide_lang::fallible_hofs::summary()
    ))
}

fn arity_shape_hint(expected: &Ty, actual: &Ty) -> Option<String> {
    let Ty::Fn { params, ret, .. } = actual else { return None };
    if matches!(expected, Ty::Fn { .. }) {
        return None;
    }
    if !same_head(ret, expected) {
        return None;
    }
    Some(if params.is_empty() {
        "This names a FUNCTION and the position expects what CALLING it \
         produces — the call was never made. Add the parentheses."
            .to_string()
    } else {
        format!(
            "This names a FUNCTION of {} argument(s) and the position expects \
             what CALLING it produces — the arguments were never supplied. A \
             constructor used as a value is the common way in: `some` builds an \
             Option FROM a value, so the expression is `some(x)`, not `some`.",
            params.len()
        )
    })
}

fn same_head(a: &Ty, b: &Ty) -> bool {
    if matches!(a, Ty::Unknown | Ty::TypeVar(_)) || matches!(b, Ty::Unknown | Ty::TypeVar(_)) {
        return true;
    }
    match (a, b) {
        (Ty::Applied(ca, _), Ty::Applied(cb, _)) => ca == cb,
        (Ty::Named(na, _), Ty::Named(nb, _)) => na == nb,
        (Ty::Fn { .. }, Ty::Fn { .. }) => true,
        _ => a == b,
    }
}

fn let_call_unwrap(fix_hint: Option<&FixHint>, exp: &Ty, act: &Ty) -> Option<(crate::ast::Span, bool)> {
    let Some(FixHint::LetCallValue { span, can_propagate }) = fix_hint else { return None };
    if exp.is_result() || exp.is_unresolved() {
        return None;
    }
    let Ty::Applied(crate::types::TypeConstructorId::Result, args) = act else { return None };
    let ok = args.first()?;
    (ok == exp).then_some((*span, *can_propagate))
}

fn bare_value_for_option_hint(exp: &Ty, act: &Ty) -> Option<String> {
    let held = exp.option_inner()?;
    (held == *act).then(|| "The place holds an Option: write `some(...)` around the value, or `none` when there is none".to_string())
}

fn unwrap_first_hint(act: &Ty) -> String {
    format!(
        "the value is a {} — unwrap it first: `!` propagates the error \
         (effect fn body), `?? fallback` supplies a default, or `match` \
         handles ok/err",
        act.display()
    )
}

fn mismatch_hint(context: &str) -> &'static str {
    match context {
        "fan.map callback" => "Return ok(value) / err(reason) from the mapper",
        "match arm" => "All match arms must share the same type. Change the mismatched arm to return the same type as the others, or change the first arm",
        "if branches" | "if arm" => "Both branches of `if/then/else` must have the same type",
        _ => "Fix the expression type or change the expected type",
    }
}

fn mismatch_message(context: &str, exp: &Ty, act: &Ty) -> String {
    if context == "fan.map callback" {
        return "fan.map callback must return Result[T, String] — \
                wrap the value: `(x) => ok(x * 10)`. (race/any/settle \
                thunks auto-wrap pure values; map mappers are \
                effectful by contract and do not.)".to_string();
    }
    if builtin_named_decl_clash(exp, act).is_some() {
        let side = |t: &Ty| match declared_builtin_named(t) {
            Some(n) => format!("{n} (the declared `type {n}`)"),
            None => format!("{} (the builtin)", t.display()),
        };
        return format!("type mismatch in {}: expected {} but got {}", context, side(exp), side(act));
    }
    format!("type mismatch in {}: expected {} but got {}", context, exp.display(), act.display())
}

pub(super) fn declared_builtin_named(t: &Ty) -> Option<String> {
    use crate::canonicalize::resolve::{builtin_type_head, TypeSpelling};
    let Ty::Named(n, args) = t else { return None };
    let base = n.as_str().rsplit('.').next().unwrap_or(n.as_str());
    (args.is_empty() && builtin_type_head(base, TypeSpelling::Bare).is_some()).then(|| base.to_string())
}

fn builtin_named_decl_clash(exp: &Ty, act: &Ty) -> Option<String> {
    match (declared_builtin_named(exp), declared_builtin_named(act)) {
        (Some(n), None) if act.display() == n => Some(n),
        (None, Some(n)) if exp.display() == n => Some(n),
        _ => None,
    }
}

pub(super) fn builtin_named_decl_hint(name: &str) -> String {
    format!(
        "`{name}` here is a type declared under the builtin's name, not the builtin `{name}`. \
         In the file that declares it, the bare `{name}` names that type in every position, \
         signatures included (module-system §4.5), so the builtin cannot be written there: \
         rename the declared type, or declare it in its own module and write it qualified"
    )
}

fn unit_leak_snippet(context: &str, exp: &Ty, act: &Ty, fix_hint: Option<&FixHint>) -> Option<String> {
    let is_arm_ctx = context == "if branches" || context == "if arm" || context == "match arm";
    let real_ty = match (*exp == Ty::Unit, *act == Ty::Unit) {
        (false, true) => exp,
        (true, false) if is_arm_ctx => act,
        _ => return None,
    };
    let exp_str = real_ty.display();
    if context.starts_with("fn '") {
        return fn_body_unit_leak(&exp_str, fix_hint);
    }
    if context == "if branches" || context == "if arm" {
        return if_arm_unit_leak(&exp_str, fix_hint);
    }
    if context == "match arm" {
        return match_arm_unit_leak(&exp_str);
    }
    None
}

fn fn_body_unit_leak(exp_str: &str, fix_hint: Option<&FixHint>) -> Option<String> {
    if let Some(FixHint::LastLetName(name)) = fix_hint {
        return Some(format!(
            "// fn body ends with `let {n} = ...` (a statement, returns Unit).\n\
            // Add `{n}` as the trailing expression so the fn returns {t}:\n\
            //\n\
            //   let {n} = <computation>\n\
            //   {n}                         // <-- add this line\n\
            //\n\
            // Or inline the computation as the tail expression directly.",
            n = name, t = exp_str
        ));
    }
    Some(format!(
        "// fn body ends with a statement (returns Unit); \
        add a final expression that evaluates to {t}:\n\
        //   let tmp = <computation>\n\
        //   tmp                            // <-- the returned value\n\
        // Or inline:\n\
        //   <expression>                   // must have type {t}",
        t = exp_str
    ))
}

fn if_arm_unit_leak(exp_str: &str, fix_hint: Option<&FixHint>) -> Option<String> {
    if let Some(FixHint::IfArmAssign { arm, var_name }) = fix_hint {
        let (unit_arm, _good_arm) = match arm {
            IfArm::Then => ("then", "else"),
            IfArm::Else => ("else", "then"),
        };
        return Some(format!(
            "// the {unit_arm}-arm is `{v} = ...` (assignment, returns Unit).\n\
            // if/else is an *expression*: both arms must produce {t}.\n\
            // Rewrite as a rebinding of `{v}`:\n\
            //\n\
            //   let new_{v} = if cond then <new-value-for-{v}> else {v}\n\
            //\n\
            // Or, if {v} is a loop-like accumulator, use recursion instead of mutation.",
            unit_arm = unit_arm, v = var_name, t = exp_str
        ));
    }
    if let Some(FixHint::IfArmsAssign { then_var, else_var }) = fix_hint {
        let primary = then_var.as_deref().or(else_var.as_deref()).unwrap_or("x");
        return Some(format!(
            "// both arms are assignments (each returns Unit).\n\
            // if/else is an *expression*: rebind `{v}` instead of mutating it:\n\
            //\n\
            //   let new_{v} = if cond then <value-when-true> else <value-when-false>",
            v = primary
        ));
    }
    Some(format!(
        "// an if-arm is a statement (e.g. `x = y` or a bare `let`) — returns Unit.\n\
        // if/else is an *expression*: both arms must produce {t}. Rebind via let instead:\n\
        //   let new_x = if cond then <then-value> else <else-value>\n\
        // Or for loop-like state, use recursion:\n\
        //   fn step(x: {t}) -> {t} = if cond then step(<update>) else x",
        t = exp_str
    ))
}

fn match_arm_unit_leak(exp_str: &str) -> Option<String> {
    Some(format!(
        "// a match arm is a statement (returns Unit). \
        Each arm must produce {t}.\n\
        //   match expr {{\n\
        //     PatA => value_a,   // <-- must be {t}\n\
        //     PatB => value_b,\n\
        //   }}",
        t = exp_str
    ))
}

impl Checker {
    pub(crate) fn in_byte_owner_module(&self) -> bool {
        let Some(owner) = Ty::Buf.stdlib_module() else { return false };
        let here = self.current_module_prefix.as_deref().or(self.stdlib_source_module.as_deref());
        here == Some(owner)
    }
}
