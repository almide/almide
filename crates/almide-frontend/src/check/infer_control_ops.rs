#[derive(Default)]
struct MatchArmTypes {
    types: Vec<Ty>,
    real_types: Vec<Ty>,
    peers: Vec<(Ty, Option<ast::Span>, bool)>,
    err_payloads: Vec<(Ty, Ty, Option<ast::Span>)>,
    blame_spans: Vec<Option<ast::Span>>,
    bangs: Vec<Option<(ast::Span, String)>>,
}

struct TimeOperands<'a> {
    lc: &'a Ty,
    rc: &'a Ty,
    lt: &'a Ty,
    rt: &'a Ty,
    l: Option<&'static str>,
    r: Option<&'static str>,
}

impl TimeOperands<'_> {
    fn time_side(&self) -> &Ty {
        if self.l.is_some() { self.lc } else { self.rc }
    }
}

pub(super) fn time_clock_of(t: &Ty) -> Option<&'static str> {
    let Ty::Named(n, args) = t else { return None };
    let is_time = args.is_empty()
        && almide_lang::time_units::TIME_MODULES
            .iter()
            .any(|(_, ty)| *ty == n.as_str());
    is_time.then(|| n.as_str())
}

fn time_module_of(clock_name: &str) -> &'static str {
    almide_lang::time_units::TIME_MODULES
        .iter()
        .find(|(_, ty)| *ty == clock_name)
        .map(|(m, _)| *m)
        .unwrap_or("compute")
}


impl Checker {
    pub(super) fn infer_expr_inner_g2(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        if let Some(ty) = self.infer_expr_g2_literal(expr) { return Some(ty); }
        if let Some(ty) = self.infer_expr_g2_collection(expr) { return Some(ty); }
        None
    }

