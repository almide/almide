use std::collections::HashMap;
use almide_lang::ast;
use almide_lang::ast::ExprKind;
use almide_base::intern::{Sym, sym};
use crate::types::Ty;
use super::types::resolve_ty;
use super::Checker;
pub(crate) use super::builtin_calls::{builtin_module_for_type, types_mismatch};
#[derive(Debug, Clone)]
pub(crate) struct DeferredBoundSite {
    /// The callee as written at the call.
    pub callee: String,
    pub sig: crate::types::FnSig,
    /// The call's generic bindings (inference vars intact).
    pub bindings: HashMap<Sym, Ty>,
    /// The bounded parameters that were open at the call.
    pub tvs: Vec<Sym>,
    pub span: Option<ast::Span>,
}

fn is_open_infer_var(t: &Ty) -> bool {
    matches!(t, Ty::TypeVar(n) if n.as_str().starts_with('?'))
}

pub(crate) fn subst_ty(ty: &Ty, subst: &HashMap<Sym, Ty>) -> Ty {
    match ty {
        Ty::TypeVar(name) => subst.get(name).cloned().unwrap_or_else(|| ty.clone()),
        Ty::Applied(id, args) => Ty::Applied(id.clone(), args.iter().map(|a| subst_ty(a, subst)).collect()),
        Ty::Named(name, args) => Ty::Named(*name, args.iter().map(|a| subst_ty(a, subst)).collect()),
        Ty::Fn { is_effect: _, params, ret } => Ty::Fn { is_effect: false, params: params.iter().map(|p| subst_ty(p, subst)).collect(), ret: Box::new(subst_ty(ret, subst)) },
        Ty::Tuple(elems) => Ty::Tuple(elems.iter().map(|e| subst_ty(e, subst)).collect()),
        Ty::Record { fields } => Ty::Record { fields: fields.iter().map(|(n, t)| (*n, subst_ty(t, subst))).collect() },
        _ => ty.clone(),
    }
}

#[derive(Copy, Clone)]
pub(crate) struct CheckedArgs<'a> {
    pub arg_tys: &'a [Ty],
    /// Realigned inference types for a named call; a `None` slot was filled from
    /// a default and gets no constraint.
    pub aligned_raw: &'a Option<Vec<Option<Ty>>>,
    /// Which parameters already reported E005, so E001 is not also emitted.
    pub e005_fired: &'a [bool],
}

#[derive(Copy, Clone)]
pub(crate) struct ArgSite<'a> {
    pub fn_name: &'a str,
    pub param_name: &'a Sym,
}

