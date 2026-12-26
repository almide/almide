use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use almide_types::types::constructor::TypeConstructorId;
use almide_types::types::Ty;

use crate::emitter::Emitter;

thread_local! {
    static LOOP_BINDS: std::cell::RefCell<Vec<Vec<VarId>>> = const { std::cell::RefCell::new(Vec::new()) };
    static IN_SCOPE: std::cell::RefCell<Vec<VarId>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct Binds {
    found: Vec<VarId>,
}

impl IrVisitor for Binds {
    fn visit_expr(&mut self, e: &IrExpr) {
        if !matches!(e.kind, IrExprKind::Lambda { .. }) {
            walk_expr(self, e);
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        if let IrStmtKind::Bind { var, .. } = &s.kind {
            self.found.push(*var);
        }
        walk_stmt(self, s);
    }
}

pub(crate) struct InLoop {
    scope: usize,
}

impl InLoop {
    pub(crate) fn enter(body: &[IrStmt]) -> InLoop {
        let mut v = Binds { found: Vec::new() };
        for s in body {
            v.visit_stmt(s);
        }
        LOOP_BINDS.with(|b| b.borrow_mut().push(v.found));
        InLoop { scope: IN_SCOPE.with(|s| s.borrow().len()) }
    }
}

impl Drop for InLoop {
    fn drop(&mut self) {
        LOOP_BINDS.with(|b| b.borrow_mut().pop());
        IN_SCOPE.with(|s| s.borrow_mut().truncate(self.scope));
    }
}

pub(crate) struct ListScope {
    base: usize,
    own: usize,
    before_tail: bool,
}

impl ListScope {
    pub(crate) fn open(before_tail: bool) -> ListScope {
        ListScope { base: IN_SCOPE.with(|s| s.borrow().len()), own: 0, before_tail }
    }

    pub(crate) fn bound(&mut self, s: &IrStmt) {
        if LOOP_BINDS.with(|b| b.borrow().is_empty()) {
            return;
        }
        IN_SCOPE.with(|sc| {
            let mut sc = sc.borrow_mut();
            sc.truncate(self.base + self.own);
            if let IrStmtKind::Bind { var, .. } = &s.kind {
                sc.push(*var);
                self.own += 1;
            }
        });
    }
}

impl Drop for ListScope {
    fn drop(&mut self) {
        if !self.before_tail {
            IN_SCOPE.with(|s| s.borrow_mut().truncate(self.base));
        }
    }
}

fn is_carrier(ty: &Ty) -> bool {
    let Ty::Applied(TypeConstructorId::Result, a) = ty else { return false };
    let [_, Ty::Tuple(err)] = a.as_slice() else { return false };
    matches!(err.split_first(), Some((Ty::String, bufs)) if !bufs.is_empty())
}

struct CarrierCall {
    found: bool,
}

impl IrVisitor for CarrierCall {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Lambda { .. } => {}
            IrExprKind::Call { .. } if is_carrier(&e.ty) => self.found = true,
            _ => walk_expr(self, e),
        }
    }
}

fn makes_carrier_call(s: &IrStmt) -> bool {
    let mut v = CarrierCall { found: false };
    walk_stmt(&mut v, s);
    v.found
}

impl Emitter<'_> {
    pub(crate) fn release_dead_binds_before_carrier(&mut self, s: &IrStmt) {
        let Some(binds) = LOOP_BINDS.with(|b| b.borrow().last().cloned()) else { return };
        if !makes_carrier_call(s) {
            return;
        }
        let in_scope: std::collections::HashSet<VarId> = IN_SCOPE.with(|sc| sc.borrow().iter().copied().collect());
        let mut seen = std::collections::HashSet::new();
        let owners: Vec<(u32, crate::SliceTy)> = binds
            .iter()
            .filter(|var| !in_scope.contains(var) && seen.insert(**var))
            .filter(|var| !self.cells.contains(var) && !self.deferred_ranges.contains_key(var))
            .filter_map(|var| self.locals.get(var).copied())
            .filter(|&(_, ty)| self.rc_droppable(ty))
            .collect();
        for (idx, ty) in owners {
            let dec = self.dec_fn_of(ty);
            self.f.instructions().local_get(idx).call(dec).i32_const(0).local_set(idx);
            if let Some(w) = self.witness.as_mut() {
                w.release_unbound(idx);
            }
        }
    }
}
