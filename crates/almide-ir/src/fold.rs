use super::*;

/// Fold constant expressions in the IR program.
/// e.g. LitInt(1) + LitInt(2) → LitInt(3)
pub fn constant_fold(program: &mut IrProgram) {
    for f in &mut program.functions {
        fold_in_place(&mut f.body);
    }
    for tl in &mut program.top_lets {
        fold_in_place(&mut tl.value);
    }
}

fn fold_in_place(slot: &mut IrExpr) {
    let placeholder = IrExpr { kind: IrExprKind::Unit, ty: slot.ty.clone(), span: None, def_id: None };
    let taken = std::mem::replace(slot, placeholder);
    *slot = fold_expr(taken);
}

fn fold_expr(mut expr: IrExpr) -> IrExpr {
    expr = expr.map_children(&mut |e| fold_expr(e));
    if let Some(kind) = try_fold(&expr) {
        expr.kind = kind;
    }
    expr
}

fn try_fold(expr: &IrExpr) -> Option<IrExprKind> {
    match &expr.kind {
        IrExprKind::BinOp { op, left, right } => fold_binop(*op, &left.kind, &right.kind),
        IrExprKind::UnOp { op, operand } => fold_unop(*op, &operand.kind),
        _ => None,
    }
}

fn fold_binop(op: BinOp, left: &IrExprKind, right: &IrExprKind) -> Option<IrExprKind> {
    match (left, right) {
        (IrExprKind::LitInt { value: a }, IrExprKind::LitInt { value: b }) => fold_int_binop(op, *a, *b),
        (IrExprKind::LitFloat { value: a }, IrExprKind::LitFloat { value: b }) => fold_float_binop(op, *a, *b),
        (IrExprKind::LitBool { value: a }, IrExprKind::LitBool { value: b }) => fold_bool_binop(op, *a, *b),
        (IrExprKind::LitStr { value: a }, IrExprKind::LitStr { value: b }) if op == BinOp::ConcatStr => {
            Some(IrExprKind::LitStr { value: format!("{}{}", a, b) })
        }
        _ => None,
    }
}

fn fold_int_binop(op: BinOp, a: i64, b: i64) -> Option<IrExprKind> {
    let value = match op {
        BinOp::AddInt => a.wrapping_add(b),
        BinOp::SubInt => a.wrapping_sub(b),
        BinOp::MulInt => a.wrapping_mul(b),
        BinOp::DivInt if b != 0 => a / b,
        BinOp::ModInt if b != 0 => a % b,
        _ => return None,
    };
    Some(IrExprKind::LitInt { value })
}

fn fold_float_binop(op: BinOp, a: f64, b: f64) -> Option<IrExprKind> {
    let value = match op {
        BinOp::AddFloat => a + b,
        BinOp::SubFloat => a - b,
        BinOp::MulFloat => a * b,
        BinOp::DivFloat if b != 0.0 => a / b,
        _ => return None,
    };
    Some(IrExprKind::LitFloat { value })
}

fn fold_bool_binop(op: BinOp, a: bool, b: bool) -> Option<IrExprKind> {
    let value = match op {
        BinOp::And => a && b,
        BinOp::Or => a || b,
        _ => return None,
    };
    Some(IrExprKind::LitBool { value })
}

fn fold_unop(op: UnOp, operand: &IrExprKind) -> Option<IrExprKind> {
    match (op, operand) {
        (UnOp::NegInt, IrExprKind::LitInt { value }) => Some(IrExprKind::LitInt { value: value.wrapping_neg() }),
        (UnOp::NegFloat, IrExprKind::LitFloat { value }) => Some(IrExprKind::LitFloat { value: -value }),
        (UnOp::Not, IrExprKind::LitBool { value }) => Some(IrExprKind::LitBool { value: !value }),
        _ => None,
    }
}
