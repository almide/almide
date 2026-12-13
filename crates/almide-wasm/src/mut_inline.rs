//! #5013: a `mut`-parameter fn called from inside a loop runs IN that loop.
//!
//! A buffer writer called per item — a sequence emitter in a compressor's
//! match loop, a field writer in an encoder's — costs a call, the buffer's
//! trip into the call and back (writeback_move.rs), the callee's own
//! copy-on-write judge and its frame, per item. Written out in the loop by
//! hand the same statements cost none of that: the loop reaches the buffer
//! only through its stores, so its judge runs once before the loop
//! (cow_hoist.rs) and the stores are the loop's own (measured on an LZ kernel:
//! 315 against 391 MiB/s). This pass does that writing-out.
//!
//! THE SITE is the move-mode write-back (C-132, `almide_ir::mut_param`) in a
//! statement list under a `while` / `for` of an entry-program fn:
//!
//!   let (res, buf) = f(a0, x, a2)   // or `let buf = f(..)` for a Unit fn
//!   x = buf
//!
//! with the `mut` argument a bare local `x` and `buf` read by nothing else.
//!
//! AT A STATEMENT, and nowhere else. The list is one the fn runs as
//! statements: a loop's body, a statement's own block and the arms of its
//! `if` / `match`, or the block a `let` or an assignment takes its value
//! from (`at = put(out, at, v)` is `at = { <site>; res }`). A site inside an
//! operand or an argument keeps its call, and so does one inside the value
//! an assignment gives the BUFFER ITSELF (`ys = keep(grow(ys))`): there the
//! assignment's own accounting of `ys` counts on the call that takes it
//! (stmts.rs, the move-in), and a body written out in its place read `ys`
//! as a plain value — a frame the ownership witness then declines, and a
//! block leaked per iteration (spec/wasm_cross/assign_nested_mut_writeback_release.almd).
//! It becomes the fn's OWN body, as it was before the move-mode rewrite, with
//! the `mut` param spelled `x`:
//!
//!   let res = {
//!     let p0 = a0; let p2 = a2      // arguments, once, in order
//!     { …the body, over x… }
//!   }
//!
//! THE BODY comes out of the rewrite's two forms. A fn that answers a value
//! is `{ let r = <body>; (r, p) }`: the body is the bind's value. A Unit fn
//! answers its buffer, `{ …; p }`, and the rewrite folds a write-back that
//! ends it into the leaf (`{ …; g(p, ..) }`, through `if` / `match` arms), so
//! its body is read back out of the leaves ([`unyield`]): `p` itself is
//! nothing to do, and any other leaf is the buffer the caller's variable
//! takes — `{ let t = <leaf>; p = t }`, the write-back as the rewrite builds
//! it at a statement.
//!
//! THE BUFFER IS SUBSTITUTED, never bound: `mut` means the fn writes the
//! caller's variable, and the write-back `x = buf` is what handed that write
//! over. Every other argument keeps call semantics, and NO HEAP VALUE IS
//! BOUND to get them:
//!   - a scalar argument is evaluated once, in order, into a `let`;
//!   - a heap argument that is a bare LOCAL other than `x` is substituted.
//!     The body cannot name the caller's locals, so nothing in it can change
//!     what that local holds while it runs (a closure it runs could, so a
//!     local one shares is never `x` nor substituted, #5309); what else could is a LATER ARGUMENT
//!     that assigns it (`f(y, x, { y = 0; 1 })`), so a `var` local is
//!     substituted only when every argument is a variable or a literal, and
//!     a `let` local always;
//!   - any other heap argument — a temporary, a literal, the buffer itself
//!     passed beside it, a module-level variable — keeps the call. A `let` of it
//!     would hold its block to the end of the caller's statement list where
//!     the fn released its parameter on return, and a block held longer is
//!     one the next allocation cannot reuse (the allocation ledger read that
//!     as three reuses lost on a tokenizer).
//!
//! EVERY VARIABLE THE BODY BINDS gets a fresh one of the caller's table
//! (`Rename`), so a fn written out at two sites, or into two callers, shares
//! no local with itself.
//!
//! A SITE INSIDE A WRITTEN-OUT BODY is under the same loop and is written
//! out too — a sequence writer built from field writers — except a fn
//! already being written out there (mutual recursion keeps its call).
//!
//! WHAT IS ADMITTED (a decline keeps the call):
//!   - the callee is an entry-program fn with one spelling, one `mut` param,
//!     no effect, no generics, no attribute (a `scoped` fn's region window is
//!     an obligation around its call), not a test, not `main`, and it does
//!     not call itself;
//!   - its body holds nothing that leaves a FRAME (`guard`, `!`, a tail
//!     call), since in the caller that would leave the caller, and nothing
//!     that reaches variables without naming them (a lambda, a closure, a
//!     fan, an iterator chain, inline target code);
//!   - the body is at most [`MAX_NODES`] nodes, and one caller takes in at
//!     most [`CALLER_BUDGET`] nodes over all its sites: a copy per site is
//!     module size, and the size ledgers are an axis too;
//!   - the site is under a loop. A call that runs once is not what this is
//!     for.
//!
//! A program that brackets a budget or timeout region is left alone: a call
//! is a charge the deterministic meter counts.

