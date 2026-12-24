use std::cell::OnceCell;
use std::collections::{HashMap, HashSet};

use almide_ir::visit::{IrVisitor, walk_expr, walk_pattern, walk_stmt};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrPattern, IrStmt, IrStmtKind, VarId};

use crate::list_take::{operand_reading, reads};
use crate::match_take::Hands;
use crate::types_table::TypeTable;
use crate::writeback_move::{MovedPlaces, Place};
use crate::{FnTable, SliceTy};

struct SpineMatch<'e> {
    subject: VarId,
    arms: &'e [IrMatchArm],
    valued: bool,
    always: bool,
}

fn spine_matches<'e>(e: &'e IrExpr, (valued, always): (bool, bool), out: &mut Vec<SpineMatch<'e>>) {
    match &e.kind {
        IrExprKind::Block { stmts, expr } => {
            for s in stmts {
                match &s.kind {
                    IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => spine_matches(value, (true, always), out),
                    IrStmtKind::Expr { expr } => spine_matches(expr, (false, always), out),
                    _ => {}
                }
            }
            if let Some(t) = expr {
                spine_matches(t, (valued, always), out);
            }
        }
        IrExprKind::If { then, else_, .. } => {
            spine_matches(then, (valued, false), out);
            spine_matches(else_, (valued, false), out);
        }
        IrExprKind::Match { subject, arms } => {
            if let IrExprKind::Var { id } = &subject.kind {
                out.push(SpineMatch { subject: *id, arms, valued, always });
            }
            arms.iter().for_each(|a| spine_matches(&a.body, (valued, false), out));
        }
        _ => {}
    }
}

fn sole_reads(body: &IrExpr) -> Vec<SpineMatch<'_>> {
    let mut found = Vec::new();
    spine_matches(body, (true, true), &mut found);
    found.retain(|m| reads(body, m.subject) == 1);
    found
}

pub(crate) fn matched_params(params: &[(VarId, SliceTy)], is_mut: &[bool], body: &IrExpr) -> HashMap<VarId, bool> {
    let kept = |v: VarId| params.iter().zip(is_mut).any(|(&(p, _), &m)| p == v && !m);
    sole_reads(body).into_iter().filter(|m| kept(m.subject)).map(|m| (m.subject, m.always)).collect()
}

#[derive(Clone)]
pub(crate) struct Caller<'a> {
    pub(crate) body: &'a IrExpr,
    pub(crate) module: Option<String>,
    pub(crate) params: Option<(usize, &'a IrFunction)>,
}

#[derive(Default)]
struct Sites {
    lent: HashSet<(usize, usize)>,
    handed: HashSet<(usize, usize)>,
    escaped: HashSet<usize>,
    unknown: HashSet<String>,
}

struct Reader<'t> {
    names: Names<'t>,
    owned: &'t [Vec<bool>],
    asked: &'t HashSet<(usize, usize)>,
    body: &'t IrExpr,
    caller: Option<(usize, &'t IrFunction)>,
    moved: MovedPlaces,
    held: OnceCell<Held<'t>>,
    last: OnceCell<HashSet<*const IrExpr>>,
    sites: &'t mut Sites,
}

#[derive(Clone, Copy)]
struct Names<'t> {
    table: &'t FnTable,
    types: &'t TypeTable,
    module: Option<&'t str>,
}

impl Names<'_> {
    fn of(&self, name: &str) -> Option<usize> {
        let by_name = &self.table.by_name;
        self.module.and_then(|m| by_name.get(&format!("{m}.{name}"))).or_else(|| by_name.get(name)).copied()
    }

    fn target(&self, target: &CallTarget) -> Option<Result<usize, String>> {
        match target {
            CallTarget::Named { name } if self.types.ctors.contains_key(name.as_str()) => None,
            CallTarget::Named { name } => Some(self.of(name.as_str()).ok_or_else(|| last_segment(name.as_str()))),
            CallTarget::Module { module, func, .. } => {
                self.table.by_name.get(&format!("{module}.{func}")).copied().map(Ok)
            }
            CallTarget::Method { method, .. } => Some(Err(last_segment(method.as_str()))),
            CallTarget::Computed { .. } => None,
        }
    }
}

fn last_segment(name: &str) -> String {
    name.rsplit('.').next().unwrap_or(name).to_string()
}

