use super::*;
use crate::pass_borrow_inference::scrutinee_binders_borrow_only;
use crate::use_kind::{ExplicitBorrows, Site, UseSites};
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};

pub(super) fn params_matched_by_reference(func: &IrFunction, ann: &CodegenAnnotations) -> HashSet<VarId> {
    if !func.params.iter().any(|p| p.borrow == ParamBorrow::RefMut) {
        return HashSet::new();
    }
    let uses = UseSites::of_expr(&func.body, Site::Result, &ExplicitBorrows);
    func.params.iter()
        .filter(|p| p.borrow == ParamBorrow::RefMut)
        .map(|p| p.var)
        .filter(|v| scrutinee_binders_borrow_only(&func.body, *v, &uses, &ann.always_clone_vars))
        .collect()
}

impl Lower<'_> {
    pub(super) fn lower_ref_mut_subject(&mut self, expr: &mut IrExpr) {
        let IrExprKind::Match { subject, arms } = &mut expr.kind else { return };
        let (id, as_str) = match &subject.kind {
            IrExprKind::Var { id } => (*id, false),
            IrExprKind::Borrow { expr: inner, as_str, mutable: false } => match var_id(inner) {
                Some(id) => (id, *as_str),
                None => return,
            },
            _ => return,
        };
        if !is_ref_mut_param(self.params, id) || is_copy_scalar(&subject.ty) {
            return;
        }
        let (ty, span) = (subject.ty.clone(), subject.span);
        let place = mk(IrExprKind::Var { id }, ty.clone(), span);
        if as_str {
            **subject = method_call(place, "as_str", ty);
            return;
        }
        if !self.matched_by_reference.contains(&id) || arms.iter().any(|arm| binds_and_writes(arm, id)) {
            **subject = owned_read(place);
            return;
        }
        let value = mk(IrExprKind::Deref { expr: Box::new(place) }, ty.clone(), span);
        **subject = mk(IrExprKind::Borrow { expr: Box::new(value), as_str: false, mutable: false }, ty, span);
        let mut bound = Vec::new();
        for arm in arms.iter() {
            pattern_binders(&arm.pattern, &mut bound);
        }
        self.ref_binders.extend(bound);
    }

    pub(super) fn own_destructured_ref_mut(&self, stmt: &mut IrStmt) {
        let IrStmtKind::BindDestructure { value, .. } = &mut stmt.kind else { return };
        let id = match &value.kind {
            IrExprKind::Var { id } => *id,
            IrExprKind::Borrow { expr: inner, mutable: false, .. } => match var_id(inner) {
                Some(id) => id,
                None => return,
            },
            _ => return,
        };
        if is_ref_mut_param(self.params, id) {
            let (ty, span) = (value.ty.clone(), value.span);
            *value = owned_read(mk(IrExprKind::Var { id }, ty, span));
        }
    }
}

fn binds_and_writes(arm: &IrMatchArm, id: VarId) -> bool {
    let mut bound = Vec::new();
    pattern_binders(&arm.pattern, &mut bound);
    if bound.is_empty() {
        return false;
    }
    let mut scan = Writes { id, found: false };
    if let Some(guard) = &arm.guard {
        scan.visit_expr(guard);
    }
    scan.visit_expr(&arm.body);
    scan.found
}

struct Writes {
    id: VarId,
    found: bool,
}

impl IrVisitor for Writes {
    fn visit_expr(&mut self, e: &IrExpr) {
        if let IrExprKind::Borrow { expr, mutable: true, .. } = &e.kind {
            self.found |= almide_ir::free_vars::free_vars(expr, &HashSet::new()).contains(&self.id);
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.found |= match &s.kind {
            IrStmtKind::Assign { var: t, .. } | IrStmtKind::IndexAssign { target: t, .. }
            | IrStmtKind::MapInsert { target: t, .. } | IrStmtKind::FieldAssign { target: t, .. }
            | IrStmtKind::ListSwap { target: t, .. } | IrStmtKind::ListReverse { target: t, .. }
            | IrStmtKind::ListRotateLeft { target: t, .. } | IrStmtKind::ListCopySlice { dst: t, .. } => *t == self.id,
            _ => false,
        };
        walk_stmt(self, s);
    }
}
