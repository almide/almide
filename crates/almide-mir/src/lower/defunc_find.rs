fn defunc_find_elem_ty(xs: &IrExpr, params: &[(VarId, Ty)], result_ty: &Ty) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    if params.len() != 1 {
        return None;
    }
    let Ty::Applied(TypeConstructorId::List, a) = &xs.ty else { return None };
    if a.len() != 1 {
        return None;
    }
    let elem_ty = a[0].clone();
    if !matches!(result_ty, Ty::Applied(TypeConstructorId::Option, r) if r.len() == 1) {
        return None;
    }
    let two_level = matches!(&elem_ty, Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _))
        || crate::lower::is_list_list_str_ty(&Ty::Applied(
            TypeConstructorId::List,
            vec![elem_ty.clone()].into(),
        ));
    (!two_level).then_some(elem_ty)
}

impl LowerCtx {
    fn try_lower_defunc_find(
        &mut self,
        xs: &IrExpr,
        params: &[(VarId, Ty)],
        body: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        use crate::PrimKind;
        
        let elem_ty = defunc_find_elem_ty(xs, params, result_ty)?;
        let elem_heap = is_heap_ty(&elem_ty);
        let list_v = match self.lower_call_args(std::slice::from_ref(xs)).ok()?.into_iter().next()? {
            CallArg::Handle(v) => v,
            _ => return None,
        };
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
        let len_v = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });

        let one_len = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_len, value: 1 });
        let opt = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: opt,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: one_len },
        });
        if !elem_heap {
            crate::option_blocks::record(&self.fn_name, opt);
        }
        let oh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(oh), args: vec![opt] });
        let zero = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: zero, value: 0 });
        let len_addr = self.load_addr(oh, 4);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 4 }, dst: None, args: vec![len_addr, zero] });

        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: cond_v, op: IntOp::Lt, a: i_v, b: len_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });

        let i8_v = self.fresh_value();
        let eight = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: eight, value: 8 });
        self.ops.push(Op::IntBinOp { dst: i8_v, op: IntOp::Mul, a: i_v, b: eight });
        let src_base = self.load_addr(h, 12);
        let src_addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: src_addr, op: IntOp::Add, a: src_base, b: i8_v });
        let elem = self.fresh_value();
        let read_kind = if elem_heap { PrimKind::LoadHandle } else { PrimKind::Load { width: 8 } };
        self.ops.push(Op::Prim { kind: read_kind, dst: Some(elem), args: vec![src_addr] });
        self.value_of.insert(params[0].0, elem);
        if elem_heap {
            self.param_values.insert(elem);
            if matches!(&elem_ty, Ty::Tuple(_)) || self.aggregate_field_tys(&elem_ty).is_some() {
                self.materialized_aggregates.insert(elem);
            }
            self.seed_variant_param(elem, &elem_ty);
        }

        let pred = self.lower_heap_result_cond(body)?;

        self.ops.push(Op::IfThen { cond: pred, dst: None });
        let slot_addr = self.load_addr(oh, 12);
        if elem_heap {
            let dup = self.fresh_value();
            self.ops.push(Op::Dup { dst: dup, src: elem });
            let ph = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(ph), args: vec![dup] });
            self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![slot_addr, ph] });
            self.ops.push(Op::Consume { v: dup });
        } else {
            self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![slot_addr, elem] });
        }
        let one_tag = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_tag, value: 1 });
        let len_addr2 = self.load_addr(oh, 4);
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 4 }, dst: None, args: vec![len_addr2, one_tag] });
        self.ops.push(Op::Else { val: None });
        self.ops.push(Op::EndIf { val: None });

        let not_pred = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: not_pred, op: IntOp::Sub, a: one_v, b: pred });
        self.ops.push(Op::LoopBreakUnless { cond: not_pred });
        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);

        if let Some(rn) = self.record_or_anon_drop_type_name(&elem_ty) {
            self.value_drops.entry(opt).or_default().named_route = Some(format!("optrec:{rn}"));
        } else if elem_heap {
            self.value_drops.entry(opt).or_default().flat_elems = true;
        }
        self.materialized_lists.insert(opt);
        Some(opt)
    }

    fn lower_owned_str_sublist(&mut self, leaf: &IrExpr) -> Option<ValueId> {
        let v = match &leaf.kind {
            IrExprKind::List { .. } => self.try_lower_str_list_literal(leaf)?,
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, .. } => {
                self.try_lower_concat_list(leaf)?
            }
            IrExprKind::UnwrapOr { expr, fallback } => {
                self.try_lower_option_unwrap_or(expr, fallback, true)?
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let lowered = self.lower_call_args(args).ok()?;
                let repr = repr_of(&leaf.ty).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(dst),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(repr),
                });
                if crate::lower::is_list_list_str_ty(&leaf.ty) {
                    self.value_drops.entry(dst).or_default().list_list_str = true;
                } else {
                    self.value_drops.entry(dst).or_default().flat_elems = true;
                }
                dst
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                let dst = self
                    .lower_pure_module_value_call(module.as_str(), func.as_str(), args, &leaf.ty)
                    .ok()?;
                if crate::lower::is_list_list_str_ty(&leaf.ty) {
                    self.value_drops.entry(dst).or_default().list_list_str = true;
                } else {
                    self.value_drops.entry(dst).or_default().flat_elems = true;
                }
                dst
            }
            _ => return None,
        };
        if !self.live_heap_handles.contains(&v) {
            self.live_heap_handles.push(v);
        }
        Some(v)
    }

    fn lower_owned_str_payload(&mut self, expr: &IrExpr) -> Option<ValueId> {
        match &expr.kind {
            IrExprKind::LitStr { value } => {
                let dst = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init: crate::Init::Str(value.clone()),
                });
                Some(dst)
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. } => self.try_lower_concat_str(expr),
            IrExprKind::StringInterp { parts } => self.try_lower_string_interp(parts),
            IrExprKind::Var { id } => {
                let src = self.value_for(*id).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::Dup { dst, src });
                Some(dst)
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let lowered = self.lower_call_args(args).ok()?;
                let repr = repr_of(&expr.ty).ok()?;
                let dst = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(dst),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(repr),
                });
                Some(dst)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                self.lower_pure_module_value_call(module.as_str(), func.as_str(), args, &expr.ty).ok()
            }
            IrExprKind::UnwrapOr { expr: inner, fallback } => {
                self.try_lower_option_unwrap_or(inner, fallback, false)
            }
            _ => None,
        }
    }

    fn materialize_str_singleton(&mut self, piece: ValueId) -> ValueId {
        use crate::PrimKind;
        let one = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one, value: 1 });
        let obj = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst: obj,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynListStr { len: one },
        });
        let oh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(oh), args: vec![obj] });
        let twelve = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: twelve, value: 12 });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: oh, b: twelve });
        let ph = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(ph), args: vec![piece] });
        self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![addr, ph] });
        self.ops.push(Op::Consume { v: piece });
        self.live_heap_handles.retain(|h| *h != piece);
        self.value_drops.entry(obj).or_default().flat_elems = true;
        self.live_heap_handles.push(obj);
        obj
    }

    fn append_owned_sub_to_acc(&mut self, sub: ValueId, acc: ValueId, arm_mark: usize) -> Option<()> {
        let new = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(new),
            name: "__list_concat_rc".to_string(),
            args: vec![CallArg::Handle(acc), CallArg::Handle(sub)],
            result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }),
        });
        if self.value_drops.get(&acc).is_some_and(|d| d.list_list_str) {
            self.value_drops.entry(new).or_default().list_list_str = true;
        } else {
            self.value_drops.entry(new).or_default().flat_elems = true;
        }
        let drop_acc = self.drop_op_for(acc);
        self.ops.push(drop_acc);
        self.ops.push(Op::SetLocal { local: acc, src: new });
        self.drop_arm_locals(arm_mark);
        Some(())
    }

    pub(crate) fn load_addr(&mut self, base: ValueId, offset: i64) -> ValueId {
        let off = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: off, value: offset });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: base, b: off });
        addr
    }
}
