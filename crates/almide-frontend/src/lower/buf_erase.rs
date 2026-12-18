//! `Buf` leaves the IR here (#5509).
//!
//! The checker keeps `Buf` apart from `Bytes`: it is the only byte type that
//! can be written, and it has exactly one owner. Past the checker the two
//! share one representation, so lowering turns every `Buf` into `Bytes` and
//! no later pass or backend sees `Buf`. What the type said is kept as a mark
//! on the variables that held a `Buf` ([`VarInfo::unique`]): a write through
//! one of them may skip the shared-block test, because the checker has proved
//! nothing else holds that block.

use almide_ir::visit_mut::{walk_expr_mut, walk_pattern_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::*;
use crate::types::Ty;

/// Whether `ty` is or holds a `Buf` or a `Span`. A type shares its parts
/// (`let t2 = (t1, t1)` names t1's type twice), so each part is looked at
/// once: a type built by doubling costs its distinct parts, not its expansion.
pub(crate) fn has_buf(ty: &Ty) -> bool {
    fn walk<'t>(ty: &'t Ty, seen: &mut std::collections::HashSet<*const Ty>) -> bool {
        matches!(ty, Ty::Buf | Ty::Span)
            || ty.children().into_iter().any(|c| seen.insert(c as *const Ty) && walk(c, seen))
    }
    walk(ty, &mut std::collections::HashSet::new())
}

fn erase(ty: &mut Ty) {
    fn go(ty: &Ty) -> Ty {
        match ty {
            Ty::Buf | Ty::Span => Ty::Bytes,
            other => other.map_children(&go),
        }
    }
    if has_buf(ty) {
        *ty = go(ty);
    }
}

struct Eraser;

impl IrMutVisitor for Eraser {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        erase(&mut expr.ty);
        match &mut expr.kind {
            IrExprKind::Call { type_args, .. } => type_args.iter_mut().for_each(erase),
            IrExprKind::Lambda { params, .. } => params.iter_mut().for_each(|(_, t)| erase(t)),
            IrExprKind::RcWrap { cast_ty: Some(t), .. } => erase(t),
            IrExprKind::ClosureCreate { captures, .. } => captures.iter_mut().for_each(|(_, t)| erase(t)),
            _ => {}
        }
        walk_expr_mut(self, expr);
    }

    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        if let IrStmtKind::Bind { ty, .. } = &mut stmt.kind {
            erase(ty);
        }
        walk_stmt_mut(self, stmt);
    }

    fn visit_pattern_mut(&mut self, pat: &mut IrPattern) {
        if let IrPattern::Bind { ty, .. } | IrPattern::As { ty, .. } = pat {
            erase(ty);
        }
        walk_pattern_mut(self, pat);
    }
}

fn erase_fns(functions: &mut [IrFunction]) {
    for f in functions {
        erase(&mut f.ret_ty);
        for p in &mut f.params {
            erase(&mut p.ty);
            if let Some(d) = &mut p.default {
                Eraser.visit_expr_mut(d);
            }
        }
        Eraser.visit_expr_mut(&mut f.body);
    }
}

fn erase_top_lets(top_lets: &mut [IrTopLet]) {
    for tl in top_lets {
        erase(&mut tl.ty);
        Eraser.visit_expr_mut(&mut tl.value);
    }
}

/// Mark the variables a `Buf` was bound to, then erase the type everywhere
/// in the table.
fn erase_vars(var_table: &mut VarTable) {
    for v in &mut var_table.entries {
        if matches!(v.ty, Ty::Buf) {
            v.unique = true;
        }
        erase(&mut v.ty);
    }
}

pub(super) fn erase_program(program: &mut IrProgram) {
    erase_vars(&mut program.var_table);
    erase_fns(&mut program.functions);
    erase_top_lets(&mut program.top_lets);
    for m in &mut program.modules {
        erase_module(m);
    }
}

pub(super) fn erase_module(module: &mut IrModule) {
    erase_vars(&mut module.var_table);
    erase_fns(&mut module.functions);
    erase_top_lets(&mut module.top_lets);
}
