use almide_base::intern::sym;
use almide_lang::types::Ty;

use crate::*;

struct Shape {
    param: VarId,
    base: IrExpr,
    left_arg: IrExpr,
    op: BinOp,
    bound: i64,
    step: i64,
}

/// True iff [`rewrite`] would transform `func` — a cheap check so callers
/// can avoid cloning a program that has nothing to rewrite.
pub fn is_candidate(func: &IrFunction) -> bool {
    match_shape(func).is_some()
}

/// Rewrite `func` in place into the accumulator loop form when every
/// precondition in the module docs holds. Returns whether it rewrote.
/// New locals are allocated in `vars` (the table `func` belongs to).
pub fn rewrite(func: &mut IrFunction, vars: &mut VarTable) -> bool {
    let Some(shape) = match_shape(func) else { return false };
    let span = func.body.span;
    let m = vars.alloc(sym("__acc_n"), Ty::Int, Mutability::Var, None);
    let acc = vars.alloc(sym("__acc"), Ty::Int, Mutability::Var, None);
    let mut var = |id: VarId| {
        vars.increment_use(id);
        IrExpr { kind: IrExprKind::Var { id }, ty: Ty::Int, span, def_id: None }
    };
    let lit = |value: i64| IrExpr { kind: IrExprKind::LitInt { value }, ty: Ty::Int, span, def_id: None };
    let bin = |op: BinOp, ty: Ty, l: IrExpr, r: IrExpr| IrExpr {
        kind: IrExprKind::BinOp { op, left: Box::new(l), right: Box::new(r) },
        ty,
        span,
        def_id: None,
    };
    let at_m = |e: &IrExpr, v: IrExpr| substitute_var_in_expr(e, shape.param, &v);
    let identity = if shape.op == BinOp::MulInt { 1 } else { 0 };
    let call = IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Named { name: func.name },
            args: vec![at_m(&shape.left_arg, var(m))],
            type_args: Vec::new(),
        },
        ty: Ty::Int,
        span,
        def_id: None,
    };
    let stmt = |kind: IrStmtKind| IrStmt { kind, span };
    let body = vec![
        stmt(IrStmtKind::Assign { var: acc, value: bin(shape.op, Ty::Int, var(acc), call) }),
        stmt(IrStmtKind::Assign { var: m, value: bin(BinOp::SubInt, Ty::Int, var(m), lit(shape.step)) }),
    ];
    let cond = bin(BinOp::Gte, Ty::Bool, var(m), lit(shape.bound));
    let while_ = IrExpr {
        kind: IrExprKind::While { cond: Box::new(cond), body },
        ty: Ty::Unit,
        span,
        def_id: None,
    };
    let result = bin(shape.op, Ty::Int, var(acc), at_m(&shape.base, var(m)));
    let param = var(shape.param);
    func.body = IrExpr {
        kind: IrExprKind::Block {
            stmts: vec![
                stmt(IrStmtKind::Bind { var: m, mutability: Mutability::Var, ty: Ty::Int, value: param }),
                stmt(IrStmtKind::Bind { var: acc, mutability: Mutability::Var, ty: Ty::Int, value: lit(identity) }),
                stmt(IrStmtKind::Expr { expr: while_ }),
            ],
            expr: Some(Box::new(result)),
        },
        ty: Ty::Int,
        span,
        def_id: None,
    };
    true
}

fn int_to_int_param(func: &IrFunction) -> Option<&IrParam> {
    let [p] = func.params.as_slice() else { return None };
    let plain_param = p.ty == Ty::Int && !p.is_mut && p.default.is_none();
    let plain_fn = !func.is_effect
        && !func.is_test
        && func.generics.as_ref().is_none_or(|g| g.is_empty())
        && func.extern_attrs.is_empty()
        && func.export_attrs.is_empty()
        && !func.has_attrs_besides_effect_origin();
    (plain_param && plain_fn && func.ret_ty == Ty::Int).then_some(p)
}

