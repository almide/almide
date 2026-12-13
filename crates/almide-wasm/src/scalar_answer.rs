//! #5013, #5292: a `mut`-parameter fn that answers more than one value hands
//! all but one of them back through module-level registers, not a heap tuple.
//!
//! The C-132 rewrite (`almide_ir::mut_param`) turns
//!
//!   fn put(mut out: Bytes, at: Int, v: Int) -> Int = { …; at + 2 }
//!   at = put(out, at, v)
//!
//! into the tuple form
//!
//!   fn put(out, at, v) -> (Int, Bytes) = { let __mp_ret = { …; at + 2 }; (__mp_ret, out) }
//!   at = { let (__mp_res, __mp_buf) = put(out, at, v); out = __mp_buf; __mp_res }
//!
//! and on this leg a tuple is a heap block: every call allocated one, stored
//! both halves, loaded them back at the site and freed it — 17 ns a call on
//! a two-byte writer, several times the write itself. A second wasm result
//! would carry the pair for nothing, but the in-house VM refuses a function
//! type with more than one result (almide-wasm-vm `module.rs`).
//!
//! So the scalar rides a module-level `var` this pass declares — one per
//! scalar type, and only in a program that has such a fn:
//!
//!   var __mp_answer_int = 0
//!   fn put(out, at, v) -> Bytes = { let __mp_ret = { …; at + 2 }; __mp_answer_int = __mp_ret; out }
//!   at = { let __mp_buf = put(out, at, v); out = __mp_buf; let __mp_res = __mp_answer_int; __mp_res }
//!
//! That is the Unit-returning `mut` fn's convention — the one whose site
//! moves its buffer into the call and back (writeback_move.rs) — plus one
//! global store and one global load.
//!
//! SEVERAL BUFFERS, OR A HEAP ANSWER (#5292). A fn with two `mut` params
//! answers `(p1, p2)`, and one that also returns a `Bytes` / `String` / list /
//! map / set answers `(r, p)`: the same heap tuple, with a share of every half
//! taken into it and out of it. The last buffer stays the wasm result; each
//! other heap half rides an `Int` register as its handle, through two ops only
//! this pass spells:
//!
//!   fn mid(m, b, n) -> Bytes = { …; __mp_answer_buf = __mp.hand#(m); b }
//!   { let b' = mid(m, b, k); let m' = __mp.take#(__mp_answer_buf); m = m'; b = b' }
//!
//! `hand#(x)` KEEPS `x` as any container's store does: a block with another
//! holder takes its share there, an owned temporary moves in (arm.rs
//! `ArgMode::Retain`). `take#(reg)` answers that block OWNED (`Lowered::owned`),
//! as a call's result is. So each frame's certificate closes on its own: the
//! callee's line moves one credit out, the site's receives one, exactly the
//! pair the wasm result itself is. The register holds that one credit between
//! the two and is dead outside the window (below), so no other holder ever
//! reads the handle and no write goes in place on the strength of it: the
//! copy-on-write judge reads the block's count, which counts the same holders
//! the tuple form did.
//!
//! WHY THE REGISTER IS NEVER STALE. The fn stores it as the last statement
//! of its body (or of a `guard`'s exit). Between that store and the site's
//! load run the fn's frame exit and the statements the load is placed
//! after: the longest run that only stores a variable, a field or a tuple
//! slot of one into a variable or a field (`inert`, the write-back's whole
//! vocabulary). None of them enters a program fn, so no other store to the
//! register happens in between. Recursion and nesting are safe for the same
//! reason: every store-to-load window is free of calls. A statement this
//! file does not recognize only moves the load EARLIER (right after the
//! call), which costs the site its move-in and never its meaning.
//!
//! ALL OR NOTHING per fn. A fn is converted only when every mention of its
//! name in the whole program is a call destructured in a statement list of
//! an entry-program fn (`site_of`), or the tail call of a converted fn that
//! answers the same tuple (its registers are still the last ones stored when
//! that fn returns: `Leaves`). A fn value, a tail call, a method
//! spelling, a mention from a linked module or a top-level initializer, or a
//! call in any other position keeps the tuple form for the fn and all its
//! sites. Effect, generic, test and attributed fns and declared exports are
//! left alone, as is a program that brackets a budget or timeout region.
//!
//! THE HOST'S VIEW DOES NOT MOVE. An entry-program fn is a wasm export under
//! its own name unless it is declared otherwise (emit.rs), and its exported
//! signature is the tuple form. So a host-callable fn is split: the body
//! moves to a worker the program's sites call (`__mp_answer_<name>`, a
//! synthesized name, never exported), and the fn's own name stays on an
//! adapter with the same signature whose body is one site of the worker —
//!
//!   fn put(out, at, v) -> (Int, Bytes) =
//!     { let b = __mp_answer_put(out, at, v); out = b; let r = __mp_answer_int; (r, out) }
//!
//! at the fn's old position, so the export section reads as before.

