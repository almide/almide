use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrPattern, IrStmt, IrStmtKind, Mutability, VarId};
use almide_types::types::Ty;

use crate::emitter::Emitter;
use crate::SliceTy;

type Counts = HashMap<VarId, u32>;

fn written_by(s: &IrStmt, mut note: impl FnMut(VarId)) {
    match &s.kind {
        IrStmtKind::Assign { var, .. }
        | IrStmtKind::IndexAssign { target: var, .. }
        | IrStmtKind::MapInsert { target: var, .. }
        | IrStmtKind::FieldAssign { target: var, .. }
        | IrStmtKind::ListSwap { target: var, .. }
        | IrStmtKind::ListReverse { target: var, .. }
        | IrStmtKind::ListRotateLeft { target: var, .. }
        | IrStmtKind::RcInc { var }
        | IrStmtKind::RcDec { var } => note(*var),
        IrStmtKind::ListCopySlice { dst, src, .. } => {
            note(*dst);
            note(*src);
        }
        _ => {}
    }
}

struct Tally<'t> {
    tracked: &'t HashSet<VarId>,
    open: Vec<Counts>,
    exprs: HashMap<*const IrExpr, Counts>,
    stmts: HashMap<*const IrStmt, Counts>,
}

impl Tally<'_> {
    fn note(&mut self, v: VarId) {
        if self.tracked.contains(&v) {
            *self.open.last_mut().expect("a node is open").entry(v).or_default() += 1;
        }
    }

    fn close(&mut self) -> Counts {
        let c = self.open.pop().expect("a node is open");
        if let Some(parent) = self.open.last_mut() {
            for (v, n) in &c {
                *parent.entry(*v).or_default() += n;
            }
        }
        c
    }
}

impl IrVisitor for Tally<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.open.push(Counts::new());
        if let IrExprKind::Var { id } = &e.kind {
            self.note(*id);
        }
        walk_expr(self, e);
        let c = self.close();
        if !c.is_empty() {
            self.exprs.insert(e as *const IrExpr, c);
        }
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        self.open.push(Counts::new());
        written_by(s, |v| self.note(v));
        walk_stmt(self, s);
        let c = self.close();
        if !c.is_empty() {
            self.stmts.insert(s as *const IrStmt, c);
        }
    }
}

struct Counted {
    exprs: HashMap<*const IrExpr, Counts>,
    stmts: HashMap<*const IrStmt, Counts>,
    empty: Counts,
}

impl Counted {
    fn of(body: &IrExpr, tracked: &HashSet<VarId>) -> Counted {
        let mut t = Tally { tracked, open: Vec::new(), exprs: HashMap::new(), stmts: HashMap::new() };
        t.visit_expr(body);
        Counted { exprs: t.exprs, stmts: t.stmts, empty: Counts::new() }
    }
    fn expr(&self, e: &IrExpr) -> &Counts {
        self.exprs.get(&(e as *const IrExpr)).unwrap_or(&self.empty)
    }
    fn stmt(&self, s: &IrStmt) -> &Counts {
        self.stmts.get(&(s as *const IrStmt)).unwrap_or(&self.empty)
    }
}

fn keys(c: &Counts) -> HashSet<VarId> {
    c.keys().copied().collect()
}

struct Survey<'o> {
    owns: &'o dyn Fn(&CallTarget, usize) -> bool,
    sources: HashSet<VarId>,
    passed: HashSet<VarId>,
    viewed: HashSet<VarId>,
}

impl Survey<'_> {
    fn view(&mut self, root: &IrExpr) {
        struct Vars<'s>(&'s mut HashSet<VarId>);
        impl IrVisitor for Vars<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                if let IrExprKind::Var { id } = &e.kind {
                    self.0.insert(*id);
                }
                walk_expr(self, e);
            }
        }
        Vars(&mut self.viewed).visit_expr(root);
    }
}

fn thawed(e: &IrExpr) -> Option<VarId> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind else {
        return None;
    };
    if module.as_str() != "bytes" || !matches!(func.as_str(), "thaw" | "freeze") {
        return None;
    }
    match args.as_slice() {
        [IrExpr { kind: IrExprKind::Var { id }, .. }] => Some(*id),
        _ => None,
    }
}

impl IrVisitor for Survey<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Match { subject, .. } => self.view(subject),
            IrExprKind::ForIn { iterable, .. } => self.view(iterable),
            _ => {
                for p in passed(e) {
                    if !self.passed.contains(&p.var) && (self.owns)(p.target, p.k) {
                        self.passed.insert(p.var);
                    }
                }
            }
        }
        if let Some(id) = thawed(e) {
            self.sources.insert(id);
        }
        walk_expr(self, e);
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Bind { value, .. } if let IrExprKind::Var { id } = &value.kind => {
                self.sources.insert(*id);
            }
            IrStmtKind::BindDestructure { value, .. } => self.view(value),
            _ => {}
        }
        walk_stmt(self, s);
    }
}

struct Pass<'e> {
    target: &'e CallTarget,
    k: usize,
    var: VarId,
    read: &'e IrExpr,
}

