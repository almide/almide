use std::collections::BTreeSet;

use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};

#[derive(Default)]
pub(crate) struct Scan {
    indexed: BTreeSet<VarId>,
    disqualified: BTreeSet<VarId>,
    any_lambda: bool,
}

impl Scan {
    pub(crate) fn invariant(self) -> Vec<VarId> {
        if self.any_lambda {
            return Vec::new();
        }
        self.indexed.difference(&self.disqualified).copied().collect()
    }
}

impl IrVisitor for Scan {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::IndexAccess { object, .. } => {
                if let IrExprKind::Var { id } = &object.kind {
                    self.indexed.insert(*id);
                }
            }
            IrExprKind::Lambda { .. } => self.any_lambda = true,
            IrExprKind::Call { args, .. } => {
                for a in args {
                    if let IrExprKind::Var { id } = &a.kind {
                        self.disqualified.insert(*id);
                    }
                }
            }
            _ => {}
        }
        walk_expr(self, expr);
    }

    fn visit_stmt(&mut self, stmt: &IrStmt) {
        match &stmt.kind {
            IrStmtKind::Assign { var, .. } | IrStmtKind::Bind { var, .. } => {
                self.disqualified.insert(*var);
            }
            IrStmtKind::IndexAssign { target, .. } => {
                self.indexed.insert(*target);
            }
            _ => {}
        }
        walk_stmt(self, stmt);
    }

    fn visit_pattern(&mut self, pat: &almide_ir::IrPattern) {
        match pat {
            almide_ir::IrPattern::Bind { var, .. } | almide_ir::IrPattern::As { var, .. } => {
                self.disqualified.insert(*var);
            }
            _ => {}
        }
        almide_ir::visit::walk_pattern(self, pat);
    }
}

pub(crate) fn invariant_counts(cond: Option<&IrExpr>, body: &[IrStmt]) -> Vec<VarId> {
    let mut scan = Scan::default();
    if let Some(c) = cond {
        scan.visit_expr(c);
    }
    for st in body {
        scan.visit_stmt(st);
    }
    scan.invariant()
}

impl crate::emitter::Emitter<'_> {
    pub(crate) fn hoist_invariant_counts(
        &mut self,
        cond: Option<&IrExpr>,
        body: &[IrStmt],
    ) -> Result<Vec<VarId>, crate::EmitError> {
        let mut added = Vec::new();
        for v in invariant_counts(cond, body) {
            if self.hoisted_counts.contains_key(&v) {
                continue;
            }
            let (slot, stride) = match self.locals.get(&v) {
                Some(&(slot, crate::SliceTy::List(h))) => (slot, Some(self.types.el(h).slot_size() as i32)),
                Some(&(slot, ty)) if ty == crate::bytes::BYTES => (slot, None),
                _ => continue,
            };
            if self.cells.contains(&v) {
                continue;
            }
            let count = self.hold_i64()?;
            let mut i = self.f.instructions();
            i.local_get(slot).i32_load(crate::len_memarg());
            if let Some(stride) = stride {
                i.i32_const(stride).i32_div_u();
            }
            i.i64_extend_i32_u().local_set(count);
            self.hoisted_counts.insert(v, count);
            added.push(v);
        }
        Ok(added)
    }

    pub(crate) fn drop_hoisted_counts(&mut self, added: Vec<VarId>) {
        for v in added.into_iter().rev() {
            self.hoisted_counts.remove(&v);
            self.release_i64();
        }
    }

    pub(crate) fn hoisted_count_of(&self, v: VarId) -> Option<u32> {
        self.hoisted_counts.get(&v).copied()
    }
}
