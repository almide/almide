use std::collections::HashSet;
use almide_ir::*;
use almide_ir::visit::IrVisitor;
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_lang::types::Ty;
use super::pass_clone_projection::{mentions, reads_binding};

pub(super) fn rewrite(func: &mut IrFunction, vt: &VarTable, top_lets: &HashSet<VarId>, by_ref: &HashSet<VarId>) -> HashSet<VarId> {
    let lets = plain_lets(&func.body).into_iter().filter(|v| !top_lets.contains(v) && !by_ref.contains(v)).collect();
    let sel = Selections { vt, lets, arms: arm_vars(&func.body), ref_lets: HashSet::new() };
    Args(&sel).visit_expr_mut(&mut func.body);
    let mut decide = Decide { sel };
    decide.visit_expr(&func.body);
    let mut sel = decide.sel;
    sel.visit_expr_mut(&mut func.body);
    sel.ref_lets
}

fn arm_vars(body: &IrExpr) -> HashSet<VarId> {
    struct Arms(HashSet<VarId>);
    impl IrVisitor for Arms {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(e.kind, IrExprKind::If { .. }) && heap_value(&e.ty) {
                self.0.extend(selected(e).into_iter().flatten());
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut arms = Arms(HashSet::new());
    arms.visit_expr(body);
    arms.0
}

struct Selections<'a> {
    vt: &'a VarTable,
    lets: HashSet<VarId>,
    arms: HashSet<VarId>,
    ref_lets: HashSet<VarId>,
}

fn plain_lets(body: &IrExpr) -> HashSet<VarId> {
    struct Lets(HashSet<VarId>);
    impl IrVisitor for Lets {
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Bind { var, mutability: Mutability::Let, .. } = &s.kind {
                self.0.insert(*var);
            }
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    let mut lets = Lets(HashSet::new());
    lets.visit_expr(body);
    lets.0
}

fn selected(e: &IrExpr) -> Option<Vec<VarId>> {
    match &e.kind {
        IrExprKind::Var { id } => Some(vec![*id]),
        IrExprKind::If { then, else_, .. } => {
            let mut vars = selected(then)?;
            vars.extend(selected(else_)?);
            Some(vars)
        }
        _ => None,
    }
}

fn borrow_arms(e: IrExpr, as_str: bool) -> IrExpr {
    let IrExpr { kind, ty, span, def_id } = e;
    let kind = match kind {
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond,
            then: Box::new(borrow_arms(*then, as_str)),
            else_: Box::new(borrow_arms(*else_, as_str)),
        },
        var => IrExprKind::Borrow { expr: Box::new(IrExpr { kind: var, ty: ty.clone(), span, def_id }), as_str, mutable: false },
    };
    IrExpr { kind, ty, span, def_id: None }
}

fn heap_value(ty: &Ty) -> bool {
    super::pass_clone::needs_clone(ty)
}

fn rest_after(stmts: &[IrStmt], i: usize, tail: Option<&IrExpr>) -> IrExpr {
    IrExpr {
        kind: IrExprKind::Block { stmts: stmts[i + 1..].to_vec(), expr: tail.map(|t| Box::new(t.clone())) },
        ty: Ty::Unit,
        span: None,
        def_id: None,
    }
}

impl Selections<'_> {
    fn locals(&self, e: &IrExpr) -> Option<Vec<VarId>> {
        if !matches!(e.kind, IrExprKind::If { .. }) || !heap_value(&e.ty) {
            return None;
        }
        let vars = selected(e)?;
        vars.iter()
            .all(|v| self.lets.contains(v) && self.vt.get(*v).mutability == Mutability::Let)
            .then_some(vars)
    }

    fn binds_by_ref(&self, stmts: &[IrStmt], i: usize, tail: Option<&IrExpr>) -> Option<VarId> {
        let IrStmtKind::Bind { var, mutability: Mutability::Let, value, .. } = &stmts[i].kind else { return None };
        let vars = self.locals(value)?;
        if vars.contains(var) || self.arms.contains(var) {
            return None;
        }
        let rest = rest_after(stmts, i, tail);
        (mentions(&rest, *var) && reads_binding(&rest, *var) && vars.iter().all(|&v| super::pass_clone_head::stays_put(&rest, v)))
            .then_some(*var)
    }

    fn borrow_args(&self, e: &mut IrExpr) {
        let (IrExprKind::Call { args, .. } | IrExprKind::RuntimeCall { args, .. }) = &mut e.kind else { return };
        for i in 0..args.len() {
            let IrExprKind::Borrow { expr: sel, as_str, mutable: false } = &args[i].kind else { continue };
            let Some(vars) = self.locals(sel) else { continue };
            if args.iter().enumerate().any(|(j, a)| j != i && vars.iter().any(|&v| mentions(a, v))) {
                continue;
            }
            let as_str = *as_str;
            let IrExprKind::Borrow { expr: sel, .. } = std::mem::replace(&mut args[i].kind, IrExprKind::Unit) else { unreachable!() };
            let ty = args[i].ty.clone();
            args[i] = IrExpr { ty, ..borrow_arms(*sel, as_str) };
        }
    }

    fn bind_ref(&self, stmts: &mut [IrStmt]) {
        for stmt in stmts.iter_mut() {
            let IrStmtKind::Bind { var, value, .. } = &mut stmt.kind else { continue };
            if !self.ref_lets.contains(var) {
                continue;
            }
            let sel = std::mem::replace(value, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None });
            *value = borrow_arms(sel, false);
        }
    }
}

struct Args<'s, 'a>(&'s Selections<'a>);

impl IrMutVisitor for Args<'_, '_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        self.0.borrow_args(e);
        walk_expr_mut(self, e);
    }
}

struct Decide<'a> {
    sel: Selections<'a>,
}

impl Decide<'_> {
    fn block(&mut self, stmts: &[IrStmt], tail: Option<&IrExpr>) {
        for i in 0..stmts.len() {
            if let Some(h) = self.sel.binds_by_ref(stmts, i, tail) {
                self.sel.ref_lets.insert(h);
            }
        }
    }
}

impl IrVisitor for Decide<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Block { stmts, expr } => self.block(stmts, expr.as_deref()),
            IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => self.block(body, None),
            _ => {}
        }
        almide_ir::visit::walk_expr(self, e);
    }
}

impl IrMutVisitor for Selections<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        match &mut e.kind {
            IrExprKind::Block { stmts, .. } => self.bind_ref(stmts),
            IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => self.bind_ref(body),
            _ => {}
        }
    }
}
