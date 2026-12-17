use std::collections::{BTreeMap, HashMap, HashSet};

use almide_base::intern::{sym, Sym};
use almide_lang::ast::{self, Expr, ExprId, ExprKind, LambdaParam, TypeExpr};

use super::collect_binders;
use super::fallible_user_hof::{
    called_mut, is_direct_cb_call, names_a_module, twin_name, unparenthesized, wrap_in_unwrap, HofCandidate,
};

pub(super) struct Received<'a> {
    cb: Sym,
    arity: usize,
    candidates: &'a BTreeMap<Sym, HofCandidate>,
    is_module: &'a dyn Fn(Sym) -> bool,
    bound: HashSet<Sym>,
    containers: HashMap<Sym, String>,
}

enum Site {
    User(Sym),
    Library,
}

impl<'a> Received<'a> {
    pub(super) fn new(
        c: &HofCandidate,
        params: &[ast::Param],
        body: &Expr,
        candidates: &'a BTreeMap<Sym, HofCandidate>,
        is_module: &'a dyn Fn(Sym) -> bool,
    ) -> Self {
        let mut names = Vec::new();
        collect_binders(body, &mut names);
        let bound: HashSet<Sym> = names.iter().map(|n| sym(n)).chain(params.iter().map(|p| p.name)).collect();
        let containers = params
            .iter()
            .filter(|p| !names.iter().any(|n| n == p.name.as_str()))
            .filter_map(|p| match &p.ty {
                TypeExpr::Generic { name, .. } => Some((p.name, name.as_str().to_lowercase())),
                _ => None,
            })
            .collect();
        let arity = match &params[c.param_idx].ty {
            TypeExpr::Fn { params, .. } => params.len(),
            _ => 0,
        };
        Received { cb: c.cb_name, arity, candidates, is_module, bound, containers }
    }

    pub(super) fn rebinds_the_callback(&self, body: &Expr) -> bool {
        let mut names = Vec::new();
        collect_binders(body, &mut names);
        names.iter().any(|n| n == self.cb.as_str())
    }

    pub(super) fn only_called_or_forwarded(&self, body: &Expr) -> bool {
        let later = runs_later(body);
        let piped = piped_calls(body);
        let mut uses: Vec<*const Expr> = Vec::new();
        let mut handled: HashSet<*const Expr> = HashSet::new();
        ast::visit_expr(body, &mut |e| {
            if self.is_cb(e) {
                uses.push(e);
            }
            if later.contains(&(e as *const Expr)) || piped.contains(&(e as *const Expr)) {
                return;
            }
            if let ExprKind::Call { callee, .. } = &e.kind
                && is_direct_cb_call(e, self.cb)
            {
                handled.insert(&**callee);
            } else if let Some((_, arg)) = self.site(e) {
                handled.insert(arg);
            }
        });
        uses.iter().all(|u| handled.contains(u))
    }

    pub(super) fn forwarded_to(&self, body: &Expr) -> Vec<Sym> {
        let mut out = Vec::new();
        ast::visit_expr(body, &mut |e| {
            if let Some((Site::User(name), _)) = self.site(e) {
                out.push(name);
            }
        });
        out
    }

    pub(super) fn propagate(&self, body: &mut Expr, next_id: &mut u32) {
        let mut done: HashSet<ExprId> = HashSet::new();
        ast::visit_expr_mut(body, &mut |e| {
            if done.contains(&e.id) {
                return;
            }
            if !is_direct_cb_call(e, self.cb) {
                match self.site(e).map(|(site, _)| site) {
                    Some(Site::User(name)) => {
                        if let Some(callee) = called_mut(e) {
                            *callee = twin_name(name);
                        }
                    }
                    Some(Site::Library) => self.call_back_with_bang(e, &mut done, next_id),
                    None => return,
                }
            }
            done.insert(e.id);
            if let ExprKind::Pipe { right, .. } = &e.kind {
                done.insert(right.id);
            }
            wrap_in_unwrap(e, next_id);
        });
    }

    fn is_cb(&self, e: &Expr) -> bool {
        matches!(&e.kind, ExprKind::Ident { name } if *name == self.cb)
    }

