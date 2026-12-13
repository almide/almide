use almide_base::intern::sym;
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrMatchArm, IrPattern, IrStmt, IrStmtKind, Mutability, VarTable};
use almide_types::types::Ty;

pub(crate) const AT: &str = "split_once#at";
pub(crate) const HEAD: &str = "split_once#head";
pub(crate) const TAIL: &str = "split_once#tail";

fn shape(arms: &[IrMatchArm]) -> Option<([Option<(almide_ir::VarId, Ty)>; 2], &IrExpr, &IrExpr)> {
    let [x, y] = arms else { return None };
    if x.guard.is_some() || y.guard.is_some() {
        return None;
    }
    let (some, none) = match (&x.pattern, &y.pattern) {
        (IrPattern::Some { .. }, IrPattern::None | IrPattern::Wildcard) => (x, y),
        (IrPattern::None, IrPattern::Some { .. }) => (y, x),
        _ => return None,
    };
    let IrPattern::Some { inner } = &some.pattern else { return None };
    let IrPattern::Tuple { elements } = inner.as_ref() else { return None };
    let [p, q] = elements.as_slice() else { return None };
    let piece = |p: &IrPattern| match p {
        IrPattern::Bind { var, ty } => Some(Some((*var, ty.clone()))),
        IrPattern::Wildcard => Some(None),
        _ => None,
    };
    Some(([piece(p)?, piece(q)?], &some.body, &none.body))
}

fn expr(kind: IrExprKind, ty: Ty, span: Option<almide_base::Span>) -> IrExpr {
    IrExpr { kind, ty, span, def_id: None }
}

fn op(func: &str, args: Vec<IrExpr>, ty: Ty, span: Option<almide_base::Span>) -> IrExpr {
    let target = CallTarget::Module { module: sym("string"), func: sym(func), def_id: None };
    expr(IrExprKind::Call { target, args, type_args: vec![] }, ty, span)
}

fn bind(var: almide_ir::VarId, ty: Ty, value: IrExpr) -> IrStmt {
    let span = value.span;
    IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span }
}

fn plain(e: &IrExpr) -> bool {
    matches!(e.kind, IrExprKind::Var { .. } | IrExprKind::LitStr { .. })
}

pub(crate) fn rewrite(vars: &mut VarTable, e: &mut IrExpr) -> bool {
    let IrExprKind::Match { subject, arms } = &e.kind else { return false };
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &subject.kind else {
        return false;
    };
    if module.as_str() != "string" || func.as_str() != "split_once" || args.len() != 2 {
        return false;
    }
    let Some((pieces, some_body, none_body)) = shape(arms) else { return false };
    let (some_body, none_body) = (some_body.clone(), none_body.clone());
    let (span, ty) = (e.span, e.ty.clone());
    let mut stmts = Vec::new();
    let mut operand = |a: &IrExpr, stmts: &mut Vec<IrStmt>| -> IrExpr {
        if plain(a) {
            return a.clone();
        }
        let id = vars.alloc(sym("__split_arg"), a.ty.clone(), Mutability::Let, a.span);
        stmts.push(bind(id, a.ty.clone(), a.clone()));
        expr(IrExprKind::Var { id }, a.ty.clone(), a.span)
    };
    let s = operand(&args[0], &mut stmts);
    let sep = operand(&args[1], &mut stmts);
    let at = vars.alloc(sym("__split_at"), Ty::Int, Mutability::Let, span);
    stmts.push(bind(at, Ty::Int, op(AT, vec![s.clone(), sep.clone()], Ty::Int, span)));
    let at_read = expr(IrExprKind::Var { id: at }, Ty::Int, span);
    let mut hit = Vec::new();
    if let Some((a, aty)) = &pieces[0] {
        hit.push(bind(*a, aty.clone(), op(HEAD, vec![s.clone(), at_read.clone()], Ty::String, span)));
    }
    if let Some((b, bty)) = &pieces[1] {
        hit.push(bind(*b, bty.clone(), op(TAIL, vec![s, sep, at_read.clone()], Ty::String, span)));
    }
    let then = expr(IrExprKind::Block { stmts: hit, expr: Some(Box::new(some_body)) }, ty.clone(), span);
    let zero = expr(IrExprKind::LitInt { value: 0 }, Ty::Int, span);
    let cond = expr(IrExprKind::BinOp { op: BinOp::Gte, left: Box::new(at_read), right: Box::new(zero) }, Ty::Bool, span);
    let branch = IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(none_body) };
    let tail = expr(branch, ty.clone(), span);
    *e = expr(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, ty, span);
    true
}
