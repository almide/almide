impl LowerCtx {
    pub(crate) fn lower_scalar_binop_eq_unit(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if !matches!(op, BinOp::Eq | BinOp::Neq) {
            return None;
        }
        if !matches!(left.ty, Ty::Unit) || !matches!(right.ty, Ty::Unit) {
            return None;
        }
        if crate::lower::expr_contains_call(left) || crate::lower::expr_contains_call(right)
        {
            return None;
        }
        let dst = self.fresh_value();
        let value = if matches!(op, BinOp::Eq) { 1 } else { 0 };
        self.ops.push(Op::ConstInt { dst, value });
        Some(dst)
    }

    fn lower_scalar_binop_eq_string_value(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if matches!(op, BinOp::Eq | BinOp::Neq) && matches!(left.ty, Ty::String) {
            let args = [left.clone(), right.clone()];
            let eq = self
                .lower_pure_module_value_call("string", "eq", &args, &Ty::Bool)
                .ok()?;
            if matches!(op, BinOp::Eq) {
                return Some(eq);
            }
            let one = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: one, value: 1 });
            let dst = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Sub, a: one, b: eq });
            return Some(dst);
        }
        if matches!(op, BinOp::Eq | BinOp::Neq) && crate::lower::is_value_ty(&left.ty) {
            let args = [left.clone(), right.clone()];
            let eq = self
                .lower_pure_module_value_call("value", "eq", &args, &Ty::Bool)
                .ok()?;
            if matches!(op, BinOp::Eq) {
                return Some(eq);
            }
            let one = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: one, value: 1 });
            let dst = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Sub, a: one, b: eq });
            return Some(dst);
        }
        None
    }

    fn lower_scalar_binop_eq_list_map(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        if let Some(dst) = self.lower_scalar_binop_eq_list(op, left, right) {
            return Some(dst);
        }
        self.lower_scalar_binop_eq_map_set(op, left, right)
    }

    fn list_eq_call_variant(es: &[Ty]) -> Option<&'static str> {
        if es.len() != 1 {
            return None;
        }
        if matches!(es[0], Ty::Int) {
            return Some("eq_int");
        }
        if matches!(es[0], Ty::String) {
            return Some("eq_str");
        }
        if crate::lower::is_value_ty(&es[0]) {
            return Some("eq_value");
        }
        if matches!(es[0], Ty::Float) {
            return Some("eq_float");
        }
        if matches!(es[0], Ty::Bool) {
            return Some("eq_bool");
        }
        None
    }

    fn lower_scalar_binop_eq_list(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if matches!(op, BinOp::Eq | BinOp::Neq) {
            if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, es) =
                &left.ty
            {
                let variant = Self::list_eq_call_variant(es);
                if let Some(v) = variant {
                    let args = [left.clone(), right.clone()];
                    let eq = self
                        .lower_pure_module_value_call("list", v, &args, &Ty::Bool)
                        .ok()?;
                    if matches!(op, BinOp::Eq) {
                        return Some(eq);
                    }
                    let one = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst: one, value: 1 });
                    let dst = self.fresh_value();
                    self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Sub, a: one, b: eq });
                    return Some(dst);
                }
            }
        }
        None
    }

    pub(crate) fn map_set_eq_module_name(ty: &Ty) -> Option<&'static str> {
        let is_set_str = matches!(ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Set, a)
                if a.len() == 1 && matches!(a[0], Ty::String));
        let is_map_skv = matches!(ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, a)
                if a.len() == 2 && matches!(a[0], Ty::String) && !crate::lower::is_heap_ty(&a[1]));
        let admitted = crate::lower::is_map_ivh_ty(ty)
            || crate::lower::is_map_hval_ty(ty)
            || is_map_skv
            || is_set_str;
        if !admitted {
            return crate::lower::scalar_core_eq_module(ty);
        }
        Some(if is_set_str { "set" } else { "map" })
    }

    fn lower_scalar_binop_eq_map_set(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if !matches!(op, BinOp::Eq | BinOp::Neq) {
            return None;
        }
        let module = Self::map_set_eq_module_name(&left.ty)?;
        let args = [left.clone(), right.clone()];
        let eq = self.lower_pure_module_value_call(module, "eq", &args, &Ty::Bool).ok()?;
        if matches!(op, BinOp::Eq) {
            return Some(eq);
        }
        let one = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one, value: 1 });
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Sub, a: one, b: eq });
        Some(dst)
    }

    fn lower_scalar_binop_string_cmp(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if !(matches!(op, BinOp::Lt | BinOp::Lte | BinOp::Gt | BinOp::Gte) && matches!(left.ty, Ty::String)) {
            return None;
        }
        let args = [left.clone(), right.clone()];
        let cmp = self.lower_pure_module_value_call("string", "cmp", &args, &Ty::Int).ok()?;
        let zero = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
        let iop = match op {
            BinOp::Lt => crate::IntOp::Lt,
            BinOp::Lte => crate::IntOp::Le,
            BinOp::Gt => crate::IntOp::Gt,
            _ => crate::IntOp::Ge,
        };
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op: iop, a: cmp, b: zero });
        Some(dst)
    }

    fn lower_scalar_binop_heap_eq(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if !(matches!(op, BinOp::Eq | BinOp::Neq) && is_heap_ty(&left.ty)) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        if let Some(eq) = self.lower_heap_eq_typed_materialized(left, right, &left.ty) {
            if matches!(op, BinOp::Eq) {
                return Some(eq);
            }
            let one = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: one, value: 1 });
            let dst = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst, op: crate::IntOp::Sub, a: one, b: eq });
            return Some(dst);
        }
        self.ops.truncate(ops_mark);
        self.live_heap_handles.truncate(lhh_mark);
        None
    }

    fn lower_scalar_binop_cmp_and_heap_eq(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        self.lower_scalar_binop_string_cmp(op, left, right)
            .or_else(|| self.lower_scalar_binop_heap_eq(op, left, right))
    }

    fn lower_scalar_binop_shortcircuit_or_int(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if matches!(op, BinOp::And | BinOp::Or) && matches!(left.ty, Ty::Bool) {
            return self.lower_scalar_binop_shortcircuit(op, left, right);
        }
        self.lower_scalar_binop_int_fallback(op, left, right)
    }

    fn lower_scalar_binop_shortcircuit(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        if !(matches!(op, BinOp::And | BinOp::Or) && matches!(left.ty, Ty::Bool)) {
            return None;
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let bindings = self.value_of.clone();
        let lowered = self.try_lower_scalar_binop_shortcircuit_body(op, left, right);
        let rebound = bindings.iter().any(|(v, val)| self.value_of.get(v) != Some(val));
        if lowered.is_some() && !rebound {
            return lowered;
        }
        self.ops.truncate(ops_mark);
        self.live_heap_handles.truncate(lhh_mark);
        self.value_of = bindings;
        lowered?;
        let lit = |value: bool| IrExpr { kind: IrExprKind::LitBool { value }, ty: Ty::Bool, span: None, def_id: None };
        let (then, else_) = if matches!(op, BinOp::And) {
            (Box::new(right.clone()), Box::new(lit(false)))
        } else {
            (Box::new(lit(true)), Box::new(right.clone()))
        };
        let branch = IrExpr { kind: IrExprKind::If { cond: Box::new(left.clone()), then, else_ }, ty: Ty::Bool, span: right.span, def_id: None };
        self.lower_scalar_operand(&branch)
    }

    fn try_lower_scalar_binop_shortcircuit_body(
        &mut self,
        op: &almide_ir::BinOp,
        left: &IrExpr,
        right: &IrExpr,
    ) -> Option<ValueId> {
        use almide_ir::BinOp;
        let lhs = self.lower_scalar_operand(left)?;
        let dst = self.fresh_value();
        self.ops.push(Op::IfThen { cond: lhs, dst: Some(dst) });
        let then_val = if matches!(op, BinOp::And) {
            self.lower_scalar_operand(right)?
        } else {
            let t = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: t, value: 1 });
            t
        };
        self.ops.push(Op::Else { val: Some(then_val) });
        let else_val = if matches!(op, BinOp::And) {
            let f = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: f, value: 0 });
            f
        } else {
            self.lower_scalar_operand(right)?
        };
        self.ops.push(Op::EndIf { val: Some(else_val) });
        Some(dst)
    }

}