    pub(super) fn infer_expr_g2_literal(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::Int { .. } => self.number_literal(Ty::Int),
            ExprKind::Float { .. } => self.number_literal(Ty::Float),
            ExprKind::String { .. } => Ty::String,
            ExprKind::InterpolatedString { parts, .. } => {
                for part in parts.iter_mut() {
                    if let ast::StringPart::Expr { expr } = part {
                        let t = self.infer_expr(expr);
                        let auto_unwraps =
                            self.env.auto_unwrap && matches!(expr.kind, ExprKind::Call { .. });
                        self.deferred_result_interp_checks.push(super::InterpSite {
                            ty: t.clone(),
                            span: expr.span,
                            auto_unwrap_call: auto_unwraps,
                            in_fn: self.current_fn.clone(),
                        });
                        if auto_unwraps {
                            self.deferred_implicit_prop_checks.push((t.clone(), expr.span, "of this interpolated call", false, false));
                        }
                        self.deferred_unresolved_binding_checks.push(super::UnresolvedBindingSite {
                            ty: t, name: None, span: expr.span,
                        });
                    }
                }
                Ty::String
            }
            ExprKind::Bool { .. } => Ty::Bool,
            ExprKind::Unit => Ty::Unit,

            ExprKind::None => Ty::option(self.fresh_var()),

            ExprKind::Ident { name: _, .. } => self.infer_expr_g2_ident(expr),
            _ => return None,
        })
    }

    pub(super) fn infer_expr_g2_collection(&mut self, expr: &mut ast::Expr) -> Option<Ty> {
        Some(match &mut expr.kind {
            ExprKind::List { elements, .. } => {
                if elements.is_empty() {
                    let ty = Ty::list(self.fresh_var());
                    self.register_empty_collection(ty.clone(), super::EmptyCollectionKind::ListLiteral);
                    ty
                }
                else {
                    let elem_expect = self.list_elem_expect.take();
                    if let Some(t) = &elem_expect {
                        self.expect_lambda(&elements[0], t);
                    }
                    let first = self.infer_expr(&mut elements[0]);
                    let mut peers: Vec<(Ty, Option<ast::Span>, bool)> = vec![
                        (first.clone(), elements[0].span, super::is_literal_numeric_ast(&elements[0])),
                    ];
                    for elem in elements.iter_mut().skip(1) {
                        if let Some(t) = &elem_expect {
                            self.expect_lambda(elem, t);
                        }
                        let et = self.infer_expr(elem);
                        peers.push((et.clone(), elem.span, super::is_literal_numeric_ast(elem)));
                        self.constrain(first.clone(), et, "list element");
                    }
                    let joined = self.join_sized_peers(&peers, "list element").unwrap_or(first);
                    if super::is_narrow_sized(&joined) {
                        for elem in elements.iter() {
                            self.record_int_literal_context(elem, &joined);
                        }
                    }
                    Ty::list(joined)
                }
            }

            ExprKind::Tuple { elements, .. } => Ty::Tuple(elements.iter_mut().map(|e| self.infer_expr(e)).collect()),
            ExprKind::SpreadRecord { base, fields, .. } => {
                let base_ty = self.infer_expr(base);
                let concrete_base = resolve_ty(&base_ty, &self.uf);
                self.reject_foreign_opaque_record(&concrete_base, "update the fields of");
                self.expect_spread_fields(&concrete_base, fields);
                for f in fields.iter_mut() { self.infer_expr(&mut f.value); }
                self.reject_foreign_opaque_record(&resolve_ty(&base_ty, &self.uf), "build a record update of");
                let shaped: Vec<Sym> = self.env.structural_bounds.keys().copied().collect();
                self.deferred_opaque_spreads.push((base_ty.clone(), self.current_span, shaped));
                let decl = match self.env.resolve_named(&self.opened(&base_ty)) {
                    Ty::Record { fields } | Ty::OpenRecord { fields } => fields,
                    _ => Vec::new(),
                };
                for f in fields.iter() {
                    if let Some((_, ety)) = decl.iter().find(|(n, _)| n.as_str() == f.name.as_str()) {
                        self.record_int_literal_context(&f.value, &resolve_ty(ety, &self.uf));
                        if let Some(vty) = self.type_map.get(&f.value.id).cloned() {
                            self.constrain(ety.clone(), vty, format!("field {}", f.name));
                        }
                    }
                }
                base_ty
            }
            ExprKind::IndexAccess { object: _, index: _, .. } => self.infer_expr_g2_index_access(expr),
            ExprKind::Binary { op: _, left: _, right: _, .. } => self.infer_expr_g2_binary(expr),

            ExprKind::Unary { op: _, operand: _, .. } => self.infer_expr_g2_unary(expr),

            ExprKind::If { cond: _, then: _, else_: _, .. } => self.infer_expr_g2_if(expr),

            ExprKind::IfLet { name: _, scrutinee: _, then: _, else_: _ } => self.infer_expr_g2_if_let(expr),

            ExprKind::Match { subject: _, arms: _, .. } => self.infer_expr_g2_match(expr),
            _ => return None,
        })
    }
}


impl Checker {
    fn infer_expr_g2_match(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Match { subject, arms, .. } = &mut expr.kind else { unreachable!("infer_expr_g2_match called on the wrong ExprKind") };
        let expect = self.expr_expect.clone();
        let subject_ty = self.infer_expr(subject);
        let sc = resolve_ty(&subject_ty, &self.uf);
        self.queue_match_implicit_prop(subject, &subject_ty, arms);
        self.check_match_exhaustiveness(&sc, arms);
        let mut inferred = self.infer_match_arms(&subject_ty, arms, expect.as_ref());
        let err_payloads = std::mem::take(&mut inferred.err_payloads);
        let joined = self.join_match_arms(inferred, expect.as_ref());
        self.check_err_arm_payloads(&joined, err_payloads);
        joined
    }