use std::collections::{HashMap, HashSet};

use almide_base::intern::{sym, Sym};
use almide_ir::top_let_storage::{copy_class, CopyClass};
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{
    CallTarget, IrExpr, IrExprKind, IrFunction, IrPattern, IrProgram, IrStmt, IrStmtKind, IrTopLet, IrVisibility,
    Mutability, TopLetKind, VarId, VarTable,
};
use almide_types::types::Ty;

/// The module the two register ops are spelled in: no source names it.
pub(crate) const REGISTER_OPS: &str = "__mp";
/// `hand#(x)`: the block `x`, kept, as the `Int` its register holds.
pub(crate) const HAND: &str = "hand#";
/// `take#(reg)`: the block a `hand#` kept, owned by the taker.
pub(crate) const TAKE: &str = "take#";

/// Where one half of the answer rides between the fn's exit and its site.
/// The registers are shared program-wide: one per class and ordinal.
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum Slot {
    /// A scalar, in a register of its own type (the `k`-th of that type).
    Scalar(ScalarClass, usize),
    /// A heap block, its handle in an `Int` register (the `k`-th handle).
    Handle(usize),
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
enum ScalarClass {
    Int,
    Float,
    Bool,
}

/// A convertible fn: the tuple it answers, half by half. The LAST half (a
/// `mut` buffer) stays the fn's wasm result; every other rides its slot.
#[derive(Clone)]
struct Shape {
    ret: Ty,
    parts: Vec<Ty>,
    slots: Vec<Slot>,
    /// How many leading halves are the fn's own answer (0 or 1): the rest
    /// are its `mut` params, in parameter order.
    answers: usize,
}

impl Shape {
    fn result(&self) -> &Ty {
        &self.parts[self.parts.len() - 1]
    }
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(&e.kind, IrExprKind::Var { id } if *id == v)
}

/// A type whose value is one refcounted block, and whose handle may ride an
/// `Int` register (#5292).
fn rides_as_handle(ty: &Ty) -> bool {
    use almide_types::types::constructor::TypeConstructorId as TC;
    matches!(ty, Ty::Bytes | Ty::String | Ty::Applied(TC::List | TC::Map | TC::Set, _))
}

/// The slots of every half but the last, or None when one cannot ride.
fn slots_of(parts: &[Ty]) -> Option<Vec<Slot>> {
    let (mut scalars, mut handles): (HashMap<ScalarClass, usize>, usize) = (HashMap::new(), 0);
    let mut out = Vec::with_capacity(parts.len() - 1);
    for ty in &parts[..parts.len() - 1] {
        if copy_class(ty) == CopyClass::Scalar {
            let class = match ty {
                Ty::Float => ScalarClass::Float,
                Ty::Bool => ScalarClass::Bool,
                Ty::Int => ScalarClass::Int,
                _ => return None,
            };
            let k = scalars.entry(class).or_default();
            out.push(Slot::Scalar(class, *k));
            *k += 1;
        } else if rides_as_handle(ty) {
            out.push(Slot::Handle(handles));
            handles += 1;
        } else {
            return None;
        }
    }
    Some(out)
}

/// `f` as a candidate: a tuple of its answer (if any) and its `mut` params in
/// order, every result leaf a pairing this pass rewrites. Also the fns its
/// leaves tail-call.
fn shape_of(f: &IrFunction) -> Option<(Shape, Vec<Leaf>)> {
    let name = f.name.as_str();
    if f.is_effect
        || f.is_test
        || f.generics.as_ref().is_some_and(|g| !g.is_empty())
        || !f.extern_attrs.is_empty()
        || !f.export_attrs.is_empty()
        || !f.attrs.is_empty()
        || name == "main"
        || name.contains('.')
    {
        return None;
    }
    let Ty::Tuple(parts) = &f.ret_ty else { return None };
    let parts = parts.as_slice().to_vec();
    let muts: Vec<&Ty> = f.params.iter().filter(|p| p.is_mut).map(|p| &p.ty).collect();
    let answers = parts.len().checked_sub(muts.len())?;
    if muts.is_empty() || parts.len() < 2 || answers > 1 || !parts[answers..].iter().eq(muts) {
        return None;
    }
    let shape = Shape { ret: f.ret_ty.clone(), slots: slots_of(&parts)?, parts, answers };
    let mut leaves = Leaves { shape: &shape, ok: true, calls: Vec::new() };
    leaves.leaf(&f.body);
    let (ok, calls) = (leaves.ok, leaves.calls);
    ok.then_some((shape, calls))
}

/// A result leaf that calls another candidate: the call node and its callee.
struct Leaf {
    at: usize,
    callee: String,
}

/// The ways a body ends. Its result leaves — through blocks, `if`s and
/// `match`es — and a `guard`'s value exit are the pairings the C-132 rewrite
/// built (`(x, p1, …)`), or a tail call answering the same tuple. Anything
/// else typed as the fn's tuple, or as a Result over it (a raise retyped to
/// the fn's carrier), is an exit this pass does not know and refuses the fn. A
/// lambda's guards are the lambda's own.
struct Leaves<'a> {
    shape: &'a Shape,
    ok: bool,
    calls: Vec<Leaf>,
}

