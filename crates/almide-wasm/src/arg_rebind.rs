//! #3815 — an operand that reads a variable a LATER operand rebinds.
//!
//! Operands are values evaluated left to right, once (ALS-E26, C-258), so in
//! `list.contains(xs, { xs = ["z"]; "a" })` the first argument is the list
//! `xs` held before the block ran. The emitter lowers a plain read — a
//! variable, or a field / position of one — as a view of the variable's
//! block, with no credit of its own: it pushes the address, the later
//! operand's assignment releases that block, and the call reads freed
//! memory (`false`, `none`, garbage, or a trap). The fold arms already
//! evaluate their source first (#2045); every other operand sequence did
//! not.
//!
//! The fix is at the IR, before the argument-temporary binder: in every
//! operand sequence — a call's arguments, a binary op, a list / tuple /
//! record / map literal, an interpolation, an index — a plain read whose
//! root variable a later operand assigns is bound first,
//! `{ let t = xs; list.contains(t, { xs = …; "a" }) }`. The Bind route takes
//! the read's `+1`, so the value survives the rebind and the frame's exit
//! plan releases it. Order is kept: every earlier operand that is not a
//! plain read, a literal or a lambda is bound with it, in source order
//! (the #3139 rule), so no observable operand changes places with the read.
//! The rule names no function: it is the operand sequence's shape alone.
//!
//! #4476: a later operand also rebinds what the fns it CALLS write — a
//! `reset()` that reassigns the module-level var an earlier operand read
//! (`almide_ir::call_writes`). Reading only the operand's own statements
//! missed it, and the call read the block the callee had released.
//!
//! #4976: the call itself rebinds what its callee writes. `f(gs)`, where `f`
//! reassigns `gs` before it reads its parameter, passed a view of the block
//! the assignment released; the parameter then read freed memory. The call
//! counts as one more operand after the last, so even a call with one
//! argument binds that argument first. Its `mut` arguments name places and
//! are not bound.

use almide_base::intern::sym;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrPattern, IrProgram, IrStmt, IrStmtKind, IrStringPart, Mutability, VarId, VarTable};
use almide_types::types::Ty;
use almide_ir::call_writes::CallWrites;
use std::collections::HashSet;

/// Rewrite every function body and top-level initializer; `None` when no
/// operand sequence reads a variable a later operand rebinds.
pub(crate) fn bind_reads_before_rebinds(ir: &IrProgram) -> Option<IrProgram> {
    let user = almide_ir::call_writes::mut_positions(ir);
    if !any_assignment(ir, &user) {
        return None;
    }
    let mut out = ir.clone();
    let mut changed = false;
    {
        let writes = CallWrites::new(None, &ir.functions, &ir.top_lets, &user);
        let mut v = Orderer { vars: &mut out.var_table, changed: &mut changed, writes: &writes };
        for f in out.functions.iter_mut() {
            v.visit_expr_mut(&mut f.body);
        }
        for tl in out.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    for (m, src) in out.modules.iter_mut().zip(&ir.modules) {
        let writes = CallWrites::new(Some(src.name), &src.functions, &src.top_lets, &user);
        let mut v = Orderer { vars: &mut m.var_table, changed: &mut changed, writes: &writes };
        for f in m.functions.iter_mut() {
            v.visit_expr_mut(&mut f.body);
        }
        for tl in m.top_lets.iter_mut() {
            v.visit_expr_mut(&mut tl.value);
        }
    }
    changed.then_some(out)
}

/// A program that assigns nothing and writes no `mut` place has nothing to
/// reorder; skip the clone.
fn any_assignment(ir: &IrProgram, user: &almide_ir::call_writes::MutPositions) -> bool {
    let mut seen = HashSet::new();
    let bodies = ir.functions.iter().map(|f| &f.body).chain(ir.top_lets.iter().map(|t| &t.value)).chain(
        ir.modules.iter().flat_map(|m| m.functions.iter().map(|f| &f.body).chain(m.top_lets.iter().map(|t| &t.value))),
    );
    let writes = CallWrites::new(None, &[], &[], user);
    for body in bodies {
        almide_ir::collect_assigned_vars(body, &mut seen);
        if !seen.is_empty() || !writes.assigned_by(body).is_empty() {
            return true;
        }
    }
    false
}

/// The variable a plain read views — `x`, `x.f`, `x.0.f` — or `None`.
fn plain_read_root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => plain_read_root(object),
        _ => None,
    }
}