    fn check_err_arm_payloads(&mut self, joined: &Ty, err_payloads: Vec<(Ty, Ty, Option<ast::Span>)>) {
        if err_payloads.is_empty() {
            return;
        }
        let target = match resolve_ty(joined, &self.uf) {
            Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
                for (ok_slot, _, _) in &err_payloads {
                    self.unify_infer(ok_slot, &args[0]);
                }
                Some(args)
            }
            Ty::Never | Ty::Unknown | Ty::TypeVar(_) => None,
            _ if self.env.lambda_depth > 0 => {
                for (_, payload, span) in &err_payloads {
                    self.record_lambda_returned_err(&Ty::result(Ty::Unit, payload.clone()), false, *span);
                }
                None
            }
            value => self.bang_channel_err_ty().map(|e| vec![value, e]).map(Into::into),
        };
        let Some(target) = target else { return };
        for (_, payload, span) in err_payloads {
            let fix_hint = self.erased_callback_behind(&payload);
            self.constraints.push(super::types::Constraint {
                expected: Ty::result(target[0].clone(), target[1].clone()),
                actual: Ty::result(target[0].clone(), payload),
                context: "match arm".into(),
                span: span.or(self.current_span),
                fix_hint,
                letters: self.letters.clone(),
            });
        }
    }

    fn constrain_err_leaf_payload(&mut self, branch: &ast::Expr, ty: &Ty) {
        fn leaf(e: &ast::Expr) -> &ast::Expr {
            match &e.kind {
                ExprKind::Block { expr: Some(tail), .. } => leaf(tail),
                _ => e,
            }
        }
        let leaf = leaf(branch);
        if self.env.lambda_depth > 0 || !matches!(leaf.kind, ExprKind::Err { .. }) {
            return;
        }
        let Ty::Applied(TypeConstructorId::Result, args) = resolve_ty(ty, &self.uf) else { return };
        let (Some(ok), Some(payload)) = (args.first(), args.get(1)) else { return };
        let Some(chan) = self.bang_channel_err_ty() else { return };
        self.constraints.push(super::types::Constraint {
            expected: Ty::result(ok.clone(), chan),
            actual: Ty::result(ok.clone(), payload.clone()),
            context: "if branch".into(),
            span: leaf.span.or(self.current_span),
            fix_hint: None,
            letters: self.letters.clone(),
        });
    }

    fn erased_callback_behind(&self, payload: &Ty) -> Option<super::types::FixHint> {
        if resolve_ty(payload, &self.uf) != Ty::String {
            return None;
        }
        let here = self.current_fn.as_ref().map(|f| f.0);
        self.lambda_err_erasures
            .iter()
            .find(|(_, _, owner)| *owner == here)
            .map(|(erased, at, _)| super::types::FixHint::ErrArmErased { erased: erased.clone(), at: *at })
    }

    fn queue_match_implicit_prop(
        &mut self,
        subject: &ast::Expr,
        subject_ty: &Ty,
        arms: &[ast::MatchArm],
    ) {
        let value_patterns_only = !arms
            .iter()
            .any(|a| matches!(a.pattern, ast::Pattern::Ok { .. } | ast::Pattern::Err { .. }));
        if self.env.auto_unwrap
            && matches!(subject.kind, ExprKind::Call { .. })
            && value_patterns_only
        {
            self.deferred_implicit_prop_checks.push((
                subject_ty.clone(), subject.span, "of this match subject", true, false,
            ));
        }
    }

    fn infer_match_arms(
        &mut self,
        subject_ty: &Ty,
        arms: &mut [ast::MatchArm],
        expect: Option<&super::types::TailExpect>,
    ) -> MatchArmTypes {
        let arms_have_result_ctor = self.expect_takes_result(expect)
            || arms.iter().any(|a| matches!(&a.body.kind, ExprKind::Ok { .. } | ExprKind::Err { .. }));
        let mut out = MatchArmTypes::default();
        for arm in arms.iter_mut() {
            self.env.push_scope();
            let sub_c = super::types::resolve_ty_keeping_records(subject_ty, &self.uf);
            self.bind_pattern(&arm.pattern, &sub_c);
            if let Some(ref mut guard) = arm.guard {
                let gty = self.infer_expr(guard);
                self.constrain(crate::types::Ty::Bool, gty, "match guard");
            }
            self.tail_expect = expect.cloned();
            let arm_ty = self.infer_expr(&mut arm.body);
            out.real_types.push(arm_ty.clone());
            out.blame_spans.push(super::arm_blame::value_leaf_span(&arm.body));
            out.bangs.push(self.wrapped_unbanged_call(&arm.body));
            if matches!(&arm.body.kind, ExprKind::Err { .. }) {
                if let Some((ok_slot, payload)) = self.opened(&arm_ty).inner2() {
                    out.err_payloads.push((ok_slot.clone(), payload.clone(), arm.body.span));
                }
            }
            let arm_ty = self.match_arm_join_ty(arm, arm_ty, arms_have_result_ctor);
            out.peers.push((arm_ty.clone(), arm.body.span, super::is_literal_numeric_ast(&arm.body)));
            out.types.push(arm_ty);
            self.env.pop_scope();
        }
        out
    }

    fn match_arm_join_ty(&mut self, arm: &ast::MatchArm, arm_ty: Ty, has_result_ctor: bool) -> Ty {
        if matches!(&arm.body.kind, ExprKind::Err { .. }) {
            return Ty::Never;
        }
        if !self.env.auto_unwrap || has_result_ctor {
            return arm_ty;
        }
        match self.opened(&arm_ty) {
            Ty::Applied(TypeConstructorId::Result, ref args) if args.len() == 2 => {
                self.queue_implicit_prop_leaves(&arm.body, "of this match arm's value", false);
                args[0].clone()
            }
            _ => arm_ty,
        }
    }

    fn join_match_arms(&mut self, inferred: MatchArmTypes, expect: Option<&super::types::TailExpect>) -> Ty {
        let MatchArmTypes { types, real_types, peers, blame_spans, bangs, .. } = inferred;
        if types.is_empty() { return Ty::Unit };
        let (types, peers) = match self.lift_mixed_tail_peers(expect, &types) {
            Some(lifted) => {
                let peers = peers.into_iter().zip(&lifted).map(|((_, s, lit), t)| (t.clone(), s, lit)).collect();
                (lifted, peers)
            }
            None => (types, peers),
        };
        let (picked, declared) = self.pick_join_anchor(expect, &types);
        let anchor = match &types[picked] {
            Ty::Never => types.iter().position(|t| !matches!(t, Ty::Never)).unwrap_or(picked),
            _ => picked,
        };
        let first = types[anchor].clone();
        for (i, aty) in types.iter().enumerate() {
            if i == anchor { continue; }
            let hint = FixHint::ArmBlame { anchor: blame_spans[anchor], declared: declared.clone(), bang: bangs[i].clone(), real: real_types[i].clone() };
            self.constrain_peer((&first, blame_spans[anchor]), (aty, blame_spans[i]), "match arm", Some(hint));
        }
        if let Some(joined) = self.join_sized_peers(&peers, "match arm") {
            return joined;
        }
        if !matches!(first, Ty::Never) {
            return first;
        }
        types
            .iter()
            .find(|t| !matches!(t, Ty::Never))
            .cloned()
            .or_else(|| {
                real_types
                    .iter()
                    .find(|t| !matches!(resolve_ty(t, &self.uf), Ty::Never))
                    .cloned()
            })
            .unwrap_or(first)
    }

    fn infer_expr_g2_if_let(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::IfLet { name, scrutinee, then, else_ } = &mut expr.kind else { unreachable!("infer_expr_g2_if_let called on the wrong ExprKind") };
                let scrut_ty = self.infer_expr(scrutinee);
                let resolved = self.opened(&scrut_ty);
                let bound_ty = match &resolved {
                    Ty::Applied(TypeConstructorId::Option, args) if args.len() == 1 => {
                        args[0].clone()
                    }
                    Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
                        args[0].clone()
                    }
                    Ty::Unknown => Ty::Unknown,
                    other => {
                        self.emit(super::err(
                            format!("`if let` requires an Option or Result, found `{}`", resolve_ty(other, &self.uf).display()),
                            "bind the inner value of an Option/Result: `if let v = some_option { … } else { … }`".to_string(),
                            "if let scrutinee".to_string(),
                        ).with_code("E001"));
                        Ty::Unknown
                    }
                };
                self.env.push_scope();
                self.env.define_var(name, bound_ty);
                let then_ty = self.infer_expr(then);
                self.env.pop_scope();
                let else_ty = self.infer_expr(else_);
                self.constrain_with_hint(then_ty.clone(), else_ty.clone(), "if let branches", None);
                if matches!(resolve_ty(&then_ty, &self.uf), Ty::Never) {
                    return else_ty;
                }
                then_ty
    }

    fn infer_expr_g2_if(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::If { cond, then, else_, .. } = &mut expr.kind else { unreachable!("infer_expr_g2_if called on the wrong ExprKind") };
                let expect = self.expr_expect.clone();
                let cond_ty = self.infer_expr(cond);
                self.constrain_condition(cond, cond_ty, "if");
                self.tail_expect = expect.clone();
                let then_ty = self.infer_expr(then);
                self.tail_expect = expect.clone();
                let else_ty = self.infer_expr(else_);
                let cmp_unwrap = |t: &Ty, uf: &_| -> Ty {
                    match resolve_ty(t, uf) {
                        Ty::Applied(TypeConstructorId::Result, ref args) if args.len() == 2 => args[0].clone(),
                        _ => t.clone(),
                    }
                };
                let lifted = self.lift_mixed_tail_peers(expect.as_ref(), &[then_ty.clone(), else_ty.clone()]);
                let (cmp_then, cmp_else) = if let Some(lifted) = lifted {
                    (lifted[0].clone(), lifted[1].clone())
                } else if self.env.auto_unwrap && !self.expect_takes_result(expect.as_ref()) {
                    for branch in [&**then, &**else_] {
                        if resolve_ty(&self.type_map.get(&branch.id).cloned().unwrap_or(Ty::Unknown), &self.uf).is_result() {
                            self.queue_implicit_prop_leaves(branch, "of this if branch's value", false);
                        }
                    }
                    for (branch, ty) in [(&**then, &then_ty), (&**else_, &else_ty)] {
                        self.constrain_err_leaf_payload(branch, ty);
                    }
                    (cmp_unwrap(&then_ty, &self.uf), cmp_unwrap(&else_ty, &self.uf))
                } else {
                    (then_ty.clone(), else_ty.clone())
                };
                let hint = if_arm_fix_hint(then, else_);
                let peers = [
                    (cmp_then.clone(), then.span, super::is_literal_numeric_ast(then)),
                    (cmp_else.clone(), else_.span, super::is_literal_numeric_ast(else_)),
                ];
                let joined = self.join_sized_peers(&peers, "if branches");
                let (anchor, declared) = self.pick_join_anchor(expect.as_ref(), &[then_ty.clone(), else_ty.clone()]);
                let then_at = super::arm_blame::value_leaf_span(then);
                let else_at = super::arm_blame::value_leaf_span(else_);
                let swapped = anchor == 1;
                let (anchor_peer, blamed_peer, blamed_expr, blamed_real) = if swapped {
                    ((&cmp_else, else_at), (&cmp_then, then_at), &**then, &then_ty)
                } else {
                    ((&cmp_then, then_at), (&cmp_else, else_at), &**else_, &else_ty)
                };
                let hint = hint.or_else(|| Some(FixHint::ArmBlame {
                    anchor: anchor_peer.1,
                    declared,
                    bang: self.wrapped_unbanged_call(blamed_expr),
                    real: blamed_real.clone(),
                }));
                self.constrain_peer(anchor_peer, blamed_peer, "if branches", hint);
                if swapped {
                    return else_ty;
                }
                if matches!(resolve_ty(&then_ty, &self.uf), Ty::Never) {
                    return else_ty;
                }
                match joined {
                    Some(t) if super::solving::is_numeric_scalar(&resolve_ty(&then_ty, &self.uf)) => t,
                    _ => then_ty,
                }
    }

}

