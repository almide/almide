use almide_ir::{IrExpr, IrExprKind, VarId};

use crate::emitter::Emitter;

impl Emitter<'_> {
    pub(super) fn assign_rhs_spends_var(&self, value: &IrExpr, var: VarId) -> bool {
        use almide_ir::CallTarget;
        let call = match &value.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => expr.as_ref(),
            _ => value,
        };
        let mentions = || crate::rc_ownership::rc_mentions_var(call, var);
        match &call.kind {
            IrExprKind::Call { target: CallTarget::Module { .. }, .. } => false,
            IrExprKind::Call { target: CallTarget::Named { .. }, .. } => self.named_call_spends_var(call, var).unwrap_or_else(mentions),
            IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } => {
                crate::rc_ownership::rc_mentions_var(callee, var)
                    || args.iter().any(|a| match &a.kind {
                        IrExprKind::Var { id } if *id == var => false,
                        _ => self.arg_spends_var(a, var),
                    })
            }
            IrExprKind::Call { .. } | IrExprKind::RuntimeCall { .. } => mentions(),
            _ => false,
        }
    }

    fn named_call_spends_var(&self, call: &IrExpr, var: VarId) -> Option<bool> {
        let IrExprKind::Call { target: almide_ir::CallTarget::Named { name }, args, .. } = &call.kind else {
            return None;
        };
        let name = name.as_str();
        if self.is_variant_ctor(name, call) {
            return Some(args.iter().any(|a| match &a.kind {
                IrExprKind::Var { id } if *id == var => false,
                _ => self.arg_spends_var(a, var),
            }));
        }
        let i = self.resolve_named_fn(name)?;
        let param_mut = &self.table.infos[i].param_mut;
        Some(args.iter().enumerate().any(|(k, a)| match &a.kind {
            IrExprKind::Var { id } if *id == var => param_mut.get(k).copied().unwrap_or(true),
            _ => self.arg_spends_var(a, var),
        }))
    }

    fn arg_spends_var(&self, a: &IrExpr, var: VarId) -> bool {
        if let Some(spends) = self.named_call_spends_var(a, var) {
            return spends;
        }
        if let IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList | almide_ir::BinOp::ConcatStr, left, right } = &a.kind {
            return [left, right].into_iter().any(|o| match &o.kind {
                IrExprKind::Var { id } if *id == var => false,
                _ => self.arg_spends_var(o, var),
            });
        }
        if let IrExprKind::Block { stmts, expr } = &a.kind {
            if write_back_settles_var(stmts, expr.as_deref(), var) {
                return false;
            }
            if let Some(spends) = self.let_block_spends_var(stmts, expr.as_deref(), var) {
                return spends;
            }
        }
        mentions_var_beyond_scalar_reads(a, var)
    }

    fn let_block_spends_var(&self, stmts: &[almide_ir::IrStmt], tail: Option<&IrExpr>, var: VarId) -> Option<bool> {
        let judge = |e: &IrExpr| match &e.kind {
            IrExprKind::Var { id } if *id == var => true,
            _ => self.arg_spends_var(e, var),
        };
        let mut spends = false;
        for s in stmts {
            let almide_ir::IrStmtKind::Bind { value, .. } = &s.kind else { return None };
            spends = spends || judge(value);
        }
        Some(spends || tail.is_some_and(judge))
    }
}

fn write_back_settles_var(stmts: &[almide_ir::IrStmt], tail: Option<&IrExpr>, var: VarId) -> bool {
    matches!(stmts.last().map(|s| &s.kind), Some(almide_ir::IrStmtKind::Assign { var: v, .. }) if *v == var)
        && !tail.is_some_and(|t| mentions_var_beyond_scalar_reads(t, var))
}

fn mentions_var_beyond_scalar_reads(e: &IrExpr, var: VarId) -> bool {
    let mut f = Finder { var, found: false };
    almide_ir::visit::IrVisitor::visit_expr(&mut f, e);
    f.found
}

fn projection_root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => projection_root(object),
        _ => None,
    }
}

struct Finder {
    var: VarId,
    found: bool,
}

impl almide_ir::visit::IrVisitor for Finder {
    fn visit_expr(&mut self, e: &IrExpr) {
        if self.found {
            return;
        }
        match &e.kind {
            IrExprKind::Var { id } if *id == self.var => self.found = true,
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                if matches!(e.ty, almide_types::types::Ty::Int | almide_types::types::Ty::Float | almide_types::types::Ty::Bool)
                    && projection_root(e) == Some(self.var) => {}
            _ => almide_ir::visit::walk_expr(self, e),
        }
    }
}
