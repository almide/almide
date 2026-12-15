impl Checker {
    fn unify_call_arg(
        &mut self, site: ArgSite<'_>,
        param_ty: &Ty, arg_ty: &Ty,
        structural_bounds: &HashMap<Sym, Ty>,
        apart: &[Sym],
        bindings: &mut HashMap<Sym, Ty>,
    ) -> bool {
        let ArgSite { fn_name: _, param_name: _ } = site;
        if let Ty::TypeVar(tv) = param_ty {
            self.unify_call_arg_typevar(site, *tv, arg_ty, structural_bounds, apart, bindings)
        } else {
            self.unify_call_arg_concrete(site, param_ty, arg_ty, apart, bindings)
        }
    }

    pub(crate) fn caller_letters_apart_from(&self, sig: &crate::types::FnSig) -> Vec<Sym> {
        let Some((key, letters)) = &self.current_fn else { return Vec::new() };
        if letters.is_empty() || sig.generics.is_empty() {
            return Vec::new();
        }
        let is_self = self.env.functions.get(key).is_some_and(|cur| {
            cur.generics == sig.generics && cur.params == sig.params && cur.ret == sig.ret
        });
        if is_self {
            return Vec::new();
        }
        letters.iter().copied().filter(|l| sig.generics.contains(l)).collect()
    }

    pub(crate) fn keep_literals_in_bindings(
        &self, sig: &crate::types::FnSig, arg_tys: &[Ty], aligned: &Option<Vec<Option<Ty>>>, bindings: &mut HashMap<Sym, Ty>,
    ) {
        if sig.generics.is_empty() {
            return;
        }
        let apart = self.caller_letters_apart_from(sig);
        for (i, (_, pty)) in sig.params.iter().enumerate() {
            let raw = match aligned {
                Some(tys) => tys.get(i).and_then(Option::as_ref),
                None => arg_tys.get(i),
            };
            let Some(raw) = raw else { continue };
            let written = super::types::resolve_ty_keeping_literals(raw, &self.uf);
            if written == super::types::resolve_ty(raw, &self.uf) {
                continue;
            }
            let mut found = HashMap::new();
            Self::unify_apart(pty, &written, &apart, &mut found);
            for (g, kept) in found {
                if let Some(bound) = bindings.get_mut(&g)
                    && *bound == super::types::resolve_ty(&kept, &self.uf)
                {
                    *bound = kept;
                }
            }
        }
    }

    pub(crate) fn unify_apart(sig_ty: &Ty, actual: &Ty, apart: &[Sym], bindings: &mut HashMap<Sym, Ty>) -> bool {
        if apart.is_empty() {
            return crate::types::unify(sig_ty, actual, bindings);
        }
        let outer = |g: &Sym| sym(&format!("{}\u{0}outer", g.as_str()));
        let there: HashMap<Sym, Ty> = apart.iter().map(|g| (*g, Ty::TypeVar(outer(g)))).collect();
        let back: HashMap<Sym, Ty> = apart.iter().map(|g| (outer(g), Ty::TypeVar(*g))).collect();
        let renamed = crate::types::substitute(actual, &there);
        let mut scratch: HashMap<Sym, Ty> =
            bindings.iter().map(|(k, v)| (*k, crate::types::substitute(v, &there))).collect();
        let ok = crate::types::unify(sig_ty, &renamed, &mut scratch);
        *bindings = scratch.into_iter().map(|(k, v)| (k, crate::types::substitute(&v, &back))).collect();
        ok
    }

    fn unify_call_arg_typevar(
        &mut self, site: ArgSite<'_>, tv: Sym, arg_ty: &Ty,
        structural_bounds: &HashMap<Sym, Ty>,
        apart: &[Sym],
        bindings: &mut HashMap<Sym, Ty>,
    ) -> bool {
        let ArgSite { fn_name, param_name } = site;
        if let Some(bound) = structural_bounds.get(&tv) {
            let arg_now = super::types::resolve_ty(arg_ty, &self.uf);
            if self.foreign_opaque_record(&arg_now).is_some() {
                self.reject_opaque_crossing(&arg_now, true);
                return true;
            }
            let resolved = self.env.resolve_named(arg_ty);
            if bound.compatible(&resolved) || bound.compatible(arg_ty) {
                bindings.insert(tv, arg_ty.clone());
                false
            } else {
                self.emit(super::err(
                    format!("argument '{}' does not satisfy bound {}: got {}", param_name, bound.display(), arg_ty.display()),
                    "The argument must have the required fields",
                    format!("call to {}()", fn_name)));
                true
            }
        } else {
            Self::unify_apart(&Ty::TypeVar(tv), arg_ty, apart, bindings);
            false
        }
    }

    fn unify_call_arg_concrete(
        &mut self, site: ArgSite<'_>, param_ty: &Ty, arg_ty: &Ty,
        apart: &[Sym],
        bindings: &mut HashMap<Sym, Ty>,
    ) -> bool {
        Self::unify_apart(param_ty, arg_ty, apart, bindings);
        let expected = if bindings.is_empty() { param_ty.clone() } else { crate::types::substitute(param_ty, bindings) };
        if let Some((opaque, reading)) = self.opaque_crossing(&expected, arg_ty) {
            self.reject_opaque_crossing(&opaque, reading);
            return true;
        }
        let expected_resolved = self.env.resolve_named(&expected);
        let arg_resolved = self.env.resolve_named(arg_ty);
        if !types_mismatch(&expected_resolved, &arg_resolved) {
            if self.effect_value_in_pure_slot(&expected_resolved, &arg_resolved) {
                self.emit_effect_value_in_pure_slot(site, &expected, arg_ty);
                return true;
            }
            return false;
        }
        if self.effect_slot_accepts(&expected_resolved, &arg_resolved) {
            return false;
        }
        let arg_shown = self.with_slot_defaults(&super::types::resolve_ty(arg_ty, &self.uf));
        let arg_resolved = self.with_slot_defaults(&arg_resolved);
        self.emit_call_arg_mismatch(site, &expected, &arg_shown, &expected_resolved, &arg_resolved);
        true
    }

    fn effect_value_in_pure_slot(&self, expected: &Ty, actual: &Ty) -> bool {
        let inner = |e: &Ty, a: &Ty| self.effect_value_in_pure_slot(&self.env.resolve_named(e), &self.env.resolve_named(a));
        match (expected, actual) {
            (Ty::Fn { is_effect: false, .. }, Ty::Fn { is_effect: true, ret, .. }) => {
                !matches!(self.env.resolve_named(ret), Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, _))
            }
            (Ty::Applied(ei, ea), Ty::Applied(ai, aa)) if ei == ai && ea.len() == aa.len() => {
                ea.iter().zip(aa.iter()).any(|(e, a)| inner(e, a))
            }
            (Ty::Tuple(ea), Ty::Tuple(aa)) if ea.len() == aa.len() => ea.iter().zip(aa.iter()).any(|(e, a)| inner(e, a)),
            _ => false,
        }
    }

    fn emit_effect_value_in_pure_slot(&mut self, site: ArgSite<'_>, expected: &Ty, arg_ty: &Ty) {
        let ArgSite { fn_name, param_name } = site;
        let mut diag = super::err(
            format!(
                "argument '{}' expects {} but got {}: an effect fn value cannot fill a plain fn slot",
                param_name,
                expected.display(),
                arg_ty.display()
            ),
            format!(
                "The value runs effects and returns the effect carrier, so a plain `{}` slot cannot call it. \
                 Either make the slot an effect slot — `{}: effect (A) -> B` — in an `effect fn`, or pass a \
                 lambda that handles the error: `(x) => f(x) ?? fallback`.",
                expected.display(),
                param_name
            ),
            format!("call to {}()", fn_name),
        )
        .with_code("E005");
        if let Some((line, col)) = self.env.fn_decl_span_in(&sym(fn_name), self.current_module_prefix.as_deref()) {
            diag = diag.with_secondary(line, Some(col), format!("fn {}() defined here", fn_name));
        }
        self.emit(diag);
    }

    fn effect_slot_accepts(&self, expected: &Ty, actual: &Ty) -> bool {
        let fits = |e: &Ty, a: &Ty| {
            let (e, a) = (self.env.resolve_named(e), self.env.resolve_named(a));
            !types_mismatch(&e, &a) || self.effect_slot_accepts(&e, &a)
        };
        match (expected, actual) {
            (Ty::Applied(ei, ea), Ty::Applied(ai, aa)) if ei == ai && ea.len() == aa.len() => {
                return ea.iter().zip(aa.iter()).all(|(e, a)| fits(e, a));
            }
            (Ty::Tuple(ea), Ty::Tuple(aa)) if ea.len() == aa.len() => {
                return ea.iter().zip(aa.iter()).all(|(e, a)| fits(e, a));
            }
            (Ty::Fn { params: ep, ret: er, is_effect: false }, Ty::Fn { params: ap, ret: ar, is_effect: false })
                if ep.len() == ap.len() =>
            {
                return ep.iter().zip(ap.iter()).all(|(e, a)| fits(e, a)) && fits(er, ar);
            }
            _ => {}
        }
        let Ty::Fn { params: ep, ret: er, is_effect: true } = expected else {
            return false;
        };
        let Ty::Fn { params: ap, ret: ar, .. } = actual else { return false };
        if ep.len() != ap.len() {
            return false;
        }
        let params_ok = ep.iter().zip(ap.iter()).all(|(e, a)| {
            !types_mismatch(&self.env.resolve_named(e), &self.env.resolve_named(a))
        });
        if !params_ok {
            return false;
        }
        match self.env.resolve_named(ar) {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, args)
                if args.len() == 2 =>
            {
                !types_mismatch(&self.env.resolve_named(er), &self.env.resolve_named(&args[0]))
                    && matches!(self.env.resolve_named(&args[1]), Ty::String)
            }
            _ => false,
        }
    }

    fn call_arg_mismatch_hint(&self, fn_name: &str, tys: MismatchTys<'_>, float_sibling: Option<&'static str>) -> String {
        if let Some(sib) = float_sibling {
            return format!(
                "`{}` is Int-only. For Floats use `{}(x)`, which preserves the Float — \
                 not `int.from_saturating`, which truncates",
                fn_name, sib
            );
        }
        regex_pattern_hint(fn_name, tys)
            .or_else(|| self.narrowed_try_hint(tys))
            .or_else(|| self.likely_typevar_hint(fn_name, tys))
            .or_else(|| unwrap_family_hint(fn_name, tys))
            .or_else(|| wrapped_into_plain_hint(tys))
            .unwrap_or_else(|| Self::hint_with_conversion("Fix the argument type", tys.expected, tys.arg))
    }

    fn narrowed_try_hint(&self, tys: MismatchTys<'_>) -> Option<String> {
        let inner = tys.arg_resolved.option_inner()?;
        if types_mismatch(tys.expected_resolved, &inner) || !self.arg_is_try_postfix() {
            return None;
        }
        Some("`?` converts a Result to an Option — it is not error propagation. \
              `!` is the propagating unwrap (valid in an effect fn body, a test \
              block, or a fn returning Result/Option): replace the `?` with `!`; \
              or `?? fallback` supplies a default, `match` handles ok/err"
            .to_string())
    }

    fn likely_typevar_hint(&self, fn_name: &str, tys: MismatchTys<'_>) -> Option<String> {
        let Ty::Named(name, args) = tys.expected else { return None };
        let n = name.as_str();
        let callee_is_stdlib = fn_name
            .split_once('.')
            .map_or(false, |(m, f)| crate::stdlib::lookup_sig(m, f).is_some());
        let is_known_builtin = n == "Value"
            || almide_lang::stdlib_info::runtime_backed_type_owner(n).is_some();
        let is_likely_typevar = args.is_empty()
            && !n.is_empty()
            && n.chars().next().map(|c| c.is_ascii_uppercase()).unwrap_or(false)
            && !self.env.types.contains_key(name)
            && !self.env.constructors.contains_key(name)
            && !callee_is_stdlib
            && !is_known_builtin;
        is_likely_typevar.then(|| {
            format!("'{}' is not a known type. To use it as a type parameter, declare it: fn {}[{}](...)", n, fn_name, n)
        })
    }

    fn emit_call_arg_mismatch(
        &mut self, site: ArgSite<'_>, expected: &Ty, arg_ty: &Ty,
        expected_resolved: &Ty, arg_resolved: &Ty,
    ) {
        let ArgSite { fn_name, param_name } = site;
        let float_sibling = if matches!(arg_resolved, Ty::Float)
            && matches!(expected_resolved, Ty::Int)
        {
            Self::math_float_sibling(fn_name)
        } else {
            None
        };
        let tys = MismatchTys { expected, arg: arg_ty, expected_resolved, arg_resolved };
        let stdlib_sibling = if float_sibling.is_none() { self.stdlib_sibling_rewrite(tys) } else { None };
        let hint = match &stdlib_sibling {
            Some((hint, _)) => hint.clone(),
            None => self.call_arg_mismatch_hint(fn_name, tys, float_sibling),
        };
        let hint = match (expected_resolved, arg_resolved) {
            (Ty::Fn { ret: er, .. }, Ty::Fn { ret: ar, .. })
                if !er.is_result() && ar.is_result() =>
            {
                format!(
                    "The callback is FALLIBLE (`(A) -> Result[..]`) but the slot is total. \
                     Either declare the slot fallible — `{}: (A) -> B!` — and consume the \
                     Result in the HOF body, or handle the error inside the lambda \
                     (`?? fallback` / match). These stdlib HOFs accept a fallible callback \
                     natively (first-err short-circuit): {}; plain-slot transparency for user \
                     HOFs is #1108 Phase 2b-iii.",
                    param_name,
                    almide_lang::fallible_hofs::summary()
                )
            }
            _ => hint,
        };
        let mut diag = super::err(
            format!("argument '{}' expects {} but got {}", param_name, expected.display(), arg_ty.display()),
            hint,
            format!("call to {}()", fn_name)).with_code("E005");
        if let Some((line, col)) = self.env.fn_decl_span_in(&sym(fn_name), self.current_module_prefix.as_deref()) {
            diag = diag.with_secondary(line, Some(col), format!("fn {}() defined here", fn_name));
        }
        if let Some((_, fixed)) = &stdlib_sibling {
            diag = diag.with_try(format!("// Try:\n{}", fixed));
        } else
        if float_sibling.is_none() {
            if let Some(span) = self.current_span {
                if let Some((_, template)) = Self::conversion_template(expected, arg_ty) {
                    if let Some(src) = self.source_slice(span) {
                        let fixed = template.replace("{}", &src);
                        diag = diag.with_try(format!("// Try:\n{}", fixed));
                    }
                }
            }
        }
        self.emit(diag);
    }
    fn stdlib_sibling_rewrite(&self, tys: MismatchTys<'_>) -> Option<(String, String)> {
        let is_ident = |s: &str| {
            !s.is_empty()
                && s.chars().next().map_or(false, |c| c.is_ascii_alphabetic() || c == '_')
                && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
        };
        let through_postfix = |span: crate::ast::Span| -> Option<(String, bool)> {
            let text = self.source_slice(span)?;
            match text.trim() {
                "!" => {
                    let inner = *self.postfix_inner_spans.get(&(span.line, span.col, span.end_col))?;
                    Some((self.source_slice(inner)?, true))
                }
                "?" => None,
                t => Some((t.to_string(), false)),
            }
        };
        let arg_span = self.current_span?;
        let (arg_text, arg_unwrapped) = through_postfix(arg_span)?;
        let (call_text, unwrapped, bound_name) = if is_ident(arg_text.trim()) {
            let name = arg_text.trim().to_string();
            let span = self.env.let_origin(&name)?;
            let (text, unwrapped) = through_postfix(span)?;
            (text, unwrapped, Some(name))
        } else {
            (arg_text, arg_unwrapped, None)
        };
        let call = call_text.trim();
        let (head, rest) = call.split_once('(')?;
        if !rest.ends_with(')') {
            return None;
        }
        let (module, func) = head.split_once('.')?;
        if !is_ident(module) || !is_ident(func) {
            return None;
        }
        let origin = crate::stdlib::lookup_sig(module, func)?;
        let through = |ret: &Ty| -> Option<Ty> {
            if unwrapped { ret.result_ok_ty().or_else(|| ret.option_inner()) } else { Some(ret.clone()) }
        };
        let origin_view = self.env.resolve_named(&through(&origin.ret)?);
        if types_mismatch(&origin_view, tys.arg_resolved) {
            return None;
        }
        let same_stem = |a: &str, b: &str| {
            a.starts_with(b) && a[b.len()..].starts_with('_')
                || b.starts_with(a) && b[a.len()..].starts_with('_')
        };
        let mut siblings = crate::stdlib::module_functions_current(module);
        siblings.sort_unstable();
        for name in siblings {
            if name == func || !same_stem(name, func) {
                continue;
            }
            let Some(sig) = crate::stdlib::lookup_sig(module, name) else { continue };
            if sig.params.len() != origin.params.len() {
                continue;
            }
            let Some(view) = through(&sig.ret) else { continue };
            if types_mismatch(tys.expected_resolved, &self.env.resolve_named(&view)) {
                continue;
            }
            let renamed = format!("{module}.{name}({rest}{}", if unwrapped { "!" } else { "" });
            let (hint, fixed) = match &bound_name {
                Some(b) => (
                    format!(
                        "`{b}` came from `{module}.{func}`, which returns {} — `{module}.{name}` returns {}, which is what this argument expects",
                        origin.ret.display(), sig.ret.display()
                    ),
                    format!("let {b} = {renamed}"),
                ),
                None => (
                    format!(
                        "`{module}.{func}` returns {} — `{module}.{name}` returns {}, which is what this argument expects",
                        origin.ret.display(), sig.ret.display()
                    ),
                    renamed,
                ),
            };
            return Some((hint, fixed));
        }
        None
    }

    fn arg_is_try_postfix(&self) -> bool {
        self.current_span
            .and_then(|sp| self.source_slice(sp))
            .map_or(false, |src| {
                let t = src.trim_end();
                t.ends_with('?') && !t.ends_with("??")
            })
    }
    pub(super) fn substitute_self_in_ty(&self, ty: &Ty, replacement: &Ty) -> Ty {
        match ty {
            Ty::TypeVar(name) if name == "Self" => replacement.clone(),
            _ => ty.map_children(&|child| self.substitute_self_in_ty(child, replacement)),
        }
    }
}

