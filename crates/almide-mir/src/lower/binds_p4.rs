impl LowerCtx {
    pub(crate) fn dup_borrowed_slot(&mut self, container_handle: ValueId, offset: u32) -> ValueId {
        use crate::{IntOp, PrimKind};
        let off = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: off, value: offset as i64 });
        let addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: container_handle, b: off });
        let borrowed = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(borrowed), args: vec![addr] });
        let owned = self.fresh_value();
        self.ops.push(Op::Dup { dst: owned, src: borrowed });
        self.live_heap_handles.push(owned);
        owned
    }

    pub(crate) fn try_lower_scalar_list_slots(&mut self, elements: &[IrExpr]) -> Option<ValueId> {
        if elements.iter().any(|e| is_heap_ty(&e.ty)) {
            return None;
        }
        let vals: Vec<ValueId> = elements
            .iter()
            .map(|e| self.lower_scalar_value(e))
            .collect::<Option<Vec<_>>>()?;
        let dst = self.fresh_value();
        self.ops.push(Op::ListLit { dst, elems: vals });
        self.materialized_lists.insert(dst);
        Some(dst)
    }

    fn seed_tuple_slot_option_result_bind(&mut self, v: ValueId, ty: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId;
        if matches!(ty, Ty::Applied(TypeConstructorId::Option, _)) {
            self.value_shapes.insert(v, crate::lower::VariantShape::Option);
            if crate::lower::is_heap_elem_list_ty(ty) {
                self.value_drops.entry(v).or_default().flat_elems = true;
            }
            return;
        }
        if crate::lower::is_result_ty(ty) {
            let shape = if Self::is_heap_ok_result(ty) {
                crate::lower::VariantShape::ResultHeapOk
            } else {
                crate::lower::VariantShape::ResultScalar
            };
            self.value_shapes.insert(v, shape);
            if crate::lower::is_heap_elem_list_ty(ty) {
                self.value_drops.entry(v).or_default().flat_elems = true;
            }
        }
    }

    pub(crate) fn try_lower_tuple_destructure(
        &mut self,
        pats: &[IrPattern],
        subject: ValueId,
        subject_ty: Option<&Ty>,
    ) -> bool {
        use crate::{IntOp, PrimKind};
        let resolve = |i: usize, pty: &Ty| -> Option<Ty> {
            if !matches!(pty, Ty::TypeVar(_) | Ty::Unknown) {
                return Some(pty.clone());
            }
            if let Some(Ty::Tuple(ts)) = subject_ty {
                if ts.len() == pats.len() && !matches!(ts[i], Ty::TypeVar(_) | Ty::Unknown) {
                    return Some(ts[i].clone());
                }
            }
            None
        };
        let heap_borrow_ok =
            self.materialized_aggregates.contains(&subject) || self.param_values.contains(&subject);
        let mut eff_tys: Vec<Option<Ty>> = vec![None; pats.len()];
        for (i, p) in pats.iter().enumerate() {
            match p {
                IrPattern::Bind { ty, .. } => {
                    let Some(eff) = resolve(i, ty) else {
                        return false;
                    };
                    if is_heap_ty(&eff) && !heap_borrow_ok {
                        return false;
                    }
                    eff_tys[i] = Some(eff);
                }
                IrPattern::Wildcard => {}
                _ => return false,
            }
        }
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subject] });
        for (i, p) in pats.iter().enumerate() {
            if let IrPattern::Bind { var, ty: _ } = p {
                let ty = eff_tys[i].as_ref().expect("validated above");
                let off = self.fresh_value();
                self.ops.push(Op::ConstInt { dst: off, value: 12 + (i as i64) * 8 });
                let addr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
                let v = self.fresh_value();
                if is_heap_ty(ty) {
                    self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v), args: vec![addr] });
                    self.param_values.insert(v);
                    if matches!(ty, Ty::Tuple(_)) || self.aggregate_field_tys(ty).is_some() {
                        self.materialized_aggregates.insert(v);
                    }
                    self.seed_tuple_slot_option_result_bind(v, ty);
                    if matches!(ty, Ty::Fn { .. }) {
                        self.closure_values.insert(v);
                    }
                } else {
                    self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(v), args: vec![addr] });
                }
                self.value_of.insert(*var, v);
            }
        }
        true
    }

    fn try_lower_record_destructure(
        &mut self,
        fields: &[almide_ir::IrFieldPattern],
        rec_ty: &Ty,
        subject: ValueId,
    ) -> bool {
        use crate::{IntOp, PrimKind};
        let Some((names, tys)) = self.aggregate_field_tys(rec_ty) else {
            return false;
        };
        let heap_borrow_ok =
            self.materialized_aggregates.contains(&subject) || self.param_values.contains(&subject);
        let mut binds: Vec<(VarId, Ty, usize)> = Vec::with_capacity(fields.len());
        for f in fields {
            let var = match &f.pattern {
                Some(IrPattern::Bind { var, .. }) => *var,
                _ => return false,
            };
            let Some(idx) = names.iter().position(|n| n.as_str() == f.name.as_str()) else {
                return false;
            };
            let fty = tys[idx].clone();
            if is_heap_ty(&fty) && !heap_borrow_ok {
                return false;
            }
            binds.push((var, fty, idx));
        }
        let h = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![subject] });
        for (var, fty, idx) in binds {
            let off = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: off, value: 12 + (idx as i64) * 8 });
            let addr = self.fresh_value();
            self.ops.push(Op::IntBinOp { dst: addr, op: IntOp::Add, a: h, b: off });
            let v = self.fresh_value();
            if is_heap_ty(&fty) {
                self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v), args: vec![addr] });
                self.param_values.insert(v);
                if matches!(fty, Ty::Tuple(_)) || self.aggregate_field_tys(&fty).is_some() {
                    self.materialized_aggregates.insert(v);
                }
            } else {
                self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(v), args: vec![addr] });
            }
            self.value_of.insert(var, v);
        }
        true
    }

    pub(crate) fn bind_pattern(
        &mut self,
        pattern: &IrPattern,
        subject: Option<ValueId>,
    ) -> Result<(), LowerError> {
        match pattern {
            IrPattern::Wildcard | IrPattern::None | IrPattern::Literal { .. } => Ok(()),
            IrPattern::Bind { var, ty } => self.bind_leaf(*var, ty, subject),
            IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
                self.bind_pattern(inner, subject)
            }
            IrPattern::Tuple { elements } if self.per_slot_subject(subject).is_some() => {
                let subj = self.per_slot_subject(subject).expect("guarded above");
                if self.try_lower_tuple_destructure(elements, subj, None) {
                    return Ok(());
                }
                self.bind_each(elements, subject)
            }
            IrPattern::Constructor { args: elements, .. }
            | IrPattern::Tuple { elements }
            | IrPattern::List { elements, rest: None } => self.bind_each(elements, subject),
            IrPattern::List { rest: Some(_), .. } => Err(LowerError::at(
                None,
                "list-rest pattern binds are outside this brick — the structural leg lowers them",
            )),
            IrPattern::As { .. } => Err(LowerError::at(
                None,
                "as-pattern binds are outside this brick — the structural leg lowers them",
            )),
            IrPattern::RecordPattern { fields, .. } => self.bind_record_fields(fields, subject),
        }
    }

    fn per_slot_subject(&self, subject: Option<ValueId>) -> Option<ValueId> {
        subject.filter(|s| {
            self.materialized_aggregates.contains(s) || self.param_values.contains(s)
        })
    }

    fn bind_leaf(
        &mut self,
        var: almide_ir::VarId,
        ty: &Ty,
        subject: Option<ValueId>,
    ) -> Result<(), LowerError> {
        let dst = self.fresh_value();
        if is_heap_ty(ty) {
            let src = subject.ok_or_else(|| {
                LowerError::Unsupported(
                    "heap pattern binding over a non-heap subject (no container to alias) not in this brick".into(),
                )
            })?;
            self.ops.push(Op::Dup { dst, src });
            self.live_heap_handles.push(dst);
        } else {
            if crate::lower::strict_values() {
                return Err(crate::lower::strict_const_wall("destructure component"));
            }
            self.ops.push(Op::Const { dst });
        }
        self.value_of.insert(var, dst);
        Ok(())
    }

    fn bind_each(
        &mut self,
        patterns: &[IrPattern],
        subject: Option<ValueId>,
    ) -> Result<(), LowerError> {
        for p in patterns {
            self.bind_pattern(p, subject)?;
        }
        Ok(())
    }

    fn bind_record_fields(
        &mut self,
        fields: &[almide_ir::IrFieldPattern],
        subject: Option<ValueId>,
    ) -> Result<(), LowerError> {
        for f in fields {
            let Some(p) = &f.pattern else {
                return Err(LowerError::Unsupported(
                    "record pattern shorthand field (no bound VarId) not in this brick".into(),
                ));
            };
            self.bind_pattern(p, subject)?;
        }
        Ok(())
    }

    pub(crate) fn try_lower_option_ctor(&mut self, value: &IrExpr, ty: &Ty) -> Option<ValueId> {
        let dst = self.try_lower_opt_tuple_and_variant_payloads(value, ty)
            .or_else(|| self.try_lower_opt_heap_general(value, ty))
            .or_else(|| self.try_lower_opt_fallback_and_none(value, ty))
            .or_else(|| self.try_lower_result_ok_heap(value, ty))
            .or_else(|| self.try_lower_result_ok_variant_ctor(value, ty))
            .or_else(|| self.try_lower_result_small_arms(value, ty))
            .or_else(|| self.try_lower_result_err_heap_ok_result(value, ty))
            .or_else(|| self.try_lower_result_err_heap_fallback(value, ty))?;
        self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(ty));
        Some(dst)
    }

}