/// True when the pattern binds a name whose value is a view into the
/// subject's block (anything but an Int / Float / Bool / Unit copy).
fn binds_a_view(p: &IrPattern) -> bool {
    let copied = |ty: &Ty| matches!(ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit);
    match p {
        IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => false,
        IrPattern::Bind { ty, .. } => !copied(ty),
        IrPattern::As { ty, inner, .. } => !copied(ty) || binds_a_view(inner),
        IrPattern::Constructor { args: ps, .. } | IrPattern::Tuple { elements: ps } => ps.iter().any(binds_a_view),
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => binds_a_view(inner),
        // A shorthand field binds the field under its own name.
        IrPattern::RecordPattern { fields, .. } => fields.iter().any(|f| f.pattern.as_ref().is_none_or(binds_a_view)),
        IrPattern::List { elements, rest } => {
            elements.iter().any(binds_a_view) || rest.as_deref().is_some_and(binds_a_view)
        }
    }
}

/// An operand that may stay in place while operands before it are bound:
/// evaluating it has no effect and nothing can change what it reads.
fn stays_in_place(e: &IrExpr) -> bool {
    plain_read_root(e).is_some()
        || matches!(
            e.kind,
            IrExprKind::LitInt { .. }
                | IrExprKind::LitFloat { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::LitStr { .. }
                | IrExprKind::Unit
                | IrExprKind::OptionNone
                | IrExprKind::EmptyMap
                | IrExprKind::FnRef { .. }
                | IrExprKind::Lambda { .. }
                | IrExprKind::ClosureCreate { .. }
        )
}


/// The operands of `e`, in evaluation order, when `e` evaluates them all
/// left to right before it acts. `None` for any other node.
fn operands(e: &mut IrExpr) -> Option<Vec<&mut IrExpr>> {
    let ops: Vec<&mut IrExpr> = match &mut e.kind {
        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
            let head: Option<&mut IrExpr> = match target {
                CallTarget::Computed { callee } => Some(callee.as_mut()),
                CallTarget::Method { object, .. } => Some(object.as_mut()),
                CallTarget::Named { .. } | CallTarget::Module { .. } => None,
            };
            head.into_iter().chain(args.iter_mut()).collect()
        }
        IrExprKind::RuntimeCall { args, .. } => args.iter_mut().collect(),
        // `and` / `or` evaluate the left operand first as well; the right
        // one may not run, which changes nothing about binding the left.
        IrExprKind::BinOp { left, right, .. } => vec![left.as_mut(), right.as_mut()],
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => elements.iter_mut().collect(),
        IrExprKind::Record { fields, .. } => fields.iter_mut().map(|(_, v)| v).collect(),
        IrExprKind::SpreadRecord { base, fields } => {
            std::iter::once(base.as_mut()).chain(fields.iter_mut().map(|(_, v)| v)).collect()
        }
        IrExprKind::MapLiteral { entries } => entries.iter_mut().flat_map(|(k, v)| [k, v]).collect(),
        IrExprKind::StringInterp { parts } => parts
            .iter_mut()
            .filter_map(|p| match p {
                IrStringPart::Expr { expr } => Some(expr),
                IrStringPart::Lit { .. } => None,
            })
            .collect(),
        IrExprKind::IndexAccess { object, index } => vec![object.as_mut(), index.as_mut()],
        IrExprKind::MapAccess { object, key } => vec![object.as_mut(), key.as_mut()],
        IrExprKind::Range { start, end, .. } => vec![start.as_mut(), end.as_mut()],
        _ => return None,
    };
    Some(ops)
}

struct Orderer<'a, 'w> {
    vars: &'a mut VarTable,
    changed: &'a mut bool,
    /// What an operand, and the fns it calls, may write (#4476).
    writes: &'a CallWrites<'w>,
}