impl Leaves<'_> {
    fn leaf(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                stmts.iter().for_each(|s| self.visit_stmt(s));
                self.leaf(tail);
            }
            IrExprKind::If { cond, then, else_ } => {
                self.visit_expr(cond);
                self.leaf(then);
                self.leaf(else_);
            }
            IrExprKind::Match { subject, arms } => {
                self.visit_expr(subject);
                for a in arms {
                    a.guard.iter().for_each(|g| self.visit_expr(g));
                    self.leaf(&a.body);
                }
            }
            IrExprKind::Tuple { elements } if e.ty == self.shape.ret && self.pairs(elements) => self.visit_expr(&elements[0]),
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if e.ty == self.shape.ret => {
                args.iter().for_each(|a| self.visit_expr(a));
                self.calls.push(Leaf { at: std::ptr::from_ref(e) as usize, callee: name.as_str().to_string() });
            }
            _ if e.ty == Ty::Never => walk_expr(self, e),
            _ => self.ok = false,
        }
    }

    /// `(x, p1, …)`: every half but the first a variable, so storing them one
    /// by one reads what building the tuple read.
    fn pairs(&self, elements: &[IrExpr]) -> bool {
        elements.len() == self.shape.parts.len()
            && elements.iter().zip(&self.shape.parts).all(|(e, t)| e.ty == *t)
            && elements[1..].iter().all(|e| matches!(e.kind, IrExprKind::Var { .. }))
    }
}

