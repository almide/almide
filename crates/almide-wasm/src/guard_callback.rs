//! A `guard` in a callback leaves the CALLBACK, not the fn around it.
//!
//! The HOF arms inline a literal lambda's body in the enclosing frame
//! (`hof_lambda`), where a `Guard` statement lowers to that frame's `return`:
//! `list.map(xs, (x) => { guard x > 1 else 0; x })` ended the enclosing fn with
//! `0` — a wrong answer with exit 0 where the types agreed, a wall where they
//! did not. So no callback reaches an arm with a guard that leaves it:
//!
//! 1. A guard on the body's value spine is the `if` it stands for, which an
//!    inlined body runs as is:
//!
//!      { a; guard c else E; b }   =>   { a; if c then { b } else E }
//!
//! 2. A guard anywhere else (under a loop, in a statement's branch, in an
//!    operand), or one whose else is not a plain value of the body's type,
//!    keeps its frame. The lambda is bound and the arm inlines a call of it
//!    (`eta.rs`):
//!
//!      list.map(xs, L)   =>   { let f = L; list.map(xs, (a) => f(a)) }
//!
//! A guard whose else is a `break` / `continue` leaves a loop, not the lambda.

use almide_base::intern::sym;
use almide_ir::meter_plan::INLINED_CALLBACK_MODULES as HOF_MODULES;
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_types::types::Ty;

/// The rewritten program, or `None` when no callback holds such a guard.
pub(crate) fn keep_guards_in_their_lambda(ir: &IrProgram) -> Option<IrProgram> {
    let mut out = ir.clone();
    let mut changed = false;
    {
        let mut v = Callbacks { vars: &mut out.var_table, changed: &mut changed };
        out.functions.iter_mut().for_each(|f| v.visit_expr_mut(&mut f.body));
        out.top_lets.iter_mut().for_each(|tl| v.visit_expr_mut(&mut tl.value));
    }
    for m in out.modules.iter_mut() {
        let mut v = Callbacks { vars: &mut m.var_table, changed: &mut changed };
        m.functions.iter_mut().for_each(|f| v.visit_expr_mut(&mut f.body));
        m.top_lets.iter_mut().for_each(|tl| v.visit_expr_mut(&mut tl.value));
    }
    changed.then_some(out)
}

struct Callbacks<'a> {
    vars: &'a mut VarTable,
    changed: &'a mut bool,
}

impl IrMutVisitor for Callbacks<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &mut e.kind else { return };
        if !HOF_MODULES.contains(&module.as_str()) || takes_a_closure(module.as_str(), func.as_str()) {
            return;
        }
        let mut binds = Vec::new();
        for a in args.iter_mut() {
            let IrExprKind::Lambda { body, .. } = &mut a.kind else { continue };
            if !leaves_lambda(body) {
                continue;
            }
            *self.changed = true;
            guards_to_ifs(body);
            if leaves_lambda(body) {
                let (ty, span) = (a.ty.clone(), a.span);
                let var = self.vars.alloc(sym("__guard_cb"), ty.clone(), Mutability::Let, span);
                let value = std::mem::take(a);
                *a = IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None };
                binds.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span });
            }
        }
        if !binds.is_empty() {
            let call = std::mem::take(e);
            *e = IrExpr { ty: call.ty.clone(), span: call.span, def_id: None, kind: IrExprKind::Block { stmts: binds, expr: Some(Box::new(call)) } };
        }
    }
}

/// The fallible twin of a HOF is an ordinary self-hosted fn (stdlib/list.almd's
/// `__fallible_fold`): its callback is a closure with a frame, where a guard
/// already returns right. Only `fs`'s twins are arms.
fn takes_a_closure(module: &str, func: &str) -> bool {
    module != "fs" && almide_ir::mono_base_or_self(func).starts_with("__fallible_")
}

/// Does `e` end in a `break` / `continue`?
fn ends_in_loop_ctl(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Break | IrExprKind::Continue => true,
        IrExprKind::Block { expr: Some(tail), .. } => ends_in_loop_ctl(tail),
        IrExprKind::Block { stmts, expr: None } => {
            matches!(stmts.last().map(|s| &s.kind), Some(IrStmtKind::Expr { expr }) if ends_in_loop_ctl(expr))
        }
        _ => false,
    }
}

/// Does a guard of this lambda's own body (not of a lambda inside it) leave it?
fn leaves_lambda(body: &IrExpr) -> bool {
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if !self.0 && !matches!(e.kind, IrExprKind::Lambda { .. }) {
                walk_expr(self, e);
            }
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if matches!(&s.kind, IrStmtKind::Guard { else_, .. } if !ends_in_loop_ctl(else_)) {
                self.0 = true;
            }
            if !self.0 {
                walk_stmt(self, s);
            }
        }
    }
    let mut s = Scan(false);
    s.visit_expr(body);
    s.0
}

/// Rewrite every guard on `e`'s value spine whose else is a plain value of
/// `e`'s type.
fn guards_to_ifs(e: &mut IrExpr) {
    let (ty, span) = (e.ty.clone(), e.span);
    match &mut e.kind {
        IrExprKind::Block { stmts, expr } => {
            let plain = |else_: &IrExpr| (else_.ty == ty || else_.ty == Ty::Never) && !crate::fs_meta::expr_propagates(else_);
            let at = stmts.iter().position(|s| matches!(&s.kind, IrStmtKind::Guard { else_, .. } if plain(else_) && !ends_in_loop_ctl(else_)));
            if let Some(i) = at {
                let rest = stmts.split_off(i + 1);
                let Some(IrStmt { kind: IrStmtKind::Guard { cond, else_ }, .. }) = stmts.pop() else { unreachable!() };
                let mk = |kind| IrExpr { kind, ty: ty.clone(), span, def_id: None };
                let then = mk(IrExprKind::Block { stmts: rest, expr: expr.take() });
                *expr = Some(Box::new(mk(IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) })));
            }
            if let Some(tail) = expr {
                guards_to_ifs(tail);
            }
        }
        IrExprKind::If { then, else_, .. } => {
            guards_to_ifs(then);
            guards_to_ifs(else_);
        }
        IrExprKind::Match { arms, .. } => arms.iter_mut().for_each(|a| guards_to_ifs(&mut a.body)),
        _ => {}
    }
}
