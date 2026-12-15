pub(super) fn binop_for(op: &str, left_ty: &Ty, right_ty: &Ty) -> BinOp {
    binop_arith(op, left_ty, right_ty)
        .or_else(|| binop_other(op, left_ty, right_ty))
        .unwrap_or(BinOp::AddInt)
}

fn binop_arith(op: &str, left_ty: &Ty, right_ty: &Ty) -> Option<BinOp> {
    Some(match (op, left_ty, right_ty) {
        ("+", Ty::String, _) | ("+", _, Ty::String) => BinOp::ConcatStr,
        ("+", Ty::Applied(TypeConstructorId::List, _), _) | ("+", _, Ty::Applied(TypeConstructorId::List, _)) => BinOp::ConcatList,
        ("+", Ty::Matrix, Ty::Matrix) => BinOp::AddMatrix,
        ("-", Ty::Matrix, Ty::Matrix) => BinOp::SubMatrix,
        ("*", Ty::Matrix, Ty::Matrix) => BinOp::MulMatrix,
        ("*", Ty::Matrix, Ty::Float) | ("*", Ty::Float, Ty::Matrix) => BinOp::ScaleMatrix,
        ("*", Ty::Matrix, Ty::Int) | ("*", Ty::Int, Ty::Matrix) => BinOp::ScaleMatrix,
        ("+", Ty::Float, _) | ("+", _, Ty::Float)
        | ("+", Ty::Float32, _) | ("+", _, Ty::Float32)
        | ("+", Ty::Float64, _) | ("+", _, Ty::Float64) => BinOp::AddFloat,
        ("+", _, _) => BinOp::AddInt,
        ("-", Ty::Float, _) | ("-", _, Ty::Float)
        | ("-", Ty::Float32, _) | ("-", _, Ty::Float32)
        | ("-", Ty::Float64, _) | ("-", _, Ty::Float64) => BinOp::SubFloat,
        ("-", _, _) => BinOp::SubInt,
        ("*", Ty::Float, _) | ("*", _, Ty::Float)
        | ("*", Ty::Float32, _) | ("*", _, Ty::Float32)
        | ("*", Ty::Float64, _) | ("*", _, Ty::Float64) => BinOp::MulFloat,
        _ => return None,
    })
}

fn binop_other(op: &str, left_ty: &Ty, right_ty: &Ty) -> Option<BinOp> {
    Some(match (op, left_ty, right_ty) {
        ("*", _, _) => BinOp::MulInt,
        ("/", Ty::Float, _) | ("/", _, Ty::Float)
        | ("/", Ty::Float32, _) | ("/", _, Ty::Float32)
        | ("/", Ty::Float64, _) | ("/", _, Ty::Float64) => BinOp::DivFloat,
        ("/", _, _) => BinOp::DivInt,
        ("%", Ty::Float, _) | ("%", _, Ty::Float)
        | ("%", Ty::Float32, _) | ("%", _, Ty::Float32)
        | ("%", Ty::Float64, _) | ("%", _, Ty::Float64) => BinOp::ModFloat,
        ("%", _, _) => BinOp::ModInt,
        ("^", Ty::Float, _) | ("^", _, Ty::Float)
        | ("^", Ty::Float32, _) | ("^", _, Ty::Float32)
        | ("^", Ty::Float64, _) | ("^", _, Ty::Float64) => BinOp::PowFloat,
        ("^", _, _) => BinOp::PowInt,
        ("==", _, _) => BinOp::Eq, ("!=", _, _) => BinOp::Neq,
        ("<", _, _) => BinOp::Lt, (">", _, _) => BinOp::Gt,
        ("<=", _, _) => BinOp::Lte, (">=", _, _) => BinOp::Gte,
        ("and", _, _) => BinOp::And, ("or", _, _) => BinOp::Or,
        _ => return None,
    })
}