impl IrVisitor for Leaves<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if matches!(e.kind, IrExprKind::Lambda { .. }) {
            return;
        }
        if e.ty == self.shape.ret || e.ty.result_ok_ty().is_some_and(|ok| ok == self.shape.ret) {
            self.ok = false;
            return;
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Guard { cond, else_ } => {
                self.visit_expr(cond);
                self.leaf(else_);
            }
            // A destructured call is a SITE (of this fn recursing, or of
            // another tuple-form fn), not an exit: its operands are read.
            IrStmtKind::BindDestructure { value, .. } if matches!(value.kind, IrExprKind::Call { .. }) => {
                walk_expr(self, value);
            }
            _ => walk_stmt(self, s),
        }
    }
}

/// One site: `let (res, b1, …) = f(…)`, `f` a candidate of matching types.
struct Site<'s> {
    name: &'s str,
    binds: Vec<VarId>,
    call: &'s IrExpr,
}

fn site_of<'s, T>(s: &'s IrStmt, shapes: &HashMap<String, (Shape, T)>) -> Option<Site<'s>> {
    let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value } = &s.kind else { return None };
    let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &value.kind else { return None };
    let (shape, _) = shapes.get(name.as_str())?;
    if elements.len() != shape.parts.len() {
        return None;
    }
    let binds = elements
        .iter()
        .zip(&shape.parts)
        .map(|(p, part)| match p {
            IrPattern::Bind { var, ty } if ty == part => Some(*var),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()?;
    Some(Site { name: name.as_str(), binds, call: value })
}

/// Every mention of a candidate's name. A site's call is admitted (by its
/// address, noted when its statement list is entered), and so is a
/// candidate's tail leaf (noted up front; what it asks of the two fns is
/// [`settled`]'s); any other mention refuses the fn.
struct Mentions<'a> {
    shapes: &'a HashMap<String, (Shape, Vec<Leaf>)>,
    /// Statement lists of the entry program's fn bodies hold sites; a linked
    /// module's or a top-level initializer's do not.
    entry: bool,
    sites: HashSet<usize>,
    /// The fns that have a site. One with none (only the host calls it, or
    /// mut_inline.rs wrote every site out) gains nothing from a worker.
    called: HashSet<String>,
    refused: HashSet<String>,
}

impl Mentions<'_> {
    fn refuse(&mut self, name: &str) {
        if self.shapes.contains_key(name) {
            self.refused.insert(name.to_string());
        }
    }
}

impl IrVisitor for Mentions<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Block { stmts, .. } | IrExprKind::While { body: stmts, .. } | IrExprKind::ForIn { body: stmts, .. }
                if self.entry =>
            {
                for s in stmts {
                    if let Some(site) = site_of(s, self.shapes) {
                        self.sites.insert(std::ptr::from_ref(site.call) as usize);
                        self.called.insert(site.name.to_string());
                    }
                }
            }
            IrExprKind::Call { target: CallTarget::Named { name }, .. } => {
                if !self.sites.contains(&(std::ptr::from_ref(e) as usize)) {
                    self.refuse(name.as_str());
                }
            }
            IrExprKind::TailCall { target: CallTarget::Named { name }, .. } | IrExprKind::FnRef { name } => {
                self.refuse(name.as_str());
            }
            IrExprKind::Call { target: CallTarget::Method { method, .. }, .. }
            | IrExprKind::TailCall { target: CallTarget::Method { method, .. }, .. } => self.refuse(method.as_str()),
            IrExprKind::ClosureCreate { func_name, .. } => self.refuse(func_name.as_str()),
            _ => {}
        }
        walk_expr(self, e);
    }
}

/// A statement of the write-back's vocabulary
/// (`almide_ir::mut_param_place::writeback_stmts`): it stores a variable, a
/// field or a tuple slot of one, or a tuple of those, into a variable or a
/// field. It enters no fn.
fn inert(s: &IrStmt) -> bool {
    fn place(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Var { .. } => true,
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => place(object),
            IrExprKind::Tuple { elements } => elements.iter().all(place),
            _ => false,
        }
    }
    match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. } => place(value),
        _ => false,
    }
}

