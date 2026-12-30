use almide_base::intern::sym;
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::*;
use almide_types::types::constructor::TypeConstructorId as TC;
use almide_types::types::Ty;

fn list_of(t: Ty) -> Ty {
    Ty::Applied(TC::List, vec![t].into())
}

/// Is every arm a computation worth its own instance: one that calls a
/// function of the program, and never leaves the arm by itself?
fn independent(arms: &[IrExpr], in_program: impl Fn(&CallTarget) -> bool) -> bool {
    struct Scan<'a> {
        calls: bool,
        leaves: bool,
        in_program: &'a dyn Fn(&CallTarget) -> bool,
    }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Lambda { .. } => return,
                IrExprKind::Try { .. } | IrExprKind::Unwrap { .. } | IrExprKind::Break | IrExprKind::Continue => self.leaves = true,
                IrExprKind::Call { target, .. } => self.calls |= (self.in_program)(target),
                _ => {}
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            self.leaves |= matches!(s.kind, IrStmtKind::Guard { .. });
            almide_ir::visit::walk_stmt(self, s);
        }
    }
    arms.len() > 1
        && arms.iter().all(|a| {
            let mut s = Scan { calls: false, leaves: false, in_program: &in_program };
            s.visit_expr(peel(a).0);
            s.calls && !s.leaves
        })
}

/// An arm's computation, and whether a `!` or `?` stands around it.
fn peel(arm: &IrExpr) -> (&IrExpr, bool) {
    match &arm.kind {
        IrExprKind::Try { expr } | IrExprKind::Unwrap { expr } => (expr, true),
        _ => (arm, false),
    }
}

/// The arms as one `list.map` over their numbers: element `j` answers a tuple
/// of lists of which only the `j`-th holds a value, arm `j`'s.
pub(crate) struct Numbered {
    pub(crate) map: IrExpr,
    row: Ty,
    /// What stands for the rows when no host serves them.
    pub(crate) unserved: IrExpr,
}

pub(crate) fn number(arms: &[IrExpr], vt: &mut VarTable, in_program: impl Fn(&CallTarget) -> bool) -> Option<Numbered> {
    if !independent(arms, in_program) {
        return None;
    }
    let span = arms[0].span;
    let mk = |kind, ty| IrExpr { kind, ty, span, def_id: None };
    let slots: Vec<Ty> = arms.iter().map(|a| list_of(peel(a).0.ty.clone())).collect();
    let row = Ty::Tuple(slots.clone().into());
    let j = vt.alloc_fresh("__fan_arm", Ty::Int, Mutability::Let, span);
    let one = |k: usize| {
        let elements = slots
            .iter()
            .enumerate()
            .map(|(i, t)| mk(IrExprKind::List { elements: if i == k { vec![peel(&arms[k]).0.clone()] } else { Vec::new() } }, t.clone()))
            .collect();
        mk(IrExprKind::Tuple { elements }, row.clone())
    };
    let last = arms.len() - 1;
    let body = (0..last).rev().fold(one(last), |rest, k| {
        let at = mk(IrExprKind::LitInt { value: k as i64 }, Ty::Int);
        let here = IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(mk(IrExprKind::Var { id: j }, Ty::Int)), right: Box::new(at) };
        mk(IrExprKind::If { cond: Box::new(mk(here, Ty::Bool)), then: Box::new(one(k)), else_: Box::new(rest) }, row.clone())
    });
    let numbers = (0..arms.len()).map(|k| mk(IrExprKind::LitInt { value: k as i64 }, Ty::Int)).collect();
    let lambda_ty = Ty::Fn { params: vec![Ty::Int], ret: Box::new(row.clone()), is_effect: false };
    let args = vec![
        mk(IrExprKind::List { elements: numbers }, list_of(Ty::Int)),
        mk(IrExprKind::Lambda { params: vec![(j, Ty::Int)], body: Box::new(body), lambda_id: None }, lambda_ty),
    ];
    let target = CallTarget::Module { module: sym("list"), func: sym("map"), def_id: None };
    let map = mk(IrExprKind::Call { target, args, type_args: vec![] }, list_of(row.clone()));
    let unserved = mk(IrExprKind::List { elements: Vec::new() }, list_of(row.clone()));
    Some(Numbered { map, row, unserved })
}

impl Numbered {
    /// The block over the answers `served` holds, or as written when it holds
    /// none: an offer nobody takes costs the arms nothing.
    pub(crate) fn block(self, arms: &[IrExpr], ty: &Ty, served: IrExpr, vt: &mut VarTable) -> IrExpr {
        let span = arms[0].span;
        let mk = |kind, ty| IrExpr { kind, ty, span, def_id: None };
        let rows_ty = list_of(self.row.clone());
        let rows = vt.alloc_fresh("__fan_rows", rows_ty.clone(), Mutability::Let, span);
        let at = |object: IrExpr, k: usize, ty: Ty| {
            let index = Box::new(mk(IrExprKind::LitInt { value: k as i64 }, Ty::Int));
            mk(IrExprKind::IndexAccess { object: Box::new(object), index }, ty)
        };
        let exprs = arms
            .iter()
            .enumerate()
            .map(|(k, arm)| {
                let inner = peel(arm).0.ty.clone();
                let row = at(mk(IrExprKind::Var { id: rows }, rows_ty.clone()), k, self.row.clone());
                let slot = mk(IrExprKind::TupleIndex { object: Box::new(row), index: k }, list_of(inner.clone()));
                let value = Box::new(at(slot, 0, inner));
                match &arm.kind {
                    IrExprKind::Try { .. } => mk(IrExprKind::Try { expr: value }, arm.ty.clone()),
                    IrExprKind::Unwrap { .. } => mk(IrExprKind::Unwrap { expr: value }, arm.ty.clone()),
                    _ => *value,
                }
            })
            .collect();
        let read = mk(IrExprKind::Fan { exprs }, ty.clone());
        let written = mk(IrExprKind::Fan { exprs: arms.to_vec() }, ty.clone());
        let len = CallTarget::Module { module: sym("list"), func: sym("len"), def_id: None };
        let rows_len = mk(IrExprKind::Call { target: len, args: vec![mk(IrExprKind::Var { id: rows }, rows_ty.clone())], type_args: vec![] }, Ty::Int);
        let zero = mk(IrExprKind::LitInt { value: 0 }, Ty::Int);
        let none = mk(IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(rows_len), right: Box::new(zero) }, Ty::Bool);
        let fan = mk(IrExprKind::If { cond: Box::new(none), then: Box::new(written), else_: Box::new(read) }, ty.clone());
        let bind = IrStmt { kind: IrStmtKind::Bind { var: rows, mutability: Mutability::Let, ty: rows_ty, value: served }, span };
        mk(IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(fan)) }, ty.clone())
    }
}
