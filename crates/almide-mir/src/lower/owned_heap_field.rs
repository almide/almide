impl LowerCtx {
    fn track_owned_field(&mut self, obj: ValueId) -> Option<ValueId> {
        if !self.live_heap_handles.contains(&obj) {
            self.live_heap_handles.push(obj);
        }
        Some(obj)
    }

    pub(crate) fn lower_owned_heap_field(&mut self, expr: &IrExpr) -> Option<ValueId> {
        if let Some(v) = self.lower_owned_heap_field_leaf(expr) { return v; }
        if let Some(v) = self.lower_owned_heap_field_aggregate(expr) { return v; }
        if let Some(v) = self.lower_owned_heap_field_call(expr) { return v; }
        None
    }

    fn lower_owned_heap_field_leaf(&mut self, expr: &IrExpr) -> Option<Option<ValueId>> {
        use almide_ir::BinOp;
        Some(match &expr.kind {
            IrExprKind::LitStr { value: s } => {
                let obj = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: obj,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init: crate::Init::Str(s.clone()),
                });
                self.live_heap_handles.push(obj);
                Some(obj)
            }
            IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => {
                let obj = self.try_lower_concat_str(expr)?;
                self.track_owned_field(obj)
            }
            IrExprKind::BinOp { op: BinOp::ConcatList, .. } => {
                let obj = self.try_lower_concat_list(expr)?;
                self.track_owned_field(obj)
            }
            IrExprKind::StringInterp { parts } => {
                let obj = self.try_lower_string_interp(parts)?;
                self.track_owned_field(obj)
            }
            IrExprKind::Lambda { params, body, .. } => {
                let blk = self.lift_lambda(params, body, &expr.ty)?;
                self.track_owned_field(blk)
            }
            IrExprKind::OptionSome { .. } | IrExprKind::OptionNone
                if crate::lower::lenlist_elem_class(&expr.ty)
                    == Some(crate::lower::CtorElemClass::Flat) =>
            {
                let obj = self.try_lower_option_ctor(expr, &expr.ty)?;
                self.track_owned_field(obj)
            }
            IrExprKind::Var { id } => {
                let src = match self.value_or_global(*id) {
                    Ok(v) => v,
                    Err(e) => {
                        crate::trace::trace("ALMIDE_DBG_ELEM", || {
                            format!("[heap-field] Var {id:?} value_or_global declined: {e:?}")
                        });
                        return None;
                    }
                };
                let dup = self.fresh_value();
                self.ops.push(Op::Dup { dst: dup, src });
                self.live_heap_handles.push(dup);
                Some(dup)
            }
            IrExprKind::Member { object, field } => {
                let offset = self.aggregate_field_offset_any(&object.ty, field.as_str())?;
                let h = self.resolve_aggregate_container_handle(object)?;
                Some(self.dup_borrowed_slot(h, offset))
            }
            IrExprKind::TupleIndex { object, index } => {
                let offset = self.aggregate_index_offset_any(&object.ty, *index)?;
                let h = self.resolve_aggregate_container_handle(object)?;
                Some(self.dup_borrowed_slot(h, offset))
            }
            IrExprKind::IndexAccess { .. } if matches!(expr.ty, Ty::String)
                || (crate::lower::owned_tco_slots() && is_heap_ty(&expr.ty)) => {
                let b = self.try_lower_heap_field_borrow(expr)?;
                let dup = self.fresh_value();
                self.ops.push(Op::Dup { dst: dup, src: b });
                self.live_heap_handles.push(dup);
                Some(dup)
            }
            _ => return None,
        })
    }

    fn lower_owned_heap_field_aggregate(&mut self, expr: &IrExpr) -> Option<Option<ValueId>> {
        Some(match &expr.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                return self.lower_named_call_heap_field(expr, name.as_str(), args);
            }
            IrExprKind::Record { name: Some(ctor), .. }
                if self.variant_layouts.is_ctor_for(ctor.as_str(), &expr.ty) =>
            {
                let obj = self.try_lower_variant_ctor(expr)?;
                self.track_owned_field(obj)
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                let obj = self
                    .lower_pure_module_value_call(module.as_str(), func.as_str(), args, &expr.ty)
                    .ok()?;
                self.track_owned_field(obj)
            }
            IrExprKind::List { elements } => {
                return self.lower_list_literal_heap_field(expr, elements);
            }
            IrExprKind::Tuple { elements }
                if crate::lower::is_anon_tuple_list_elem(&expr.ty) =>
            {
                let obj = self.try_lower_tuple_construct(elements)?;
                self.record_masks.remove(&obj);
                self.value_drops.entry(obj).or_default().named_route =
                    Some(crate::lower::anon_tuple_drop_name(&expr.ty));
                self.track_owned_field(obj)
            }
            IrExprKind::Tuple { elements } if self.is_flat_heap_pair_ty(&expr.ty) => {
                self.build_tracked_tuple(elements)?
            }
            IrExprKind::Tuple { elements } if is_str_closure_pair_ty(&expr.ty) => {
                self.build_tracked_tuple(elements)?
            }
            IrExprKind::Tuple { elements } if self.is_flat_heap_scalar_pair_ty(&expr.ty) => {
                self.build_tracked_tuple(elements)?
            }
            IrExprKind::Tuple { elements } if self.is_scalar_flat_heap_pair_ty(&expr.ty) => {
                self.build_tracked_tuple(elements)?
            }
            IrExprKind::Tuple { elements } if is_value_scalar_pair_ty(&expr.ty) => {
                let obj = self.try_lower_tuple_construct(elements)?;
                self.record_masks.remove(&obj);
                self.value_drops.entry(obj).or_default().named_route = Some("value_tuple".to_string());
                self.track_owned_field(obj)
            }
            _ => return None,
        })
    }

    fn lower_named_call_heap_field(
        &mut self,
        expr: &IrExpr,
        name: &str,
        args: &[IrExpr],
    ) -> Option<Option<ValueId>> {
        Some({
                if self.variant_layouts.is_ctor_for(name, &expr.ty) {
                    let obj = self.try_lower_variant_ctor(expr)?;
                    if !self.live_heap_handles.contains(&obj) {
                        self.live_heap_handles.push(obj);
                    }
                    return Some(Some(obj));
                }
                let lowered = self.lower_call_args(args).ok()?;
                let repr = repr_of(&expr.ty).ok()?;
                let obj = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(obj),
                    name: name.to_string(),
                    args: lowered,
                    result: Some(repr),
                });
                self.live_heap_handles.push(obj);
                Some(obj)
        })
    }

    fn lower_list_literal_heap_field(
        &mut self,
        expr: &IrExpr,
        elements: &[IrExpr],
    ) -> Option<Option<ValueId>> {
        Some({
                use almide_lang::types::constructor::TypeConstructorId;
                let scalar_list = matches!(&expr.ty,
                    Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && !is_heap_ty(&a[0]));
                if !scalar_list && !elements.is_empty() {
                    if let Some(obj) = self.try_lower_record_list_literal(expr) {
                        return Some(Some(obj));
                    }
                    if let Some(obj) = self.try_lower_str_list_literal(expr) {
                        self.live_heap_handles.push(obj);
                        return Some(Some(obj));
                    }
                    return Some(None);
                }
                let obj = self.try_lower_scalar_list_slots(elements)?;
                self.live_heap_handles.push(obj);
                Some(obj)
        })
    }

    fn build_tracked_tuple(&mut self, elements: &[IrExpr]) -> Option<Option<ValueId>> {
        let obj = self.try_lower_tuple_construct(elements)?;
        if !self.live_heap_handles.contains(&obj) {
            self.live_heap_handles.push(obj);
        }
        Some(Some(obj))
    }

    fn is_flat_heap_pair_ty(&self, ty: &Ty) -> bool {
        matches!(ty,
            Ty::Tuple(tys) if tys.len() == 2
                && is_heap_ty(&tys[0]) && is_heap_ty(&tys[1])
                && self.is_flat_heap_tuple_slot(&tys[0])
                && self.is_flat_heap_tuple_slot(&tys[1]))
    }

    fn is_flat_heap_scalar_pair_ty(&self, ty: &Ty) -> bool {
        matches!(ty,
            Ty::Tuple(tys) if tys.len() == 2 && is_heap_ty(&tys[0]) && !is_heap_ty(&tys[1])
                && self.is_flat_heap_tuple_slot(&tys[0]))
    }

    fn is_scalar_flat_heap_pair_ty(&self, ty: &Ty) -> bool {
        matches!(ty,
            Ty::Tuple(tys) if tys.len() == 2 && !is_heap_ty(&tys[0]) && is_heap_ty(&tys[1])
                && self.is_flat_heap_tuple_slot(&tys[1]))
    }
}