fn reads(s: &IrStmt, var: VarId) -> bool {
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
    f.visit_stmt(s);
    f.1
}

/// A converted fn's registers, slot by slot, and the name its sites call: the
/// worker's for a host-callable fn, its own otherwise.
#[derive(Clone)]
struct Answer {
    registers: Vec<VarId>,
    callee: Sym,
}

fn read(id: VarId, ty: &Ty) -> IrExpr {
    node(IrExprKind::Var { id }, ty.clone())
}

fn register_op(func: &str, arg: IrExpr, ty: Ty) -> IrExpr {
    let target = CallTarget::Module { module: sym(REGISTER_OPS), func: sym(func), def_id: None };
    node(IrExprKind::Call { target, args: vec![arg], type_args: Vec::new() }, ty)
}

fn let_(var: VarId, ty: &Ty, value: IrExpr) -> IrStmtKind {
    IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value }
}

/// The statements that read a call's registers into `binds`, right after it:
/// the heap halves' first (each is an owned block that must reach its holder),
/// then the scalars'.
fn loads(shape: &Shape, answer: &Answer, binds: &[VarId]) -> (Vec<IrStmtKind>, Vec<IrStmtKind>) {
    let (mut handles, mut scalars) = (Vec::new(), Vec::new());
    for (k, slot) in shape.slots.iter().enumerate() {
        let (ty, register) = (&shape.parts[k], answer.registers[k]);
        match slot {
            Slot::Handle(_) => handles.push(let_(binds[k], ty, register_op(TAKE, read(register, &Ty::Int), ty.clone()))),
            Slot::Scalar(..) => scalars.push(let_(binds[k], ty, read(register, ty))),
        }
    }
    (handles, scalars)
}

/// The site rewrite, over the same statement lists `Mentions` admitted.
struct Sites<'a> {
    kept: &'a HashMap<String, (Shape, Answer)>,
}

impl Sites<'_> {
    fn list(&self, stmts: &mut Vec<IrStmt>) {
        let mut k = 0;
        while k < stmts.len() {
            let Some((binds, name)) = site_of(&stmts[k], self.kept).map(|s| (s.binds, s.name.to_string())) else {
                k += 1;
                continue;
            };
            let (shape, answer) = &self.kept[&name];
            let span = stmts[k].span;
            let taken = std::mem::replace(&mut stmts[k].kind, IrStmtKind::Expr { expr: IrExpr::default() });
            let IrStmtKind::BindDestructure { value: mut call, .. } = taken else {
                stmts[k].kind = taken;
                k += 1;
                continue;
            };
            call.ty = shape.result().clone();
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &mut call.kind {
                *name = answer.callee;
            }
            stmts[k].kind = let_(binds[binds.len() - 1], shape.result(), call);
            let at = |kind| IrStmt { kind, span };
            let (handles, scalars) = loads(shape, answer, &binds);
            let first = k + 1 + handles.len();
            stmts.splice(k + 1..k + 1, handles.into_iter().map(at));
            let scalar_binds = || shape.slots.iter().zip(&binds).filter(|(s, _)| matches!(s, Slot::Scalar(..))).map(|(_, b)| *b);
            let run = stmts[first..].iter().take_while(|s| inert(s) && !scalar_binds().any(|b| reads(s, b))).count();
            stmts.splice(first + run..first + run, scalars.into_iter().map(at));
            k += 1;
        }
    }
}

impl IrMutVisitor for Sites<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        match &mut e.kind {
            IrExprKind::Block { stmts, .. } | IrExprKind::While { body: stmts, .. } | IrExprKind::ForIn { body: stmts, .. } => {
                self.list(stmts);
            }
            _ => {}
        }
    }
}

