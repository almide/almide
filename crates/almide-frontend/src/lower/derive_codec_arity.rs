fn tuple_arity_guard(arr: IrExpr, n: usize, case: &str, type_name: &str, result_ty: &Ty, body: IrExpr) -> IrExpr {
    let len = call_mod_("list", "len", vec![arr], Ty::Int);
    let mismatch = e_(IrExprKind::BinOp {
        op: BinOp::Neq,
        left: Box::new(len.clone()),
        right: Box::new(e_(IrExprKind::LitInt { value: n as i64 }, Ty::Int)),
    }, Ty::Bool);
    let msg = e_(IrExprKind::BinOp {
        op: BinOp::ConcatStr,
        left: Box::new(e_(IrExprKind::LitStr {
            value: format!("expected {n} element(s) for variant {case} of {type_name}, received "),
        }, Ty::String)),
        right: Box::new(call_mod_("int", "to_string", vec![len], Ty::String)),
    }, Ty::String);
    e_(IrExprKind::If {
        cond: Box::new(mismatch),
        then: Box::new(e_(IrExprKind::ResultErr { expr: Box::new(msg) }, result_ty.clone())),
        else_: Box::new(body),
    }, result_ty.clone())
}
