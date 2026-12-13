//! #3661: a var bound from a source that DIES at the bind takes the
//! source's credit instead of sharing it.
//!
//! `var a = acc` in a fold callback, or `var a = s` before a self tail call,
//! shared the block (+1) although nothing reads the source again. The first
//! in-place write on `a` — `list.push`, `bytes.put_u8`, a string append, any
//! mutator that judges `rc == 1` — then met the block at rc 2 and copied it
//! whole, so a loop of such writes stayed quadratic. Where the bind is the
//! source's last read, the bind now MOVES the credit: no share, the source's
//! local is emptied (a later release of it is a release of NULL), and the
//! write finds the block unique. One rule for every mutator, decided from
//! liveness alone — no list of operations.
//!
//! **Liveness.** [`dying_rebinds`] walks a frame body backwards in
//! structure: a block statement's continuation is the statements after it,
//! the block's tail and the block's own continuation; a branch's is its
//! `if` / `match`'s; a child of any other node also has its siblings (in
//! either order, so no evaluation order is assumed). A loop body's
//! continuation adds every var the loop mentions (the next iteration), and
//! a lambda body's every var the body mentions (the next call) — minus the
//! vars declared inside, which are rebound before they are read again. A
//! bind whose source is in none of that dies there.
//!
//! **Views.** A match binding, a destructured `let` and a loop variable are
//! views into their subject's block, which an in-place write on the moved
//! block would change under them. A source any match subject, destructure
//! or loop iterable of the frame mentions is never moved.
//!
//! **Ownership.** Only a source whose credit the frame holds moves
//! (`dying_local`): an owned local, an owned param, a fold accumulator. A
//! param the frame only borrows (param_borrow.rs) is made owned when its
//! last read is a `var` rebind, so the caller hands its credit over instead
//! of lending the block the rebind would copy. The SOURCE must be a plain
//! local, not a C-319 cell (a closure may read it whenever it runs).
//!
//! **A cell target** (#5292). A `mut` param a closure captures and the fn
//! writes is rebound at entry onto a C-319 cell (cells.rs
//! `rebind_cell_params`), and that bind is the param's one mention. Sharing
//! there left the param's own credit on the block for the whole frame, so
//! every first write through the cell — the closure's or the frame's —
//! copied the buffer. The bind moves instead: the source's credit becomes the
//! cell's on its occupant, and the closures hold the CELL, never the block. An
//! alias anyone takes of the occupant (`let keep = b`, a value the closure
//! returns, the caller's own) still counts on the block, so the write that
//! meets it copies as before.
//!
//! Value semantics hold by count: a source read after the bind does not die
//! there and shares as before, and a block another holder still has is at
//! rc > 1 when the write judges it, so it is copied.

use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{IrExpr, IrExprKind, IrPattern, IrStmt, IrStmtKind, Mutability, VarId};

use crate::emitter::Emitter;
use crate::SliceTy;

type Counts = HashMap<VarId, u32>;

/// The vars statement `s` itself writes (not its children's): the targets
/// of the statements that write a var.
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

/// How often each tracked var is mentioned (read, or written through) in
/// each node of the frame body: `Var` reads and [`written_by`] targets,
/// tallied in one walk (#4695). The liveness walk asks for the counts of
/// every node it passes and of each statement; counting the subtree afresh
/// at each ask was quadratic in the depth of a body, which made it the
/// largest cost of building a program whose `json.parse` the directed JSON
/// reader serves. A node whose subtree mentions no tracked var has no entry.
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

    /// Close the innermost node: its counts join its parent's.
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

/// The tallied counts of the frame body's nodes.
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

/// The candidates, and the vars a view is taken of: every bind of a whole
/// var (`let a = v` / `var a = v`), and every var any match subject,
/// destructure or loop iterable mentions.
#[derive(Default)]
struct Survey {
    sources: HashSet<VarId>,
    viewed: HashSet<VarId>,
}