/// The exits of a converted body: each pairing `(x, p1, …, pn)` the leaves
/// admitted becomes `{ <reg> = x; <reg> = hand#(p1); …; pn }`, and a tail call
/// answers for its caller under the callee's new name.
struct Exits<'a> {
    kept: &'a HashMap<String, (Shape, Answer)>,
    shape: &'a Shape,
    answer: &'a Answer,
}

impl Exits<'_> {
    fn leaf(&self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                self.leaf(tail);
                // The stores join the block that ends in them.
                if matches!(&tail.kind, IrExprKind::Block { expr: Some(_), .. }) {
                    let IrExprKind::Block { stmts: inner, expr: Some(last) } = std::mem::take(&mut **tail).kind else { return };
                    stmts.extend(inner);
                    *tail = last;
                }
            }
            IrExprKind::If { then, else_, .. } => {
                self.leaf(then);
                self.leaf(else_);
            }
            IrExprKind::Match { arms, .. } => arms.iter_mut().for_each(|a| self.leaf(&mut a.body)),
            IrExprKind::Call { target: CallTarget::Named { name }, .. } if e.ty == self.shape.ret => {
                *name = self.kept[name.as_str()].1.callee;
            }
            IrExprKind::Tuple { elements } if e.ty == self.shape.ret => {
                let mut halves = std::mem::take(elements);
                let last = halves.pop();
                let stores = halves.into_iter().zip(&self.shape.slots).zip(&self.answer.registers).map(|((half, slot), &var)| {
                    let value = match slot {
                        Slot::Handle(_) => register_op(HAND, half, Ty::Int),
                        Slot::Scalar(..) => half,
                    };
                    IrStmt { kind: IrStmtKind::Assign { var, value }, span: e.span }
                });
                e.kind = IrExprKind::Block { stmts: stores.collect(), expr: last.map(Box::new) };
            }
            // A leaf that never answers.
            _ => return,
        }
        if e.ty == self.shape.ret {
            e.ty = self.shape.result().clone();
        }
    }
}

impl IrMutVisitor for Exits<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if !matches!(e.kind, IrExprKind::Lambda { .. }) {
            walk_expr_mut(self, e);
        }
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
        if let IrStmtKind::Guard { else_, .. } = &mut s.kind {
            self.leaf(else_);
        }
    }
}

/// The fn answering its last buffer, the other halves in their registers.
fn convert_callee(f: &mut IrFunction, shape: &Shape, answer: &Answer, kept: &HashMap<String, (Shape, Answer)>) {
    let mut exits = Exits { kept, shape, answer };
    exits.visit_expr_mut(&mut f.body);
    exits.leaf(&mut f.body);
    f.ret_ty = shape.result().clone();
}

/// Does the fn's own name reach the host (emit.rs's implicit-export rule,
/// minus the reserved names, for which the adapter is merely unreached)?
fn host_callable(f: &IrFunction) -> bool {
    matches!(f.visibility, IrVisibility::Public) && !almide_ir::is_synthesized_entry_fn(f.name.as_str())
}

