use super::buf_owner::{children, unparen};
use crate::ast::{Decl, Expr, ExprId, ExprKind, PlaceStep, Program, Stmt};
use crate::concurrent_reach::pattern_binders;
use almide_base::intern::Sym;
use std::collections::{HashMap, HashSet};

pub(super) struct Reach {
    by_fn: HashMap<Sym, HashSet<Sym>>,
    vars: HashSet<Sym>,
    outer: HashSet<ExprId>,
    by_value: HashSet<Sym>,
}

impl Reach {
    pub(super) fn of(program: &Program) -> Self {
        let vars: HashSet<Sym> = program.decls.iter().filter_map(|d| match d { Decl::TopLet { name, .. } => Some(*name), _ => None }).collect();
        let mut outer = HashSet::new();
        let mut direct: HashMap<Sym, HashSet<Sym>> = HashMap::new();
        for d in &program.decls {
            let (name, mut bound, body) = match d {
                Decl::Fn { name, params, body: Some(body), .. } => (Some(*name), params.iter().map(|p| p.name).collect(), body),
                Decl::Test { body, .. } => (None, Vec::new(), body),
                _ => continue,
            };
            let mut named = HashSet::new();
            free(body, &mut bound, &mut |n, id| {
                named.insert(n);
                outer.extend(id);
            });
            if let Some(name) = name {
                direct.insert(name, named);
            }
        }
        let mut by_fn: HashMap<Sym, HashSet<Sym>> = direct.iter().map(|(f, named)| (*f, named & &vars)).collect();
        loop {
            let mut grew = false;
            for (f, named) in &direct {
                let more: HashSet<Sym> = named.iter().filter_map(|c| by_fn.get(c)).flatten().copied().collect();
                let mine = by_fn.get_mut(f).expect("every fn has a row");
                let before = mine.len();
                mine.extend(more);
                grew |= mine.len() != before;
            }
            if !grew {
                break;
            }
        }
        let mut reach = Reach { by_fn, vars, outer, by_value: HashSet::new() };
        reach.by_value = reach.reached_by_values(program);
        reach
    }

    fn reached_by_values(&self, program: &Program) -> HashSet<Sym> {
        let mut out = HashSet::new();
        for d in &program.decls {
            let (Decl::Fn { body: Some(body), .. } | Decl::Test { body, .. }) = d else { continue };
            let mut called: HashSet<ExprId> = HashSet::new();
            crate::ast::visit_expr(body, &mut |e| match &e.kind {
                ExprKind::Call { callee, .. } => {
                    called.insert(callee.id);
                }
                ExprKind::Lambda { body, .. } => free(body, &mut Vec::new(), &mut |n, id| {
                    if id.is_some_and(|id| self.outer.contains(&id)) {
                        out.extend(self.by_fn.get(&n).into_iter().flatten().copied());
                        out.extend(self.vars.get(&n));
                    }
                }),
                ExprKind::Ident { name } if self.is_outer(e) && !called.contains(&e.id) => {
                    out.extend(self.by_fn.get(name).into_iter().flatten().copied());
                }
                _ => {}
            });
        }
        out
    }

    pub(super) fn is_outer(&self, e: &Expr) -> bool {
        self.outer.contains(&e.id)
    }

    pub(super) fn callee(&self, callee: &Expr) -> Option<Sym> {
        match &callee.kind {
            ExprKind::Ident { name } if self.is_outer(callee) => Some(*name),
            _ => None,
        }
    }

    pub(super) fn fn_reaches(&self, f: Sym, var: Sym) -> bool {
        self.by_fn.get(&f).is_some_and(|vars| vars.contains(&var))
    }

    pub(super) fn value_reaches(&self, arg: &Expr, body: &Expr, var: Sym) -> bool {
        let arg = unparen(arg);
        match &arg.kind {
            ExprKind::Ident { name } if self.is_outer(arg) => self.fn_reaches(*name, var),
            ExprKind::Ident { name } => {
                let mut bindings = 0;
                let mut found = false;
                crate::ast::visit_expr(body, &mut |e| {
                    if let ExprKind::Block { stmts, .. } | ExprKind::While { body: stmts, .. } | ExprKind::ForIn { body: stmts, .. } = &e.kind {
                        for s in stmts {
                            if let Stmt::Let { name: n, value, .. } = s
                                && n == name
                                && matches!(unparen(value).kind, ExprKind::Lambda { .. })
                            {
                                bindings += 1;
                                found |= self.closure_reaches(value, var);
                            }
                        }
                    }
                });
                if bindings > 0 { found } else { self.by_value.contains(&var) }
            }
            ExprKind::Lambda { .. } => self.closure_reaches(arg, var),
            _ => self.by_value.contains(&var),
        }
    }