impl Reader<'_> {
    fn hands_over(&self, args: &[IrExpr], a: &IrExpr) -> bool {
        let Some(place) = Place::of(a) else { return makes_fresh(a) };
        let Place::Var(v) = place else { return false };
        let lent = self.caller.is_some_and(|(i, f)| f.params.iter().position(|p| p.var == v).is_some_and(|k| !self.owned[i][k]));
        if lent {
            return false;
        }
        let held = self.held.get_or_init(|| held_elsewhere(self.body, self.names.types));
        !held.named.contains(&v) && (self.moved.at(args).contains(&place) || (!held.shared.contains(&v) && self.passes_last(a)))
    }

    fn passes_last(&self, a: &IrExpr) -> bool {
        let last = self.last.get_or_init(|| {
            let asked = |target: &CallTarget, k| matches!(self.names.target(target), Some(Ok(j)) if self.asked.contains(&(j, k)));
            let mut out = HashSet::new();
            crate::rebind_move::last_passes(self.body, &asked, |read| {
                out.insert(std::ptr::from_ref(read));
            });
            out
        });
        last.contains(&std::ptr::from_ref(a))
    }

    fn call(&mut self, target: &CallTarget, args: &[IrExpr]) {
        match self.names.target(target) {
            Some(Ok(j)) => {
                for (k, a) in args.iter().enumerate().filter(|&(k, _)| self.asked.contains(&(j, k))) {
                    let side = if self.hands_over(args, a) { &mut self.sites.handed } else { &mut self.sites.lent };
                    side.insert((j, k));
                }
            }
            Some(Err(name)) => {
                self.sites.unknown.insert(name);
            }
            None => {}
        }
    }

    fn escape(&mut self, name: &str) {
        match self.names.of(name) {
            Some(j) => self.sites.escaped.insert(j),
            None => self.sites.unknown.insert(last_segment(name)),
        };
    }
}

struct Held<'t> {
    types: &'t TypeTable,
    named: HashSet<VarId>,
    shared: HashSet<VarId>,
}

impl Held<'_> {
    fn keep<'e>(&mut self, values: impl IntoIterator<Item = &'e IrExpr>) {
        self.named.extend(values.into_iter().filter_map(|e| match &e.kind {
            IrExprKind::Var { id } => Some(*id),
            _ => None,
        }));
    }
}

impl IrVisitor for Held<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Tuple { elements } | IrExprKind::List { elements } => self.keep(elements),
            IrExprKind::Record { fields, .. } | IrExprKind::SpreadRecord { fields, .. } => self.keep(fields.iter().map(|(_, f)| f)),
            IrExprKind::OptionSome { expr } | IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr } => self.keep([&**expr]),
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if self.types.ctors.contains_key(name.as_str()) => self.keep(args),
            IrExprKind::ForIn { var, var_tuple, .. } => self.shared.extend(var_tuple.iter().flatten().chain([var])),
            IrExprKind::Lambda { params, .. } => self.shared.extend(params.iter().map(|(v, _)| *v)),
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { var, value, .. } | IrStmtKind::Assign { var, value } = &s.kind {
            self.keep([value]);
            if !makes_fresh(value) {
                self.shared.insert(*var);
            }
        }
        walk_stmt(self, s);
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.shared.insert(*var);
        }
        walk_pattern(self, p);
    }
}

fn held_elsewhere<'t>(body: &IrExpr, types: &'t TypeTable) -> Held<'t> {
    let mut held = Held { types, named: HashSet::new(), shared: HashSet::new() };
    held.visit_expr(body);
    held
}

fn makes_fresh(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Call { target, .. } => !matches!(target, CallTarget::Module { module, .. } if module.as_str() == "prim"),
        IrExprKind::Block { expr: Some(t), .. } => makes_fresh(t),
        IrExprKind::If { then, else_, .. } => makes_fresh(then) && makes_fresh(else_),
        IrExprKind::Match { arms, .. } => arms.iter().all(|a| makes_fresh(&a.body)),
        k => crate::rc_ownership::rc_certainly_fresh(k),
    }
}

impl IrVisitor for Reader<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Block { stmts, expr } => self.moved.note(stmts, expr.as_deref()),
            IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => self.moved.note(body, None),
            IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => self.call(target, args),
            IrExprKind::FnRef { name } | IrExprKind::ClosureCreate { func_name: name, .. } => self.escape(name.as_str()),
            _ => {}
        }
        walk_expr(self, e);
    }
}

pub(crate) struct Choice<'a> {
    pub(crate) callers: &'a [Caller<'a>],
    pub(crate) table: &'a FnTable,
    pub(crate) types: &'a TypeTable,
}