fn is_str_closure_pair_ty(ty: &Ty) -> bool {
    matches!(ty,
        Ty::Tuple(tys) if tys.len() == 2
            && matches!(tys[0], Ty::String) && matches!(tys[1], Ty::Fn { .. }))
}

fn is_value_scalar_pair_ty(ty: &Ty) -> bool {
    matches!(ty,
        Ty::Tuple(tys) if tys.len() == 2
            && crate::lower::is_value_ty(&tys[0]) && !is_heap_ty(&tys[1]))
}

impl LowerCtx {
    fn lower_owned_heap_field_call(&mut self, expr: &IrExpr) -> Option<Option<ValueId>> {
        match &expr.kind {
            IrExprKind::EmptyMap
            | IrExprKind::MapLiteral { .. }
            | IrExprKind::Record { .. }
            | IrExprKind::Tuple { .. }
            | IrExprKind::SpreadRecord { .. } => self.lower_owned_heap_field_construct(expr),
            _ => self.lower_owned_heap_field_branch_or_call(expr),
        }
    }

    fn lower_owned_heap_field_construct(&mut self, expr: &IrExpr) -> Option<Option<ValueId>> {
        Some(match &expr.kind {
            IrExprKind::EmptyMap => {
                let obj = self.try_lower_scalar_list_slots(&[])?;
                self.live_heap_handles.push(obj);
                Some(obj)
            }
            IrExprKind::MapLiteral { entries } if entries.is_empty() => {
                let obj = self.try_lower_scalar_list_slots(&[])?;
                self.live_heap_handles.push(obj);
                Some(obj)
            }
            IrExprKind::Record { .. }
                if self.record_or_anon_drop_type_name(&expr.ty).is_some() =>
            {
                let obj = self.try_lower_record_construct(expr)?;
                if let Some(name) = self.record_or_anon_drop_type_name(&expr.ty) {
                    self.value_drops.entry(obj).or_default().named_route = Some(name);
                }
                self.track_owned_field(obj)
            }
            IrExprKind::Tuple { elements }
                if crate::lower::owned_tco_slots() && elements.iter().any(|e| is_heap_ty(&e.ty)) =>
            {
                self.build_tracked_tuple(elements)?
            }
            IrExprKind::Record { .. } | IrExprKind::Tuple { .. } => {
                return self.lower_scalar_only_aggregate_field(expr);
            }
            IrExprKind::SpreadRecord { .. } => {
                let obj = self.try_lower_spread_record_construct(expr)?;
                if let Some(name) = self.record_or_anon_drop_type_name(&expr.ty) {
                    self.record_masks.remove(&obj);
                    self.value_drops.entry(obj).or_default().named_route = Some(name);
                }
                self.track_owned_field(obj)
            }
            _ => return None,
        })
    }