#[derive(Copy, Clone)]
struct MismatchTys<'a> {
    expected: &'a Ty,
    arg: &'a Ty,
    expected_resolved: &'a Ty,
    arg_resolved: &'a Ty,
}

fn unwrap_family_hint(fn_name: &str, tys: MismatchTys<'_>) -> Option<String> {
    let unwrap_family = matches!(fn_name,
        "option.unwrap_or" | "option.unwrap_or_else" | "option.unwrap"
        | "result.unwrap_or" | "result.unwrap_or_else" | "result.unwrap");
    if unwrap_family
        && (tys.expected.is_option() || tys.expected.is_result())
        && !tys.arg.is_option() && !tys.arg.is_result() && !tys.arg.is_unresolved()
    {
        return Some(format!(
            "nothing to unwrap — the value is already {}. In an effect fn, a \
             Result-returning call is auto-propagated (`?`), so its value arrives \
             unwrapped; for a fallback, apply `?? <default>` to the producing call instead",
            tys.arg.display()));
    }
    None
}

fn regex_pattern_hint(fn_name: &str, tys: MismatchTys<'_>) -> Option<String> {
    let expected = tys.expected.display();
    (fn_name.starts_with("regex.") && matches!(tys.arg_resolved, Ty::String) && expected.contains("Regex"))
        .then(|| "a regex operation takes a Regex, made once from the pattern: `regex.find(regex.new(\"[0-9]+\"), s)`; a pattern built at run time goes through `regex.compile`, and the subject goes second, never piped into the pattern's place".to_string())
}

fn wrapped_into_plain_hint(tys: MismatchTys<'_>) -> Option<String> {
    if tys.arg.is_result() && !tys.expected.is_result() && !tys.expected.is_unresolved() {
        return Some(format!(
            "the argument is a {} — unwrap it first: `!` propagates the error \
             (effect fn body), `?? fallback` supplies a default, or `match` \
             handles ok/err",
            tys.arg.display()));
    }
    if tys.arg_resolved.is_option() && !tys.expected_resolved.is_option() && !tys.expected_resolved.is_unresolved() {
        return Some(format!(
            "the argument is an {} — unwrap it first: `?? fallback` supplies \
             a default, or `match` handles the none case",
            tys.arg.display()));
    }
    None
}