    fn site<'e>(&self, e: &'e Expr) -> Option<(Site, &'e Expr)> {
        let (call, piped) = match &e.kind {
            ExprKind::Pipe { right, .. } => (&**right, true),
            _ => (e, false),
        };
        let ExprKind::Call { callee, args, named_args, .. } = &call.kind else { return None };
        if !named_args.is_empty() {
            return None;
        }
        if let Some(at) = self.library_slot(callee, piped) {
            let arg = unparenthesized(args.get(at)?);
            return self.is_cb(arg).then_some((Site::Library, arg));
        }
        let (name, before) = match &callee.kind {
            ExprKind::Ident { name } if !self.bound.contains(name) => (*name, usize::from(piped)),
            ExprKind::Member { object, field } if !piped && !names_a_module(object, self.is_module) => (*field, 1),
            _ => return None,
        };
        let c = self.candidates.get(&name).filter(|c| matches!(callee.kind, ExprKind::Ident { .. }) || c.method)?;
        let arg = unparenthesized(args.get(c.param_idx.checked_sub(before)?)?);
        self.is_cb(arg).then_some((Site::User(name), arg))
    }

    fn library_slot(&self, callee: &Expr, piped: bool) -> Option<usize> {
        let ExprKind::Member { object, field } = &callee.kind else { return None };
        let ExprKind::Ident { name } = &object.kind else { return None };
        let (module, before) = match self.containers.get(name) {
            Some(container) if !piped => (container.as_str(), 1),
            _ if !self.bound.contains(name) && (self.is_module)(*name) => (name.as_str(), usize::from(piped)),
            _ => return None,
        };
        if !almide_lang::fallible_hofs::is_fallible_hof(module, field.as_str()) {
            return None;
        }
        crate::bundled_sigs::callback_position(module, field.as_str())?.checked_sub(before)
    }

    fn call_back_with_bang(&self, site: &mut Expr, done: &mut HashSet<ExprId>, next_id: &mut u32) {
        if let ExprKind::Pipe { right, .. } = &mut site.kind {
            self.lambda_for_callback(right, true, done, next_id);
        } else {
            self.lambda_for_callback(site, false, done, next_id);
        }
    }

    fn lambda_for_callback(&self, call: &mut Expr, piped: bool, done: &mut HashSet<ExprId>, next_id: &mut u32) {
        let ExprKind::Call { callee, args, .. } = &mut call.kind else { return };
        let Some(arg) = self.library_slot(callee, piped).and_then(|at| args.get_mut(at)) else { return };
        let span = arg.span;
        let mut make = |kind: ExprKind| {
            *next_id += 1;
            Expr { id: ExprId(*next_id), span, kind }
        };
        let names: Vec<Sym> = (0..self.arity).map(|i| sym(&format!("__given{i}"))).collect();
        let callee = Box::new(make(ExprKind::Ident { name: self.cb }));
        let given = names.iter().map(|&name| make(ExprKind::Ident { name })).collect();
        let call = make(ExprKind::Call { callee, args: given, named_args: vec![], type_args: None });
        done.insert(call.id);
        let body = Box::new(make(ExprKind::Unwrap { expr: Box::new(call) }));
        let params = names.iter().map(|&name| LambdaParam { name, tuple_names: None, ty: None }).collect();
        *arg = make(ExprKind::Lambda { params, body });
        *next_id += 1;
    }
}

fn runs_later(body: &Expr) -> HashSet<*const Expr> {
    let mut out: HashSet<*const Expr> = HashSet::new();
    ast::visit_expr(body, &mut |e| {
        if matches!(&e.kind, ExprKind::ForIn { .. } | ExprKind::While { .. } | ExprKind::Lambda { .. }) {
            ast::visit_expr(e, &mut |c| {
                out.insert(c);
            });
        }
    });
    out
}

fn piped_calls(body: &Expr) -> HashSet<*const Expr> {
    let mut out: HashSet<*const Expr> = HashSet::new();
    ast::visit_expr(body, &mut |e| {
        let ExprKind::Pipe { right, .. } = &e.kind else { return };
        let mut call: &Expr = right;
        while let ExprKind::Unwrap { expr } | ExprKind::Try { expr } | ExprKind::ToOption { expr } = &call.kind {
            call = expr;
        }
        out.insert(call);
    });
    out
}