use std::collections::{HashMap, HashSet};

use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_pattern_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrPattern, IrProgram, IrStmt, IrStmtKind, Mutability, VarId,
    VarTable,
};
use almide_types::types::{Ty, TypeConstructorId};

/// The body-size cap, in IR nodes (expressions and statements).
const MAX_NODES: usize = 200;

/// The nodes one caller takes in, over all its sites.
const CALLER_BUDGET: usize = 1000;

/// An admitted callee.
struct Callee {
    /// Its params in order: the var, its type, whether it is the `mut` one.
    params: Vec<(VarId, Ty, bool)>,
    /// The fn's own body: a value for a fn that answers one, a Unit
    /// expression run for its writes otherwise.
    old: IrExpr,
    /// Whether the fn answers a value (the tuple form) or Unit.
    value: bool,
    /// Every var the body binds.
    binds: Vec<VarId>,
    nodes: usize,
}

/// Walks a candidate body: counts nodes, collects binders, and refuses what
/// the header lists.
struct Admit<'a> {
    me: &'a str,
    nodes: usize,
    binds: Vec<VarId>,
    ok: bool,
}

impl IrVisitor for Admit<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.nodes += 1;
        match &e.kind {
            IrExprKind::Try { .. }
            | IrExprKind::Unwrap { .. }
            | IrExprKind::TailCall { .. }
            | IrExprKind::Lambda { .. }
            | IrExprKind::ClosureCreate { .. }
            | IrExprKind::EnvLoad { .. }
            | IrExprKind::IterChain { .. }
            | IrExprKind::InlineRust { .. }
            | IrExprKind::RenderedCall { .. }
            | IrExprKind::Fan { .. }
            | IrExprKind::Hole
            | IrExprKind::Todo { .. } => self.ok = false,
            IrExprKind::Call { target: CallTarget::Named { name }, .. } if name.as_str() == self.me => self.ok = false,
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.binds.push(*var);
                self.binds.extend(var_tuple.iter().flatten());
            }
            _ => {}
        }
        if self.ok {
            walk_expr(self, e);
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.nodes += 1;
        match &s.kind {
            IrStmtKind::Guard { .. } => self.ok = false,
            IrStmtKind::Bind { var, .. } => self.binds.push(*var),
            _ => {}
        }
        if self.ok {
            walk_stmt(self, s);
        }
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        match p {
            IrPattern::Bind { var, .. } | IrPattern::As { var, .. } => self.binds.push(*var),
            // A field bound by its name alone has no var here to rename.
            IrPattern::RecordPattern { fields, .. } if fields.iter().any(|f| f.pattern.is_none()) => self.ok = false,
            _ => {}
        }
        walk_pattern(self, p);
    }
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(&e.kind, IrExprKind::Var { id } if *id == v)
}

fn unit(kind: IrExprKind, like: &IrExpr) -> IrExpr {
    IrExpr { kind, ty: Ty::Unit, span: like.span, def_id: None }
}