/// The host-facing twin of a converted fn: its name, position and tuple-form
/// signature, over fresh parameters, the body one site of `worker`.
fn adapter_of(f: &IrFunction, shape: &Shape, answer: &Answer, vars: &mut VarTable) -> IrFunction {
    let mut adapter = f.clone();
    let mut args = Vec::with_capacity(adapter.params.len());
    // The adapter's own `mut` parameters, written back as at any site.
    let mut outs = Vec::new();
    for p in &mut adapter.params {
        let mutability = vars.get(p.var).mutability;
        p.var = vars.alloc_like(p.var, p.ty.clone(), mutability);
        args.push(read(p.var, &p.ty));
        if p.is_mut {
            outs.push(p.var);
        }
    }
    let name = |k: usize| if k < shape.answers { "__mp_res" } else { "__mp_buf" };
    let binds: Vec<VarId> =
        shape.parts.iter().enumerate().map(|(k, t)| vars.alloc(sym(name(k)), t.clone(), Mutability::Let, None)).collect();
    let call = IrExprKind::Call { target: CallTarget::Named { name: answer.callee }, args, type_args: Vec::new() };
    let last = shape.parts.len() - 1;
    let mut stmts = vec![let_(binds[last], shape.result(), node(call, shape.result().clone()))];
    let (handles, scalars) = loads(shape, answer, &binds);
    stmts.extend(handles);
    let back = |k: usize| IrStmtKind::Assign { var: outs[k - shape.answers], value: read(binds[k], &shape.parts[k]) };
    let is_scalar = |k: usize| matches!(shape.slots.get(k), Some(Slot::Scalar(..)));
    stmts.extend((shape.answers..=last).filter(|&k| !is_scalar(k)).map(back));
    stmts.extend(scalars);
    stmts.extend((shape.answers..=last).filter(|&k| is_scalar(k)).map(back));
    let halves = (0..=last).map(|k| read(if k < shape.answers { binds[k] } else { outs[k - shape.answers] }, &shape.parts[k]));
    let pair = node(IrExprKind::Tuple { elements: halves.collect() }, f.ret_ty.clone());
    let stmts = stmts.into_iter().map(|kind| IrStmt { kind, span: None }).collect();
    adapter.body = node(IrExprKind::Block { stmts, expr: Some(Box::new(pair)) }, f.ret_ty.clone());
    adapter
}

/// The register a slot names: its type, its name and the zero it starts at
/// (it is stored before it is ever loaded).
fn register_of(slot: Slot) -> (Ty, String, IrExprKind) {
    let (ty, base, zero, k) = match slot {
        Slot::Scalar(ScalarClass::Int, k) => (Ty::Int, "__mp_answer_int", IrExprKind::LitInt { value: 0 }, k),
        Slot::Scalar(ScalarClass::Float, k) => (Ty::Float, "__mp_answer_float", IrExprKind::LitFloat { value: 0.0 }, k),
        Slot::Scalar(ScalarClass::Bool, k) => (Ty::Bool, "__mp_answer_bool", IrExprKind::LitBool { value: false }, k),
        Slot::Handle(k) => (Ty::Int, "__mp_answer_buf", IrExprKind::LitInt { value: 0 }, k),
    };
    (ty, if k == 0 { base.to_string() } else { format!("{base}_{k}") }, zero)
}

fn declare_register(program: &mut IrProgram, slot: Slot) -> VarId {
    let (ty, name, zero) = register_of(slot);
    let var = program.var_table.alloc(sym(&name), ty.clone(), Mutability::Var, None);
    program.top_lets.push(IrTopLet {
        var,
        ty: ty.clone(),
        value: node(zero, ty),
        kind: TopLetKind::Const,
        mutable: true,
        doc: None,
        blank_lines_before: 0,
        def_id: None,
    });
    var
}

/// The candidates to convert. One is dropped when a mention refuses it or no
/// site calls it, directly or through a converted fn's tail call; and a tail
/// leaf ties its two fns together (both answer by register, or neither), so a
/// dropped fn drops the candidates its leaves call and those whose leaves call
/// it, until nothing changes.
fn settled(shapes: &HashMap<String, (Shape, Vec<Leaf>)>, refused: &HashSet<String>, called: &HashSet<String>) -> HashSet<String> {
    let mut keep: HashSet<String> = shapes.keys().filter(|n| !refused.contains(*n)).cloned().collect();
    loop {
        let mut live: Vec<&str> = keep.iter().filter(|n| called.contains(*n)).map(String::as_str).collect();
        let mut reached: HashSet<&str> = live.iter().copied().collect();
        while let Some(n) = live.pop() {
            for leaf in &shapes[n].1 {
                if keep.contains(&leaf.callee) && reached.insert(&leaf.callee) {
                    live.push(&leaf.callee);
                }
            }
        }
        let tied = |n: &String| {
            let calls_kept = shapes[n].1.iter().all(|l| keep.contains(&l.callee) && shapes[&l.callee].0.ret == shapes[n].0.ret);
            let by_kept = shapes.iter().all(|(m, (_, leaves))| keep.contains(m) || leaves.iter().all(|l| l.callee != *n));
            calls_kept && by_kept
        };
        let next: HashSet<String> = keep.iter().filter(|n| reached.contains(n.as_str()) && tied(n)).cloned().collect();
        if next.len() == keep.len() {
            return next;
        }
        keep = next;
    }
}