include!("infer_operators.rs");

impl Checker {

    fn infer_expr_g2_index_access(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::IndexAccess { object, index, .. } = &mut expr.kind else { unreachable!("infer_expr_g2_index_access called on the wrong ExprKind") };
                let obj_ty = self.infer_expr(object);
                let index_ty = self.infer_expr(index);
                self.record_index(&obj_ty, index, false);
                let is_range = matches!(&index.kind, ExprKind::Range { .. });
                let concrete = self.opened(&obj_ty);
                if is_range {
                    concrete
                } else {
                    match &concrete {
                        Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => args[0].clone(),
                        Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 => {
                            self.record_int_literal_context(index, &resolve_ty(&args[0], &self.uf));
                            self.constrain(args[0].clone(), index_ty, "key of this map index");
                            Ty::option(args[1].clone())
                        }
                        Ty::Bytes | Ty::Buf | Ty::Span => Ty::Int,
                        Ty::String => {
                            self.emit(super::err(
                                "cannot index a String with `[]`",
                                "a String is a UTF-8 codepoint sequence, not an array — use `string.get(s, i)` (returns `Option[String]`) or `string.char_at(s, i)`",
                                "string index",
                            ).with_code("E026"));
                            Ty::Unknown
                        }
                        _ => Ty::Unknown,
                    }
                }
    }

