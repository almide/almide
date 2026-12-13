impl LowerCtx {
    fn lower_scalar_loop_result_delivery(
        &mut self,
        value: &IrExpr,
        expr: &IrExpr,
    ) -> Option<ValueId> {
        let is_err = matches!(&value.kind, IrExprKind::ResultErr { .. });
        if Self::is_heap_ok_result(&value.ty) {
            match (self.lower_result_str_piece(expr), repr_of(&value.ty)) {
                (Some(piece), Ok(repr)) => {
                    Some(self.materialize_result_str(piece, repr, is_err, false))
                }
                _ => None,
            }
        } else if is_err {
            match (self.lower_result_str_piece(expr), repr_of(&value.ty)) {
                (Some(piece), Ok(repr)) => {
                    Some(self.materialize_opt_str_some(piece, repr))
                }
                _ => None,
            }
        } else {
            match (self.lower_scalar_value(expr), repr_of(&value.ty)) {
                (Some(payload), Ok(repr)) => {
                    Some(self.materialize_result_ok(payload, repr))
                }
                _ => None,
            }
        }
    }
}