fn match_shape(func: &IrFunction) -> Option<Shape> {
    let p = int_to_int_param(func)?;
    let IrExprKind::If { cond, then, else_ } = &peel(&func.body).kind else { return None };
    let (rec_when_true, base, rec) = if is_rec_op(then) { (true, else_, then) } else { (false, then, else_) };
    let bound = rec_bound(cond, p.var, rec_when_true)?;
    let IrExprKind::BinOp { op, left, right } = &peel(rec).kind else { return None };
    if !matches!(op, BinOp::AddInt | BinOp::MulInt) {
        return None;
    }
    let name = func.name.as_str();
    let (l, r) = (self_call_arg(left, name)?, self_call_arg(right, name)?);
    let (left_arg, step) = match (step_of(r, p.var), step_of(l, p.var)) {
        (Some(k), _) => (l, k),
        (None, Some(k)) => (r, k),
        _ => return None,
    };
    let base = peel(base);
    if !(scalar(cond, p.var) && scalar(base, p.var) && scalar(left_arg, p.var)) {
        return None;
    }
    if step < 1 || bound.checked_sub(step).is_none() {
        return None;
    }
    Some(Shape { param: p.var, base: base.clone(), left_arg: left_arg.clone(), op: *op, bound, step })
}

fn peel(e: &IrExpr) -> &IrExpr {
    match &e.kind {
        IrExprKind::Block { stmts, expr: Some(inner) } if stmts.is_empty() => peel(inner),
        _ => e,
    }
}

fn is_rec_op(e: &IrExpr) -> bool {
    matches!(&peel(e).kind, IrExprKind::BinOp { op: BinOp::AddInt | BinOp::MulInt, left, right }
        if matches!(left.kind, IrExprKind::Call { .. }) && matches!(right.kind, IrExprKind::Call { .. }))
}

fn rec_bound(cond: &IrExpr, p: VarId, rec_when_true: bool) -> Option<i64> {
    let IrExprKind::BinOp { op, left, right } = &peel(cond).kind else { return None };
    let is_p = |e: &IrExpr| matches!(peel(e).kind, IrExprKind::Var { id } if id == p);
    let lit = |e: &IrExpr| match peel(e).kind {
        IrExprKind::LitInt { value } => Some(value),
        _ => None,
    };
    let (op, c) = if is_p(left) {
        (*op, lit(right)?)
    } else if is_p(right) {
        let flipped = match op {
            BinOp::Lt => BinOp::Gt,
            BinOp::Lte => BinOp::Gte,
            BinOp::Gt => BinOp::Lt,
            BinOp::Gte => BinOp::Lte,
            _ => return None,
        };
        (flipped, lit(left)?)
    } else {
        return None;
    };
    match (op, rec_when_true) {
        (BinOp::Lt, false) | (BinOp::Gte, true) => Some(c),
        (BinOp::Lte, false) | (BinOp::Gt, true) => c.checked_add(1),
        _ => None,
    }
}

fn self_call_arg<'a>(e: &'a IrExpr, name: &str) -> Option<&'a IrExpr> {
    match &peel(e).kind {
        IrExprKind::Call { target: CallTarget::Named { name: n }, args, type_args }
            if n.as_str() == name && type_args.is_empty() =>
        {
            match args.as_slice() {
                [a] => Some(a),
                _ => None,
            }
        }
        _ => None,
    }
}

fn step_of(arg: &IrExpr, p: VarId) -> Option<i64> {
    let IrExprKind::BinOp { op: BinOp::SubInt, left, right } = &peel(arg).kind else { return None };
    match (&peel(left).kind, &peel(right).kind) {
        (IrExprKind::Var { id }, IrExprKind::LitInt { value }) if *id == p => Some(*value),
        _ => None,
    }
}

fn scalar(e: &IrExpr, p: VarId) -> bool {
    match &e.kind {
        IrExprKind::Var { id } => *id == p,
        IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. } => true,
        IrExprKind::UnOp { op: UnOp::NegInt | UnOp::Not, operand } => scalar(operand, p),
        IrExprKind::BinOp { op, left, right } => {
            matches!(
                op,
                BinOp::AddInt | BinOp::SubInt | BinOp::MulInt
                    | BinOp::Lt | BinOp::Lte | BinOp::Gt | BinOp::Gte
                    | BinOp::Eq | BinOp::Neq | BinOp::And | BinOp::Or
            ) && matches!(left.ty, Ty::Int | Ty::Bool)
                && scalar(left, p)
                && scalar(right, p)
        }
        IrExprKind::If { cond, then, else_ } => scalar(cond, p) && scalar(then, p) && scalar(else_, p),
        IrExprKind::Block { stmts, expr: Some(inner) } if stmts.is_empty() => scalar(inner, p),
        _ => false,
    }
}