    fn infer_expr_g2_ident(&mut self, expr: &mut ast::Expr) -> Ty {
        let ExprKind::Ident { name, .. } = &mut expr.kind else { unreachable!("infer_expr_g2_ident called on the wrong ExprKind") };
                self.env.used_vars.insert(sym(name));
                if let Some(ty) = self.env.lookup_var(name).cloned() { ty }
                else if let Some(ty) = self.selective_top_let_ty(name) { ty }
                else if let Some(ty) = self.env.top_lets.get(&sym(name)).cloned() { ty }
                else if let Some(Ty::ConstParam { ty, .. }) = self.env.types.get(&sym(name)).cloned() {
                    *ty
                }
                else if let Some(ty) = self.selective_fn_value_ty(name.as_str(), expr.span) { ty }
                else if let Some(sig) = self.env.functions.get(&sym(name)).cloned() {
                    if !self.env.pure_fns_absent {
                        let callee = self.purity_callee(name);
                        self.record_purity_ref(callee, expr.span);
                    }
                    self.reject_mut_param_fn_value(name.as_str(), &sig, true);
                    self.fn_value_ty(&sig)
                }
                else {
                    self.report_undefined_variable(name)
                }
    }

    fn selective_fn_value_ty(&mut self, name: &str, span: Option<crate::ast::Span>) -> Option<Ty> {
        let own_key = match &self.current_module_prefix {
            Some(p) => sym(&format!("{}.{}", p, name)),
            None => sym(name),
        };
        if self.env.functions.contains_key(&own_key) {
            return None;
        }
        let module = self.env.selective_fn_module(&sym(name))?;
        let qualified = sym(&format!("{}.{}", module.as_str(), name));
        let (sig, user_fn) = match crate::stdlib::lookup_sig(module.as_str(), name) {
            Some(sig) => (sig, false),
            None => (self.env.functions.get(&qualified).cloned()?, true),
        };
        self.env.import_table.used.insert(module);
        if !self.env.pure_fns_absent {
            let callee = self.purity_callee(name);
            self.record_purity_ref(callee, span);
        }
        self.reject_mut_param_fn_value(name, &sig, user_fn);
        Some(self.instantiated_fn_value_ty(name, &sig))
    }