impl Choice<'_> {
    fn sites(&self, owned: &[Vec<bool>], asked: &HashSet<(usize, usize)>) -> Sites {
        let mut sites = Sites::default();
        for c in self.callers {
            let names = Names { table: self.table, types: self.types, module: c.module.as_deref() };
            Reader {
                names,
                owned,
                asked,
                body: c.body,
                caller: c.params,
                moved: MovedPlaces::default(),
                held: OnceCell::new(),
                last: OnceCell::new(),
                sites: &mut sites,
            }
            .visit_expr(c.body);
        }
        sites
    }

    fn flat_owner(&self, i: usize, k: usize) -> bool {
        let Some(&t) = self.table.infos[i].params.get(k) else { return false };
        crate::rc_ownership::rc_droppable_ty(self.types, t) && !matches!(t, SliceTy::Named(n) if self.types.named_on_cycle(n))
    }

    fn hands_a_part_on(&self, m: &SpineMatch<'_>, names: Names<'_>, owned: &[Vec<bool>]) -> bool {
        m.arms.iter().filter(|a| a.guard.is_none()).any(|a| {
            let Some(parts) = flat_binds(&a.pattern, self.types) else { return false };
            let ctor = |name: &str, _: &IrExpr| self.types.ctors.contains_key(name);
            let moved = |e, p| moves_into_owned(e, p, names, owned);
            let hands = Hands { ctor: &ctor, moved: &moved };
            parts.iter().any(|&p| reads(&a.body, p) == 1 && hands.read_in(&a.body, p, m.valued).is_some())
        })
    }

    pub(crate) fn worth_owning(&self, fixed: &[bool], owned: &[Vec<bool>]) -> Vec<(usize, usize)> {
        let mut asked = Vec::new();
        for c in self.callers {
            let Some((i, f)) = c.params.filter(|&(i, _)| !fixed[i]) else { continue };
            let names = Names { table: self.table, types: self.types, module: c.module.as_deref() };
            for m in sole_reads(c.body) {
                let Some(k) = f.params.iter().position(|p| p.var == m.subject && !p.is_mut) else { continue };
                if !owned[i][k] && self.flat_owner(i, k) && self.hands_a_part_on(&m, names, owned) {
                    asked.push((i, k, last_segment(f.name.as_str())));
                }
            }
        }
        if asked.is_empty() {
            return Vec::new();
        }
        let sites = self.sites(owned, &asked.iter().map(|&(i, k, _)| (i, k)).collect());
        let every = |at: &(usize, usize)| sites.handed.contains(at) && !sites.lent.contains(at);
        asked.retain(|(i, k, name)| every(&(*i, *k)) && !sites.escaped.contains(i) && !sites.unknown.contains(name));
        asked.into_iter().map(|(i, k, _)| (i, k)).collect()
    }
}

fn moves_into_owned<'e>(e: &'e IrExpr, p: VarId, names: Names<'_>, owned: &[Vec<bool>]) -> Option<&'e IrExpr> {
    let mut at = e;
    loop {
        if let Some(inner) = operand_reading(at, p) {
            at = inner;
            continue;
        }
        let IrExprKind::Call { target, args, .. } = &at.kind else { return None };
        let (k, a) = args.iter().enumerate().find(|(_, a)| reads(a, p) == 1)?;
        if matches!(a.kind, IrExprKind::Var { .. }) {
            return matches!(names.target(target), Some(Ok(j)) if owned[j].get(k) == Some(&true)).then_some(a);
        }
        at = a;
    }
}

fn flat_binds(p: &IrPattern, types: &TypeTable) -> Option<Vec<VarId>> {
    let counted = |ty: &almide_types::types::Ty| crate::slice_ty_of(ty, types).is_some_and(|t| crate::rc_ownership::rc_droppable_ty(types, t));
    let of = |ps: &mut dyn Iterator<Item = &IrPattern>| {
        let mut out = Vec::new();
        for p in ps {
            match p {
                IrPattern::Bind { var, ty } if counted(ty) => out.push(*var),
                IrPattern::Bind { .. } | IrPattern::Wildcard => {}
                _ => return None,
            }
        }
        Some(out)
    };
    match p {
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => of(&mut std::iter::once(&**inner)),
        IrPattern::Tuple { elements } | IrPattern::Constructor { args: elements, .. } => of(&mut elements.iter()),
        IrPattern::RecordPattern { fields, .. } => of(&mut fields.iter().filter_map(|f| f.pattern.as_ref())),
        _ => None,
    }
}
