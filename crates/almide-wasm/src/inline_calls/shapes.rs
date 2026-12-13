use almide_ir::{CallTarget, IrExpr, IrExprKind, VarId};

use super::{is_byte_view_var, visit};

pub(super) fn first_read(body: &IrExpr) -> Option<VarId> {
    match &body.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Call { args, .. } | IrExprKind::TailCall { args, .. } => first_read(args.first()?),
        IrExprKind::BinOp { left, .. } => first_read(left),
        IrExprKind::UnOp { operand, .. } => first_read(operand),
        IrExprKind::If { cond, .. } => first_read(cond),
        _ => None,
    }
}

pub(super) fn is_call_tree(body: &IrExpr) -> bool {
    match &body.kind {
        IrExprKind::Call { target: CallTarget::Module { .. }, args, .. }
        | IrExprKind::TailCall { target: CallTarget::Module { .. }, args } => args.iter().all(|a| {
            matches!(
                a.kind,
                IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. }
            ) || is_call_tree(a)
        }),
        _ => false,
    }
}

pub(super) fn has_scalar_module_call(body: &IrExpr) -> bool {
    let mut found = false;
    visit(body, &mut |x| {
        if let IrExprKind::Call { target: CallTarget::Module { module, .. }, args, .. }
        | IrExprKind::TailCall { target: CallTarget::Module { module, .. }, args } = &x.kind
            && module.as_str() != "prim"
            && !args.iter().any(is_byte_view_var)
        {
            found = true;
        }
    });
    found
}

pub(super) fn is_forwarder(body: &IrExpr, params: &[VarId]) -> bool {
    let (IrExprKind::Call { target: CallTarget::Module { .. }, args, .. }
    | IrExprKind::TailCall { target: CallTarget::Module { .. }, args }) = &body.kind
    else {
        return false;
    };
    args.iter().all(|a| match &a.kind {
        IrExprKind::Var { id } => params.contains(id),
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } => true,
        _ => false,
    })
}

pub(super) fn is_ordered_forwarder(body: &IrExpr, params: impl ExactSizeIterator<Item = VarId>) -> bool {
    let (IrExprKind::Call { target: CallTarget::Module { .. }, args, .. }
    | IrExprKind::TailCall { target: CallTarget::Module { .. }, args }) = &body.kind else {
        return false;
    };
    args.len() == params.len() && args.iter().zip(params).all(|(a, p)| {
        matches!(&a.kind, IrExprKind::Var { id } if *id == p)
    })
}

pub(super) fn is_portable(body: &IrExpr, key: &str, params: &[VarId]) -> bool {
    let mut ok = true;
    visit(body, &mut |x| match &x.kind {
        IrExprKind::Var { id } if !params.contains(id) => ok = false,
        IrExprKind::Call { target: CallTarget::Named { .. }, .. }
        | IrExprKind::TailCall { target: CallTarget::Named { .. }, .. } => ok = false,
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        | IrExprKind::TailCall { target: CallTarget::Module { module, func, .. }, .. }
            if format!("{}.{}", module.as_str(), func.as_str()) == key =>
        {
            ok = false
        }
        IrExprKind::Block { stmts, .. } if !stmts.is_empty() => ok = false,
        _ => {}
    });
    ok
}
