impl LowerCtx {
    fn region_prim_kind(&self, func: &str) -> Option<crate::PrimKind> {
        if matches!(func, "budget_enter" | "budget_exhausted" | "budget_exit" | "budget_spend") {
            crate::charge_probe::note_budget_used();
            return Some(match func {
                "budget_enter" => crate::PrimKind::BudgetEnter,
                "budget_exhausted" => crate::PrimKind::BudgetExhausted,
                "budget_spend" => crate::PrimKind::BudgetSpend,
                _ => crate::PrimKind::BudgetExit,
            });
        }
        if matches!(func, "timeout_enter" | "timeout_exit" | "timeout_hit") {
            crate::charge_probe::note_timeout_used();
            return Some(match func {
                "timeout_enter" => crate::PrimKind::TimeoutEnter,
                "timeout_hit" => crate::PrimKind::TimeoutHit,
                _ => crate::PrimKind::TimeoutExit,
            });
        }
        let step = crate::RaceStep::named(func)?;
        crate::charge_probe::note_timeout_used();
        Some(crate::PrimKind::Race(step))
    }

    fn lower_declared_prim(
        &mut self,
        func: &str,
        args: &[IrExpr],
        op: crate::prim_ops::PrimOp,
        span: Option<almide_ir::Span>,
    ) -> Result<Option<ValueId>, LowerError> {
        use crate::prim_ops::PrimOp;
        use crate::PrimKind;
        match op {
            PrimOp::Addr => self.emit_prim_call(func, args, PrimKind::Handle),
            PrimOp::Abort => self.emit_prim_call(func, args, PrimKind::Die),
            PrimOp::Load { width } => self.emit_prim_call(func, args, PrimKind::Load { width }),
            PrimOp::LoadRef => self.emit_prim_call(func, args, PrimKind::LoadHandle),
            PrimOp::Store { width } => self.emit_prim_call(func, args, PrimKind::Store { width }),
            PrimOp::Direct(kind) => self.emit_prim_call(func, args, kind),
            PrimOp::Int(int_op) => self.emit_prim_bitop(func, int_op, args, span),
            PrimOp::Alloc(block) => self.emit_prim_alloc(func, args, block, span),
            PrimOp::StoreOwned => self.emit_prim_store_owned(func, args, span),
            PrimOp::Rc { .. } | PrimOp::Ptr | PrimOp::Host => Err(LowerError::at(
                span,
                format!("prim.{func} ({op:?}) is not lowered to MIR on this path"),
            )),
        }
    }

