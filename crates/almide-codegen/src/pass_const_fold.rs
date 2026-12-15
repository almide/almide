use almide_ir::*;
use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct ConstFoldPass;

impl NanoPass for ConstFoldPass {
    fn name(&self) -> &str { "ConstFold" }
    fn targets(&self) -> Option<Vec<Target>> { None }
    fn depends_on(&self) -> Vec<&'static str> { vec![] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut folder = ConstFolder { changed: false };
        for func in &mut program.functions {
            folder.visit_expr_mut(&mut func.body);
        }
        for tl in &mut program.top_lets {
            folder.visit_expr_mut(&mut tl.value);
        }
        for module in &mut program.modules {
            for func in &mut module.functions {
                folder.visit_expr_mut(&mut func.body);
            }
            for tl in &mut module.top_lets {
                folder.visit_expr_mut(&mut tl.value);
            }
        }
        PassResult { program, changed: folder.changed }
    }
}

struct ConstFolder {
    changed: bool,
}

impl IrMutVisitor for ConstFolder {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);

        if let IrExprKind::BinOp { op, left, right } = &expr.kind {
            if let Some(folded) = try_fold(*op, left, right) {
                expr.kind = folded;
                self.changed = true;
            }
        }
        if let IrExprKind::UnOp { op: UnOp::NegFloat, operand } = &expr.kind {
            if let IrExprKind::LitFloat { value } = &operand.kind {
                expr.kind = IrExprKind::LitFloat { value: -*value };
                self.changed = true;
            }
        }
        if let IrExprKind::UnOp { op: UnOp::NegInt, operand } = &expr.kind {
            if let IrExprKind::LitInt { value } = &operand.kind {
                expr.kind = IrExprKind::LitInt { value: narrow_to_width(value.wrapping_neg(), &operand.ty) };
                self.changed = true;
            }
        }
    }
}

fn try_fold(op: BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
    try_fold_float(op, left, right)
        .or_else(|| try_fold_int(op, left, right))
        .or_else(|| try_fold_identity(op, left, right))
}

fn try_fold_float(op: BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
    let (IrExprKind::LitFloat { value: a }, IrExprKind::LitFloat { value: b })
        = (&left.kind, &right.kind) else { return None };
    let v = match op {
        BinOp::AddFloat => Some(a + b),
        BinOp::SubFloat => Some(a - b),
        BinOp::MulFloat => Some(a * b),
        BinOp::DivFloat if *b != 0.0 => Some(a / b),
        _ => None,
    };
    v.map(|v| IrExprKind::LitFloat { value: v })
}

fn try_fold_int(op: BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
    let (IrExprKind::LitInt { value: a }, IrExprKind::LitInt { value: b })
        = (&left.kind, &right.kind) else { return None };
    let v = match op {
        BinOp::AddInt => a.checked_add(*b),
        BinOp::SubInt => a.checked_sub(*b),
        BinOp::MulInt => a.checked_mul(*b),
        BinOp::DivInt if *b != 0 => a.checked_div(*b),
        BinOp::ModInt if *b != 0 => a.checked_rem(*b),
        _ => None,
    };
    v.map(|v| IrExprKind::LitInt { value: narrow_to_width(v, &left.ty) })
}

fn narrow_to_width(v: i64, ty: &almide_lang::types::Ty) -> i64 {
    use almide_lang::types::Ty;
    match ty {
        Ty::Int8 => v as i8 as i64,
        Ty::Int16 => v as i16 as i64,
        Ty::Int32 => v as i32 as i64,
        Ty::UInt8 => v as u8 as i64,
        Ty::UInt16 => v as u16 as i64,
        Ty::UInt32 => v as u32 as i64,
        _ => v,
    }
}

fn is_pos_zero_f(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::LitFloat { value } if *value == 0.0 && !value.is_sign_negative())
}
fn is_neg_zero_f(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::LitFloat { value } if *value == 0.0 && value.is_sign_negative())
}
fn is_one_f(e: &IrExpr) -> bool { matches!(&e.kind, IrExprKind::LitFloat { value } if *value == 1.0) }
fn is_zero_i(e: &IrExpr) -> bool { matches!(&e.kind, IrExprKind::LitInt { value } if *value == 0) }
fn is_one_i(e: &IrExpr) -> bool { matches!(&e.kind, IrExprKind::LitInt { value } if *value == 1) }

fn try_fold_identity(op: BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
    try_fold_identity_add_sub(op, left, right)
        .or_else(|| try_fold_identity_mul_div(op, left, right))
}

fn try_fold_identity_add_sub(op: BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
    match op {
        BinOp::AddFloat if is_neg_zero_f(right) => Some(left.kind.clone()),
        BinOp::AddFloat if is_neg_zero_f(left) => Some(right.kind.clone()),
        BinOp::AddInt if is_zero_i(right) => Some(left.kind.clone()),
        BinOp::AddInt if is_zero_i(left) => Some(right.kind.clone()),
        BinOp::SubFloat if is_pos_zero_f(right) => Some(left.kind.clone()),
        BinOp::SubInt if is_zero_i(right) => Some(left.kind.clone()),
        _ => None,
    }
}

fn try_fold_identity_mul_div(op: BinOp, left: &IrExpr, right: &IrExpr) -> Option<IrExprKind> {
    match op {
        BinOp::MulFloat if is_one_f(right) => Some(left.kind.clone()),
        BinOp::MulFloat if is_one_f(left) => Some(right.kind.clone()),
        BinOp::MulInt if is_one_i(right) => Some(left.kind.clone()),
        BinOp::MulInt if is_one_i(left) => Some(right.kind.clone()),
        BinOp::DivFloat if is_one_f(right) => Some(left.kind.clone()),
        BinOp::DivInt if is_one_i(right) => Some(left.kind.clone()),
        _ => None,
    }
}