/// A Unit fn's body, which answers the buffer `p` of type `ty`, as the Unit
/// expression it was (module header). `None`: a leaf that is not a buffer.
fn unyield(e: &IrExpr, p: VarId, ty: &Ty, vars: &mut VarTable) -> Option<IrExpr> {
    Some(match &e.kind {
        IrExprKind::Var { id } if *id == p => unit(IrExprKind::Unit, e),
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let mut stmts = stmts.clone();
            let tail = match unyield(tail, p, ty, vars)? {
                IrExpr { kind: IrExprKind::Unit, .. } => None,
                // A leaf's own statements join the block's (variables are
                // ids: no name is shadowed by the merge).
                IrExpr { kind: IrExprKind::Block { stmts: more, expr: None }, .. } => {
                    stmts.extend(more);
                    None
                }
                other => Some(Box::new(other)),
            };
            unit(IrExprKind::Block { stmts, expr: tail }, e)
        }
        IrExprKind::If { cond, then, else_ } => {
            let (then, else_) = (Box::new(unyield(then, p, ty, vars)?), Box::new(unyield(else_, p, ty, vars)?));
            unit(IrExprKind::If { cond: cond.clone(), then, else_ }, e)
        }
        IrExprKind::Match { subject, arms } => {
            let arms = arms
                .iter()
                .map(|a| Some(IrMatchArm { pattern: a.pattern.clone(), guard: a.guard.clone(), body: unyield(&a.body, p, ty, vars)? }))
                .collect::<Option<Vec<_>>>()?;
            unit(IrExprKind::Match { subject: subject.clone(), arms }, e)
        }
        _ if e.ty == *ty => {
            let t = vars.alloc_fresh("__mp_buf", ty.clone(), Mutability::Let, e.span);
            let read = IrExpr { kind: IrExprKind::Var { id: t }, ty: ty.clone(), span: e.span, def_id: None };
            let bind = IrStmtKind::Bind { var: t, mutability: Mutability::Let, ty: ty.clone(), value: e.clone() };
            let back = IrStmtKind::Assign { var: p, value: read };
            let stmts = vec![IrStmt { kind: bind, span: e.span }, IrStmt { kind: back, span: e.span }];
            unit(IrExprKind::Block { stmts, expr: None }, e)
        }
        _ => return None,
    })
}

/// The fn's own body out of the move-mode rewrite, when the fn qualifies.
fn callee_of(f: &IrFunction, vars: &mut VarTable) -> Option<Callee> {
    let name = f.name.as_str();
    if f.is_effect
        || f.is_test
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
        || !f.extern_attrs.is_empty()
        || !f.attrs.is_empty()
        || name == "main"
    {
        return None;
    }
    let mut muts = f.params.iter().filter(|p| p.is_mut);
    let (Some(p), None) = (muts.next(), muts.next()) else { return None };
    // What a loop gains is its buffer's judge, run once (cow_hoist.rs): a
    // list's or a byte buffer's. A record's field paths judge level by level
    // at each store, in the fn as in the loop.
    if !matches!(p.ty, Ty::Bytes | Ty::Applied(TypeConstructorId::List, _)) {
        return None;
    }
    let tuple_form = match &f.body.kind {
        // `{ let r = <body>; (r, p) }`
        IrExprKind::Block { stmts, expr: Some(tail) } => match (stmts.as_slice(), &tail.kind) {
            ([IrStmt { kind: IrStmtKind::Bind { var, value, .. }, .. }], IrExprKind::Tuple { elements }) => {
                match elements.as_slice() {
                    [r, b] if is_var(r, *var) && is_var(b, p.var) => Some(value),
                    _ => return None,
                }
            }
            _ => None,
        },
        _ => None,
    };
    let (old, value) = match tuple_form {
        Some(body) => (body.clone(), true),
        None if f.ret_ty == p.ty => (unyield(&f.body, p.var, &p.ty, vars)?, false),
        None => return None,
    };
    let mut admit = Admit { me: name, nodes: 0, binds: Vec::new(), ok: true };
    admit.visit_expr(&old);
    (admit.ok && admit.nodes <= MAX_NODES).then(|| Callee {
        params: f.params.iter().map(|q| (q.var, q.ty.clone(), q.is_mut)).collect(),
        old,
        value,
        binds: admit.binds,
        nodes: admit.nodes,
    })
}

/// Respells variables everywhere one can stand: reads, statement targets,
/// binders.
struct Rename(HashMap<VarId, VarId>);

impl Rename {
    fn id(&self, v: &mut VarId) {
        if let Some(to) = self.0.get(v) {
            *v = *to;
        }
    }
}

