use super::Checker;
use super::types::resolve_ty;
use crate::ast::{self, ExprKind};
use crate::types::{Ty, TypeConstructorId};

type Bindings = std::collections::HashMap<almide_base::intern::Sym, Ty>;

const MAX_DEPTH: usize = 8;

type Expanded = std::collections::HashMap<almide_base::intern::Sym, Vec<(Vec<Ty>, usize)>>;

fn first_expansion(seen: &mut Expanded, name: almide_base::intern::Sym, args: &[Ty], depth: usize) -> bool {
    let at = seen.entry(name).or_default();
    match at.iter_mut().find(|(a, _)| a.as_slice() == args) {
        Some((_, d)) if *d <= depth => false,
        Some((_, d)) => {
            *d = depth;
            true
        }
        None => {
            at.push((args.to_vec(), depth));
            true
        }
    }
}

impl Checker {
    fn expect_view(&self, t: &Ty) -> Ty {
        self.env.resolve_named(&resolve_ty(t, &self.uf))
    }

    pub(crate) fn holds_effect_fn(&self, t: &Ty) -> bool {
        self.type_holds(t, 0, &mut Expanded::new(), &|v| matches!(v, Ty::Fn { is_effect: true, .. }))
    }

    fn holds_fn(&self, t: &Ty) -> bool {
        self.type_holds(t, 0, &mut Expanded::new(), &|v| v.is_fn())
    }

    fn type_holds(&self, t: &Ty, depth: usize, seen: &mut Expanded, hit: &dyn Fn(&Ty) -> bool) -> bool {
        if depth > MAX_DEPTH {
            return false;
        }
        let t = resolve_ty(t, &self.uf);
        if let Ty::Named(name, args) = &t
            && !first_expansion(seen, *name, args, depth)
        {
            return false;
        }
        let view = self.env.resolve_named(&t);
        hit(&view) || view.children().iter().any(|c| self.type_holds(c, depth + 1, seen, hit))
    }

    pub(crate) fn expect_expr(&mut self, expr: &ast::Expr, expected: &Ty) {
        if !self.holds_fn(expected) {
            return;
        }
        let holds_effect = self.holds_effect_fn(expected);
        let t = self.expect_view(expected);
        match &expr.kind {
            ExprKind::Lambda { .. } if matches!(t, Ty::Fn { .. }) => {
                self.lambda_expect.insert(expr.id, t);
            }
            ExprKind::Paren { expr: e } | ExprKind::Block { expr: Some(e), .. } => self.expect_expr(e, &t),
            ExprKind::If { then, else_, .. } => {
                self.expect_expr(then, &t);
                self.expect_expr(else_, &t);
            }
            ExprKind::Match { arms, .. } => arms.iter().for_each(|a| self.expect_expr(&a.body, &t)),
            ExprKind::UnwrapOr { expr: inner, fallback } => {
                self.expect_expr(inner, &Ty::option(t.clone()));
                if holds_effect {
                    self.qq_fallback_expect.insert(fallback.id, t);
                }
            }
            ExprKind::Call { .. } if holds_effect => {
                self.call_expect.insert(expr.id, t);
            }
            ExprKind::Pipe { right, .. } if holds_effect && matches!(right.kind, ExprKind::Call { .. }) => {
                self.call_expect.insert(right.id, t);
            }
            ExprKind::Call { .. } | ExprKind::Pipe { .. } => {}
            _ => self.expect_data(expr, &t),
        }
    }

    fn expect_data(&mut self, expr: &ast::Expr, t: &Ty) {
        use TypeConstructorId::{List, Map, Option as Opt, Result as Res};
        match (&expr.kind, t) {
            (ExprKind::Some { expr: e }, Ty::Applied(Opt, a))
            | (ExprKind::Ok { expr: e }, Ty::Applied(Res, a)) => {
                if let Some(inner) = a.first() {
                    self.expect_expr(e, inner);
                }
            }
            (ExprKind::Err { expr: e }, Ty::Applied(Res, a)) => {
                if let Some(inner) = a.get(1) {
                    self.expect_expr(e, inner);
                }
            }
            (ExprKind::List { elements }, Ty::Applied(List, a)) if a.len() == 1 => {
                elements.iter().for_each(|e| self.expect_expr(e, &a[0]));
            }
            (ExprKind::MapLiteral { entries }, Ty::Applied(Map, a)) if a.len() == 2 => {
                for (k, v) in entries {
                    self.expect_expr(k, &a[0]);
                    self.expect_expr(v, &a[1]);
                }
            }
            (ExprKind::Tuple { elements }, Ty::Tuple(ts)) => {
                elements.iter().zip(ts).for_each(|(e, et)| self.expect_expr(e, et));
            }
            (ExprKind::Record { fields, .. }, Ty::Record { fields: decl } | Ty::OpenRecord { fields: decl }) => {
                self.expect_fields(fields, decl);
            }
            _ => {}
        }
    }

