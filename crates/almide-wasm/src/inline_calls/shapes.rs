//! Body-shape predicates of the call inliner, split from inline_calls.rs for
//! the file budget: what a callee's body is built of (a forwarder, a tree of
//! calls, a portable body) and which param it reads first.

use almide_ir::{CallTarget, IrExpr, IrExprKind, VarId};

use super::{is_byte_view_var, visit};

/// The variable a body reads before it does anything else: the leftmost
/// operand of its outermost calls and operators, when that is a variable.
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

/// A body built only of calls over its params and literals
/// (`int.__to_uint8(int.band(a, b))` once the conversions are inlined):
/// its copy makes exactly the calls the callee would make, with no
/// operator, branch or `let` of its own.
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

/// A module call with scalar arguments that reads no byte view: admitted only
/// in a FORWARDER (see `is_forwarder`) or a call tree (`is_call_tree`).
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

/// A body that is ONE module call whose arguments are the params or literals
/// (`float.from[S]`'s specialization is `int.__to_float(x)`): inlining it
/// trades a call for a call, so the module never grows for it, and the call
/// it forwards to may be an inline arm.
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

/// A transparent forwarding body: f(a, b) = module.g(a, b), with no
/// omitted, duplicated or reordered parameter and no other computation.
/// Unlike general inlining this admits collection arguments: evaluating
/// g's arguments still evaluates exactly the original argument expressions,
/// once and in order. Exposing the original collection expression lets its
/// consumer fuse a chain (e.g. Numeric's sum wrappers), without a name list.
pub(super) fn is_ordered_forwarder(body: &IrExpr, params: impl ExactSizeIterator<Item = VarId>) -> bool {
    let (IrExprKind::Call { target: CallTarget::Module { .. }, args, .. }
    | IrExprKind::TailCall { target: CallTarget::Module { .. }, args }) = &body.kind else {
        return false;
    };
    args.len() == params.len() && args.iter().zip(params).all(|(a, p)| {
        matches!(&a.kind, IrExprKind::Var { id } if *id == p)
    })
}

/// Whether a body names nothing of its own space — every variable is one of
/// its `params` (a module's top-level `let` is a var of that space too) — and
/// does not call `key` (its own `module.fn` spelling) again.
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