impl Checker {
    pub(crate) fn report_ambiguous_ctor(&mut self, name: &str) -> bool {
        let key = sym(name);
        if self.env.ctor_owned_by(&key, self.current_module_prefix.as_deref()) {
            return false;
        }
        if self.env.import_table.declared_types.contains(&key) {
            return false;
        }
        let visible = self.env.visible_ctor_candidates(&key, self.current_module_prefix.as_deref());
        if visible.len() > 1 {
            let types = visible.iter()
                .map(|(t, _)| t.as_str().to_string())
                .collect::<Vec<_>>().join(" and ");
            let qualified: Option<Vec<String>> = visible.iter()
                .map(|(_, owner)| owner.map(|o| format!("`{}.{}`", self.env.import_table.written_name_of(o).as_str(), name)))
                .collect();
            let hint = match qualified {
                Some(q) => format!("Write it qualified with its module: {}", q.join(" or ")),
                None => format!("Rename the constructor in one of them so its name is unique (a qualified `Type.{}` is not yet supported)", name),
            };
            self.emit(super::err(
                format!("ambiguous constructor '{}': declared in {}", name, types),
                hint,
                format!("constructor {}", name),
            ).with_code("E019"));
            true
        } else {
            false
        }
    }
    pub(crate) fn lookup_call_sig(&self, callee: &ast::Expr) -> Option<crate::types::FnSig> {
        match &callee.kind {
            ExprKind::Ident { name, .. } => {
                self.env.functions.get(&sym(name)).cloned()
            }
            ExprKind::Member { object, field, .. } => {
                let module = match &object.kind {
                    ExprKind::Ident { name, .. } => name.as_str(),
                    _ => return None,
                };
                let canonical = self.env.import_table.resolve(module)
                    .map(|s| s.as_str().to_string())
                    .unwrap_or_else(|| module.to_string());
                let key = format!("{}.{}", canonical, field);
                self.env.functions.get(&sym(&key)).cloned()
                    .or_else(|| crate::stdlib::lookup_sig(&canonical, field))
            }
            _ => None,
        }
    }
    pub(crate) fn check_call_with_type_args(&mut self, callee: &mut ast::Expr, args: &mut [ast::Expr], type_args: Option<&[Ty]>, receiver: Option<Ty>) -> Ty {
        self.warn_if_deprecated(callee);
        self.reject_unopted_memory_unsafe_callee(callee);
        if let [argument] = args {
            self.reject_exit_literal(callee, argument);
        }
        let (call_sig, bindings) = match (&receiver, &callee.kind) {
            (Some(ty), ExprKind::Member { field, .. }) => self.method_sig_after_receiver(ty, field),
            _ => (self.lookup_call_sig(callee), HashMap::new()),
        };
        let mut arg_tys = self.infer_call_arg_tys(callee, args, &call_sig, bindings);
        let callee_span_snapshot = callee.span;
        let callee_id = callee.id;
        match &mut callee.kind {
            ExprKind::Ident { name, .. } => {
                let name = name.clone();
                self.note_value_callee(callee_id, &name);
                if self.env.lookup_var(&name).is_some() {
                    let _ = self.infer_expr(callee);
                    self.record_local_call(&name);
                }
                self.arg_spans = args.iter().map(|a| a.span).collect();
                self.check_effect_alias_call(&name);
                let local_fn_ty = self.env.lookup_var(&name)
                    .map(|t| super::types::resolve_ty_keeping_literals(t, &self.uf))
                    .filter(|t| matches!(t, Ty::Fn { .. }));
                if let Some(t) = local_fn_ty {
                    if let Some(ret) = self.call_fn_typed_local(&name, &t, &arg_tys) {
                        return ret;
                    }
                }
                self.strip_builtin_effect_args(name.as_str(), args, &mut arg_tys);
                let ret = self.check_named_call_spanned(&name, &arg_tys, type_args, callee_span_snapshot);
                let arg_refs: Vec<&ast::Expr> = args.iter().collect();
                self.validate_mut_args(&name, &arg_refs);
                ret
            }
            ExprKind::TypeName { name, .. } => {
                let name = name.clone();
                self.check_type_name_call(name.as_str(), &arg_tys)
            }
            ExprKind::Member { object, field, .. } => {
                self.member_call_type_args = type_args.map(<[Ty]>::to_vec);
                self.known_receiver = receiver;
                self.check_call_target_member(object, field, args, &arg_tys, callee_span_snapshot)
            }
            _ => {
                let ct = self.infer_expr(callee);
                if let Some(ty) = self.report_uncallable_callee(callee, &ct) {
                    return ty;
                }
                if let Ty::Fn { params, .. } = resolve_ty(&ct, &self.uf) {
                    self.check_effect_fn_args(args, Some(&params));
                }
                if let Ty::Fn { is_effect: true, params, ret } = resolve_ty(&ct, &self.uf) {
                    if !self.env.can_call_effect {
                        self.emit(super::err(
                            "cannot call an effect function value from a pure context".to_string(),
                            "Mark the enclosing function as `effect fn`".to_string(),
                            "call to a computed function value".to_string()).with_code("E006"));
                    }
                    for (aty, pty) in arg_tys.iter().zip(params.iter()) {
                        self.constrain(pty.clone(), aty.clone(), "function call");
                    }
                    return Ty::result(*ret, Ty::String);
                }
                let ret = self.fresh_var();
                self.constrain(ct, Ty::Fn { is_effect: false, params: arg_tys.to_vec(), ret: Box::new(ret.clone()) }, "function call");
                ret
            }
        }
    }
    pub(crate) fn infer_call_arg_tys(&mut self, callee: &ast::Expr, args: &mut [ast::Expr], call_sig: &Option<crate::types::FnSig>, mut bindings: HashMap<Sym, Ty>) -> Vec<Ty> {
        let seeds = self.bindings_from_expected_ret(call_sig.as_ref());
        let mut tys: Vec<Ty> = vec![Ty::Unknown; args.len()];
        for i in self.arg_inference_order(args, call_sig.as_ref(), &bindings) {
            let a = &mut args[i];
            if let Some(sig) = call_sig.as_ref() {
                self.regroup_tuple_lambda_arg(a, sig, i, &bindings);
            }
            let pinned = if is_lambda_arg(a) {
                call_sig.as_ref().and_then(|sig| self.lambda_pin_for_arg(sig, i, &bindings))
            } else { None };
            let prev_hint = self.lambda_arg_hint.take();
            self.lambda_arg_hint = pinned;
            let prev_slot_effect = self.lambda_slot_effect;
            self.lambda_slot_effect = if is_lambda_arg(a) {
                call_sig.as_ref().and_then(|sig| sig.params.get(i)).is_some_and(
                    |(_, pty)| matches!(pty, Ty::Fn { is_effect: true, .. }),
                )
            } else {
                false
            };
            let prev_ret_expect = self.lambda_ret_expect.take();
            if is_lambda_arg(a)
                && let Some((_, Ty::Fn { ret, .. })) = call_sig.as_ref().and_then(|sig| sig.params.get(i))
            {
                self.lambda_ret_expect = Some((**ret).clone());
            }
            let slot_source = if is_lambda_arg(a) {
                call_sig.as_ref().and_then(|sig| sig.params.get(i))
                    .and_then(|(name, pty)| super::lambda_channel::slot_source(name, pty))
            } else { None };
            let prev_slot_source = self.swap_pending_lambda_source(slot_source);
            let prev_list_expect = self.list_elem_expect.take();
            if matches!(a.kind, ExprKind::List { .. })
                && let Some((_, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, e))) =
                    call_sig.as_ref().and_then(|sig| sig.params.get(i))
                && matches!(e.first(), Some(Ty::Fn { .. }))
            {
                self.list_elem_expect = e.first().cloned();
            }
            if let Some((_, pty)) = call_sig.as_ref().and_then(|sig| sig.params.get(i)) {
                let view = self.expected_bindings_view(&seeds, &bindings);
                self.expect_expr(a, &crate::types::substitute(pty, &view));
            } else if let ExprKind::TypeName { name } | ExprKind::Ident { name } = &callee.kind {
                self.expect_constructor_arg(*name, i, a);
            }
            let slot = Self::fn_value_slot_for_arg(a, call_sig, i, &bindings);
            let prev_fn_slot = std::mem::replace(&mut self.fn_value_slot, slot);
            let aty = self.infer_expr(a);
            self.fn_value_slot = prev_fn_slot;
            self.list_elem_expect = prev_list_expect;
            self.swap_pending_lambda_source(prev_slot_source);
            self.lambda_ret_expect = prev_ret_expect;
            self.lambda_slot_effect = prev_slot_effect;
            self.lambda_arg_hint = prev_hint;
            self.enqueue_ctor_arg_unresolved(a, &aty);
            self.pin_arg_literal_context(callee, call_sig, i, a);
            if let Some(sig) = call_sig {
                if let Some((_, pty)) = sig.params.get(i) {
                    let apart = self.caller_letters_apart_from(sig);
                    let written = super::types::resolve_ty_keeping_literals(&aty, &self.uf);
                    Self::unify_apart(pty, &written, &apart, &mut bindings);
                }
            }
            tys[i] = aty;
        }
        tys
    }

    fn arg_inference_order(&self, args: &[ast::Expr], sig: Option<&crate::types::FnSig>, bindings: &HashMap<Sym, Ty>) -> Vec<usize> {
        let waits = |i: usize| {
            is_lambda_arg(&args[i])
                && sig.and_then(|sig| self.lambda_pin_for_arg(sig, i, bindings)).is_some_and(|pin| pin.iter().any(Option::is_none))
        };
        let (late, mut order): (Vec<usize>, Vec<usize>) = (0..args.len()).partition(|&i| waits(i));
        order.extend(late);
        order
    }

    fn regroup_tuple_lambda_arg(&mut self, a: &mut ast::Expr, sig: &crate::types::FnSig, i: usize, bindings: &HashMap<Sym, Ty>) {
        let Some((_, pty)) = sig.params.get(i) else { return };
        let Ty::Fn { params: slot, .. } = crate::types::substitute(pty, bindings) else { return };
        let arities: Vec<usize> = slot.iter().map(|t| match resolve_ty(t, &self.uf) {
            Ty::Tuple(es) if es.len() >= 2 => es.len(),
            _ => 1,
        }).collect();
        let span = a.span;
        let Some(params) = lambda_params_mut(a) else { return };
        if params.len() <= slot.len()
            || arities.iter().sum::<usize>() != params.len()
            || params.iter().any(|p| p.tuple_names.is_some() || p.ty.is_some())
        {
            return;
        }
        let mut flat = std::mem::take(params).into_iter();
        let mut grouped: Vec<ast::LambdaParam> = Vec::with_capacity(arities.len());
        for &n in &arities {
            if n == 1 {
                grouped.extend(flat.next());
            } else {
                let names: Vec<Sym> = flat.by_ref().take(n).map(|p| p.name).collect();
                grouped.push(ast::LambdaParam { name: names[0], tuple_names: Some(names), ty: None });
            }
        }
        let spelled = grouped.iter().map(|p| match &p.tuple_names {
            Some(ns) => format!("({})", ns.iter().map(|n| n.as_str()).collect::<Vec<_>>().join(", ")),
            None => p.name.as_str().to_string(),
        }).collect::<Vec<_>>().join(", ");
        *params = grouped;
        if slot.len() == 1 {
            return;
        }
        let saved = self.current_span;
        if span.is_some() {
            self.current_span = span;
        }
        self.emit(super::err(
            format!(
                "this callback takes {} parameter(s), and the lambda spells a tuple parameter's elements as separate parameters",
                slot.len()
            ),
            format!(
                "a tuple parameter is one parenthesized pattern: rewrite as `({spelled}) => …` (the flat `(acc, k, v)` callback of `map.fold` was removed at dialect epoch 15)"
            ),
            "lambda argument".to_string(),
        ).with_code("E004"));
        self.current_span = saved;
    }

    fn fn_value_slot_for_arg(a: &ast::Expr, call_sig: &Option<crate::types::FnSig>, i: usize, bindings: &HashMap<Sym, Ty>) -> Option<Ty> {
        if !matches!(a.kind, ExprKind::Ident { .. } | ExprKind::Member { .. }) {
            return None;
        }
        let (_, pty) = call_sig.as_ref()?.params.get(i)?;
        Some(crate::types::substitute(pty, bindings)).filter(|t| matches!(t, Ty::Fn { .. }))
    }

    fn lambda_pin_for_arg(&self, sig: &crate::types::FnSig, i: usize, bindings: &HashMap<Sym, Ty>) -> Option<Vec<Option<Ty>>> {
        let (_, pty) = sig.params.get(i)?;
        let pty = crate::types::substitute(pty, bindings);
        let Ty::Fn { params, .. } = pty else { return None };
        let unbound: std::collections::HashSet<Sym> = sig.generics.iter().copied()
            .filter(|g| !bindings.contains_key(g))
            .filter(|g| !matches!(self.env.types.get(g), Some(Ty::TypeVar(n)) if n == g))
            .collect();
        let mentions_unbound = |t: &Ty| -> bool {
            let hit = |t: &Ty| matches!(t, Ty::TypeVar(n) if unbound.contains(n));
            if hit(t) {
                return true;
            }
            t.any_child_recursive(&hit)
        };
        Some(params.into_iter()
            .map(|t| if mentions_unbound(&t) { None } else { Some(t) })
            .collect::<Vec<Option<Ty>>>())
    }

    fn enqueue_ctor_arg_unresolved(&mut self, a: &ast::Expr, aty: &Ty) {
        if matches!(
            a.kind,
            ExprKind::None | ExprKind::Some { .. } | ExprKind::Ok { .. } | ExprKind::Err { .. }
                | ExprKind::TypeName { .. }
        ) {
            self.deferred_unresolved_binding_checks.push(crate::check::UnresolvedBindingSite {
                ty: aty.clone(),
                name: None,
                span: a.span,
            });
        }
    }

    fn pin_arg_literal_context(&mut self, callee: &ast::Expr, call_sig: &Option<crate::types::FnSig>, i: usize, a: &ast::Expr) {
        if let Some(sig) = call_sig {
            if let Some((_, pty)) = sig.params.get(i) {
                self.record_int_literal_context(a, pty);
            }
            return;
        }
        let ctor_name: Option<String> = match &callee.kind {
            ExprKind::Ident { name, .. } => Some(name.as_str().to_string()),
            ExprKind::TypeName { name, .. } => Some(name.as_str().to_string()),
            _ => None,
        };
        if let Some(n) = ctor_name {
            if let Some((_, case)) = self.env.lookup_ctor_in(&sym(&n), self.current_module_prefix.as_deref()) {
                if let crate::types::VariantPayload::Tuple(expected) = &case.payload {
                    if let Some(ety) = expected.get(i) {
                        let ety = ety.clone();
                        self.record_int_literal_context(a, &ety);
                    }
                }
            }
        }
    }

    pub(crate) fn check_named_call(&mut self, name: &str, arg_tys: &[Ty]) -> Ty {
        self.check_named_call_with_type_args(name, arg_tys, None)
    }
    pub(crate) fn check_named_call_spanned(
        &mut self,
        name: &str,
        arg_tys: &[Ty],
        type_args: Option<&[Ty]>,
        callee_span: Option<ast::Span>,
    ) -> Ty {
        let prev = self.callee_span_hint.take();
        self.callee_span_hint = callee_span;
        let ty = self.check_named_call_with_type_args(name, arg_tys, type_args);
        self.callee_span_hint = prev;
        ty
    }
    fn resolve_call_sig_and_import(&self, name: &str) -> (Option<crate::types::FnSig>, Option<String>) {
        let qualified_via_direct = self.env.import_table.resolve_direct(name);
        let resolved_name = if let Some((module, func)) = name.split_once('.') {
            if let Some(canonical) = self.env.import_table.resolve(module) {
                Some(format!("{}.{}", canonical.as_str(), func))
            } else {
                None
            }
        } else {
            None
        };
        if let (Some(p), Some((ty, _))) = (&self.current_module_prefix, name.split_once('.'))
            && almide_base::names::is_type_side_name(ty)
        {
            let own = sym(&format!("{}.{}", p, name));
            if !self.env.explicit_convention_fns.contains(&own)
                && let Some(sig) = self.env.functions.get(&own)
            {
                return (Some(sig.clone()), None);
            }
        }
        let declares_it_itself = match (&self.current_module_prefix, name.contains('.')) {
            (Some(p), false) => self.env.functions.contains_key(&sym(&format!("{}.{}", p, name))),
            _ => true,
        };
        if !declares_it_itself
            && let Some(q) = qualified_via_direct.as_ref()
            && let Some(sig) = self.env.functions.get(&sym(q)).cloned()
        {
            return (Some(sig), qualified_via_direct);
        }
        let sig = self.env.def_map.get(&sym(name))
            .and_then(|_did| self.env.functions.get(&sym(name)).cloned())
            .or_else(|| {
                if let Some(ref rn) = resolved_name {
                    self.env.def_map.get(&sym(rn))
                        .and_then(|_did| self.env.functions.get(&sym(rn)).cloned())
                        .or_else(|| self.env.functions.get(&sym(rn)).cloned())
                } else {
                    None
                }
            })
            .or_else(|| self.env.functions.get(&sym(name)).cloned())
            .or_else(|| {
                let (module, func) = name.split_once('.')?;
                crate::stdlib::lookup_sig(module, func)
            }).or_else(|| {
                let q = qualified_via_direct.as_ref()?;
                let (module, func) = q.split_once('.')?;
                crate::stdlib::lookup_sig(module, func)
                    .or_else(|| self.env.functions.get(&sym(q)).cloned())
            });
        (sig, qualified_via_direct)
    }
    pub(crate) fn check_named_call_with_type_args(&mut self, name: &str, arg_tys: &[Ty], type_args: Option<&[Ty]>) -> Ty {
        self.record_purity_call(name);
        if let Some(ty) = self.check_builtin_call(name, arg_tys) {
            return ty;
        }

        let (sig, qualified_via_direct) = self.resolve_call_sig_and_import(name);

        if qualified_via_direct.is_some() {
            if let Some(module) = self.env.import_table.direct.get(&sym(name)).copied() {
                self.env.import_table.used.insert(module);
            }
        }

        let Some(sig) = sig else {
            return self.check_unresolved_named_call(name, arg_tys);
        };
        let call_span = self.current_span;

        self.last_mut_params = self.mut_arg_positions(&sig);
        self.last_own_params = sig.own_params.clone();

        self.check_effect_isolation(name, &sig);
        if sig.is_effect && !sig.ret.is_result() && let Some(s) = self.current_span {
            self.effect_call_spans.insert((s.line, s.col, s.end_col));
        }
        if sig.is_effect && sig.ret.option_inner().is_some() {
            self.note_effect_option_call();
        }
        self.check_arg_count(name, &sig, arg_tys);

        let (mut bindings, concrete_args, aligned_raw) = self.build_call_bindings(&sig, arg_tys, type_args);
        let e005_fired = self.unify_call_args(name, &sig, &concrete_args, &mut bindings);
        self.keep_literals_in_bindings(&sig, arg_tys, &aligned_raw, &mut bindings);

        for g in &sig.generics {
            bindings.entry(*g).or_insert_with(|| self.fresh_var());
        }
        self.defer_type_param_check(name, &sig.generics, &bindings, arg_tys);
        self.defer_capability_checks(qualified_via_direct.as_deref().unwrap_or(name), &sig, &bindings, call_span);

        if !sig.generics.is_empty()
            && let Some(callee) = self.generic_call_key(name, qualified_via_direct.as_deref())
        {
            self.deferred_generic_calls.push(super::DeferredGenericCall {
                callee,
                bindings: bindings.clone(),
                span: self.current_span,
                caller: self.current_fn.as_ref()
                    .filter(|(_, gs)| !gs.is_empty())
                    .map(|(k, _)| *k),
                call_span: self.call_span_hint.or(self.current_span),
            });
        }

        self.check_protocol_bounds(name, &sig, &bindings);
        self.defer_input_sink_checks(name, qualified_via_direct.as_deref(), &bindings);
        self.propagate_call_arg_types(name, &sig, CheckedArgs {
            arg_tys, aligned_raw: &aligned_raw, e005_fired: &e005_fired,
        }, &bindings);

        self.finalize_call_return_ty(name, &sig, bindings)
    }
    fn defer_capability_checks(&mut self, qualified: &str, sig: &crate::types::FnSig, bindings: &HashMap<Sym, Ty>, span: Option<crate::ast::Span>) {
        use almide_lang::capability_bounds::{self, Cap};
        let Some((module, func)) = qualified.split_once('.') else { return };
        for bound in capability_bounds::of(module, func) {
            let Some(g) = sig.generics.get(bound.generic) else { continue };
            let Some(binding) = bindings.get(g) else { continue };
            match bound.cap {
                Cap::Eq if !Self::sig_keys_on(sig, *g) => {
                    let in_fn = self.generic_fn_key();
                    self.deferred_eq_checks.push(super::EqSite { ty: binding.clone(), span, what: format!("{qualified}()"), in_fn, generic_compare: true });
                }
                Cap::Eq => {
                    if let Some(in_fn) = self.generic_fn_key() {
                        self.deferred_map_key_checks.push((binding.clone(), span, Some(in_fn)));
                    }
                }
                Cap::Ord => self.deferred_ord_elem_checks.push((binding.clone(), span, qualified.to_string())),
            }
        }
    }
    fn sig_keys_on(sig: &crate::types::FnSig, g: Sym) -> bool {
        use almide_lang::types::TypeConstructorId::{Map, Set};
        fn walk(t: &Ty, g: Sym) -> bool {
            match t {
                Ty::Applied(Map | Set, args) if matches!(args.first(), Some(Ty::TypeVar(n)) if *n == g) => true,
                _ => t.children().iter().any(|c| walk(c, g)),
            }
        }
        sig.params.iter().map(|(_, t)| t).chain(std::iter::once(&sig.ret)).any(|t| walk(t, g))
    }
    pub(crate) fn check_effect_isolation(&mut self, name: &str, sig: &crate::types::FnSig) {
        if sig.is_effect && !self.env.can_call_effect {
            self.report_effect_isolation(name, None);
        }
    }

    pub(crate) fn check_effect_isolation_via_bound(&mut self, name: &str) {
        if !self.env.can_call_effect {
            self.report_effect_isolation(name, None);
        }
    }

    pub(crate) fn report_effect_isolation(&mut self, name: &str, via: Option<&str>) {
        let (msg, hint) = match self.env.metered_region {
            Some("fan.min") => (
                format!("cannot call effect function '{name}' inside a fan.min region"),
                "fan.min over compute.ms(...) picks the arm that computes least, so its arms are PURE. \
                 Run the effect before the region and pass the value in. To take the first arm to succeed in real time, give it duration.ms(...): \
                 those arms may call effect functions"
                    .to_string(),
            ),
            Some(region) => (
                format!("cannot call effect function '{}' inside a {} region", name, region),
                format!(
                    "{region} meters deterministic computation, so its body is PURE. \
                     Run the effect before the region and pass the value in"
                ),
            ),
            None if self.env.lambda_depth > 0 => (
                format!("cannot call effect function '{}' from a pure function", name),
                "A lambda inherits its context's effect capability — mark the enclosing \
                 function as `effect fn`"
                    .to_string(),
            ),
            None => (
                format!("cannot call effect function '{}' from a pure function", name),
                argv_reader_hint(name).unwrap_or_else(|| super::effect_isolation_cascade::GENERIC_HINT.to_string()),
            ),
        };
        let (msg, context) = match via {
            Some(alias) => (format!("{} (through `{}`, which holds it)", msg, alias), format!("call to {}()", alias)),
            None => (msg, format!("call to {}()", name)),
        };
        let mut diag = super::err(msg, hint, context).with_code("E006");
        if let Some((line, col)) = self.env.fn_decl_span_in(&sym(name), self.current_module_prefix.as_deref()) {
            diag = diag.with_secondary(line, Some(col), format!("'{}' declared as effect fn here", name));
        }
        self.emit(diag);
        if self.env.metered_region.is_none() && self.env.lambda_depth == 0 && self.current_fn.is_some() {
            self.defer_isolation_hint(self.diagnostics.len() - 1, via.unwrap_or(name));
        }
    }
    fn check_arg_count(&mut self, name: &str, sig: &crate::types::FnSig, arg_tys: &[Ty]) {
        let min_params = self.env.fn_min_params.get(&sym(name)).copied()
            .or_else(|| name.split_once('.')
                .and_then(|(module, func)| crate::stdlib::min_params(module, func)))
            .unwrap_or(sig.params.len());
        if arg_tys.len() < min_params || arg_tys.len() > sig.params.len() {
            let placeholder = sig.params.iter()
                .map(|(pname, pty)| format!("<{}: {}>", pname.as_str(), pty.display()))
                .collect::<Vec<_>>()
                .join(", ");
            let snippet = format!(
                "// {name}() takes {n} arg(s) — you passed {got}\n\
                {name}({placeholder})",
                name = name, n = sig.params.len(), got = arg_tys.len(),
                placeholder = placeholder,
            );
            let mut diagnostic = super::err(
                format!("{}() expects {} argument(s) but got {}", name, sig.params.len(), arg_tys.len()),
                "Check the number of arguments", format!("call to {}()", name)
            ).with_code("E004").with_try(snippet);
            if let Some(receiver) = self.shadowed_receiver {
                diagnostic.hint = format!(
                    "`{r}` here is your local binding, so this is the method call \
                     `{r}.{method}(..)` on it — the receiver is the first argument and \
                     the one you wrote is the second. Drop the argument, or rename the \
                     binding so it does not shadow the `{r}` module",
                    r = receiver.as_str(),
                    method = name.split_once('.').map_or(name, |(_, f)| f),
                );
                diagnostic.clear_try();
                if let Some(span) = self.env.let_origin(receiver.as_str()) {
                    diagnostic = diagnostic.with_secondary(
                        span.line,
                        Some(1),
                        format!("`{}` bound here", receiver.as_str()),
                    );
                }
            }
            self.emit(diagnostic);
        }
    }
    fn build_call_bindings(
        &mut self, sig: &crate::types::FnSig, arg_tys: &[Ty], type_args: Option<&[Ty]>,
    ) -> (HashMap<Sym, Ty>, Vec<Ty>, Option<Vec<Option<Ty>>>) {
        let mut bindings: HashMap<Sym, Ty> = HashMap::new();
        if let Some(ta) = type_args {
            for (gname, gty) in sig.generics.iter().zip(ta.iter()) {
                bindings.insert(*gname, gty.clone());
            }
        }
        let mut concrete_args: Vec<Ty> = arg_tys.iter().map(|a| resolve_ty(a, &self.uf)).collect();
        let aligned_raw = self.realign_named_call_args(sig, arg_tys, &mut concrete_args);
        (bindings, concrete_args, aligned_raw)
    }
    fn unify_call_args(
        &mut self, name: &str, sig: &crate::types::FnSig, concrete_args: &[Ty], bindings: &mut HashMap<Sym, Ty>,
    ) -> Vec<bool> {
        let mut e005_fired: Vec<bool> = Vec::new();
        let apart = self.caller_letters_apart_from(sig);
        for (i, ((pname, pty), aty)) in sig.params.iter().zip(concrete_args.iter()).enumerate() {
            let saved_span = self.current_span;
            if let Some(sp) = self.arg_spans.get(i).copied().flatten() {
                self.current_span = Some(sp);
            }
            let site = ArgSite { fn_name: name, param_name: pname };
            let lent = Ty::Bytes;
            if matches!(pty, Ty::TypeVar(_)) && matches!(resolve_ty(aty, &self.uf), Ty::Buf | Ty::Span) && !self.in_byte_owner_module() {
                self.buf_generic_lends.push(self.arg_spans.get(i).copied().flatten());
            }
            let aty = if self.lends_buf_for_reading(name, sig, i, pty, aty) {
                &lent
            } else if self.lends_to_span(pty, aty) {
                pty
            } else if self.same_block_in_owner_module(pty, aty) {
                pty
            } else if let Some(wants_buf) = self.crosses_buf_line(pty, aty) {
                let at = self.arg_spans.get(i).copied().flatten();
                self.buf_crossings.push((at, wants_buf, Some((name.to_string(), *pname)), sig.mut_params.contains(&i)));
                pty
            } else {
                aty
            };
            let fired = self.unify_call_arg(site, pty, aty, &sig.structural_bounds, &apart, bindings);
            if !fired { self.current_span = saved_span; }
            e005_fired.push(fired);
        }
        self.arg_spans.clear();
        e005_fired
    }
    fn check_protocol_bounds(&mut self, name: &str, sig: &crate::types::FnSig, bindings: &HashMap<Sym, Ty>) {
        let open: Vec<Sym> = sig.protocol_bounds.keys()
            .filter(|tv| bindings.get(*tv).is_some_and(|b| is_open_infer_var(&resolve_ty(b, &self.uf))))
            .copied()
            .collect();
        if !open.is_empty() {
            self.deferred_protocol_bounds.push(DeferredBoundSite {
                callee: name.to_string(),
                sig: sig.clone(),
                bindings: bindings.clone(),
                tvs: open.clone(),
                span: self.current_span,
            });
        }
        self.check_protocol_bounds_on(name, sig, bindings, &|tv| !open.contains(&tv));
    }

    pub(crate) fn defer_fn_value_protocol_bounds(&mut self, name: &str, sig: &crate::types::FnSig, bindings: &HashMap<Sym, Ty>) {
        let declared = self.env.functions.get(&sym(name)).filter(|d| d.generics == sig.generics).cloned();
        let sig = declared.as_ref().filter(|d| !d.protocol_bounds.is_empty()).unwrap_or(sig);
        let tvs: Vec<Sym> = sig.protocol_bounds.keys().filter(|tv| bindings.contains_key(*tv)).copied().collect();
        if tvs.is_empty() {
            return;
        }
        self.deferred_protocol_bounds.push(DeferredBoundSite {
            callee: name.to_string(),
            sig: sig.clone(),
            bindings: bindings.clone(),
            tvs,
            span: self.current_span,
        });
    }

    pub(crate) fn validate_deferred_protocol_bounds(&mut self) {
        let sites = std::mem::take(&mut self.deferred_protocol_bounds);
        for site in sites {
            let resolved: HashMap<Sym, Ty> = site.bindings.iter()
                .map(|(k, v)| (*k, resolve_ty(v, &self.uf)))
                .collect();
            let closed: Vec<Sym> = site.tvs.iter()
                .filter(|tv| resolved.get(*tv).is_some_and(|t| !is_open_infer_var(t)))
                .copied()
                .collect();
            if closed.is_empty() {
                continue;
            }
            let saved_span = std::mem::replace(&mut self.current_span, site.span);
            self.check_protocol_bounds_on(&site.callee, &site.sig, &resolved, &|tv| closed.contains(&tv));
            self.current_span = saved_span;
        }
    }

    fn check_protocol_bounds_on(&mut self, name: &str, sig: &crate::types::FnSig, bindings: &HashMap<Sym, Ty>, judge: &dyn Fn(Sym) -> bool) {
        let mut bounds: Vec<(&Sym, &Vec<Sym>)> = sig.protocol_bounds.iter().collect();
        bounds.sort_by_key(|(tv, _)| tv.as_str());
        for (tv_name, proto_names) in bounds {
            if !judge(*tv_name) {
                continue;
            }
            if let Some(bound_ty) = bindings.get(tv_name) {
                let concrete_ty = resolve_ty(bound_ty, &self.uf);
                let proto_names = self.check_ord_bound(name, proto_names, &concrete_ty);
                let proto_names = &proto_names;
                let type_name = self.resolve_type_name_for_protocol(&concrete_ty);
                if let Some(type_name) = type_name {
                    for proto in proto_names {
                        if !self.env.protocols.contains_key(proto) {
                            continue;
                        }
                        let has_proto = self.env.type_protocols
                            .get(&type_name)
                            .map_or(false, |ps| ps.contains(proto));
                        if !has_proto {
                            let applied = self.display_applied_bound(sig, *tv_name, *proto, bindings);
                            self.emit(super::err(
                                format!("type '{}' does not implement protocol '{}'", type_name, applied),
                                format!("Add `: {}` to the type declaration: type {}: {} = ...", applied, type_name, applied),
                                format!("call to {}()", name)));
                        }
                    }
                } else {
                    self.check_structural_protocol_bound(name, sig, *tv_name, proto_names, &concrete_ty, bindings);
                }
            }
        }
        self.check_protocol_bound_args(name, sig, bindings, judge);
    }

    fn check_ord_bound(&mut self, name: &str, proto_names: &[Sym], concrete_ty: &Ty) -> Vec<Sym> {
        let open = matches!(concrete_ty, Ty::Unknown | Ty::TypeVar(_));
        let eq = sym("Eq");
        if proto_names.contains(&eq) && !matches!(concrete_ty, Ty::Unknown) {
            let in_fn = self.generic_fn_key();
            self.deferred_eq_checks.push(super::EqSite { ty: concrete_ty.clone(), span: self.current_span, what: format!("{name}()"), in_fn, generic_compare: true });
        }
        let structural = |p: &Sym| self.env.structural_bound_admits(*p, concrete_ty);
        if !open && proto_names.iter().any(|p| *p != eq && structural(p) == Some(false)) {
            let ty_name = Self::type_display_name(concrete_ty);
            let diag = Self::unordered_diag(&ty_name, name, self.current_span);
            self.diagnostics.push(diag);
        }
        proto_names.iter().copied().filter(|p| structural(p).is_none()).collect()
    }

    fn check_structural_protocol_bound(&mut self, name: &str, sig: &crate::types::FnSig, tv_name: Sym, proto_names: &[Sym], concrete_ty: &Ty, bindings: &HashMap<Sym, Ty>) {
        let concrete = resolve_ty(concrete_ty, &self.uf);
        if !matches!(concrete, Ty::Applied(..) | Ty::Tuple(_) | Ty::Fn { .. })
            || matches!(concrete, Ty::Applied(almide_lang::types::TypeConstructorId::UserDefined(_), _)) {
            return;
        }
        for proto in proto_names {
            let derivable_builtin = crate::canonicalize::protocols::builtin_protocol(proto.as_str())
                .is_some_and(|p| p.derivable);
            if derivable_builtin || !self.env.protocols.contains_key(proto) {
                continue;
            }
            let applied = self.display_applied_bound(sig, tv_name, *proto, bindings);
            let shown = concrete.display();
            self.emit(super::err(
                format!("type '{}' does not implement protocol '{}'", shown, applied),
                format!("'{}' is satisfied only by the types that declare it; pass a value of such a type (for example by mapping each element first)", applied),
                format!("call to {}()", name)));
        }
    }
    fn display_applied_bound(&self, sig: &crate::types::FnSig, tv: Sym, proto: Sym, bindings: &HashMap<Sym, Ty>) -> String {
        match sig.protocol_bound_args.get(&(tv, proto)) {
            Some(args) => format!("{}[{}]", proto, args.iter()
                .map(|a| resolve_ty(&crate::types::substitute(a, bindings), &self.uf).display())
                .collect::<Vec<_>>().join(", ")),
            None => proto.to_string(),
        }
    }
    fn check_protocol_bound_args(&mut self, name: &str, sig: &crate::types::FnSig, bindings: &HashMap<Sym, Ty>, judge: &dyn Fn(Sym) -> bool) {
        let mut applied: Vec<(&(Sym, Sym), &Vec<Ty>)> = sig.protocol_bound_args.iter().collect();
        applied.sort_by_key(|((tv, p), _)| (tv.as_str(), p.as_str()));
        for ((tv, proto), want) in applied {
            if !judge(*tv) { continue; }
            let Some(bound_ty) = bindings.get(tv) else { continue };
            let concrete = resolve_ty(bound_ty, &self.uf);
            let Some(type_name) = self.resolve_type_name_for_protocol(&concrete) else { continue };
            let Some(have) = self.env.type_protocol_args.get(&type_name).and_then(|m| m.get(proto)).cloned() else { continue };
            if have.len() != want.len() { continue; }
            let want: Vec<Ty> = want.iter().map(|a| crate::types::substitute(a, bindings)).collect();
            let fits = want.iter().zip(have.iter()).all(|(w, h)| {
                let w = resolve_ty(w, &self.uf);
                if ty_has_inference_var(&w) {
                    self.unify_infer(&w, h)
                } else {
                    strip_ty_module(&w) == strip_ty_module(&resolve_ty(h, &self.uf))
                }
            });
            if !fits {
                let shown = |ts: &[Ty], uf: &super::types::UnionFind| ts.iter().map(|t| resolve_ty(t, uf).display()).collect::<Vec<_>>().join(", ");
                self.emit(super::err(
                    format!("type '{}' implements '{}[{}]', but {}() requires '{}[{}]'",
                        type_name, proto, shown(&have, &self.uf), name, proto, shown(&want, &self.uf)),
                    format!("A type conforms to '{}' exactly once, with the arguments written at its declaration (`type {}: {}[{}]`). Pass a value whose type conforms to '{}[{}]', or change the bound",
                        proto, type_name, proto, shown(&have, &self.uf), proto, shown(&want, &self.uf)),
                    format!("call to {}()", name)));
            }
        }
    }
    fn propagate_call_arg_types(
        &mut self, name: &str, sig: &crate::types::FnSig,
        args: CheckedArgs<'_>, bindings: &HashMap<Sym, Ty>,
    ) {
        let CheckedArgs { arg_tys, aligned_raw, e005_fired } = args;
        for (i, (_, pty)) in sig.params.iter().enumerate() {
            if e005_fired.get(i).copied().unwrap_or(false) { continue; }
            let aty = match aligned_raw {
                Some(raw) => match raw.get(i).and_then(|o| o.clone()) { Some(t) => t, None => continue },
                None => match arg_tys.get(i) { Some(t) => t.clone(), None => continue },
            };
            let expected = if bindings.is_empty() { pty.clone() } else { crate::types::substitute(pty, bindings) };
            if self.lends_buf_for_reading(name, sig, i, pty, &aty) || self.lends_to_span(pty, &aty) || self.crosses_buf_line(pty, &aty).is_some() {
                continue;
            }
            if expected != Ty::Unknown {
                self.constrain(expected, aty, format!("call to {}()", name));
            }
        }
    }
    fn finalize_call_return_ty(&mut self, name: &str, sig: &crate::types::FnSig, bindings: HashMap<Sym, Ty>) -> Ty {
        let mut final_bindings = bindings;
        for g in &sig.generics {
            if !final_bindings.contains_key(g) {
                final_bindings.insert(*g, self.fresh_var());
            }
        }
        let ret = if final_bindings.is_empty() { sig.ret.clone() } else { crate::types::substitute(&sig.ret, &final_bindings) };
        let is_bundled_stdlib_call = name.split_once('.')
            .map(|(m, _)| {
                let table = &self.env.import_table;
                let user_import = table.aliases.contains_key(&sym(m)) && !table.stdlib.contains(&sym(m));
                almide_lang::stdlib_info::is_bundled_module(m) && !user_import
            })
            .unwrap_or(false);
        let bundled_sibling = !name.contains('.')
            && self.in_bundled_module
            && self.current_module_prefix.as_deref().is_some_and(|m| crate::bundled_sigs::bundled_effect_fn_is_template(m, name) == Some(true));
        if sig.is_effect {
            if !ret.is_result() {
                if self.env.functions.contains_key(&sym(name)) {
                    if !is_bundled_stdlib_call {
                        if !bundled_sibling {
                            return Ty::result(ret, Ty::String);
                        }
                    }
                    if bundled_call_is_lifted(name) {
                        return Ty::result(ret, Ty::String);
                    }
                }
                if is_bundled_stdlib_call {
                    if bundled_call_is_lifted(name) {
                        return Ty::result(ret, Ty::String);
                    }
                }
            }
        }
        ret
    }
    fn realign_named_call_args(
        &mut self,
        sig: &crate::types::FnSig,
        arg_tys: &[Ty],
        concrete_args: &mut Vec<Ty>,
    ) -> Option<Vec<Option<Ty>>> {
        let (named_start, names) = self.named_arg_meta.clone()?;
        if named_start > concrete_args.len() {
            return None;
        }
        let param_index: std::collections::HashMap<Sym, usize> =
            sig.params.iter().enumerate().map(|(i, (pn, _))| (*pn, i)).collect();
        let mut aligned: Vec<Ty> = sig.params.iter().map(|(_, t)| t.clone()).collect();
        let mut aligned_spans: Vec<Option<crate::ast::Span>> = vec![None; sig.params.len()];
        let mut raw: Vec<Option<Ty>> = vec![None; sig.params.len()];
        let mut ok = true;
        for i in 0..named_start.min(aligned.len()) {
            aligned[i] = concrete_args[i].clone();
            aligned_spans[i] = self.arg_spans.get(i).copied().flatten();
            raw[i] = arg_tys.get(i).cloned();
        }
        for (k, nm) in names.iter().enumerate() {
            let src = named_start + k;
            match param_index.get(nm) {
                Some(&pi) if src < concrete_args.len() => {
                    aligned[pi] = concrete_args[src].clone();
                    aligned_spans[pi] = self.arg_spans.get(src).copied().flatten();
                    raw[pi] = arg_tys.get(src).cloned();
                }
                None => {
                    let roster = sig
                        .params
                        .iter()
                        .map(|(pn, _)| pn.as_str().to_string())
                        .collect::<Vec<_>>()
                        .join(", ");
                    self.emit(super::err(
                        format!("no parameter named '{}' on this function", nm),
                        format!("declared parameter name(s): {}", roster),
                        format!("named argument {}:", nm),
                    ).with_code("E004"));
                    ok = false;
                    break;
                }
                _ => { ok = false; break; }
            }
        }
        if !ok {
            return None;
        }
        *concrete_args = aligned;
        self.arg_spans = aligned_spans;
        Some(raw)
    }
    fn check_unresolved_named_call(&mut self, name: &str, arg_tys: &[Ty]) -> Ty {
        self.last_mut_params = vec![];
        self.last_own_params = vec![];
        if let Some(ty) = self.try_unresolved_call_ctor_or_var(name, arg_tys) {
            return ty;
        }
        self.emit_unresolved_call_diagnostic(name, arg_tys)
    }

    fn report_uncallable_callee(&mut self, callee: &ast::Expr, ct: &Ty) -> Option<Ty> {
        let rty = resolve_ty(ct, &self.uf);
        if matches!(rty, Ty::Unknown | Ty::TypeVar(_) | Ty::Fn { .. }) {
            return None;
        }
        let (subject, hint, fix) = match &callee.kind {
            ExprKind::None => (
                "`none`".to_string(),
                "`none` is the empty Option itself, not a function that builds one — \
                 drop the parentheses. (`some` takes an argument, which is why the \
                 symmetric spelling looks right and is not.)"
                    .to_string(),
                Some("none".to_string()),
            ),
            _ => (
                "this expression".to_string(),
                "Only functions and closures can be called; this is a value. \
                 Remove the call, or call something that names a function."
                    .to_string(),
                None,
            ),
        };
        let mut diag = super::err(
            format!("{subject} is not a function — it has type {}", rty.display()),
            hint,
            "function call".to_string(),
        )
        .with_code("E002");
        if let Some(fix) = fix {
            diag = diag.with_try(fix);
        }
        self.emit(diag);
        Some(Ty::Unknown)
    }

    pub(crate) fn note_value_callee(&mut self, id: crate::ast::ExprId, name: &str) {
        if self.env.lookup_var(name).is_some() {
            self.value_callees.insert(id);
        }
    }

    pub(crate) fn call_fn_typed_local(&mut self, name: &str, ty: &Ty, arg_tys: &[Ty]) -> Option<Ty> {
        let Ty::Fn { is_effect, params, ret } = ty else { return None };
        if arg_tys.len() != params.len() {
            self.emit(super::err(
                format!("function value `{}` takes {} argument(s), {} given",
                    name, params.len(), arg_tys.len()),
                "A function value has a fixed parameter list — match its arity exactly (named-fn defaults do not apply here)".to_string(),
                format!("call to {}()", name)).with_code("E004"));
        }
        arg_tys.iter().zip(params.iter()).for_each(|(aty, pty)| {
            self.constrain(pty.clone(), aty.clone(), format!("call to {}()", name));
        });
        if *is_effect {
            if !self.env.can_call_effect {
                self.emit(super::err(
                    format!("cannot call effect function value `{}` from a pure context", name),
                    "Mark the enclosing function as `effect fn`".to_string(),
                    format!("call to {}()", name)).with_code("E006"));
            }
            return Some(Ty::result(ret.as_ref().clone(), Ty::String));
        }
        Some(ret.as_ref().clone())
    }

    fn try_unresolved_call_ctor_or_var(&mut self, name: &str, arg_tys: &[Ty]) -> Option<Ty> {
        if let Some((type_name, case)) = self.env.lookup_ctor_in(&sym(name), self.current_module_prefix.as_deref()) {
            self.report_ambiguous_ctor(name);
            return Some(self.check_positional_ctor_call(name, &case, arg_tys, type_name.as_str(), type_name));
        }
        let ty = match self.env.lookup_var(name).cloned() {
            Some(ty) => ty,
            None => self.selective_top_let_ty(name)
                .or_else(|| self.env.top_lets.get(&sym(name)).cloned())?,
        };
        if let Some(ret) = self.call_fn_typed_local(name, &ty, arg_tys) {
            return Some(ret);
        }
        let rty = resolve_ty(&ty, &self.uf);
        if !matches!(rty, Ty::Unknown | Ty::TypeVar(_)) {
            self.emit(super::err(
                format!("`{}` is not a function — it has type {}", name, rty.display()),
                format!("`{}` is a value; only functions and closures can be called", name),
                format!("call to {}()", name)).with_code("E002"));
            return Some(Ty::Unknown);
        }
        let ret = self.fresh_var();
        let fn_ty = Ty::Fn { is_effect: false, params: arg_tys.to_vec(), ret: Box::new(ret.clone()) };
        self.constrain(fn_ty, ty, format!("call to {}()", name));
        Some(ret)
    }

    fn unresolved_call_hint(&self, name: &str) -> (String, Option<String>, Option<&'static str>) {
        if self.lambdas_being_bound.iter().any(|bound| bound.as_str() == name) {
            let hint = format!(
                "`{name}` is the lambda this `let` is still binding, and a lambda cannot call itself. \
                 Move it to a top-level `fn {name}(...) -> ... = ...`, and pass what it captured as parameters"
            );
            return (hint, None, None);
        }
        if let Some(removal) = crate::removed_spellings::lookup(name) {
            return (crate::removed_spellings::hint(removal), None, None);
        }
        if let Some((module, func)) = name.split_once('.') {
            let module_funcs = crate::stdlib::module_functions_current(module);
            if !module_funcs.is_empty() {
                if let Some(alias) = crate::stdlib::suggest_alias(module, func) {
                    let fix = is_clean_fn_name(alias).then(|| alias.to_string());
                    let rich = crate::stdlib::try_snippet_for_alias(module, func);
                    (format!("Did you mean `{}`?", alias), fix, rich)
                } else if let Some(suggestion) = almide_base::diagnostic::suggest(
                    func,
                    module_funcs.iter().copied().filter(|f| !f.starts_with("__")),
                ) {
                    let full = format!("{}.{}", module, suggestion);
                    (format!("Did you mean `{}`?", full), Some(full), None)
                } else if let Some(hint) = crate::stdlib::same_name_elsewhere_hint(module, func) {
                    (hint, None, None)
                } else {
                    (format!("No function '{}' in module '{}'. See docs/CHEATSHEET.md for available functions", func, module), None, None)
                }
            } else {
                let candidates = self.env.all_visible_names();
                if let Some(suggestion) = almide_base::diagnostic::suggest(name, candidates.iter().map(|s| s.as_str())) {
                    let suggestion = match suggestion.split_once('.') {
                        Some((m, f)) => {
                            let alias = self.env.import_table.aliases.iter()
                                .find(|(a, canon)| canon.as_str() == m && a.as_str() != m)
                                .map(|(a, _)| a.as_str().to_string());
                            match alias {
                                Some(a) => format!("{a}.{f}"),
                                None => suggestion.to_string(),
                            }
                        }
                        None => suggestion.to_string(),
                    };
                    (format!("Did you mean `{}`?", suggestion), Some(suggestion), None)
                } else {
                    ("Check the function name".to_string(), None, None)
                }
            }
        } else {
            let candidates = self.env.all_visible_names();
            if let Some(suggestion) = almide_base::diagnostic::suggest(name, candidates.iter().map(|s| s.as_str())) {
                (format!("Did you mean `{}`?", suggestion), Some(suggestion.to_string()), None)
            } else {
                ("Check the function name".to_string(), None, None)
            }
        }
    }

    fn emit_unresolved_call_diagnostic(&mut self, name: &str, arg_tys: &[Ty]) -> Ty {
        let (mut hint, fix_name, rich_snippet) = self.unresolved_call_hint(name);
        let on_float = !arg_tys.is_empty() && arg_tys.iter().all(|t| resolve_ty(t, &self.uf) == Ty::Float);
        let float_twin = if on_float { crate::removed_spellings::float_twin(name) } else { None };
        if let Some((_, twin_hint)) = &float_twin {
            hint = twin_hint.clone();
        }
        let removal_rename = float_twin.map(|(rename, _)| rename).or_else(|| crate::removed_spellings::same_shape_rename(name));
        if let Some(change) = removal_rename.as_ref().and_then(|r| r.type_change.as_ref()) {
            hint = format!("{hint}. Not applied by `almide fix`: {change}");
        }
        if self.env.failed_fn_names.contains(name) {
            return Ty::Unknown;
        }
        let mut diag = super::err(format!("undefined function '{}'", name), hint, format!("call to {}()", name)).with_code("E002");
        if let Some(span) = self.callee_span_hint {
            if let Some(file) = &self.source_file {
                diag.file = Some(file.clone());
            }
            diag.line = Some(span.line);
            diag.col = Some(span.col);
            if span.end_col > span.col {
                diag.end_col = Some(span.end_col);
            }
        }
        if let Some(rename) = removal_rename.as_ref().filter(|r| !r.is_machine_applicable()) {
            diag = diag.with_try(format!("// {wrong}(...)  →  {right}(...)\n{right}(...)", wrong = name, right = rename.to));
        } else if let (Some(rename), Some(span)) = (&removal_rename, self.callee_span_hint) {
            diag = diag.with_machine_fix(span.line, span.col, span.end_col, rename.to.clone());
        } else if let Some(rich) = rich_snippet {
            diag = diag.with_try(rich.to_string());
        } else if let (Some(fix), Some(span)) = (&fix_name, self.callee_span_hint) {
            diag = diag.with_suggested_fix(span.line, span.col, span.end_col, fix.clone());
        } else if let Some(fix) = &fix_name {
            diag = diag.with_try(format!("// {wrong}(...)  →  {right}(...)\n{right}(...)", wrong = name, right = fix));
        }
        self.emit(diag);
        Ty::Unknown
    }

    pub(crate) fn instantiate_type_generics(&mut self, type_name: &str) -> Vec<Ty> {
        let Some(def) = self.env.types.get(&sym(type_name)) else { return Vec::new() };
        let count = self.env.type_parameters(sym(type_name), def).len();
        (0..count).map(|_| self.fresh_var()).collect()
    }

    pub(crate) fn instantiate_ctor_case(&mut self, type_key: &str) -> (Vec<Ty>, HashMap<Sym, Ty>) {
        let generic_args = self.instantiate_type_generics(type_key);
        if generic_args.is_empty() {
            return (generic_args, HashMap::new());
        }
        let subst = self.env.types.get(&sym(type_key)).map(|def| {
            self.env.type_parameters(sym(type_key), def).into_iter().zip(generic_args.iter().cloned()).collect()
        }).unwrap_or_default();
        (generic_args, subst)
    }

    pub(crate) fn ctor_tuple_payload(case: &crate::types::VariantCase, subst: &HashMap<Sym, Ty>) -> Vec<Ty> {
        match &case.payload {
            crate::types::VariantPayload::Tuple(tys) => tys.iter().map(|t| subst_ty(t, subst)).collect(),
            _ => Vec::new(),
        }
    }

    pub(crate) fn check_positional_ctor_call(&mut self, name: &str, case: &crate::types::VariantCase, arg_tys: &[Ty], type_key: &str, result_name: Sym) -> Ty {
        self.check_constructor_args(name, case, arg_tys);
        let (generic_args, subst) = self.instantiate_ctor_case(type_key);
        let declared = Self::ctor_tuple_payload(case, &HashMap::new());
        for ((aty, ety), written) in arg_tys.iter().zip(Self::ctor_tuple_payload(case, &subst).iter()).zip(&declared) {
            if self.letters.is_empty() && written == ety {
                self.unify_infer(aty, ety);
            } else {
                self.constrain(ety.clone(), aty.clone(), format!("constructor {}()", name));
            }
        }
        Ty::Named(result_name, generic_args.into())
    }

    pub(crate) fn ctor_fn_value_ty(&mut self, case: &crate::types::VariantCase, type_key: &str, result_name: Sym) -> Ty {
        let (generic_args, subst) = self.instantiate_ctor_case(type_key);
        Ty::Fn {
            params: Self::ctor_tuple_payload(case, &subst),
            ret: Box::new(Ty::Named(result_name, generic_args.into())),
            is_effect: false,
        }
    }

    pub(super) fn check_constructor_args(&mut self, name: &str, case: &crate::types::VariantCase, arg_tys: &[Ty]) {
        if let crate::types::VariantPayload::Tuple(expected_tys) = &case.payload {
            if arg_tys.len() != expected_tys.len() {
                self.emit(super::err(
                    format!("{}() expects {} argument(s) but got {}", name, expected_tys.len(), arg_tys.len()),
                    "Check the number of arguments", format!("constructor {}()", name)).with_code("E004"));
            }
            for (i, (aty, ety)) in arg_tys.iter().zip(expected_tys.iter()).enumerate() {
                let concrete_arg = resolve_ty(aty, &self.uf);
                if concrete_arg == Ty::Unknown {
                    continue;
                }
                if !ety.compatible(&concrete_arg) {
                    let sig_shape = expected_tys.iter()
                        .map(|t| t.display()).collect::<Vec<_>>().join(", ");
                    let base = format!(
                        "{}({}) expects argument #{} to be {}, got {}",
                        name, sig_shape, i + 1, ety.display(), concrete_arg.display()
                    );
                    let hint = Self::hint_with_conversion(&base, ety, &concrete_arg);
                    self.emit(super::err(
                        format!("{}() argument {} expects {} but got {}", name, i + 1, ety.display(), concrete_arg.display()),
                        hint, format!("constructor {}()", name)).with_code("E005"));
                }
            }
        }
    }
}
fn is_clean_fn_name(s: &str) -> bool {
    if s.is_empty() {
        return false;
    }
    if !s.chars().all(is_dotted_ident_char) {
        return false;
    }
    if s.starts_with('.') {
        return false;
    }
    !s.ends_with('.')
}

