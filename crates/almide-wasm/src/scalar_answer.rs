//! #5013: a `mut`-parameter fn that also answers a scalar hands the scalar
//! back through a module-level register, not a heap tuple.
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
//! an entry-program fn (`site_of`). A fn value, a tail call, a method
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

/// A convertible fn: the scalar it answers and its `mut` parameter.
#[derive(Clone)]
struct Shape {
    scalar: Ty,
    param: VarId,
    buf: Ty,
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn is_var(e: &IrExpr, v: VarId) -> bool {
    matches!(&e.kind, IrExprKind::Var { id } if *id == v)
}

/// The scalar half of `(x, p)` typed as the fn's tuple.
fn paired<'e>(e: &'e IrExpr, ret: &Ty, param: VarId) -> Option<&'e IrExpr> {
    let IrExprKind::Tuple { elements } = &e.kind else { return None };
    match elements.as_slice() {
        [x, p] if e.ty == *ret && is_var(p, param) => Some(x),
        _ => None,
    }
}

/// The value-form body the C-132 rewrite builds: `{ let r = <old body>;
/// (r, p) }` answering a scalar top-let class (`copy_class`), `p` the fn's
/// one `mut` parameter.
fn shape_of(f: &IrFunction) -> Option<Shape> {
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
    let [scalar, buf] = parts.as_slice() else { return None };
    if copy_class(scalar) != CopyClass::Scalar {
        return None;
    }
    let mut muts = f.params.iter().filter(|p| p.is_mut);
    let (Some(p), None) = (muts.next(), muts.next()) else { return None };
    if p.ty != *buf {
        return None;
    }
    let IrExprKind::Block { stmts, expr: Some(tail) } = &f.body.kind else { return None };
    let [IrStmt { kind: IrStmtKind::Bind { var, ty, value, .. }, .. }] = stmts.as_slice() else { return None };
    if ty != scalar || !paired(tail, &f.ret_ty, p.var).is_some_and(|x| is_var(x, *var)) {
        return None;
    }
    let mut exits = Exits { ret: &f.ret_ty, scalar, param: p.var, ok: true };
    exits.visit_expr(value);
    exits.ok.then(|| Shape { scalar: scalar.clone(), param: p.var, buf: buf.clone() })
}

/// The ways an old body leaves early. The C-132 rewrite pairs a `guard`'s
/// value exit with the buffer (`guard c else (v, p)`); that is the one exit
/// this pass rewrites. Anything else typed as the fn's tuple, or as a Result
/// over it (a raise retyped to the fn's carrier), is an exit it does not
/// know and refuses the fn. A lambda's guards are the lambda's own.
struct Exits<'a> {
    ret: &'a Ty,
    scalar: &'a Ty,
    param: VarId,
    ok: bool,
}

impl IrVisitor for Exits<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        if matches!(e.kind, IrExprKind::Lambda { .. }) {
            return;
        }
        if e.ty == *self.ret || e.ty.result_ok_ty().is_some_and(|ok| ok == *self.ret) {
            self.ok = false;
            return;
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Guard { cond, else_ } => {
                self.visit_expr(cond);
                match paired(else_, self.ret, self.param) {
                    Some(x) if x.ty == *self.scalar => self.visit_expr(x),
                    _ => self.ok = false,
                }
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

/// One site: `let (res, buf) = f(…)`, `f` a candidate of matching types.
struct Site<'s> {
    name: &'s str,
    res: VarId,
    buf: VarId,
    call: &'s IrExpr,
}

fn site_of<'s, T>(s: &'s IrStmt, shapes: &HashMap<String, (Shape, T)>) -> Option<Site<'s>> {
    let IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value } = &s.kind else { return None };
    let [IrPattern::Bind { var: res, ty: res_ty }, IrPattern::Bind { var: buf, ty: buf_ty }] = elements.as_slice() else {
        return None;
    };
    let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &value.kind else { return None };
    let (shape, _) = shapes.get(name.as_str())?;
    (*res_ty == shape.scalar && *buf_ty == shape.buf).then_some(Site { name: name.as_str(), res: *res, buf: *buf, call: value })
}

/// Every mention of a candidate's name. A site's call is admitted (by its
/// address, noted when its statement list is entered); any other mention
/// refuses the fn.
struct Mentions<'a> {
    shapes: &'a HashMap<String, (Shape, ())>,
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

/// A converted fn's register, and the name its sites call: the worker's
/// for a host-callable fn, its own otherwise.
#[derive(Clone, Copy)]
struct Answer {
    register: VarId,
    callee: Sym,
}

/// The site rewrite, over the same statement lists `Mentions` admitted.
struct Sites<'a> {
    kept: &'a HashMap<String, (Shape, Answer)>,
}