impl IrMutVisitor for Rename {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Var { id } => self.id(id),
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.id(var);
                var_tuple.iter_mut().flatten().for_each(|v| self.id(v));
            }
            _ => {}
        }
        walk_expr_mut(self, e);
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        match &mut s.kind {
            IrStmtKind::Bind { var, .. }
            | IrStmtKind::Assign { var, .. }
            | IrStmtKind::RcInc { var }
            | IrStmtKind::RcDec { var }
            | IrStmtKind::IndexAssign { target: var, .. }
            | IrStmtKind::MapInsert { target: var, .. }
            | IrStmtKind::FieldAssign { target: var, .. }
            | IrStmtKind::ListSwap { target: var, .. }
            | IrStmtKind::ListReverse { target: var, .. }
            | IrStmtKind::ListRotateLeft { target: var, .. } => self.id(var),
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.id(dst);
                self.id(src);
            }
            _ => {}
        }
        walk_stmt_mut(self, s);
    }

    fn visit_pattern_mut(&mut self, p: &mut IrPattern) {
        if let IrPattern::Bind { var, .. } | IrPattern::As { var, .. } = p {
            self.id(var);
        }
        walk_pattern_mut(self, p);
    }
}

/// Whether anything after the site — the rest of its list, the block's tail —
/// reads `var`.
fn read_after(rest: &[IrStmt], tail: Option<&IrExpr>, var: VarId) -> bool {
    struct Finder(VarId, bool);
    impl IrVisitor for Finder {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.1 |= is_var(e, self.0);
            if !self.1 {
                walk_expr(self, e);
            }
        }
    }
    let mut f = Finder(var, false);
    rest.iter().for_each(|s| f.visit_stmt(s));
    tail.into_iter().for_each(|e| f.visit_expr(e));
    f.1
}

/// An argument whose evaluation assigns nothing: a variable or a literal.
fn inert(e: &IrExpr) -> bool {
    matches!(
        e.kind,
        IrExprKind::Var { .. }
            | IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitStr { .. }
    )
}

/// One site, taken apart: the callee's name, the arguments, the caller's
/// buffer variable, the call's temp, and the answer's bind for a value fn.
struct Site<'s> {
    name: &'s str,
    args: &'s [IrExpr],
    buffer: VarId,
    temp: VarId,
    answer: Option<(VarId, Ty)>,
}

fn site_of<'s>(call: &'s IrStmt, back: &'s IrStmt) -> Option<Site<'s>> {
    let IrStmtKind::Assign { var: buffer, value: IrExpr { kind: IrExprKind::Var { id: stored }, .. } } = &back.kind else {
        return None;
    };
    let (value, temp, answer) = match &call.kind {
        IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value } => match elements.as_slice() {
            [IrPattern::Bind { var: res, ty }, IrPattern::Bind { var: buf, .. }] => (value, *buf, Some((*res, ty.clone()))),
            _ => return None,
        },
        IrStmtKind::Bind { var, value, .. } => (value, *var, None),
        _ => return None,
    };
    let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &value.kind else { return None };
    (temp == *stored).then_some(Site { name: name.as_str(), args, buffer: *buffer, temp, answer })
}

struct Inliner<'a> {
    callees: &'a HashMap<String, Callee>,
    /// Module-level variables: a `mut` argument naming one is not a local,
    /// and a by-value argument naming one is bound, not substituted (the
    /// body can reach it under its own name).
    globals: &'a HashSet<VarId>,
    /// The caller's locals a closure shares (cells.rs). The body can run such a
    /// closure, handed to it or kept by a module `var`, which must not meet the
    /// body's writes before the write-back (#5309): the site keeps its call.
    shared: HashSet<VarId>,
    /// The caller being rewritten (a fn is not written out into itself).
    me: &'a str,
    vars: &'a mut VarTable,
    /// The variables the statements around the node being visited assign.
    assigning: Vec<VarId>,
    /// The fns being written out around the node being visited.
    stack: Vec<&'a str>,
    /// The nodes this caller may still take in.
    budget: usize,
    changed: bool,
}

/// Finds the loops of an expression that is not at a statement (an operand,
/// an argument, a condition): nothing in it is a site, but a loop inside it
/// has a body, and that body is a statement list.
struct Loops<'i, 'a>(&'i mut Inliner<'a>);

impl IrMutVisitor for Loops<'_, '_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::While { cond, body } => {
                self.visit_expr_mut(cond);
                self.0.stmts(body, None, true);
            }
            IrExprKind::ForIn { iterable, body, .. } => {
                self.visit_expr_mut(iterable);
                self.0.stmts(body, None, true);
            }
            _ => walk_expr_mut(self, e),
        }
    }
}