fn is_dotted_ident_char(c: char) -> bool {
    if c.is_ascii_alphanumeric() {
        return true;
    }
    if c == '_' {
        return true;
    }
    c == '.'
}

include!("calls_ufcs.rs");

include!("method_receiver.rs");

include!("calls_arg.rs");

fn lambda_params_mut(a: &mut ast::Expr) -> Option<&mut Vec<ast::LambdaParam>> {
    match &mut a.kind {
        ExprKind::Lambda { params, .. } => Some(params),
        ExprKind::Paren { expr } => lambda_params_mut(expr),
        _ => None,
    }
}

pub(crate) fn is_lambda_arg(a: &ast::Expr) -> bool {
    match &a.kind {
        ExprKind::Lambda { .. } => true,
        ExprKind::Paren { expr } => is_lambda_arg(expr),
        _ => false,
    }
}

fn ty_has_inference_var(ty: &Ty) -> bool {
    super::types::is_inference_var(ty).is_some()
        || ty.any_child_recursive(&|c| super::types::is_inference_var(c).is_some())
}

fn strip_ty_module(ty: &Ty) -> Ty {
    match ty {
        Ty::Named(name, args) => {
            let bare = name.as_str().rsplit('.').next().unwrap_or(name.as_str());
            Ty::Named(sym(bare), args.iter().map(strip_ty_module).collect())
        }
        _ => ty.map_children(&strip_ty_module),
    }
}