fn passed(e: &IrExpr) -> impl Iterator<Item = Pass<'_>> {
    let call = match &e.kind {
        IrExprKind::Call { target: target @ (CallTarget::Named { .. } | CallTarget::Module { .. }), args, .. }
        | IrExprKind::TailCall { target: target @ (CallTarget::Named { .. } | CallTarget::Module { .. }), args } => Some((target, args)),
        _ => None,
    };
    call.into_iter().flat_map(|(target, args)| {
        args.iter().enumerate().filter_map(move |(k, read)| match read.kind {
            IrExprKind::Var { id: var } if !matches!(read.ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit) => Some(Pass { target, k, var, read }),
            _ => None,
        })
    })
}

struct Declared<'t> {
    tracked: &'t HashSet<VarId>,
    out: HashSet<VarId>,
}

impl Declared<'_> {
    fn note(&mut self, v: VarId) {
        if self.tracked.contains(&v) {
            self.out.insert(v);
        }
    }
}

impl IrVisitor for Declared<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.note(*var);
                var_tuple.iter().flatten().for_each(|v| self.note(*v));
            }
            IrExprKind::Lambda { params, .. } => params.iter().for_each(|(v, _)| self.note(*v)),
            _ => {}
        }
        walk_expr(self, e);
    }
    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { var, .. } = &s.kind {
            self.note(*var);
        }
        walk_stmt(self, s);
    }
    fn visit_pattern(&mut self, p: &IrPattern) {
        match p {
            IrPattern::Bind { var, .. } | IrPattern::As { var, .. } => self.note(*var),
            _ => {}
        }
        almide_ir::visit::walk_pattern(self, p);
    }
}

enum Ctx {
    Given(HashSet<VarId>),
    Siblings { live: HashSet<VarId>, all: Counts },
}

#[derive(Clone, Copy)]
enum Last {
    Rebound(Mutability),
    Passed,
}

struct Liveness<'t, F: FnMut(&IrExpr, Last)> {
    tracked: &'t HashSet<VarId>,
    counted: &'t Counted,
    ctx: Vec<Ctx>,
    found: F,
}

impl<F: FnMut(&IrExpr, Last)> Liveness<'_, F> {
    fn given(&mut self, live: HashSet<VarId>, e: &IrExpr) {
        self.ctx.push(Ctx::Given(live));
        self.visit_expr(e);
        self.ctx.pop();
    }

    fn stmts(&mut self, stmts: &[IrStmt], after: &HashSet<VarId>) {
        let mut live = after.clone();
        let mut lives = Vec::with_capacity(stmts.len());
        for s in stmts.iter().rev() {
            lives.push(live.clone());
            live.extend(keys(self.counted.stmt(s)));
        }
        for (s, live) in stmts.iter().zip(lives.into_iter().rev()) {
            self.stmt(s, live);
        }
    }

    fn stmt(&mut self, s: &IrStmt, live: HashSet<VarId>) {
        if let IrStmtKind::Bind { value, mutability, .. } = &s.kind
            && let IrExprKind::Var { id } = &value.kind
            && self.tracked.contains(id)
            && !live.contains(id)
        {
            (self.found)(value, Last::Rebound(*mutability));
        }
        let all = self.counted.stmt(s).clone();
        self.ctx.push(Ctx::Siblings { live, all });
        walk_stmt(self, s);
        self.ctx.pop();
    }

    fn repeated(&self, outer: &HashSet<VarId>, whole: &IrExpr, body: &IrExpr) -> HashSet<VarId> {
        let mut decl = Declared { tracked: self.tracked, out: HashSet::new() };
        decl.visit_expr(body);
        let mut live = outer.clone();
        live.extend(keys(self.counted.expr(whole)));
        live.retain(|v| !decl.out.contains(v));
        live
    }

    fn expr(&mut self, e: &IrExpr, live: HashSet<VarId>) {
        let counted = self.counted;
        let union = |a: &HashSet<VarId>, b: &Counts| a.iter().copied().chain(b.keys().copied()).collect::<HashSet<_>>();
        match &e.kind {
            IrExprKind::Block { stmts, expr } => {
                let after = match expr {
                    Some(t) => union(&live, counted.expr(t)),
                    None => live.clone(),
                };
                self.stmts(stmts, &after);
                if let Some(t) = expr {
                    self.given(live, t);
                }
            }
            IrExprKind::If { cond, then, else_ } => {
                let mut c = union(&live, counted.expr(then));
                c.extend(keys(counted.expr(else_)));
                self.given(c, cond);
                self.given(live.clone(), then);
                self.given(live, else_);
            }
            IrExprKind::Match { subject, arms } => {
                let mut rest = live.clone();
                for a in arms {
                    rest.extend(keys(counted.expr(&a.body)));
                    if let Some(g) = &a.guard {
                        rest.extend(keys(counted.expr(g)));
                    }
                }
                self.given(rest.clone(), subject);
                for a in arms {
                    if let Some(g) = &a.guard {
                        self.given(rest.clone(), g);
                    }
                    self.given(live.clone(), &a.body);
                }
            }
            IrExprKind::ForIn { iterable, body, .. } | IrExprKind::While { cond: iterable, body } => {
                let next = self.repeated(&live, e, e);
                self.given(union(&live, counted.expr(e)), iterable);
                self.stmts(body, &next);
            }
            IrExprKind::Lambda { params, body, .. } => {
                let mut next = self.repeated(&live, body, body);
                params.iter().for_each(|(v, _)| {
                    next.remove(v);
                });
                self.given(next, body);
            }
            _ => {
                let all = counted.expr(e).clone();
                self.ctx.push(Ctx::Siblings { live, all });
                walk_expr(self, e);
                self.ctx.pop();
            }
        }
    }
}

