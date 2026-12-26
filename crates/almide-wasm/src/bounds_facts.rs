use almide_ir::{BinOp, IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId};
use almide_types::types::Ty;

use crate::emitter::Emitter;

fn scalar(t: &Ty) -> bool {
    matches!(t, Ty::Int | Ty::Float | Ty::Bool)
}

fn plain(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } => true,
        IrExprKind::IndexAccess { object, index } => matches!(object.kind, IrExprKind::Var { .. }) && plain(index),
        IrExprKind::UnOp { operand, .. } => scalar(&operand.ty) && plain(operand),
        IrExprKind::BinOp { op, left, right } => {
            !matches!(op, BinOp::And | BinOp::Or) && scalar(&left.ty) && scalar(&right.ty) && plain(left) && plain(right)
        }
        _ => false,
    }
}

pub(crate) fn fact_preserving(st: &IrStmt) -> bool {
    match &st.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => plain(value),
        IrStmtKind::IndexAssign { index, value, .. } => plain(index) && plain(value),
        IrStmtKind::Comment { .. } => true,
        _ => false,
    }
}

pub(crate) type FixedFact = (VarId, i64, Option<crate::witness::bounds::Site>);

fn fixed_slot(index: &IrExpr) -> Option<i64> {
    match index.kind {
        IrExprKind::LitInt { value } if value >= 0 => Some(value),
        _ => None,
    }
}

impl Emitter<'_> {
    pub(crate) fn fixed_known(&self, xs: VarId, index: &IrExpr) -> Option<Option<crate::witness::bounds::Site>> {
        let slot = fixed_slot(index)?;
        self.hoisted_counts.get(&xs)?;
        self.fixed_facts.iter().find(|&&(l, k, _)| l == xs && k == slot).map(|&(_, _, site)| site)
    }

    pub(crate) fn fixed_note(&mut self, xs: VarId, index: &IrExpr, site: Option<crate::witness::bounds::Site>) {
        if let Some(slot) = fixed_slot(index)
            && self.bounds_facts.is_some()
            && self.hoisted_counts.contains_key(&xs)
        {
            self.fixed_facts.push((xs, slot, site));
        }
    }

    pub(crate) fn lower_stmt_with_facts(&mut self, st: &IrStmt) -> Result<(), crate::EmitError> {
        if !fact_preserving(st) {
            let on = self.bounds_facts.take().is_some();
            if on {
                crate::witness::bounds::close();
            }
            self.lower_stmt(st)?;
            self.bounds_facts = on.then(Vec::new);
            if on {
                crate::witness::bounds::open();
            }
            return Ok(());
        }
        self.lower_stmt(st)?;
        if let IrStmtKind::Bind { var, .. } | IrStmtKind::Assign { var, .. } = &st.kind {
            crate::witness::bounds::kill(var.0);
            if let Some(facts) = self.bounds_facts.as_mut() {
                facts.retain(|&(xs, i, _)| xs != *var && i != *var);
            }
        }
        Ok(())
    }

    fn fact_key(&self, xs: VarId, index: &IrExpr) -> Option<(VarId, VarId, i64)> {
        self.bounds_facts.as_ref()?;
        self.hoisted_counts.get(&xs)?;
        let (v, c) = super::payload_ptr::affine_index(index)?;
        Some((xs, v, c))
    }

    pub(crate) fn bounds_known(&self, xs: VarId, index: &IrExpr) -> bool {
        self.fact_key(xs, index).is_some_and(|k| self.bounds_facts.as_ref().is_some_and(|f| f.contains(&k)))
    }

    pub(crate) fn bounds_site(&self, xs: Option<VarId>, index: &IrExpr) -> Option<crate::witness::bounds::Site> {
        let key = xs.and_then(|xs| self.fact_key(xs, index)).map(|(l, v, c)| (l.0, v.0, c));
        crate::witness::bounds::site(key)
    }

    pub(crate) fn bounds_note(&mut self, xs: VarId, index: &IrExpr, checked: bool) {
        if checked {
            self.bounds_record(xs, index);
        }
    }

    fn bounds_record(&mut self, xs: VarId, index: &IrExpr) {
        if let Some(k) = self.fact_key(xs, index)
            && let Some(f) = self.bounds_facts.as_mut()
            && !f.contains(&k)
        {
            f.push(k);
        }
    }
}
