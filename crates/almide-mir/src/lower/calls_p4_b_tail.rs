impl LowerCtx {
    fn unrewritten_bang_wall(&mut self, position: &'static str, at: &IrExpr) -> Option<LowerError> {
        if !crate::lower::owned_tco_slots() || self.bang_dies {
            return None;
        }
        self.bang_refused = Some((position, at.span));
        Some(Self::bang_wall(position, at.span))
    }

    fn bang_wall(position: &str, span: Option<almide_ir::Span>) -> LowerError {
        LowerError::at(span, format!(
            "a `!` in {position} position that no rewrite gave a continuation, in a fn \
             that returns its err to a caller (lowering it here would lose the err)"
        ))
    }

    pub(crate) fn refused_bang(&self) -> Result<(), LowerError> {
        self.bang_refused.map_or(Ok(()), |(position, span)| Err(Self::bang_wall(position, span)))
    }

    fn lower_discarded_unwrap(&mut self, inner: &IrExpr) -> Result<(), LowerError> {
        if let Some(wall) = self.unrewritten_bang_wall("statement", inner) {
            return Err(wall);
        }
        let unit = mk_at(inner, IrExprKind::Block { stmts: Vec::new(), expr: None }, Ty::Unit);
        let ok = almide_ir::IrPattern::Ok { inner: Box::new(almide_ir::IrPattern::Wildcard) };
        let mut next_var = crate::lower::desugar_var_seed();
        match build_unwrap_match(inner.clone(), ok, unit.clone(), &unit, &mut next_var, true) {
            Some(dies) => self.lower_stmt_expr(&dies),
            None => Err(LowerError::at(
                inner.span,
                "a discarded `!` whose err has no text form cannot end the process with its message",
            )),
        }
    }

    fn lower_scalar_option_abort_unwrap(&mut self, inner: &IrExpr) -> Option<ValueId> {
        let message = mk_at(inner, IrExprKind::LitStr { value: "Error: none\n".into() }, Ty::String);
        let handle = mk_at(inner, IrExprKind::Call {
            target: CallTarget::Module { module: sym("prim"), func: sym("handle"), def_id: None },
            args: vec![message], type_args: Vec::new(),
        }, Ty::Int);
        let abort = mk_at(inner, IrExprKind::Call {
            target: CallTarget::Module { module: sym("prim"), func: sym("die"), def_id: None },
            args: vec![handle], type_args: Vec::new(),
        }, Ty::Never);
        self.try_lower_option_unwrap_or(inner, &abort, false)
    }

    fn scalar_binop_int_arith_op(op: &almide_ir::BinOp, left_ty: &Ty) -> Option<crate::IntOp> {
        use almide_ir::BinOp;
        let u64_lane = matches!(left_ty, Ty::UInt64);
        Some(match op {
            BinOp::AddInt => crate::IntOp::Add,
            BinOp::SubInt => crate::IntOp::Sub,
            BinOp::MulInt => crate::IntOp::Mul,
            BinOp::DivInt if u64_lane => crate::IntOp::DivU,
            BinOp::ModInt if u64_lane => crate::IntOp::ModU,
            BinOp::DivInt => crate::IntOp::Div,
            BinOp::ModInt => crate::IntOp::Mod,
            _ => return None,
        })
    }

    fn scalar_binop_int_ord_op(op: &almide_ir::BinOp, left_ty: &Ty) -> Option<crate::IntOp> {
        use almide_ir::BinOp;
        if matches!(left_ty, Ty::UInt64) {
            return Some(match op {
                BinOp::Lt => crate::IntOp::LtU,
                BinOp::Lte => crate::IntOp::LeU,
                BinOp::Gt => crate::IntOp::GtU,
                BinOp::Gte => crate::IntOp::GeU,
                _ => return None,
            });
        }
        Some(match op {
            BinOp::Lt if Self::int_ord_operand_ty(left_ty) => crate::IntOp::Lt,
            BinOp::Lte if Self::int_ord_operand_ty(left_ty) => crate::IntOp::Le,
            BinOp::Gt if Self::int_ord_operand_ty(left_ty) => crate::IntOp::Gt,
            BinOp::Gte if Self::int_ord_operand_ty(left_ty) => crate::IntOp::Ge,
            _ => return None,
        })
    }

    fn scalar_binop_int_eq_op(op: &almide_ir::BinOp, left_ty: &Ty) -> Option<crate::IntOp> {
        use almide_ir::BinOp;
        Some(match op {
            BinOp::Eq if Self::int_eq_operand_ty(left_ty) => crate::IntOp::Eq,
            BinOp::Neq if Self::int_eq_operand_ty(left_ty) => crate::IntOp::Ne,
            _ => return None,
        })
    }

    fn scalar_binop_int_cmp_op(op: &almide_ir::BinOp, left_ty: &Ty) -> Option<crate::IntOp> {
        Self::scalar_binop_int_ord_op(op, left_ty).or_else(|| Self::scalar_binop_int_eq_op(op, left_ty))
    }

    fn scalar_binop_int_op(op: &almide_ir::BinOp, left_ty: &Ty) -> Option<crate::IntOp> {
        Self::scalar_binop_int_arith_op(op, left_ty)
            .or_else(|| Self::scalar_binop_int_cmp_op(op, left_ty))
    }

    fn lower_scalar_binop_int_fallback(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        let lane_ty = if matches!(right.ty, Ty::UInt64) { &right.ty } else { &left.ty };
        let iop = Self::scalar_binop_int_op(op, lane_ty)?;
        let a = self.lower_scalar_value(left)?;
        let b = self.lower_scalar_value(right)?;
        self.emit_narrow_div_overflow_guard(iop, &left.ty, a, b);
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op: iop, a, b });
        Some(self.narrow_wrap(dst, lane_ty, iop))
    }

    fn narrow_wrap(&mut self, v: ValueId, ty: &Ty, iop: crate::IntOp) -> ValueId {
        if !matches!(
            iop,
            crate::IntOp::Add | crate::IntOp::Sub | crate::IntOp::Mul
        ) {
            return v;
        }
        self.wrap_to_declared_width(v, ty)
    }

    pub(crate) fn wrap_to_declared_width(&mut self, v: ValueId, ty: &Ty) -> ValueId {
        let Some((bits, signed)) = crate::lower::narrow_int_width(ty) else { return v };
        if signed {
            let shift = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: shift, value: (64 - bits) as i64 });
            let up = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: up, op: crate::IntOp::Shl, a: v, b: shift });
            let down = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: down, op: crate::IntOp::Shr, a: up, b: shift });
            down
        } else {
            let mask = self.fresh_value();
            let m = if bits == 64 { -1i64 } else { ((1u64 << bits) - 1) as i64 };
            self.ops.push(Op::ConstInt { dst: mask, value: m });
            let out = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: out, op: crate::IntOp::And, a: v, b: mask });
            out
        }
    }

    fn emit_narrow_div_overflow_guard(&mut self, iop: crate::IntOp, left_ty: &Ty, a: ValueId, b: ValueId) {
        if !matches!(iop, crate::IntOp::Div | crate::IntOp::Mod) {
            return;
        }
        let min_w = match left_ty {
            Ty::Int8 => Some(-128i64),
            Ty::Int16 => Some(-32768i64),
            Ty::Int32 => Some(-2147483648i64),
            _ => None,
        };
        let Some(mw) = min_w else { return };
        let minc = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: minc, value: mw });
        let negc = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: negc, value: -1 });
        let c1 = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: c1, op: crate::IntOp::Eq, a, b: minc });
        let c2 = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: c2, op: crate::IntOp::Eq, a: b, b: negc });
        let both = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: both, op: crate::IntOp::And, a: c1, b: c2 });
        let msg = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: msg,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::Str("Error: integer overflow\n".into()),
        });
        let mh = self.fresh_value();
        self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(mh), args: vec![msg] });
        self.ops.push(Op::IfThen { cond: both, dst: None });
        self.ops.push(Op::Prim { kind: crate::PrimKind::Die, dst: None, args: vec![mh] });
        self.ops.push(Op::Else { val: None });
        self.ops.push(Op::EndIf { val: None });
        self.ops.push(Op::Drop { v: msg });
    }

    pub(crate) fn lower_prim_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<ValueId>, LowerError> {
        if let Some(kind) = self.region_prim_kind(func) {
            return self.emit_prim_call(func, args, kind);
        }
        let span = args.first().and_then(|a| a.span);
        let op = crate::prim_ops::declared(func).map_err(|e| LowerError::at(span, e))?;
        self.lower_declared_prim(func, args, op, span)
    }

}


impl LowerCtx {
    fn emit_error_abort(&mut self, payload: ValueId) {
        use crate::{CallArg, PrimKind};
        let repr = crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT };
        let pre = self.fresh_value();
        let nl = self.fresh_value();
        self.ops.push(Op::Alloc { dst: pre, repr, init: crate::Init::Str("Error: ".into()) });
        self.ops.push(Op::Alloc { dst: nl, repr, init: crate::Init::Str("\n".into()) });
        let first = self.fresh_value();
        self.ops.push(Op::CallFn { dst: Some(first), name: "__str_concat".into(),
            args: vec![CallArg::Handle(pre), CallArg::Handle(payload)], result: Some(repr) });
        let line = self.fresh_value();
        self.ops.push(Op::CallFn { dst: Some(line), name: "__str_concat".into(),
            args: vec![CallArg::Handle(first), CallArg::Handle(nl)], result: Some(repr) });
        let handle = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![line] });
        self.ops.push(Op::Prim { kind: PrimKind::Die, dst: None, args: vec![handle] });
        for v in [line, first, nl, pre] { self.ops.push(Op::Drop { v }); }
    }
}