impl<F: FnMut(&IrExpr, Last)> IrVisitor for Liveness<'_, F> {
    fn visit_expr(&mut self, e: &IrExpr) {
        let counted = self.counted;
        let here = counted.expr(e);
        if here.is_empty() {
            return;
        }
        let live = match self.ctx.last() {
            Some(Ctx::Given(l)) => l.clone(),
            Some(Ctx::Siblings { live, all }) => {
                let mut l = live.clone();
                l.extend(all.iter().filter(|(v, n)| here.get(v).is_none_or(|m| *n > m)).map(|(v, _)| *v));
                l
            }
            None => HashSet::new(),
        };
        if let Some(id) = thawed(e)
            && self.tracked.contains(&id)
            && !live.contains(&id)
            && let IrExprKind::Call { args, .. } = &e.kind
        {
            (self.found)(&args[0], Last::Rebound(Mutability::Let));
        }
        for p in passed(e) {
            if here.get(&p.var) == Some(&1) && !live.contains(&p.var) {
                (self.found)(p.read, Last::Passed);
            }
        }
        self.expr(e, live);
    }
    fn visit_pattern(&mut self, _: &IrPattern) {}
}

pub(crate) fn dying_rebinds(body: &IrExpr, mut found: impl FnMut(&IrExpr, Mutability)) {
    last_reads(body, &|_, _| false, |read, last| {
        if let Last::Rebound(m) = last {
            found(read, m);
        }
    });
}

pub(crate) fn last_passes(body: &IrExpr, owns: &dyn Fn(&CallTarget, usize) -> bool, mut found: impl FnMut(&IrExpr)) {
    last_reads(body, owns, |read, last| {
        if matches!(last, Last::Passed) {
            found(read);
        }
    });
}

fn last_reads(body: &IrExpr, owns: &dyn Fn(&CallTarget, usize) -> bool, mut found: impl FnMut(&IrExpr, Last)) {
    let mut survey = Survey { owns, sources: HashSet::new(), passed: HashSet::new(), viewed: HashSet::new() };
    survey.visit_expr(body);
    let Survey { sources: mut tracked, passed, viewed, .. } = survey;
    tracked.extend(passed);
    tracked.retain(|v| !viewed.contains(v));
    if tracked.is_empty() {
        return;
    }
    let counted = Counted::of(body, &tracked);
    let mut l = Liveness { tracked: &tracked, counted: &counted, ctx: Vec::new(), found: &mut found };
    l.visit_expr(body);
}

impl Emitter<'_> {
    pub(crate) fn note_dying_rebinds(&mut self, body: &IrExpr) {
        if self.metered {
            return;
        }
        let mut marks = std::mem::take(&mut self.owned_call_marks);
        last_reads(body, &|target, k| self.owns_param(target, k), |read, last| match last {
            Last::Rebound(_) => marks.set_dying(read, true),
            Last::Passed => marks.set_last_pass(read),
        });
        self.owned_call_marks = marks;
    }

    fn owns_param(&self, target: &CallTarget, k: usize) -> bool {
        let at = match target {
            CallTarget::Named { name } => self.resolve_named_fn(name.as_str()),
            CallTarget::Module { module, func, .. } => self.resolve_qualified(&format!("{module}.{func}")),
            _ => None,
        };
        at.is_none_or(|i| self.table.infos[i].param_owned.get(k) == Some(&true))
    }

    pub(crate) fn take_rebind_move(&mut self, value: &IrExpr, declared: SliceTy) -> Option<(VarId, u32)> {
        if !matches!(value.kind, IrExprKind::Var { .. }) || !self.owned_call_marks.is_dying(value) {
            return None;
        }
        let (id, idx, ty) = self.dying_local(value)?;
        (ty == declared).then_some((id, idx))
    }

    pub(crate) fn empty_rebound(&mut self, dst: u32, src: u32) {
        self.f.instructions().i32_const(0).local_set(src);
        if let Some(w) = self.witness.as_mut() {
            if !w.bind_moved(dst, src) {
                w.poison();
            }
            w.empty_local(src);
        }
    }

    pub(crate) fn empty_rebound_into_cell(&mut self, cell: u32, src: u32) {
        self.f.instructions().i32_const(0).local_set(src);
        if let Some(w) = self.witness.as_mut() {
            if !w.move_local(src) {
                w.poison();
            }
            w.empty_local(src);
            w.bind_fresh(cell);
        }
    }
}
