impl LowerCtx {
    pub(crate) fn option_scalar_eq_from_handles(
        &mut self,
        hl: ValueId,
        hr: ValueId,
        elem: &Ty,
    ) -> ValueId {
        let tag_l = self.load_at_offset(hl, 4, crate::PrimKind::Load { width: 4 });
        let tag_r = self.load_at_offset(hr, 4, crate::PrimKind::Load { width: 4 });
        let pay_l = self.load_at_offset(hl, 12, crate::PrimKind::Load { width: 8 });
        let pay_r = self.load_at_offset(hr, 12, crate::PrimKind::Load { width: 8 });
        let tags_eq = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: tags_eq, op: crate::IntOp::Eq, a: tag_l, b: tag_r });
        let zero = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
        let is_none = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: is_none, op: crate::IntOp::Eq, a: tag_l, b: zero });
        let pay_eq = self.fresh_value();
        if matches!(elem, Ty::Float) {
            self.ops.push(Op::Prim {
                kind: crate::PrimKind::FloatCmp(crate::FCmpOp::Eq),
                dst: Some(pay_eq),
                args: vec![pay_l, pay_r],
            });
        } else {
            self.ops.push(Op::IntBinOp { dst: pay_eq, op: crate::IntOp::Eq, a: pay_l, b: pay_r });
        }
        let none_or_pay = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: none_or_pay, op: crate::IntOp::Or, a: is_none, b: pay_eq });
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::And, a: tags_eq, b: none_or_pay });
        dst
    }

    pub(crate) fn option_heap_eq_from_handles(
        &mut self,
        hl: ValueId,
        hr: ValueId,
        elem_ty: &Ty,
        depth: u32,
    ) -> Option<ValueId> {
        let tag_l = self.load_at_offset(hl, 4, crate::PrimKind::Load { width: 4 });
        let tag_r = self.load_at_offset(hr, 4, crate::PrimKind::Load { width: 4 });
        let both_some = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: both_some, op: crate::IntOp::And, a: tag_l, b: tag_r });
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: both_some, dst: Some(dst) });
        let pay_l = self.load_payload_addr(hl, 12);
        let pay_r = self.load_payload_addr(hr, 12);
        let pay_eq = self.typed_slot_eq(pay_l, pay_r, elem_ty, depth + 1)?;
        self.ops.push(Op::Else { val: Some(pay_eq) });
        let tags_eq = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: tags_eq, op: crate::IntOp::Eq, a: tag_l, b: tag_r });
        self.ops.push(Op::EndIf { val: Some(tags_eq) });
        Some(dst)
    }

    pub(crate) fn result_scalar_eq_from_handles(
        &mut self,
        hl: ValueId,
        hr: ValueId,
        ok_ty: &Ty,
    ) -> Option<ValueId> {
        let tag_l = self.load_at_offset(hl, 4, crate::PrimKind::Load { width: 4 });
        let tag_r = self.load_at_offset(hr, 4, crate::PrimKind::Load { width: 4 });
        let zero = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
        let ok_l = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: ok_l, op: crate::IntOp::Eq, a: tag_l, b: zero });
        let ok_r = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: ok_r, op: crate::IntOp::Eq, a: tag_r, b: zero });
        let both_ok = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: both_ok, op: crate::IntOp::And, a: ok_l, b: ok_r });
        let pay_ok_l = self.load_at_offset(hl, 12, crate::PrimKind::Load { width: 8 });
        let pay_ok_r = self.load_at_offset(hr, 12, crate::PrimKind::Load { width: 8 });
        let ok_eq = self.fresh_value();
        if matches!(ok_ty, Ty::Float) {
            self.ops.push(Op::Prim {
                kind: crate::PrimKind::FloatCmp(crate::FCmpOp::Eq),
                dst: Some(ok_eq),
                args: vec![pay_ok_l, pay_ok_r],
            });
        } else {
            self.ops.push(Op::IntBinOp { dst: ok_eq, op: crate::IntOp::Eq, a: pay_ok_l, b: pay_ok_r });
        }
        let inner = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: inner, op: crate::IntOp::And, a: both_ok, b: ok_eq });
        let both_err = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: both_err, op: crate::IntOp::And, a: tag_l, b: tag_r });
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: both_err, dst: Some(dst) });
        let pay_err_l = self.load_payload_addr(hl, 12);
        let pay_err_r = self.load_payload_addr(hr, 12);
        let err_eq = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(err_eq),
            name: "string.eq".to_string(),
            args: vec![CallArg::Handle(pay_err_l), CallArg::Handle(pay_err_r)],
            result: Some(repr_of(&Ty::Bool).ok()?),
        });
        self.ops.push(Op::Else { val: Some(err_eq) });
        self.ops.push(Op::EndIf { val: Some(inner) });
        Some(dst)
    }

    fn lower_scalar_value_inner(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::Var { id } => self.value_or_global(*id).ok(),
            IrExprKind::Block { .. } => self.lower_scalar_block_binds_then_tail(expr),
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } => {
                self.lower_scalar_field_access(expr)
            }
            IrExprKind::IndexAccess { object, index } => {
                self.lower_scalar_index_access(object, index, &expr.ty)
            }
            IrExprKind::LitInt { .. } | IrExprKind::LitBool { .. } | IrExprKind::LitFloat { .. } => {
                self.lower_scalar_literal(expr)
            }
            IrExprKind::Unit => {
                let z = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: z, value: 0 });
                Some(z)
            }
            IrExprKind::BinOp { op, left, right } => {
                self.lower_scalar_binop(expr, op, left, right)
            }
            IrExprKind::RuntimeCall { symbol, args } => {
                let func = symbol.as_str().strip_prefix("almide_rt_prim_")?;
                self.lower_prim_call(func, args).ok().flatten()
            }
            IrExprKind::Call { .. } => self.lower_scalar_call_form(expr),
            IrExprKind::If { .. } => self.lower_scalar_if_operand(expr),
            IrExprKind::Match { .. } => self.lower_scalar_match_operand(expr),
            IrExprKind::UnOp { .. } => self.lower_scalar_unop(expr),
            IrExprKind::UnwrapOr { .. } => self.lower_scalar_unwrap_or_operand(expr),
            IrExprKind::Unwrap { .. } => self.lower_scalar_ok_payload_unwrap(expr),
            _ => None,
        }
    }

    fn lower_scalar_block_binds_then_tail(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                let mark = self.ops.len();
                let lhh = self.live_heap_handles.len();
                for st in stmts {
                    if self.lower_stmt(st).is_err() {
                        self.ops.truncate(mark);
                        self.live_heap_handles.truncate(lhh);
                        return None;
                    }
                }
                match self.lower_scalar_value(tail) {
                    Some(v) => Some(v),
                    None => {
                        self.ops.truncate(mark);
                        self.live_heap_handles.truncate(lhh);
                        None
                    }
                }
            }
            _ => None,
        }
    }

    fn lower_scalar_literal(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::LitInt { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: *value });
                Some(dst)
            }
            IrExprKind::LitBool { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: if *value { 1 } else { 0 } });
                Some(dst)
            }
            IrExprKind::LitFloat { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::ConstInt { dst, value: crate::lower::float_lit_bits(*value, &expr.ty) });
                Some(dst)
            }
            _ => None,
        }
    }

    fn lower_scalar_call_form(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                if module.as_str() == "prim" =>
            {
                self.lower_prim_call(func.as_str(), args).ok().flatten()
            }
            IrExprKind::Call { .. }
                if crate::lower::identity_int_widening_call(expr).is_some() =>
            {
                let operand = crate::lower::identity_int_widening_call(expr)?;
                self.lower_scalar_value(operand)
            }
            IrExprKind::Call { .. }
                if crate::lower::float_from_int_prim_call(expr).is_some() =>
            {
                let operand = crate::lower::float_from_int_prim_call(expr)?;
                let v = self.lower_scalar_value(operand)?;
                let dst = self.fresh_value();
                self.ops.push(Op::Prim {
                    kind: crate::PrimKind::F64FromInt,
                    dst: Some(dst),
                    args: vec![v],
                });
                Some(dst)
            }
            IrExprKind::Call { .. } if !is_heap_ty(&expr.ty) => {
                self.try_lower_scalar_call(expr, &expr.ty)
            }
            _ => None,
        }
    }

    fn lower_scalar_if_operand(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::If { cond, then, else_ } if !is_heap_ty(&expr.ty) => {
                self.try_lower_scalar_if(cond, then, else_, &expr.ty)
            }
            _ => None,
        }
    }

    pub(crate) fn lower_scalar_match_operand(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::Match { subject, arms } if !is_heap_ty(&expr.ty) => {
                if arms.iter().any(|a| {
                    matches!(a.body.kind, IrExprKind::Unwrap { .. } | IrExprKind::Try { .. })
                }) {
                    return None;
                }
                if let Some(dst) = self.try_lower_custom_variant_match(subject, arms, &expr.ty) {
                    return Some(dst);
                }
                if let Some(dst) = self.try_lower_tuple_refinement_match(subject, arms, &expr.ty) {
                    return Some(dst);
                }
                if is_heap_ty(&subject.ty) && !matches!(subject.ty, Ty::String) {
                    return self.try_lower_variant_value_match(subject, arms, &expr.ty);
                }
                let if_expr = self.desugar_match_to_if(subject, arms, &expr.ty)?;
                self.lower_scalar_arm(&if_expr)
            }
            _ => None,
        }
    }

    fn lower_scalar_unop(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::UnOp { op, operand } => {
                use almide_ir::UnOp;
                let x = self.lower_scalar_operand(operand)?;
                let dst = self.fresh_value();
                match op {
                    UnOp::NegInt => {
                        let zero = self.fresh_value();
                        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
                        self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Sub, a: zero, b: x });
                        Some(self.wrap_to_declared_width(dst, &operand.ty))
                    }
                    UnOp::NegFloat => {
                        let kind = if matches!(operand.ty, Ty::Float32) {
                            crate::PrimKind::F32Un(crate::FUnOp::Neg)
                        } else {
                            crate::PrimKind::FloatUn(crate::FUnOp::Neg)
                        };
                        self.ops.push(Op::Prim { kind, dst: Some(dst), args: vec![x] });
                        Some(dst)
                    }
                    UnOp::Not => {
                        let one = self.fresh_value();
                        self.ops.push(Op::ConstInt { dst: one, value: 1 });
                        self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Sub, a: one, b: x });
                        Some(dst)
                    }
                }
            }
            _ => None,
        }
    }

    fn lower_scalar_unwrap_or_operand(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::UnwrapOr { expr, fallback } if !is_heap_ty(&fallback.ty) => {
                self.try_lower_option_unwrap_or(expr, fallback, false)
            }
            _ => None,
        }
    }

    fn lower_scalar_ok_payload_unwrap(&mut self, expr: &IrExpr) -> Option<ValueId> {
        if matches!(&expr.kind, IrExprKind::Unwrap { .. }) && !self.bang_dies && !is_heap_ty(&expr.ty) {
            if let Ok(Some(v)) = self.lower_unwrap_by_return(expr) {
                return Some(v);
            }
        }
        if matches!(&expr.kind, IrExprKind::Unwrap { .. }) && self.unrewritten_bang_wall("operand", expr).is_some() {
            return None;
        }
        match &expr.kind {
            IrExprKind::Unwrap { expr: inner }
                if !is_heap_ty(&expr.ty) && inner.ty.is_option() =>
            {
                self.lower_scalar_option_abort_unwrap(inner)
            }
            IrExprKind::Unwrap { expr: inner }
                if !is_heap_ty(&expr.ty) && matches!(&inner.ty,
                    Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                        if a.len() == 2 && a[1] == Ty::String) =>
            {
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                if let Some(block) = self.try_lower_scalar_call(inner, &inner.ty) {
                    let h = self.fresh_value();
                    self.ops.push(Op::Prim { kind: crate::PrimKind::Handle, dst: Some(h), args: vec![block] });
                    let tagoff = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst: tagoff, value: 4 });
                    let tagaddr = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: tagaddr, op: crate::IntOp::Add, a: h, b: tagoff });
                    let tag = self.fresh_value();
                    self.ops.push(Op::Prim { kind: crate::PrimKind::Load { width: 4 }, dst: Some(tag), args: vec![tagaddr] });
                    let off = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst: off, value: 12 });
                    let addr = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off });
                    self.ops.push(Op::IfThen { cond: tag, dst: None });
                    let msgh = self.fresh_value();
                    self.ops.push(Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(msgh), args: vec![addr] });
                    self.emit_error_abort(msgh);
                    self.ops.push(Op::Else { val: None });
                    self.ops.push(Op::EndIf { val: None });
                    let payload = self.fresh_value();
                    self.ops.push(Op::Prim { kind: crate::PrimKind::Load { width: 8 }, dst: Some(payload), args: vec![addr] });
                    let split = lhh_mark.min(self.live_heap_handles.len());
                    let owned_outside = self.live_heap_handles[..split].contains(&block);
                    let owned_inside = self.live_heap_handles[split..].contains(&block);
                    self.drop_arm_locals(lhh_mark);
                    if !owned_outside && !owned_inside {
                        let op = self.drop_op_for(block);
                        self.ops.push(op);
                    }
                    return Some(payload);
                }
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                None
            }
            _ => None,
        }
    }

    pub(crate) fn int_eq_operand_ty(ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int
                | Ty::Bool
                | Ty::Int8
                | Ty::Int16
                | Ty::Int32
                | Ty::Int64
                | Ty::UInt8
                | Ty::UInt16
                | Ty::UInt32
                | Ty::UInt64
        )
    }

    pub(crate) fn int_ord_operand_ty(ty: &Ty) -> bool {
        matches!(
            ty,
            Ty::Int
                | Ty::Bool
                | Ty::Int8
                | Ty::Int16
                | Ty::Int32
                | Ty::Int64
                | Ty::UInt8
                | Ty::UInt16
                | Ty::UInt32
        )
    }

    pub(crate) fn float_operand_ty(ty: &Ty) -> bool {
        matches!(ty, Ty::Float | Ty::Float32 | Ty::Float64)
    }

    fn lower_scalar_binop(
        &mut self,
        expr: &IrExpr,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        if let Some(dst) = self.lower_scalar_binop_pow_float(expr, op, left, right) {
            return Some(dst);
        }
        if let Some(dst) = self.lower_scalar_binop_eq_family(op, left, right) {
            return Some(dst);
        }
        if let Some(dst) = self.lower_scalar_binop_cmp_and_heap_eq(op, left, right) {
            return Some(dst);
        }
        self.lower_scalar_binop_shortcircuit_or_int(op, left, right)
    }

    fn lower_scalar_binop_pow_float(
        &mut self,
        expr: &IrExpr,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        if let Some(dst) = self.lower_scalar_binop_pow(expr, op, left, right) {
            return Some(dst);
        }
        self.lower_scalar_binop_float_prim(op, left, right)
    }

    fn scalar_binop_float_prim_kind(
        op: &almide_ir::BinOp,
        is_f32: bool,
        ty: &Ty,
    ) -> Option<crate::PrimKind> {
        Self::scalar_binop_float_prim_arith_kind(op, is_f32)
            .or_else(|| Self::scalar_binop_float_prim_cmp_kind(op, is_f32, ty))
    }

    fn scalar_binop_float_prim_arith_kind(op: &almide_ir::BinOp, is_f32: bool) -> Option<crate::PrimKind> {
        use almide_ir::BinOp;
        match op {
            BinOp::AddFloat if is_f32 => Some(crate::PrimKind::F32Bin(crate::FBinOp::Add)),
            BinOp::SubFloat if is_f32 => Some(crate::PrimKind::F32Bin(crate::FBinOp::Sub)),
            BinOp::MulFloat if is_f32 => Some(crate::PrimKind::F32Bin(crate::FBinOp::Mul)),
            BinOp::DivFloat if is_f32 => Some(crate::PrimKind::F32Bin(crate::FBinOp::Div)),
            BinOp::AddFloat => Some(crate::PrimKind::FloatBin(crate::FBinOp::Add)),
            BinOp::SubFloat => Some(crate::PrimKind::FloatBin(crate::FBinOp::Sub)),
            BinOp::MulFloat => Some(crate::PrimKind::FloatBin(crate::FBinOp::Mul)),
            BinOp::DivFloat => Some(crate::PrimKind::FloatBin(crate::FBinOp::Div)),
            _ => None,
        }
    }

    fn scalar_binop_float_prim_cmp_kind(op: &almide_ir::BinOp, is_f32: bool, ty: &Ty) -> Option<crate::PrimKind> {
        Self::scalar_binop_float_prim_f32_cmp_kind(op, is_f32)
            .or_else(|| Self::scalar_binop_float_prim_f64_cmp_kind(op, ty))
    }

    fn scalar_binop_float_prim_f32_cmp_kind(op: &almide_ir::BinOp, is_f32: bool) -> Option<crate::PrimKind> {
        use almide_ir::BinOp;
        match op {
            BinOp::Lt if is_f32 => Some(crate::PrimKind::F32Cmp(crate::FCmpOp::Lt)),
            BinOp::Lte if is_f32 => Some(crate::PrimKind::F32Cmp(crate::FCmpOp::Le)),
            BinOp::Gt if is_f32 => Some(crate::PrimKind::F32Cmp(crate::FCmpOp::Gt)),
            BinOp::Gte if is_f32 => Some(crate::PrimKind::F32Cmp(crate::FCmpOp::Ge)),
            BinOp::Eq if is_f32 => Some(crate::PrimKind::F32Cmp(crate::FCmpOp::Eq)),
            BinOp::Neq if is_f32 => Some(crate::PrimKind::F32Cmp(crate::FCmpOp::Ne)),
            _ => None,
        }
    }

    fn scalar_binop_float_prim_f64_cmp_kind(op: &almide_ir::BinOp, ty: &Ty) -> Option<crate::PrimKind> {
        use almide_ir::BinOp;
        match op {
            BinOp::Lt if Self::float_operand_ty(ty) => Some(crate::PrimKind::FloatCmp(crate::FCmpOp::Lt)),
            BinOp::Lte if Self::float_operand_ty(ty) => Some(crate::PrimKind::FloatCmp(crate::FCmpOp::Le)),
            BinOp::Gt if Self::float_operand_ty(ty) => Some(crate::PrimKind::FloatCmp(crate::FCmpOp::Gt)),
            BinOp::Gte if Self::float_operand_ty(ty) => Some(crate::PrimKind::FloatCmp(crate::FCmpOp::Ge)),
            BinOp::Eq if Self::float_operand_ty(ty) => Some(crate::PrimKind::FloatCmp(crate::FCmpOp::Eq)),
            BinOp::Neq if Self::float_operand_ty(ty) => Some(crate::PrimKind::FloatCmp(crate::FCmpOp::Ne)),
            _ => None,
        }
    }

    fn lower_scalar_binop_float_prim(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        let is_f32 = matches!(left.ty, Ty::Float32);
        let fkind = Self::scalar_binop_float_prim_kind(op, is_f32, &left.ty);
        if let Some(kind) = fkind {
            let a = self.lower_scalar_value(left)?;
            let b = self.lower_scalar_value(right)?;
            let dst = self.fresh_value();
            self.ops.push(Op::Prim { kind, dst: Some(dst), args: vec![a, b] });
            return Some(dst);
        }
        None
    }

    fn lower_scalar_binop_eq_family(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        if let Some(dst) = self.lower_scalar_binop_eq_unit(op, left, right) {
            return Some(dst);
        }
        if let Some(dst) = self.lower_scalar_binop_eq_string_value(op, left, right) {
            return Some(dst);
        }
        self.lower_scalar_binop_eq_list_map(op, left, right)
    }
}

include!("calls_scalar_math.rs");