    pub(crate) fn fn_value_ty(&self, sig: &crate::types::FnSig) -> Ty {
        let ret = if sig.is_effect && !sig.ret.is_result() {
            Ty::result(sig.ret.clone(), Ty::String)
        } else {
            sig.ret.clone()
        };
        Ty::Fn {
            params: sig.params.iter().map(|(_, t)| t.clone()).collect(),
            ret: Box::new(ret),
            is_effect: false,
        }
    }

    pub(crate) fn instantiated_fn_value_ty(&mut self, name: &str, sig: &crate::types::FnSig) -> Ty {
        let ty = self.fn_value_ty(sig);
        if sig.generics.is_empty() {
            return ty;
        }
        let fresh: std::collections::HashMap<Sym, Ty> = sig.generics.iter().map(|g| (*g, self.fresh_var())).collect();
        self.defer_fn_value_protocol_bounds(name, sig, &fresh);
        crate::types::substitute(&ty, &fresh)
    }

    fn report_undefined_variable(&mut self, name: &str) -> Ty {
                let foreign = match name {
                    "nil" | "null" => Some("Almide writes an absent value as `none`, and a present one as `some(x)`"),
                    "defer" => Some("Almide has no `defer`: write the call where it must run, after the lines it follows"),
                    _ => None,
                };
                let (hint, fix): (String, Option<String>) = if let Some(hint) = foreign {
                    (hint.to_string(), None)
                } else if crate::stdlib::is_import_suggestable(name) {
                    let desc = crate::stdlib::module_description(name);
                    (format!("Add `import {}` (stdlib: {})\nOr run `almide fmt` to auto-add missing imports", name, desc),
                     Some(format!("import {}", name)))
                } else {
                    let candidates = self.env.all_visible_names();
                    if let Some(suggestion) = almide_base::diagnostic::suggest(name, candidates.iter().map(|s| s.as_str())) {
                        (format!("Did you mean `{}`?", suggestion), Some(suggestion.to_string()))
                    } else {
                        ("Check the variable name".to_string(), None)
                    }
                };
                let mut diag = super::err(format!("undefined variable '{}'", name), hint, format!("variable {}", name)).with_code("E003");
                if let Some(fix) = fix {
                    if let Some(stripped) = fix.strip_prefix("import ") {
                        diag = diag.with_suggested_fix(
                            1, 1, 1,
                            format!("import {}\n", stripped),
                        );
                    } else if let Some(span) = self.current_span {
                        diag = diag.with_suggested_fix(
                            span.line, span.col, span.end_col,
                            fix,
                        );
                    } else {
                        diag = diag.with_try(format!("// {}  →  {}\n{}", name, fix, fix));
                    }
                }
                self.emit(diag);
                Ty::Unknown
    }

}

fn same_head_applied_mismatch(lc: &Ty, rc: &Ty) -> bool {
    fn fully_concrete(t: &Ty) -> bool {
        let hit = |t: &Ty| matches!(t, Ty::Unknown | Ty::TypeVar(_) | Ty::Never);
        !hit(t) && !t.any_child_recursive(&hit)
    }
    match (lc, rc) {
        (Ty::Applied(c1, _), Ty::Applied(c2, _)) =>
            c1 == c2 && lc != rc && fully_concrete(lc) && fully_concrete(rc),
        _ => false,
    }
}

fn scalar_kind_mismatch(lc: &Ty, rc: &Ty) -> bool {
    fn kind(t: &Ty) -> Option<u8> {
        Some(match t {
            Ty::Int | Ty::Float | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
            | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
            | Ty::Float32 | Ty::Float64 => 0,
            Ty::String => 1,
            Ty::Bool => 2,
            Ty::Bytes => 3,
            Ty::Unit => 4,
            Ty::Matrix => 5,
            Ty::RawPtr => 6,
            _ => return None,
        })
    }
    matches!((kind(lc), kind(rc)), (Some(a), Some(b)) if a != b)
}