    fn closure_reaches(&self, value: &Expr, var: Sym) -> bool {
        let ExprKind::Lambda { body, .. } = &unparen(value).kind else { return false };
        let mut found = false;
        free(body, &mut Vec::new(), &mut |n, id| {
            found |= id.is_some_and(|id| self.outer.contains(&id)) && (n == var || self.fn_reaches(n, var));
        });
        found
    }
}

type Out<'o> = &'o mut dyn FnMut(Sym, Option<ExprId>);

fn free(e: &Expr, bound: &mut Vec<Sym>, out: Out) {
    match &e.kind {
        ExprKind::Ident { name } => {
            if !bound.contains(name) {
                out(*name, Some(e.id));
            }
        }
        ExprKind::Paren { expr } | ExprKind::Scoped { body: expr, .. } => free(expr, bound, out),
        ExprKind::Block { stmts, expr } => {
            let depth = bound.len();
            free_stmts(stmts, bound, out);
            if let Some(t) = expr {
                free(t, bound, out);
            }
            bound.truncate(depth);
        }
        ExprKind::Call { callee, args, named_args, .. } => {
            free(callee, bound, out);
            for a in args.iter().chain(named_args.iter().map(|(_, a)| a)) {
                free(a, bound, out);
            }
        }
        ExprKind::Pipe { left, right } => {
            free(left, bound, out);
            free(right, bound, out);
        }
        ExprKind::If { cond, then, else_ } => {
            for x in [cond, then, else_] {
                free(x, bound, out);
            }
        }
        ExprKind::IfLet { name, scrutinee, then, else_, .. } => {
            free(scrutinee, bound, out);
            under([*name], then, bound, out);
            free(else_, bound, out);
        }
        ExprKind::Match { subject, arms } => {
            free(subject, bound, out);
            for a in arms {
                let names = pattern_binders(&a.pattern);
                if let Some(g) = &a.guard {
                    under(names.iter().copied(), g, bound, out);
                }
                under(names, &a.body, bound, out);
            }
        }
        ExprKind::ForIn { var, var_tuple, iterable, body, .. } => {
            free(iterable, bound, out);
            let depth = bound.len();
            bound.push(*var);
            bound.extend(var_tuple.iter().flatten().copied());
            free_stmts(body, bound, out);
            bound.truncate(depth);
        }
        ExprKind::While { cond, body } => {
            free(cond, bound, out);
            let depth = bound.len();
            free_stmts(body, bound, out);
            bound.truncate(depth);
        }
        ExprKind::Lambda { params, body } => {
            let names = params.iter().flat_map(|p| std::iter::once(p.name).chain(p.tuple_names.iter().flatten().copied()));
            under(names, body, bound, out);
        }
        _ => {
            for k in children(e) {
                free(k, bound, out);
            }
        }
    }
}

fn under(names: impl IntoIterator<Item = Sym>, e: &Expr, bound: &mut Vec<Sym>, out: Out) {
    let depth = bound.len();
    bound.extend(names);
    free(e, bound, out);
    bound.truncate(depth);
}

fn place(target: Sym, path: &[PlaceStep], bound: &mut Vec<Sym>, out: Out) {
    if !bound.contains(&target) {
        out(target, None);
    }
    for i in path.iter().filter_map(PlaceStep::index) {
        free(i, bound, out);
    }
}

fn free_stmts(stmts: &[Stmt], bound: &mut Vec<Sym>, out: Out) {
    for s in stmts {
        match s {
            Stmt::Let { name, value, .. } | Stmt::Var { name, value, .. } => {
                free(value, bound, out);
                bound.push(*name);
            }
            Stmt::LetDestructure { pattern, value, .. } => {
                free(value, bound, out);
                bound.extend(pattern_binders(pattern));
            }
            Stmt::Assign { name, value, .. } => {
                place(*name, &[], bound, out);
                free(value, bound, out);
            }
            Stmt::IndexAssign { target, path, index, value, .. } => {
                place(*target, path, bound, out);
                free(index, bound, out);
                free(value, bound, out);
            }
            Stmt::FieldAssign { target, path, value, .. } => {
                place(*target, path, bound, out);
                free(value, bound, out);
            }
            Stmt::Guard { cond, else_, .. } => {
                free(cond, bound, out);
                free(else_, bound, out);
            }
            Stmt::GuardLet { name, scrutinee, else_, fail, .. } => {
                free(scrutinee, bound, out);
                under(fail.iter().flat_map(pattern_binders), else_, bound, out);
                bound.push(*name);
            }
            Stmt::Expr { expr, .. } => free(expr, bound, out),
            Stmt::Comment { .. } | Stmt::Error { .. } => {}
        }
    }
}