impl<'a> Inliner<'a> {
    /// A statement list the fn runs as statements; `looped`: under a loop.
    fn stmts(&mut self, list: &mut Vec<IrStmt>, tail: Option<&IrExpr>, looped: bool) {
        for s in list.iter_mut() {
            match &mut s.kind {
                IrStmtKind::Expr { expr } => self.tree(expr, looped),
                IrStmtKind::Bind { value, .. } => self.tree(value, looped),
                IrStmtKind::Assign { var, value } => {
                    self.assigning.push(*var);
                    self.tree(value, looped);
                    self.assigning.pop();
                }
                _ => Loops(self).visit_stmt_mut(s),
            }
        }
        if looped {
            self.pairs(list, tail);
        }
    }

    /// What a statement runs as statements: itself, the block a `let` or an
    /// assignment takes its value from, and through either the arms of an
    /// `if` / `match`, a block's own statements and its tail, a loop's body.
    /// An operand, an argument or a condition is none of these (module
    /// header): only its loops are entered.
    fn tree(&mut self, e: &mut IrExpr, looped: bool) {
        match &mut e.kind {
            IrExprKind::Block { stmts, expr } => {
                self.stmts(stmts, expr.as_deref(), looped);
                if let Some(t) = expr {
                    self.tree(t, looped);
                }
            }
            IrExprKind::If { cond, then, else_ } => {
                Loops(self).visit_expr_mut(cond);
                self.tree(then, looped);
                self.tree(else_, looped);
            }
            IrExprKind::Match { subject, arms } => {
                Loops(self).visit_expr_mut(subject);
                for arm in arms {
                    if let Some(g) = &mut arm.guard {
                        Loops(self).visit_expr_mut(g);
                    }
                    self.tree(&mut arm.body, looped);
                }
            }
            _ => Loops(self).visit_expr_mut(e),
        }
    }

    /// Write out the sites among the statements of one list.
    fn pairs(&mut self, stmts: &mut Vec<IrStmt>, tail: Option<&IrExpr>) {
        let mut k = 0;
        while k + 1 < stmts.len() {
            let Some(spliced) = self.expand(&stmts[k], &stmts[k + 1], &stmts[k + 2..], tail) else {
                k += 1;
                continue;
            };
            let n = spliced.len();
            stmts.splice(k..k + 2, spliced);
            self.changed = true;
            record(self.me);
            k += n;
        }
    }

    /// The statements that replace one site, or None to keep the call.
    fn expand(&mut self, call: &IrStmt, back: &IrStmt, rest: &[IrStmt], tail: Option<&IrExpr>) -> Option<Vec<IrStmt>> {
        let site = site_of(call, back)?;
        let (name, callee) = self.callees.get_key_value(site.name)?;
        if name == self.me
            || self.stack.contains(&name.as_str())
            || callee.nodes > self.budget
            || callee.value != site.answer.is_some()
            || callee.params.len() != site.args.len()
            || self.globals.contains(&site.buffer)
            || self.shared.contains(&site.buffer)
            || self.assigning.contains(&site.buffer)
            || read_after(rest, tail, site.temp)
        {
            return None;
        }
        // A `var` local stands for its param only when no argument can assign
        // it between its own position and the body: `f(y, x, { y = 0; 1 })`
        // hands the fn the `y` from before the assignment.
        let quiet = site.args.iter().all(inert);
        let mut names: HashMap<VarId, VarId> = HashMap::new();
        let mut out = Vec::new();
        for ((param, ty, is_mut), arg) in callee.params.iter().zip(site.args) {
            if *is_mut {
                if !is_var(arg, site.buffer) {
                    return None;
                }
                names.insert(*param, site.buffer);
                continue;
            }
            match &arg.kind {
                IrExprKind::Var { id }
                    if *id != site.buffer
                        && !self.globals.contains(id)
                        && !self.shared.contains(id)
                        && (quiet || self.vars.get(*id).mutability == Mutability::Let) =>
                {
                    names.insert(*param, *id);
                }
                // A scalar: a `let` of it holds no block.
                _ if matches!(ty, Ty::Int | Ty::Float | Ty::Bool) => {
                    let fresh = self.vars.alloc_like(*param, ty.clone(), Mutability::Let);
                    names.insert(*param, fresh);
                    let bind = IrStmtKind::Bind { var: fresh, mutability: Mutability::Let, ty: ty.clone(), value: arg.clone() };
                    out.push(IrStmt { kind: bind, span: call.span });
                }
                // Any other heap value would need a `let` here, and that
                // `let` would hold its block to the end of the caller's
                // statement list where the fn released its parameter on
                // return: the site keeps its call (module header).
                _ => return None,
            }
        }
        for v in &callee.binds {
            let info = self.vars.get(*v).clone();
            names.insert(*v, self.vars.alloc_like(*v, info.ty, info.mutability));
        }
        let mut body = callee.old.clone();
        Rename(names).visit_expr_mut(&mut body);
        // The frame the call was, as a block: an argument's `let` and the
        // body's own locals end where the fn returned, not where the caller's
        // statement list does (a temporary held to the end of the loop body
        // is a block the next allocation cannot reuse).
        let frame = IrExprKind::Block { stmts: out, expr: Some(Box::new(body)) };
        let ty = site.answer.as_ref().map_or(Ty::Unit, |(_, ty)| ty.clone());
        let frame = IrExpr { kind: frame, ty, span: call.span, def_id: None };
        let mut written = vec![IrStmt {
            kind: match site.answer {
                Some((var, ty)) => IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: frame },
                None => IrStmtKind::Expr { expr: frame },
            },
            span: call.span,
        }];
        // The body's own sites are under this loop too.
        self.budget -= callee.nodes;
        self.stack.push(name.as_str());
        self.stmts(&mut written, None, true);
        self.stack.pop();
        Some(written)
    }
}