    fn emit_prim_bitop(
        &mut self,
        func: &str,
        op: crate::IntOp,
        args: &[IrExpr],
        span: Option<almide_ir::Span>,
    ) -> Result<Option<ValueId>, LowerError> {
        let [a, b] = args else {
            return Err(LowerError::at(span, format!("prim.{func} takes two operands")));
        };
        let operand = |s: &mut Self, e: &IrExpr| {
            s.lower_scalar_value(e)
                .ok_or_else(|| LowerError::at(e.span, format!("prim.{func} operand is not a lowerable scalar")))
        };
        let a = operand(self, a)?;
        let b = operand(self, b)?;
        let dst = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst, op, a, b });
        Ok(Some(dst))
    }

    fn emit_prim_alloc(
        &mut self,
        func: &str,
        args: &[IrExpr],
        block: crate::prim_ops::AllocBlock,
        span: Option<almide_ir::Span>,
    ) -> Result<Option<ValueId>, LowerError> {
        use crate::prim_ops::AllocBlock;
        let len = args
            .first()
            .and_then(|a| self.lower_scalar_value(a))
            .ok_or_else(|| LowerError::at(span, format!("prim.{func} length is not a lowerable scalar")))?;
        let init = match block {
            AllocBlock::Bytes => crate::Init::DynStr { len },
            AllocBlock::Slots => crate::Init::DynList { len },
            AllocBlock::OwnedSlots => crate::Init::DynListStr { len },
        };
        let dst = self.fresh_value();
        self.ops.push(Op::Alloc { dst, repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }, init });
        if block == AllocBlock::OwnedSlots {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
        Ok(Some(dst))
    }

    fn emit_prim_store_owned(
        &mut self,
        func: &str,
        args: &[IrExpr],
        span: Option<almide_ir::Span>,
    ) -> Result<Option<ValueId>, LowerError> {
        use crate::PrimKind;
        let [addr, piece] = args else {
            return Err(LowerError::at(span, format!("prim.{func} takes a slot address and a value")));
        };
        let addr = self
            .lower_scalar_value(addr)
            .ok_or_else(|| LowerError::at(addr.span, format!("prim.{func} slot address is not a lowerable scalar")))?;
        let IrExprKind::Var { id } = &piece.kind else {
            return Err(LowerError::at(piece.span, format!("prim.{func} piece must be a heap variable (to consume)")));
        };
        let piece = self.value_for(*id)?;
        let handle = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(handle), args: vec![piece] });
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![addr, handle] });
        self.ops.push(Op::Consume { v: piece });
        self.live_heap_handles.retain(|h| *h != piece);
        Ok(None)
    }

    fn lower_prim_call_one_arg(&mut self, func: &str, a: &IrExpr, kind: crate::PrimKind) -> Result<ValueId, LowerError> {
        use crate::PrimKind;
        if matches!(kind, PrimKind::Handle) {
            if let IrExprKind::LitStr { value } = &a.kind {
                let dst = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst,
                    repr: repr_of(&a.ty)?,
                    init: crate::Init::Str(value.clone()),
                });
                self.live_heap_handles.push(dst);
                return Ok(dst);
            }
            if matches!(
                &a.kind,
                IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. }
                    | IrExprKind::StringInterp { .. }
            ) {
                let obj = match &a.kind {
                    IrExprKind::BinOp { .. } => self.try_lower_concat_str(a),
                    IrExprKind::StringInterp { parts } => self.try_lower_string_interp(parts),
                    _ => unreachable!(),
                };
                if let Some(obj) = obj {
                    self.live_heap_handles.push(obj);
                    return Ok(obj);
                }
            }
        }
        self.lower_scalar_value(a).ok_or_else(|| {
            LowerError::Unsupported(format!("prim.{func} argument is not a lowerable scalar/handle"))
        })
    }

    fn emit_prim_call(&mut self, func: &str, args: &[IrExpr], kind: crate::PrimKind) -> Result<Option<ValueId>, LowerError> {
        use crate::PrimKind;
        let mut lowered = Vec::with_capacity(args.len());
        for a in args {
            lowered.push(self.lower_prim_call_one_arg(func, a, kind)?);
        }
        let dst = if matches!(kind, PrimKind::Die | PrimKind::Store { .. }) {
            None
        } else {
            Some(self.fresh_value())
        };
        if let (PrimKind::LoadHandle, Some(d)) = (kind, dst) {
            self.param_values.insert(d);
        }
        self.ops.push(Op::Prim { kind, dst, args: lowered });
        Ok(dst)
    }

    fn seed_call_arg_heap_drop_route(&mut self, dst: ValueId, ty: &Ty) {
        if crate::lower::is_res_fs_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("res_fs".to_string());
            return;
        }
        if crate::lower::is_res_lenlist_str_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("res_lsl".to_string());
            return;
        }
        if crate::lower::is_result_listval_ty(ty) {
            self.value_drops.entry(dst).or_default().value_result_list = true;
            return;
        }
        if let Some(df) = self.variant_pair_result_drop_fn(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(format!("resrec:{df}"));
            return;
        }
        if crate::lower::is_list_list_str_ty(ty) {
            self.value_drops.entry(dst).or_default().list_list_str = true;
            return;
        }
        if let Some(n) = crate::lower::anon_tuple_list_route(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(n);
            return;
        }
        if crate::lower::is_list_str_str_ty(ty) {
            self.value_drops.entry(dst).or_default().str_str_elems = true;
            return;
        }
        if crate::lower::is_lenlist_list_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("list_lenlist".to_string());
            return;
        }
        if crate::lower::is_map_fn_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_mclo".to_string());
            return;
        }
        self.seed_call_arg_map_drop_route(dst, ty);
    }

    fn seed_call_arg_map_drop_route(&mut self, dst: ValueId, ty: &Ty) {
        if let Some(hname) = self.map_named_value_drop(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(hname);
            return;
        }
        if crate::lower::is_map_msv_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_msv".to_string());
            return;
        }
        if crate::lower::is_map_mlo_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_mlo".to_string());
            return;
        }
        if crate::lower::is_map_hval_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_hval".to_string());
            return;
        }
        if crate::lower::is_map_ivh_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_ivh".to_string());
            return;
        }
        if let Some(rname) = match ty {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 =>
            {
                self.record_or_anon_drop_type_name(&a[0])
            }
            _ => None,
        }  {
            self.value_drops.entry(dst).or_default().named_route = Some(format!("list_{rname}"));
            return;
        }
        if matches!(ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, a)
                if a.len() == 2 && matches!(a[0], Ty::String) && !is_heap_ty(&a[1]))
        {
            self.value_drops.entry(dst).or_default().flat_elems = true;
            return;
        }
        if crate::lower::is_heap_elem_list_ty(ty) {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
    }

    pub(crate) fn materialized_call_arg(&mut self, dst: ValueId, repr: Repr, ty: &Ty) -> CallArg {
        if repr.is_heap() {
            self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(ty));
            self.live_heap_handles.push(dst);
            self.seed_call_arg_heap_drop_route(dst, ty);
            if crate::lower::is_value_ty(ty) {
                self.value_handles.insert(dst);
            }
            if let Some((_, tys)) = self.aggregate_field_tys(ty) {
                let heap_slots: Vec<usize> =
                    (0..tys.len()).filter(|&i| is_heap_ty(&tys[i])).collect();
                self.record_masks.insert(dst, heap_slots);
                if let Some(name) = self.record_drop_type_name(ty) {
                    self.value_drops.entry(dst).or_default().named_route = Some(name);
                }
            }
            CallArg::Handle(dst)
        } else {
            CallArg::Scalar(dst)
        }
    }
}
