impl LowerCtx {
    fn lower_bind_heap_call_module(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &value.kind else { unreachable!() };
        let dst =
            self.lower_pure_module_value_call(module.as_str(), func.as_str(), args, ty)?;
        self.value_of.insert(var, dst);
        let faithful = self.check_call_module_faithful(module.as_str(), func.as_str(), args)?;
        self.seed_call_module_heap_read_shape(dst, ty, module.as_str(), func.as_str(), faithful);
        self.seed_call_module_heap_drop_route(dst, ty);
        if crate::lower::is_value_ty(ty) {
            self.value_handles.insert(dst);
        }
        Ok(())
    }

    pub(crate) fn check_call_module_faithful(
        &mut self,
        module: &str,
        func: &str,
        args: &[IrExpr],
    ) -> Result<bool, LowerError> {
        let data_arg_has_fn = args.iter().any(|a| {
            let is_closure_arg = matches!(
                &a.kind,
                IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. } | IrExprKind::ClosureCreate { .. }
            ) || matches!(&a.kind, IrExprKind::Var { id } if self.lambda_bindings.contains_key(id))
                || (matches!(a.ty, Ty::Fn { .. })
                    && matches!(&a.kind, IrExprKind::Var { id }
                        if self.value_of.get(id).is_some_and(|v| self.closure_values.contains(v))));
            let is_representable_closure_list = matches!(&a.ty,
                Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, e)
                    if e.len() == 1 && (matches!(e[0], Ty::Fn { .. })
                        || matches!(&e[0], Ty::Tuple(slots) if slots.iter().all(|s|
                            matches!(s, Ty::Fn { .. }) || !crate::lower::ty_contains_fn(s)))))
                || crate::lower::is_map_fn_ty(&a.ty);
            !is_closure_arg && !is_representable_closure_list && crate::lower::ty_contains_fn(&a.ty)
        });
        let faithful = !self.last_call_had_unlifted_closure && !data_arg_has_fn;
        if crate::lower::is_higher_order(args) && !faithful {
            crate::trace::trace("ALMIDE_DBG_ANF", || format!(
                "[hof-guard] {}.{} unlifted={} data_arg_has_fn={}",
                module, func, self.last_call_had_unlifted_closure, data_arg_has_fn));
            return Err(LowerError::Unsupported(format!(
                "{module}.{func} with an unliftable/closure-list higher-order argument \
                 cannot execute faithfully in this brick (walled, not mis-valued)"
            )));
        }
        Ok(faithful)
    }

    pub(crate) fn seed_faithful_read_shape(&mut self, dst: ValueId, ty: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId;
        let list_shape = is_scalar_elem_list_ty(ty)
            || matches!(ty, Ty::Applied(TypeConstructorId::List, a)
                if a.len() == 1 && is_heap_ty(&a[0]));
        if list_shape {
            self.materialized_lists.insert(dst);
        }
        if self.aggregate_field_tys(ty).is_some() {
            self.materialized_aggregates.insert(dst);
        }
    }

    pub(crate) fn seed_variant_read_shape(&mut self, dst: ValueId, ty: &Ty) {
        use almide_lang::types::constructor::TypeConstructorId as TC;
        let shape = match ty {
            Ty::Applied(TC::Option, a) if a.len() == 1 => crate::lower::VariantShape::Option,
            Ty::Applied(TC::Result, a) if a.len() == 2 => match crate::lower::result_family(ty) {
                crate::lower::ResultFamily::HeapOk => crate::lower::VariantShape::ResultHeapOk,
                crate::lower::ResultFamily::Scalar => crate::lower::VariantShape::ResultScalar,
            },
            _ => return,
        };
        self.value_shapes.entry(dst).or_insert(shape);
    }

    fn seed_call_module_heap_read_shape(
        &mut self,
        dst: ValueId,
        ty: &Ty,
        module: &str,
        func: &str,
        faithful: bool,
    ) {
        if faithful {
            self.seed_faithful_read_shape(dst, ty);
        }
        if !self.param_values.contains(&dst) {
            self.live_heap_handles.push(dst);
        }
        if is_self_host_option_module_fn(module, func) {
            self.value_shapes.insert(dst, crate::lower::VariantShape::Option);
        } else if faithful {
            self.seed_variant_read_shape(dst, ty);
        }
        if matches!(ty, Ty::Fn { .. }) {
            self.closure_values.insert(dst);
        }
        let materialized = crate::lower::is_self_host_materialized_result_fn(module, func)
            || (matches!(module, "result" | "option") && func == "unwrap_or");
        let family = crate::lower::result_family(ty);
        if materialized {
            self.seed_variant_value_shape(dst, ty);
        }
        if materialized && family == crate::lower::ResultFamily::Scalar {
            if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a) = ty {
                if a.len() == 2 && !is_heap_ty(&a[0]) {
                    if let Some(vname) = self.custom_variant_type_name(&a[1]) {
                        let needs_rec = self.variant_layouts.needs_recursive_drop(&vname, &|rn| {
                            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
                        });
                        if needs_rec {
                            self.value_drops.entry(dst).or_default().named_route = Some(format!("res_{vname}"));
                        } else {
                            self.value_drops.entry(dst).or_default().flat_elems = true;
                        }
                    }
                }
            }
        }
    }

    fn seed_call_module_heap_drop_route(&mut self, dst: ValueId, ty: &Ty) {
        if !self.seed_call_module_heap_drop_route_a(dst, ty) {
            self.seed_call_module_heap_drop_route_b(dst, ty);
        }
    }

    fn seed_call_module_heap_drop_route_a(&mut self, dst: ValueId, ty: &Ty) -> bool {
        if crate::lower::is_res_fs_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("res_fs".to_string());
            self.value_shapes.insert(dst, crate::lower::VariantShape::ResultHeapOk);
            return true;
        }
        if crate::lower::is_res_lenlist_str_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("res_lsl".to_string());
            self.value_shapes.insert(dst, crate::lower::VariantShape::ResultHeapOk);
            return true;
        }
        if crate::lower::is_res_intlist_strlist_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("res_ilsl".to_string());
            self.value_shapes.insert(dst, crate::lower::VariantShape::ResultHeapOk);
            return true;
        }
        if let Some(df) = self.variant_pair_result_drop_fn(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(format!("resrec:{df}"));
            self.value_shapes.insert(dst, crate::lower::VariantShape::ResultHeapOk);
            return true;
        }
        if crate::lower::is_list_list_str_ty(ty) {
            self.value_drops.entry(dst).or_default().list_list_str = true;
            return true;
        }
        if let Some(n) = crate::lower::anon_tuple_list_route(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(n);
            return true;
        }
        if crate::lower::is_list_str_str_ty(ty) {
            self.value_drops.entry(dst).or_default().str_str_elems = true;
            return true;
        }
        if crate::lower::is_list_int_str_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("list_int_str".to_string());
            return true;
        }
        if let Some(n) = self.list_int_variant_drop(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(n);
            return true;
        }
        if crate::lower::is_map_ivh_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_ivh".to_string());
            return true;
        }
        if crate::lower::is_map_fn_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_mclo".to_string());
            return true;
        }
        if crate::lower::is_map_hval_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_hval".to_string());
            return true;
        }
        if let Some(hname) = self.map_named_value_drop(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(hname);
            return true;
        }
        false
    }

    fn seed_call_module_heap_drop_route_b(&mut self, dst: ValueId, ty: &Ty) {
        if let Some(route) = self.nested_result_drop_route(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some(route);
            return;
        }
        if crate::lower::is_opt_list_str_ty(ty) {
            self.value_drops.entry(dst).or_default().list_list_str = true;
            return;
        }
        let map_str_scalar = matches!(ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, a)
                if a.len() == 2 && matches!(a[0], Ty::String) && !is_heap_ty(&a[1]));
        if map_str_scalar || is_heap_elem_list_ty(ty) {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
    }

    fn nested_result_drop_route(&self, ty: &Ty) -> Option<String> {
        if crate::lower::is_map_msv_ty(ty) {
            return Some("map_msv".to_string());
        }
        if crate::lower::is_map_msb_ty(ty) {
            return Some("map_msb".to_string());
        }
        if crate::lower::is_map_mlo_ty(ty) {
            return Some("map_mlo".to_string());
        }
        let elem_record = match ty {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 =>
            {
                self.record_or_anon_drop_type_name(&a[0])
            }
            _ => None,
        };
        if let Some(rname) = elem_record {
            return Some(format!("list_{rname}"));
        }
        crate::lower::is_lenlist_list_ty(ty).then(|| "list_lenlist".to_string())
    }

    fn lower_bind_heap_call_computed(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } = &value.kind else { unreachable!() };
        let blk = match self.lower_closure_callee(callee) {
            Some(b) => b,
            None => {
                return Err(LowerError::Unsupported(
                    "heap-result record-slot closure call over an unresolvable \
                     container not in this brick"
                        .into(),
                ))
            }
        };
        let repr = repr_of(ty)?;
        let lowered = self.lower_call_args(args)?;
        let dst = self.fresh_value();
        self.emit_closure_call(blk, Some(dst), lowered, Some(repr));
        self.value_of.insert(var, dst);
        self.live_heap_handles.push(dst);
        if matches!(ty, Ty::Fn { .. }) {
            self.closure_values.insert(dst);
        }
        self.seed_variant_param(dst, ty);
        if crate::lower::is_opt_list_str_ty(ty) {
            self.value_drops.get_mut(&dst).map(|d| d.flat_elems = false);
            self.value_drops.entry(dst).or_default().list_list_str = true;
        }
        if matches!(ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, a)
            if a.len() == 2 && matches!(a[0], Ty::String)
                && (!is_heap_ty(&a[1]) || matches!(a[1], Ty::String)))
        {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
        if matches!(ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
            if a.len() == 1
                && (matches!(a[0], Ty::String | Ty::Bytes)
                    || matches!(&a[0], Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, b)
                        if b.len() == 1 && !is_heap_ty(&b[0]))
                    || crate::lower::lenlist_elem_class(&a[0])
                        == Some(crate::lower::CtorElemClass::Flat)))
        {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
        Ok(())
    }

    fn lower_bind_heap_match(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::Match { subject, arms } = &value.kind else { unreachable!() };
        if let Some(dst) = self.try_lower_scalar_tuple_option_match_bind(subject, arms) {
            self.value_of.insert(var, dst);
            self.live_heap_handles.push(dst);
            self.materialized_aggregates.insert(dst);
            return Ok(());
        }
        if let Some((idx, elem_ty)) = self.tuple_extract_match_index(subject, arms) {
            if is_heap_ty(&elem_ty) {
                let synth = Self::synth_tuple_index(subject, idx, elem_ty);
                if let Some(borrow) = self.try_lower_heap_field_borrow(&synth) {
                    let dst = self.fresh_value();
                    self.ops.push(Op::Dup { dst, src: borrow });
                    self.value_of.insert(var, dst);
                    self.live_heap_handles.push(dst);
                    return Ok(());
                }
            }
        }
        if let Some(dst) = self.try_lower_tuple_refinement_match(subject, arms, ty) {
            self.value_of.insert(var, dst);
            if !self.live_heap_handles.contains(&dst) {
                self.live_heap_handles.push(dst);
            }
            return Ok(());
        }
        if is_variant_ty(ty) || is_variant_ty(&subject.ty) || (owned_tco_slots() && self.custom_variant_type_name(&subject.ty).is_some()) {
            let mark = self.ops.len();
            let lhh_mark = self.live_heap_handles.len();
            let mut dst = self.try_lower_custom_variant_match(subject, arms, ty);
            if dst.is_none() && is_variant_ty(&subject.ty) {
                dst = self.try_lower_variant_value_match(subject, arms, ty);
            }
            if dst.is_none() {
                dst = self.try_lower_result_match_value(subject, arms, ty);
            }
            if dst.is_none() {
                dst = self.try_lower_option_match_value(subject, arms, ty);
            }
            if let Some(obj) = dst {
                self.seed_bound_heap_match_merge(var, ty, obj);
                return Ok(());
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
        }
        if let Some(obj) = self.try_lower_heap_match_via_if(subject, arms, ty) {
            self.seed_bound_heap_match_merge(var, ty, obj);
            return Ok(());
        }
        Err(LowerError::shaped(
            value.span,
            WallShape::HeapResultBind,
            "heap-result `match` bound to a let/var cannot be faithfully \
             computed in this brick (would bind an empty deferred heap value); \
             the merged result has no sound scope-end drop in the flat certificate",
        ))
    }

    fn seed_bound_heap_match_merge(&mut self, var: VarId, ty: &Ty, obj: ValueId) {
        self.value_of.insert(var, obj);
        if !self.live_heap_handles.contains(&obj) {
            self.live_heap_handles.push(obj);
        }
        if is_variant_ty(ty) {
            self.seed_variant_param(obj, ty);
        } else if crate::lower::is_heap_elem_list_ty(ty)
            || matches!(ty, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 && !is_heap_ty(&a[0]))
        {
            self.materialized_lists.insert(obj);
        } else {
            self.seed_aggregate_merge(obj, ty);
        }
    }

    pub(crate) fn seed_aggregate_merge(&mut self, obj: ValueId, ty: &Ty) {
        if let Some((_, tys)) = self.aggregate_field_tys(ty) {
            let heap_slots: Vec<usize> =
                (0..tys.len()).filter(|&i| is_heap_ty(&tys[i])).collect();
            self.materialized_aggregates.insert(obj);
            self.record_masks.insert(obj, heap_slots);
            if let Some(name) = self.record_or_anon_drop_type_name(ty) {
                self.value_drops.entry(obj).or_default().named_route = Some(name);
            }
        }
    }

    fn lower_bind_heap_if(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::If { else_, .. } = &value.kind else { unreachable!() };
        if is_variant_ty(ty) {
            if let IrExprKind::If { cond, then, else_ } = &value.kind {
                if let Some(obj) = self.try_lower_heap_result_if(cond, then, else_, ty) {
                    self.value_of.insert(var, obj);
                    if !self.live_heap_handles.contains(&obj) {
                        self.live_heap_handles.push(obj);
                    }
                    self.seed_variant_param(obj, ty);
                    return Ok(());
                }
            }
        }
        if let IrExprKind::Var { id: acc_id } = &else_.kind {
            if let Some(&acc_local) = self.value_of.get(acc_id) {
                if self.live_heap_handles.contains(&acc_local)
                    && !self.param_values.contains(&acc_local)
                {
                    let mark = self.ops.len();
                    if self.try_lower_line_cond_acc(value, *acc_id, acc_local) {
                        self.value_of.insert(var, acc_local);
                        return Ok(());
                    }
                    self.ops.truncate(mark);
                }
            }
        }
        if let IrExprKind::If { cond, then, else_ } = &value.kind {
            if let Some(obj) = self.try_lower_heap_result_if(cond, then, else_, ty) {
                self.seed_bound_heap_match_merge(var, ty, obj);
                return Ok(());
            }
        }
        Err(LowerError::shaped(
            value.span,
            WallShape::HeapResultBind,
            "heap-result `if` bound to a let/var cannot be faithfully \
             computed in this brick (would bind an empty deferred heap value); \
             the merged result has no sound scope-end drop in the flat certificate",
        ))
    }

    fn seed_call_result_tuple_mask(&mut self, subj: ValueId, elements: &[IrPattern], value: &IrExpr) {
        let elem_tys: Option<Vec<Ty>> = if let Ty::Tuple(tys) = &value.ty {
            Some(tys.clone().into_vec())
        } else if matches!(&value.kind, IrExprKind::Unwrap { .. } | IrExprKind::Call { .. }) {
            Some(
                elements
                    .iter()
                    .map(|p| match p {
                        IrPattern::Bind { ty, .. } => ty.clone(),
                        _ => Ty::Unit,
                    })
                    .collect(),
            )
        } else {
            None
        };
        let Some(tys) = elem_tys else { return };
        let value_tuple =
            tys.len() == 2 && crate::lower::is_value_ty(&tys[0]) && !is_heap_ty(&tys[1]);
        let heap_slots: Vec<usize> = (0..tys.len()).filter(|&i| is_heap_ty(&tys[i])).collect();
        if value_tuple {
            self.value_drops.entry(subj).or_default().named_route = Some("value_tuple".to_string());
            self.materialized_aggregates.insert(subj);
        } else if !heap_slots.is_empty() {
            self.record_masks.insert(subj, heap_slots);
            self.materialized_aggregates.insert(subj);
        }
    }

    pub(crate) fn lower_destructure(&mut self, pattern: &IrPattern, value: &IrExpr) -> Result<(), LowerError> {
        if let (IrPattern::Tuple { elements: pats }, IrExprKind::Tuple { elements: vals }) =
            (pattern, &value.kind)
        {
            if pats.len() == vals.len() {
                self.lower_tuple_literal_components(pats, vals)?;
                return Ok(());
            }
        }
        let subject: Option<ValueId> = if is_heap_ty(&value.ty) {
            match self.lower_call_args(std::slice::from_ref(value))?.into_iter().next() {
                Some(CallArg::Handle(v)) => Some(v),
                _ => None,
            }
        } else {
            self.record_elided_calls(value);
            None
        };
        if self.try_lower_tuple_pattern_from_subject(pattern, subject, value) {
            return Ok(());
        }
        if self.try_lower_record_pattern_from_subject(pattern, subject, value) {
            return Ok(());
        }
        self.bind_pattern(pattern, subject)
    }

    fn lower_tuple_literal_components(
        &mut self,
        pats: &[IrPattern],
        vals: &[IrExpr],
    ) -> Result<(), LowerError> {
        for (p, v) in pats.iter().zip(vals) {
            match p {
                IrPattern::Bind { var, ty } => self.lower_bind(*var, ty, v)?,
                IrPattern::Wildcard => {}
                IrPattern::Tuple { .. } => self.lower_destructure(p, v)?,
                _ => {
                    return Err(LowerError::Unsupported(
                        "destructure sub-pattern (only a bound var, `_`, or nested tuple) not in this brick"
                            .into(),
                    ))
                }
            }
        }
        Ok(())
    }

    fn try_lower_tuple_pattern_from_subject(
        &mut self,
        pattern: &IrPattern,
        subject: Option<ValueId>,
        value: &IrExpr,
    ) -> bool {
        if let IrPattern::Tuple { elements } = pattern {
            if let Some(subj) = subject {
                if !self.materialized_aggregates.contains(&subj)
                    && self.live_heap_handles.contains(&subj)
                {
                    self.seed_call_result_tuple_mask(subj, elements, value);
                }
                if self.try_lower_tuple_destructure(elements, subj, Some(&value.ty)) {
                    return true;
                }
            }
        }
        false
    }

    fn try_lower_record_pattern_from_subject(
        &mut self,
        pattern: &IrPattern,
        subject: Option<ValueId>,
        value: &IrExpr,
    ) -> bool {
        if let IrPattern::RecordPattern { fields, .. } = pattern {
            if let Some(subj) = subject {
                if !self.materialized_aggregates.contains(&subj)
                    && self.live_heap_handles.contains(&subj)
                {
                    if let Some((_, tys)) = self.aggregate_field_tys(&value.ty) {
                        let heap_slots: Vec<usize> =
                            (0..tys.len()).filter(|&i| is_heap_ty(&tys[i])).collect();
                        if !heap_slots.is_empty() {
                            self.record_masks.insert(subj, heap_slots);
                        }
                        self.materialized_aggregates.insert(subj);
                    }
                }
                if self.try_lower_record_destructure(fields, &value.ty, subj) {
                    return true;
                }
            }
        }
        false
    }
}