thread_local! {
    /// The caller of each site written out, while a [`mut_loop_sites`] call
    /// records (this thread only).
    static SITES: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
    /// Set while [`emit_keeping_mut_calls`] runs: the pass stands aside.
    static KEEP: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn record(caller: &str) {
    SITES.with(|s| s.borrow_mut().as_mut().map(|v| v.push(caller.to_string())));
}

/// Test hook: emit `ir` and return the calling fn of every site this pass
/// wrote out, in order.
#[doc(hidden)]
pub fn mut_loop_sites(ir: &IrProgram) -> Vec<String> {
    SITES.with(|s| *s.borrow_mut() = Some(Vec::new()));
    let _ = crate::emit_program(ir);
    SITES.with(|s| s.borrow_mut().take()).unwrap_or_default()
}

/// Test hook: emit `ir` with this pass standing aside, so the forms a KEPT
/// call takes (scalar_answer.rs, writeback_move.rs) are still exercised
/// under a loop.
#[doc(hidden)]
pub fn emit_keeping_mut_calls(ir: &IrProgram) -> Result<Vec<u8>, crate::EmitError> {
    KEEP.with(|k| k.set(true));
    let out = crate::emit_program(ir);
    KEEP.with(|k| k.set(false));
    out
}

/// Write out every admitted site of the entry program. `None` when there is
/// none, so the common program is not cloned.
pub(crate) fn inline_mut_loop_sites(ir: &IrProgram) -> Option<IrProgram> {
    let one_mut = |f: &IrFunction| f.params.iter().filter(|p| p.is_mut).count() == 1;
    if !ir.functions.iter().any(one_mut) || KEEP.with(|k| k.get()) || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let mut spellings: HashMap<&str, usize> = HashMap::new();
    for f in &ir.functions {
        *spellings.entry(f.name.as_str()).or_default() += 1;
    }
    // A Unit fn's leaves take a temp each (`unyield`), from a table of its own
    // until a site is known to exist.
    let mut vars = ir.var_table.clone();
    let callees: HashMap<String, Callee> = ir
        .functions
        .iter()
        .filter(|f| spellings[f.name.as_str()] == 1)
        .filter_map(|f| Some((f.name.as_str().to_string(), callee_of(f, &mut vars)?)))
        .collect();
    if callees.is_empty() {
        return None;
    }
    let globals: HashSet<VarId> = ir.top_lets.iter().map(|t| t.var).collect();
    let mut out = ir.clone();
    out.var_table = vars;
    let mut changed = false;
    for f in &mut out.functions {
        if !f.attrs.is_empty() {
            continue;
        }
        let me = f.name.as_str().to_string();
        let mut inliner = Inliner {
            callees: &callees,
            globals: &globals,
            shared: crate::cells::cell_vars_of(&f.body),
            me: &me,
            vars: &mut out.var_table,
            assigning: Vec::new(),
            stack: Vec::new(),
            budget: CALLER_BUDGET,
            changed: false,
        };
        inliner.tree(&mut f.body, false);
        changed |= inliner.changed;
    }
    changed.then_some(out)
}