impl Sites<'_> {
    fn list(&self, stmts: &mut Vec<IrStmt>) {
        let mut k = 0;
        while k < stmts.len() {
            let Some((res, buf, name)) = site_of(&stmts[k], self.kept).map(|s| (s.res, s.buf, s.name.to_string())) else {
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
            call.ty = shape.buf.clone();
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &mut call.kind {
                *name = answer.callee;
            }
            stmts[k].kind = IrStmtKind::Bind { var: buf, mutability: Mutability::Let, ty: shape.buf.clone(), value: call };
            let run = stmts[k + 1..].iter().take_while(|s| inert(s) && !reads(s, res)).count();
            let load = node(IrExprKind::Var { id: answer.register }, shape.scalar.clone());
            let bind = IrStmtKind::Bind { var: res, mutability: Mutability::Let, ty: shape.scalar.clone(), value: load };
            stmts.insert(k + 1 + run, IrStmt { kind: bind, span });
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

/// The paired `guard` exits of a converted body: `guard c else (v, p)`
/// becomes `guard c else { <register> = v; p }`.
struct GuardExits<'a> {
    ret: &'a Ty,
    shape: &'a Shape,
    register: VarId,
}

impl IrMutVisitor for GuardExits<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if !matches!(e.kind, IrExprKind::Lambda { .. }) {
            walk_expr_mut(self, e);
        }
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
        let IrStmtKind::Guard { else_, .. } = &mut s.kind else { return };
        if paired(else_, self.ret, self.shape.param).is_none() {
            return;
        }
        let IrExprKind::Tuple { elements } = std::mem::take(else_).kind else { return };
        let mut halves = elements.into_iter();
        let (Some(v), Some(p)) = (halves.next(), halves.next()) else { return };
        let store = IrStmt { kind: IrStmtKind::Assign { var: self.register, value: v }, span: s.span };
        *else_ = node(IrExprKind::Block { stmts: vec![store], expr: Some(Box::new(p)) }, self.shape.buf.clone());
    }
}

/// `{ let r = <old>; (r, p) }` → `{ let r = <old>; <register> = r; p }`,
/// the fn now returning its buffer.
fn convert_callee(f: &mut IrFunction, shape: &Shape, register: VarId) {
    let ret = std::mem::replace(&mut f.ret_ty, shape.buf.clone());
    let IrExprKind::Block { stmts, expr } = &mut f.body.kind else { return };
    let Some(IrStmt { kind: IrStmtKind::Bind { var, value, .. }, .. }) = stmts.first_mut() else { return };
    let answer = *var;
    GuardExits { ret: &ret, shape, register }.visit_expr_mut(value);
    let read = node(IrExprKind::Var { id: answer }, shape.scalar.clone());
    stmts.push(IrStmt { kind: IrStmtKind::Assign { var: register, value: read }, span: None });
    *expr = Some(Box::new(node(IrExprKind::Var { id: shape.param }, shape.buf.clone())));
    f.body.ty = shape.buf.clone();
}

/// Does the fn's own name reach the host (emit.rs's implicit-export rule,
/// minus the reserved names, for which the adapter is merely unreached)?
fn host_callable(f: &IrFunction) -> bool {
    matches!(f.visibility, IrVisibility::Public) && !almide_ir::is_synthesized_entry_fn(f.name.as_str())
}

/// The host-facing twin of a converted fn: its name, position and tuple-form
/// signature, over fresh parameters, the body one site of `worker`.
fn adapter_of(f: &IrFunction, shape: &Shape, answer: Answer, vars: &mut VarTable) -> IrFunction {
    let mut adapter = f.clone();
    let mut args = Vec::with_capacity(adapter.params.len());
    // The adapter's own `mut` parameter (`shape.param` is one of `f`'s).
    let mut out = shape.param;
    for p in &mut adapter.params {
        let mutability = vars.get(p.var).mutability;
        let var = vars.alloc_like(p.var, p.ty.clone(), mutability);
        if p.var == shape.param {
            out = var;
        }
        args.push(node(IrExprKind::Var { id: var }, p.ty.clone()));
        p.var = var;
    }
    let buf = vars.alloc(sym("__mp_buf"), shape.buf.clone(), Mutability::Let, None);
    let res = vars.alloc(sym("__mp_res"), shape.scalar.clone(), Mutability::Let, None);
    let read = |id: VarId, ty: &Ty| node(IrExprKind::Var { id }, ty.clone());
    let call = IrExprKind::Call { target: CallTarget::Named { name: answer.callee }, args, type_args: Vec::new() };
    let stmts = [
        IrStmtKind::Bind { var: buf, mutability: Mutability::Let, ty: shape.buf.clone(), value: node(call, shape.buf.clone()) },
        IrStmtKind::Assign { var: out, value: read(buf, &shape.buf) },
        IrStmtKind::Bind { var: res, mutability: Mutability::Let, ty: shape.scalar.clone(), value: read(answer.register, &shape.scalar) },
    ];
    let pair = IrExprKind::Tuple { elements: vec![read(res, &shape.scalar), read(out, &shape.buf)] };
    adapter.body = node(
        IrExprKind::Block {
            stmts: stmts.into_iter().map(|kind| IrStmt { kind, span: None }).collect(),
            expr: Some(Box::new(node(pair, f.ret_ty.clone()))),
        },
        f.ret_ty.clone(),
    );
    adapter
}

