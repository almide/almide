use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind};
use almide_types::types::Ty;

use crate::emitter::BORROW_POOL;

pub(crate) fn borrow_pool_of<'a>(bodies: impl Iterator<Item = &'a IrExpr>) -> u32 {
    bodies.map(held_at_once).fold(BORROW_POOL, u32::max)
}

struct Children(u32);

impl IrVisitor for Children {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.0 = self.0.max(held_at_once(e));
    }
}

fn held_at_once(e: &IrExpr) -> u32 {
    match &e.kind {
        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
            let callee = match target {
                CallTarget::Method { object, .. } => Some(&**object),
                CallTarget::Computed { callee } => Some(&**callee),
                _ => None,
            };
            in_order(callee.into_iter().chain(args))
        }
        IrExprKind::RuntimeCall { args, .. } => in_order(args.iter()),
        IrExprKind::BinOp { left, right, .. } => in_order([&**left, &**right].into_iter()),
        _ => {
            let mut children = Children(0);
            walk_expr(&mut children, e);
            children.0
        }
    }
}

fn in_order<'a>(args: impl Iterator<Item = &'a IrExpr>) -> u32 {
    let (mut held, mut most) = (0, 0);
    for a in args {
        most = most.max(held + held_at_once(a));
        held += u32::from(is_heap_temporary(a));
        most = most.max(held);
    }
    most
}

fn is_heap_temporary(a: &IrExpr) -> bool {
    !matches!(a.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. })
        && !matches!(a.ty, Ty::Int | Ty::Bool | Ty::Float | Ty::Unit)
}
