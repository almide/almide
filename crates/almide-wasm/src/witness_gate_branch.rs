use almide_ir::{IrExpr, IrExprKind};

use super::{match_head_subset, stmts_subset, value_subset, Why};

pub(super) fn branch_value_subset(e: &IrExpr) -> Option<Why> {
    match &e.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            stmts_subset(stmts).map(Why::Deep).or_else(|| value_subset(tail))
        }
        IrExprKind::Block { stmts, expr: None } => stmts_subset(stmts).map(Why::Deep),
        IrExprKind::If { cond, then, else_ } => value_subset(cond)
            .map(|w| w.inside("if-cond"))
            .or_else(|| value_subset(then))
            .or_else(|| value_subset(else_)),
        IrExprKind::Match { subject, arms } => match_head_subset(subject, arms)
            .map(Why::Deep)
            .or_else(|| arms.iter().find_map(|a| value_subset(&a.body))),
        _ => None,
    }
}
