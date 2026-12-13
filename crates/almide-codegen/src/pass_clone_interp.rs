use std::collections::HashSet;
use almide_ir::*;
use super::pass_clone::{CloneCtx, insert_clones_live};
use super::use_kind::{ExplicitBorrows, Site, UseSites};

fn place_root(expr: &IrExpr) -> Option<VarId> {
    match &expr.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. }
        | IrExprKind::TupleIndex { object, .. }
        | IrExprKind::Borrow { expr: object, .. }
        | IrExprKind::Deref { expr: object } => place_root(object),
        _ => None,
    }
}

pub(crate) fn moves_var(expr: &IrExpr, var: VarId) -> bool {
    UseSites::of_expr(expr, Site::Operand, &ExplicitBorrows).of(var).any(|u| {
        u.is_node() && !matches!(
            u.site,
            Site::Member | Site::TupleIndex | Site::Index | Site::MapKeyed | Site::Borrow { .. } | Site::Deref
        )
    })
}

fn part_expr(part: &IrStringPart) -> Option<&IrExpr> {
    match part {
        IrStringPart::Expr { expr } => Some(expr),
        IrStringPart::Lit { .. } => None,
    }
}

pub(crate) fn insert_clones_string_interp(parts: Vec<IrStringPart>, ctx: &mut CloneCtx) -> IrExprKind {
    let roots: HashSet<VarId> = parts.iter().filter_map(part_expr).filter_map(place_root)
        .filter(|v| ctx.eligible.contains(v))
        .collect();
    let conflicted: HashSet<VarId> = roots.into_iter()
        .filter(|v| parts.iter().filter_map(part_expr).any(|e| place_root(e) != Some(*v) && moves_var(e, *v)))
        .collect();
    let merged: HashSet<VarId> = ctx.always.union(&conflicted).copied().collect();
    let parts = parts.into_iter().map(|p| match p {
        IrStringPart::Expr { expr } if matches!(&expr.kind, IrExprKind::Var { id } if ctx.eligible.contains(id)) => {
            if let IrExprKind::Var { id } = &expr.kind
                && let Some(r) = ctx.remaining.get_mut(id)
            {
                *r = r.saturating_sub(1);
            }
            IrStringPart::Expr { expr }
        }
        IrStringPart::Expr { expr } => {
            let expr = if conflicted.is_empty() || place_root(&expr).is_some() {
                insert_clones_live(expr, ctx)
            } else {
                let mut guard = CloneCtx {
                    ref_lets: ctx.ref_lets, bumped: ctx.bumped,
                    always: &merged,
                    eligible: ctx.eligible,
                    remaining: ctx.remaining,
                    in_loop: ctx.in_loop,
                    memo: ctx.memo,
                    fresh: ctx.fresh,
                    owned: ctx.owned,
                    loops: ctx.loops, captured: ctx.captured,
                };
                insert_clones_live(expr, &mut guard)
            };
            IrStringPart::Expr { expr }
        }
        lit => lit,
    }).collect();
    IrExprKind::StringInterp { parts }
}
