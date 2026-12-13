use std::collections::HashSet;
use almide_ir::*;
use super::use_kind::{Ctor, ExplicitBorrows, Site, UseSites};

pub(super) fn root(e: &IrExpr) -> Option<VarId> {
    match &e.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. }
        | IrExprKind::Borrow { expr: object, mutable: false, .. } => root(object),
        _ => None,
    }
}

pub(super) fn borrowable_index(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } | IrExprKind::LitInt { .. } => true,
        IrExprKind::Deref { expr } => matches!(expr.kind, IrExprKind::Var { .. }),
        IrExprKind::UnOp { op: UnOp::NegInt, operand } => borrowable_index(operand),
        IrExprKind::BinOp { op: BinOp::AddInt | BinOp::SubInt | BinOp::MulInt | BinOp::DivInt | BinOp::ModInt, left, right } => {
            borrowable_index(left) && borrowable_index(right)
        }
        _ => false,
    }
}

pub(super) fn mentions(e: &IrExpr, v: VarId) -> bool {
    almide_ir::free_vars::free_vars(e, &HashSet::new()).contains(&v)
}

pub(super) fn reads_binding(e: &IrExpr, var: VarId) -> bool {
    UseSites::of_expr(e, Site::Result, &ExplicitBorrows).of(var).all(|u| {
        u.depth == 0 && !u.in_chain && !u.in_mut
            && matches!(u.site, Site::Borrow { mutable: false } | Site::Clone | Site::Member | Site::Construct(Ctor::Interp))
    })
}

pub(super) fn match_binders(subject: &IrExpr, arms: &[IrMatchArm]) -> Option<HashSet<VarId>> {
    use almide_lang::types::{Ty, constructor::TypeConstructorId};
    if !matches!(subject.ty, Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, _)) {
        return None;
    }
    let root = match &subject.kind {
        IrExprKind::Var { id } => *id,
        IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } => root(subject)?,
        IrExprKind::RuntimeCall { .. } => super::pass_clone_head::head_source(subject)?,
        _ => return None,
    };
    let mut all = HashSet::new();
    for arm in arms {
        let held = |e: &IrExpr| mentions(e, root) && !reads_binding(e, root);
        if held(&arm.body) || arm.guard.as_ref().is_some_and(held) {
            return None;
        }
        let mut vars = HashSet::new();
        almide_ir::free_vars::collect_pattern_bindings(&arm.pattern, &mut vars);
        for &v in &vars {
            if !reads_binding(&arm.body, v) || arm.guard.as_ref().is_some_and(|g| !reads_binding(g, v)) {
                return None;
            }
        }
        all.extend(vars);
    }
    Some(all)
}

pub(super) const BORROWED_HEAD: &str = "almide_list_get_ref!";

pub(super) fn is_borrowed_head(subject: &IrExpr) -> bool {
    matches!(&subject.kind, IrExprKind::RuntimeCall { symbol, .. } if symbol.as_str() == BORROWED_HEAD)
}

pub(super) fn borrowed_subject(subject: IrExpr) -> IrExpr {
    let IrExpr { kind, ty, span, .. } = subject;
    match kind {
        IrExprKind::RuntimeCall { symbol, mut args } if matches!(symbol.as_str(), "almide_rt_list_get" | "almide_rt_list_first") => {
            if args.len() == 1 {
                args.push(IrExpr { kind: IrExprKind::LitInt { value: 0 }, ty: almide_lang::types::Ty::Int, span, def_id: None });
            }
            IrExpr { kind: IrExprKind::RuntimeCall { symbol: almide_base::intern::sym(BORROWED_HEAD), args }, ty, span, def_id: None }
        }
        kind => {
            let place = IrExpr { kind, ty: ty.clone(), span, def_id: None };
            IrExpr { kind: IrExprKind::Borrow { expr: Box::new(place), as_str: false, mutable: false }, ty, span, def_id: None }
        }
    }
}

pub(super) fn fold_bindings(body: &mut IrExpr) {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
    struct Fold;
    impl IrMutVisitor for Fold {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Block { stmts, expr: Some(tail) } = &mut e.kind else { return; };
            let IrExprKind::Match { subject, arms } = &mut tail.kind else { return; };
            let Some(IrStmt { kind: IrStmtKind::Bind { var, value, mutability: Mutability::Let, .. }, .. }) = stmts.last() else { return; };
            if !matches!(subject.kind, IrExprKind::Var { id } if id == *var)
                || match_binders(value, arms).is_none()
                || arms.iter().any(|a| mentions(&a.body, *var) || a.guard.as_ref().is_some_and(|g| mentions(g, *var)))
            { return; }
            let IrStmtKind::Bind { value, .. } = stmts.pop().unwrap().kind else { unreachable!() };
            **subject = value;
        }
    }
    Fold.visit_expr_mut(body);
}