impl Orderer<'_, '_> {
    fn snapshot_match_subject(&mut self, e: &mut IrExpr) -> Option<IrStmt> {
        let IrExprKind::Match { subject, arms } = &mut e.kind else { return None; };
        let root = plain_read_root(subject)?;
        if !crate::arg_temps::bindable_ty(&subject.ty) { return None; }
        // A guard that replaces the root is followed by the next arm's test
        // of the same subject; a body that replaces it is followed only by
        // its own reads of the pattern's binders, and a scalar binder is a
        // copy taken at the arm's entry — nothing of the old block is read
        // again, so the block is released at the assignment as before.
        let rebound = arms.iter().any(|arm|
            (binds_a_view(&arm.pattern) && self.writes.assigned_by(&arm.body).contains(&root.0))
                || arm.guard.as_ref().is_some_and(|g| self.writes.assigned_by(g).contains(&root.0)));
        if !rebound { return None; }
        // Pattern binders borrow this subject throughout the selected arm.
        // A guard or callee can replace its root; keep a normal Bind credit
        // until the whole match finishes, including failed guard retries.
        let (ty, span) = (subject.ty.clone(), subject.span);
        let var = self.vars.alloc(sym("__match_before_rebind"), ty.clone(), Mutability::Let, span);
        let value = std::mem::replace(subject.as_mut(), IrExpr {
            kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None,
        });
        Some(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span })
    }
}

impl IrMutVisitor for Orderer<'_, '_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        if let Some(bind) = self.snapshot_match_subject(e) {
            *self.changed = true;
            let (ty, span) = (e.ty.clone(), e.span);
            let node = std::mem::take(e);
            *e = IrExpr { kind: IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(node)) }, ty, span, def_id: None };
            return;
        }
        // #4976: a call acts after its operands, and the callee itself may
        // assign the module-level var an operand read. Its `mut` operands
        // name places and stay where they are.
        let (acts, mut_ops): (HashSet<u32>, HashSet<usize>) = match &e.kind {
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => {
                let head = usize::from(matches!(target, CallTarget::Computed { .. } | CallTarget::Method { .. }));
                let muts = self.writes.mut_positions_of(target).into_iter().map(|i| i + head).collect();
                (self.writes.written_by_call(target), muts)
            }
            _ => (HashSet::new(), HashSet::new()),
        };
        let Some(ops) = operands(e) else { return };
        if ops.is_empty() || (ops.len() < 2 && acts.is_empty()) {
            return;
        }
        // The variables each operand's SUCCESSORS assign.
        let mut later: Vec<HashSet<u32>> = vec![HashSet::new(); ops.len()];
        for i in (0..ops.len() - 1).rev() {
            let mut s = later[i + 1].clone();
            s.extend(self.writes.assigned_by(ops[i + 1]));
            later[i] = s;
        }
        let rebound: Vec<bool> = ops
            .iter()
            .zip(&later)
            .enumerate()
            .map(|(i, (a, l))| {
                plain_read_root(a).is_some_and(|v| l.contains(&v.0) || (!mut_ops.contains(&i) && acts.contains(&v.0)))
            })
            .collect();
        let Some(last) = rebound.iter().rposition(|r| *r) else { return };
        let mut binds = Vec::new();
        for (i, a) in ops.into_iter().enumerate().take(last + 1) {
            if !(rebound[i] || !stays_in_place(a)) {
                continue;
            }
            let (ty, span) = (a.ty.clone(), a.span);
            let id = self.vars.alloc(sym("__arg_before_rebind"), ty.clone(), Mutability::Let, span);
            let value = std::mem::replace(a, IrExpr { kind: IrExprKind::Var { id }, ty: ty.clone(), span, def_id: None });
            binds.push(IrStmt { kind: IrStmtKind::Bind { var: id, mutability: Mutability::Let, ty, value }, span });
        }
        *self.changed = true;
        let (ty, span) = (e.ty.clone(), e.span);
        let node = std::mem::take(e);
        *e = IrExpr { kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(node)) }, ty, span, def_id: None };
    }
}