fn bundled_call_is_lifted(name: &str) -> bool {
    name.split_once('.')
        .is_some_and(|(m, f)| crate::bundled_sigs::bundled_effect_fn_is_template(m, f) == Some(false))
}

fn argv_reader_hint(name: &str) -> Option<String> {
    let reads_argv = matches!(
        name.split_once('.'),
        Some(("env", "args")) | Some(("args", "has_flag" | "option" | "positional"))
    );
    let call = if name.starts_with("args.") { format!("{name}(..)!") } else { format!("{name}()") };
    reads_argv.then(|| {
        format!(
            "`{name}` reads the program's arguments, and a plain fn never reads input. \
             Mark the calling function as `effect fn`, or call `{call}` in `effect fn main` \
             and pass the value in as a parameter"
        )
    })
}

impl Checker {
    fn crosses_buf_line(&self, pty: &Ty, aty: &Ty) -> Option<bool> {
        if self.in_byte_owner_module() {
            return None;
        }
        match (pty, resolve_ty(aty, &self.uf)) {
            (Ty::Buf, Ty::Bytes) => Some(true),
            (Ty::Bytes, Ty::Buf | Ty::Span) => Some(false),
            _ => None,
        }
    }

    fn same_block_in_owner_module(&self, pty: &Ty, aty: &Ty) -> bool {
        self.in_byte_owner_module()
            && matches!(pty, Ty::Bytes | Ty::Buf | Ty::Span)
            && matches!(resolve_ty(aty, &self.uf), Ty::Bytes | Ty::Buf | Ty::Span)
    }

    fn lends_to_span(&self, pty: &Ty, aty: &Ty) -> bool {
        matches!(pty, Ty::Span) && matches!(resolve_ty(aty, &self.uf), Ty::Bytes | Ty::Buf | Ty::Span)
    }

    fn lends_buf_for_reading(&self, name: &str, sig: &crate::types::FnSig, i: usize, pty: &Ty, aty: &Ty) -> bool {
        fn holds_bytes(t: &Ty) -> bool {
            matches!(t, Ty::Bytes | Ty::Buf | Ty::TypeVar(_)) || t.children().into_iter().any(holds_bytes)
        }
        let lent = resolve_ty(aty, &self.uf);
        let writes = sig.mut_params.contains(&i);
        matches!(pty, Ty::Bytes)
            && (matches!(lent, Ty::Buf) || (matches!(lent, Ty::Span) && !writes))
            && !sig.own_params.contains(&i)
            && !holds_bytes(&sig.ret)
            && (name.split_once('.').is_some_and(|(m, _)| Some(m) == Ty::Buf.stdlib_module())
                || self.is_extern_fn(name)
                || sig.native_body)
    }
}