/// Convert every fn of the entry program that qualifies. `None` when none
/// does, so the common program is not cloned.
pub(crate) fn answer_scalars_by_register(ir: &IrProgram) -> Option<IrProgram> {
    let mut copies: HashMap<&str, usize> = HashMap::new();
    for f in &ir.functions {
        *copies.entry(f.name.as_str()).or_default() += 1;
    }
    let worker_of = |name: &str| format!("__mp_answer_{name}");
    // The worker's name must be free (a second fn of it would be a second
    // table entry under one key).
    let shapes: HashMap<String, (Shape, Vec<Leaf>)> = ir
        .functions
        .iter()
        .filter(|f| copies[f.name.as_str()] == 1 && !copies.contains_key(worker_of(f.name.as_str()).as_str()))
        .filter_map(|f| Some((f.name.as_str().to_string(), shape_of(f)?)))
        .collect();
    if shapes.is_empty() || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let sites = shapes.values().flat_map(|(_, leaves)| leaves.iter().map(|l| l.at)).collect();
    let mut seen = Mentions { shapes: &shapes, entry: true, sites, called: HashSet::new(), refused: HashSet::new() };
    for f in &ir.functions {
        seen.visit_expr(&f.body);
    }
    seen.entry = false;
    let elsewhere = ir.top_lets.iter().map(|t| &t.value).chain(
        ir.modules.iter().flat_map(|m| m.functions.iter().map(|f| &f.body).chain(m.top_lets.iter().map(|t| &t.value))),
    );
    for e in elsewhere {
        seen.visit_expr(e);
    }
    let keep = settled(&shapes, &seen.refused, &seen.called);
    if keep.is_empty() {
        return None;
    }
    let mut program = ir.clone();
    let mut registers: HashMap<Slot, VarId> = HashMap::new();
    let mut kept: HashMap<String, (Shape, Answer)> = HashMap::new();
    for f in ir.functions.iter().filter(|f| keep.contains(f.name.as_str())) {
        let name = f.name.as_str();
        let shape = shapes[name].0.clone();
        let registers =
            shape.slots.iter().map(|&s| *registers.entry(s).or_insert_with(|| declare_register(&mut program, s))).collect();
        let callee = if host_callable(f) { sym(&worker_of(name)) } else { f.name };
        kept.insert(name.to_string(), (shape, Answer { registers, callee }));
    }
    let sites = &mut Sites { kept: &kept };
    let mut workers = Vec::new();
    for f in &mut program.functions {
        sites.visit_expr_mut(&mut f.body);
        let Some((shape, answer)) = kept.get(f.name.as_str()) else { continue };
        if answer.callee == f.name {
            convert_callee(f, shape, answer, &kept);
            continue;
        }
        // Host-callable: the adapter takes the fn's place, the body moves
        // to the worker.
        let adapter = adapter_of(f, shape, answer, &mut program.var_table);
        let mut worker = std::mem::replace(f, adapter);
        worker.name = answer.callee;
        worker.visibility = IrVisibility::Private;
        worker.def_id = None;
        worker.doc = None;
        convert_callee(&mut worker, shape, answer, &kept);
        workers.push(worker);
    }
    program.functions.extend(workers);
    Some(program)
}