impl Survey {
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

impl IrVisitor for Survey {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Match { subject, .. } => self.view(subject),
            IrExprKind::ForIn { iterable, .. } => self.view(iterable),
            _ => {}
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

/// Every var a loop / lambda body declares (each is rebound before it is
/// read again on the next pass).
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

/// How the node being visited learns what is live after it.
enum Ctx {
    /// Set by the parent for exactly this child.
    Given(HashSet<VarId>),
    /// A child of a node with no special order: the parent's continuation
    /// plus whatever its OTHER children mention (`all` minus this child's).
    Siblings { live: HashSet<VarId>, all: Counts },
}

struct Liveness<'t, F: FnMut(&IrExpr, Mutability)> {
    tracked: &'t HashSet<VarId>,
    counted: &'t Counted,
    ctx: Vec<Ctx>,
    found: F,
}

impl<F: FnMut(&IrExpr, Mutability)> Liveness<'_, F> {
    fn given(&mut self, live: HashSet<VarId>, e: &IrExpr) {
        self.ctx.push(Ctx::Given(live));
        self.visit_expr(e);
        self.ctx.pop();
    }

    /// A statement list run in order, `after` live once it is done.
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
            (self.found)(value, *mutability);
        }
        let all = self.counted.stmt(s).clone();
        self.ctx.push(Ctx::Siblings { live, all });
        walk_stmt(self, s);
        self.ctx.pop();
    }

    /// The continuation of a loop / lambda body: its own mentions (the
    /// next pass) and `outer`, minus what the body declares.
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

impl<F: FnMut(&IrExpr, Mutability)> IrVisitor for Liveness<'_, F> {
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
        self.expr(e, live);
    }
    fn visit_pattern(&mut self, _: &IrPattern) {}
}

/// Every `let` / `var` bind of a whole var in `body` at which that var
/// dies, with the bind's mutability: the read node (the bind's value).
pub(crate) fn dying_rebinds(body: &IrExpr, mut found: impl FnMut(&IrExpr, Mutability)) {
    let mut survey = Survey::default();
    survey.visit_expr(body);
    let tracked: HashSet<VarId> = survey.sources.difference(&survey.viewed).copied().collect();
    if tracked.is_empty() {
        return;
    }
    let counted = Counted::of(body, &tracked);
    let mut l = Liveness { tracked: &tracked, counted: &counted, ctx: Vec::new(), found: &mut found };
    l.visit_expr(body);
}

impl Emitter<'_> {
    /// Note the frame body's dying whole-var binds (`dying_local` takes the
    /// note at the bind).
    pub(crate) fn note_dying_rebinds(&mut self, body: &IrExpr) {
        if self.metered {
            return;
        }
        let marks = &mut self.owned_call_marks;
        dying_rebinds(body, |read, _| marks.set_dying(read, true));
    }

    /// The source the bind of `value` into a `declared` local (or cell) moves
    /// out of — its var and local — when the bind is its noted last read
    /// and the frame holds its credit. `None`: the bind shares as before.
    pub(crate) fn take_rebind_move(&mut self, value: &IrExpr, declared: SliceTy) -> Option<(VarId, u32)> {
        if !matches!(value.kind, IrExprKind::Var { .. }) || !self.owned_call_marks.is_dying(value) {
            return None;
        }
        let (id, idx, ty) = self.dying_local(value)?;
        (ty == declared).then_some((id, idx))
    }

    /// The moved source no longer holds the block: the new local does.
    pub(crate) fn empty_rebound(&mut self, dst: u32, src: u32) {
        self.f.instructions().i32_const(0).local_set(src);
        if let Some(w) = self.witness.as_mut() {
            if !w.bind_moved(dst, src) {
                w.poison();
            }
            w.empty_local(src);
        }
    }

    /// The moved source handed its credit to the occupant slot of the C-319
    /// cell local `cell` (#5292): the cell holds the block from here, as it
    /// holds any occupant (`m` off the source's line), and is itself a fresh
    /// block this frame owns.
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
