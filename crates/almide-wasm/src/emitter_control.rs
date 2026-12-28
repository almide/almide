use super::*;

impl Emitter<'_> {
    pub(crate) fn lower_control(
        &mut self,
        e: &IrExpr,
        want: Option<SliceTy>,
        tail: bool,
    ) -> Result<SliceTy, EmitError> {
        let got = match &e.kind {
            IrExprKind::If { cond, then, else_ } if picks_an_operand(cond, then, else_) => {
                self.lower(then, Some(FLOAT))?;
                self.lower(else_, Some(FLOAT))?;
                self.lower(cond, Some(BOOL))?;
                self.f.instructions().select();
                FLOAT
            }
            IrExprKind::If { cond, .. } => {
                self.lower(cond, Some(BOOL))?;
                let ty = match want {
                    Some(w) => w,
                    None => self.infer(e)?,
                };
                self.lower_if_arms(e, ty, tail)?;
                ty
            }
            IrExprKind::Match { subject, arms } => {
                let ty = match want {
                    Some(w) => w,
                    None => self.infer(e)?,
                };
                self.lower_match_at(subject, arms, Some(ty), tail)?;
                ty
            }
            other => return unsup(&format!("expr:{}", expr_kind_name(other))),
        };
        Ok(got)
    }
}

fn picks_an_operand(cond: &IrExpr, then: &IrExpr, else_: &IrExpr) -> bool {
    use almide_ir::BinOp;
    let IrExprKind::BinOp { op: BinOp::Lt | BinOp::Lte | BinOp::Gt | BinOp::Gte, left, right } = &cond.kind else { return false };
    let at_hand = |e: &IrExpr| e.ty == Ty::Float && matches!(e.kind, IrExprKind::Var { .. } | IrExprKind::LitFloat { .. });
    let same = |a: &IrExpr, b: &IrExpr| match (&a.kind, &b.kind) {
        (IrExprKind::Var { id: x }, IrExprKind::Var { id: y }) => x == y,
        (IrExprKind::LitFloat { value: x }, IrExprKind::LitFloat { value: y }) => x.to_bits() == y.to_bits(),
        _ => false,
    };
    at_hand(left) && at_hand(right) && ((same(then, left) && same(else_, right)) || (same(then, right) && same(else_, left)))
}

pub(crate) fn is_sum_shape(k: &IrExprKind) -> bool {
    matches!(
        k,
        IrExprKind::OptionNone
            | IrExprKind::OptionSome { .. }
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. }
            | IrExprKind::Try { .. }
            | IrExprKind::Unwrap { .. }
            | IrExprKind::UnwrapOr { .. }
            | IrExprKind::ToOption { .. }
    )
}
