use std::collections::HashSet;

use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction};
use almide_types::types::Ty;

use super::{admissible_size, is_byte_view, is_byte_view_var, is_scalar};
use crate::record_locals::Records;

const MAX_SIZE: usize = 48;

pub(super) fn is_record(ty: &Ty) -> bool {
    matches!(ty, Ty::Named(..))
}

fn scalar_size(e: &IrExpr, fns: &HashSet<String>) -> Option<usize> {
    if !is_scalar(&e.ty) {
        return None;
    }
    match &e.kind {
        IrExprKind::Member { object, .. } => matches!(object.kind, IrExprKind::Var { .. }).then_some(1),
        IrExprKind::BinOp { op, left, right } if !almide_ir::speculation::binop_may_trap(*op, right) => {
            Some(1 + scalar_size(left, fns)? + scalar_size(right, fns)?)
        }
        IrExprKind::UnOp { operand, .. } => Some(1 + scalar_size(operand, fns)?),
        IrExprKind::If { cond, then, else_ } => {
            Some(1 + scalar_size(cond, fns)? + scalar_size(then, fns)? + scalar_size(else_, fns)?)
        }
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if fns.contains(name.as_str()) => {
            let size = |a: &IrExpr| if is_byte_view_var(a) { Some(1) } else { scalar_size(a, fns) };
            args.iter().map(size).sum::<Option<usize>>().map(|n| n + 1)
        }
        _ => admissible_size(e, fns),
    }
}

pub(super) fn is_record_helper(f: &IrFunction, fns: &HashSet<String>, records: &Records) -> bool {
    let fits = |ty: &Ty| is_scalar(ty) || records.all_scalar(ty);
    if !fits(&f.ret_ty) || f.params.iter().any(|p| p.is_mut || !(fits(&p.ty) || is_byte_view(&p.ty))) {
        return false;
    }
    if !is_record(&f.ret_ty) && !f.params.iter().any(|p| is_record(&p.ty)) {
        return false;
    }
    let tail = match &f.body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.is_empty() => tail,
        _ => &f.body,
    };
    let size = match &tail.kind {
        IrExprKind::Record { fields, .. } if tail.ty == f.ret_ty && records.spells_every_field(&tail.ty, fields) => {
            fields.iter().map(|(_, v)| scalar_size(v, fns)).sum::<Option<usize>>()
        }
        _ => scalar_size(tail, fns),
    };
    size.is_some_and(|n| n <= MAX_SIZE)
}