    fn lower_scalar_only_aggregate_field(&mut self, expr: &IrExpr) -> Option<Option<ValueId>> {
        let scalar_only = self
            .aggregate_field_tys(&expr.ty)
            .is_some_and(|(_, tys)| tys.iter().all(|t| !is_heap_ty(t)));
        if !scalar_only {
            return Some(None);
        }
        let obj = match &expr.kind {
            IrExprKind::Record { .. } => self.try_lower_scalar_record_construct(expr)?,
            IrExprKind::Tuple { elements } => self.try_lower_scalar_tuple_construct(elements)?,
            _ => return None,
        };
        self.live_heap_handles.push(obj);
        Some(Some(obj))
    }

    fn lower_owned_heap_field_branch_or_call(&mut self, expr: &IrExpr) -> Option<Option<ValueId>> {
        Some(match &expr.kind {
            IrExprKind::UnwrapOr { expr, fallback } if crate::lower::owned_tco_slots() => {
                let obj = self.try_lower_option_unwrap_or(expr, fallback, true)?;
                self.track_owned_field(obj)
            }
            IrExprKind::If { cond, then, else_ } => {
                let obj = self.try_lower_heap_result_if(cond, then, else_, &expr.ty)?;
                self.track_owned_field(obj)
            }
            IrExprKind::Match { subject, arms } if crate::lower::is_variant_ty(&subject.ty) => {
                let obj = self.try_lower_variant_value_match(subject, arms, &expr.ty)?;
                self.track_owned_field(obj)
            }
            IrExprKind::Match { subject, arms } => {
                let if_expr = self.desugar_match_to_if(subject, arms, &expr.ty)?;
                let IrExprKind::If { cond, then, else_ } = &if_expr.kind else {
                    return Some(None);
                };
                let obj = self.try_lower_heap_result_if(cond, then, else_, &expr.ty)?;
                self.track_owned_field(obj)
            }
            IrExprKind::OptionSome { .. }
            | IrExprKind::OptionNone
            | IrExprKind::ResultOk { .. }
            | IrExprKind::ResultErr { .. } => {
                let obj = self.try_lower_option_ctor(expr, &expr.ty)?;
                self.track_owned_field(obj)
            }
            IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } => {
                let blk = self.closure_block_of_mut(callee)?;
                let repr = repr_of(&expr.ty).ok()?;
                let lowered = self.lower_call_args(args).ok()?;
                let obj = self.fresh_value();
                self.emit_closure_call(blk, Some(obj), lowered, Some(repr));
                self.live_heap_handles.push(obj);
                Some(obj)
            }
            IrExprKind::Block { stmts, expr: tail } => {
                let tail = tail.as_deref()?;
                let mark = self.live_heap_handles.len();
                for s in stmts {
                    if let Err(e) = self.lower_stmt(s) {
                        crate::trace::trace("ALMIDE_DBG_ELEM", || {
                            format!("[field-block] stmt declined: {e:?}")
                        });
                        return Some(None);
                    }
                }
                let Some(obj) = self.lower_owned_heap_field(tail) else {
                    crate::trace::trace("ALMIDE_DBG_ELEM", || {
                        format!(
                            "[field-block] tail declined: {}",
                            crate::lower::kind_name(&tail.kind)
                        )
                    });
                    return Some(None);
                };
                self.live_heap_handles.retain(|h| *h != obj);
                self.drop_arm_locals(mark);
                self.live_heap_handles.push(obj);
                Some(obj)
            }
            _ => return None,
        })
    }
}