/// The zero a register starts at (it is stored before it is ever loaded).
fn zero(ty: &Ty) -> IrExprKind {
    match ty {
        Ty::Float => IrExprKind::LitFloat { value: 0.0 },
        Ty::Bool => IrExprKind::LitBool { value: false },
        _ => IrExprKind::LitInt { value: 0 },
    }
}

fn register_name(ty: &Ty) -> &'static str {
    match ty {
        Ty::Float => "__mp_answer_float",
        Ty::Bool => "__mp_answer_bool",
        _ => "__mp_answer_int",
    }
}

/// Convert every fn of the entry program that qualifies. `None` when none
/// does, so the common program is not cloned.
pub(crate) fn answer_scalars_by_register(ir: &IrProgram) -> Option<IrProgram> {
    let mut copies: HashMap<&str, usize> = HashMap::new();
    for f in &ir.functions {
        *copies.entry(f.name.as_str()).or_default() += 1;
    }
    let shapes: HashMap<String, (Shape, ())> = ir
        .functions
        .iter()
        .filter(|f| copies[f.name.as_str()] == 1)
        .filter_map(|f| Some((f.name.as_str().to_string(), (shape_of(f)?, ()))))
        .collect();
    if shapes.is_empty() || crate::fuel::program_has_regions(ir) {
        return None;
    }
    let mut seen =
        Mentions { shapes: &shapes, entry: true, sites: HashSet::new(), called: HashSet::new(), refused: HashSet::new() };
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
    let (refused, called) = (seen.refused, seen.called);
    let mut out: Option<IrProgram> = None;
    let mut registers: Vec<(Ty, VarId)> = Vec::new();
    let mut kept: HashMap<String, (Shape, Answer)> = HashMap::new();
    for f in &ir.functions {
        let name = f.name.as_str();
        let Some((shape, ())) = shapes.get(name) else { continue };
        // The worker's name must be free (a second fn of it would be a
        // second table entry under one key).
        let worker = format!("__mp_answer_{name}");
        if refused.contains(name) || !called.contains(name) || copies.contains_key(worker.as_str()) {
            continue;
        }
        let shape = shape.clone();
        let program = out.get_or_insert_with(|| ir.clone());
        let register = match registers.iter().find(|(t, _)| *t == shape.scalar) {
            Some(&(_, r)) => r,
            None => {
                let ty = shape.scalar.clone();
                let var = program.var_table.alloc(sym(register_name(&ty)), ty.clone(), Mutability::Var, None);
                program.top_lets.push(IrTopLet {
                    var,
                    ty: ty.clone(),
                    value: node(zero(&ty), ty.clone()),
                    kind: TopLetKind::Const,
                    mutable: true,
                    doc: None,
                    blank_lines_before: 0,
                    def_id: None,
                });
                registers.push((ty, var));
                var
            }
        };
        let callee = if host_callable(f) { sym(&worker) } else { f.name };
        kept.insert(name.to_string(), (shape, Answer { register, callee }));
    }
    let mut program = out?;
    let sites = &mut Sites { kept: &kept };
    let mut workers = Vec::new();
    for f in &mut program.functions {
        sites.visit_expr_mut(&mut f.body);
        let Some((shape, answer)) = kept.get(f.name.as_str()) else { continue };
        if answer.callee == f.name {
            convert_callee(f, shape, answer.register);
            continue;
        }
        // Host-callable: the adapter takes the fn's place, the body moves
        // to the worker.
        let adapter = adapter_of(f, shape, *answer, &mut program.var_table);
        let mut worker = std::mem::replace(f, adapter);
        worker.name = answer.callee;
        worker.visibility = IrVisibility::Private;
        worker.def_id = None;
        worker.doc = None;
        convert_callee(&mut worker, shape, answer.register);
        workers.push(worker);
    }
    program.functions.extend(workers);
    Some(program)
}