    fn expect_fields(&mut self, fields: &[ast::FieldInit], decl: &[(almide_base::intern::Sym, Ty)]) {
        for f in fields {
            if let Some((_, ft)) = decl.iter().find(|(n, _)| *n == f.name) {
                self.expect_expr(&f.value, ft);
            }
        }
    }

    pub(crate) fn expect_named_record_fields(&mut self, name: almide_base::intern::Sym, fields: &[ast::FieldInit]) {
        if let Ty::Record { fields: decl } = self.env.resolve_named(&Ty::Named(name, Default::default())) {
            self.expect_fields(fields, &decl);
        }
    }

    pub(crate) fn arm_call_expect(&mut self, id: ast::ExprId) {
        self.pending_call_ret = self.call_expect.remove(&id);
    }

    pub(crate) fn bindings_from_expected_ret(&mut self, sig: Option<&crate::types::FnSig>) -> Bindings {
        let mut seeds = Bindings::new();
        let expected = self.pending_call_ret.take();
        if let (Some(sig), Some(expected)) = (sig, expected)
            && !sig.generics.is_empty()
        {
            crate::types::unify(&sig.ret, &expected, &mut seeds);
            seeds.retain(|g, _| sig.generics.contains(g));
        }
        seeds
    }

    pub(crate) fn expected_bindings_view(&self, seeds: &Bindings, bindings: &Bindings) -> Bindings {
        let mut view = seeds.clone();
        for (g, actual) in bindings {
            if !seeds.contains_key(g) || self.holds_pure_fn(actual) {
                view.insert(*g, actual.clone());
            }
        }
        view
    }

    pub(crate) fn holds_pure_fn(&self, t: &Ty) -> bool {
        let pure = |v: &Ty| matches!(v, Ty::Fn { is_effect: false, ret, .. } if !ret.is_result());
        self.type_holds(t, 0, &mut Expanded::new(), &pure)
    }

    pub(crate) fn expect_spread_fields(&mut self, base: &Ty, fields: &[ast::FieldInit]) {
        if let Ty::Record { fields: decl } | Ty::OpenRecord { fields: decl } = self.expect_view(base) {
            self.expect_fields(fields, &decl);
        }
    }

    pub(crate) fn expect_constructor_arg(&mut self, name: almide_base::intern::Sym, at: usize, arg: &ast::Expr) {
        let case = self.env.lookup_ctor_in(&name, self.current_module_prefix.as_deref()).map(|(_, case)| case);
        if let Some(crate::types::VariantCase { payload: crate::types::VariantPayload::Tuple(tys), .. }) = case
            && let Some(ty) = tys.get(at).cloned()
        {
            self.expect_expr(arg, &ty);
        }
    }

    pub(crate) fn take_lambda_expect(&mut self, id: ast::ExprId) -> Option<Ty> {
        self.lambda_expect.remove(&id)
    }
}

impl Checker {
    pub(crate) fn merge_lambda_expect(
        &mut self,
        id: ast::ExprId,
        slot_effect: bool,
        ret_expect: &mut Option<Ty>,
        param_hint: &mut Option<Vec<Option<Ty>>>,
    ) -> bool {
        let Some(expected) = self.take_lambda_expect(id) else {
            return slot_effect;
        };
        let holds_effect = self.holds_effect_fn(&expected);
        let Ty::Fn { params, ret, is_effect } = expected else {
            return slot_effect;
        };
        if holds_effect || (ret_expect.is_none() && self.holds_fn(&ret)) {
            *ret_expect = Some(*ret);
        }
        if param_hint.is_none() && !params.iter().any(Ty::contains_typevar) {
            *param_hint = Some(params.into_iter().map(Some).collect());
        }
        slot_effect || is_effect
    }
}
