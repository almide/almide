impl LowerCtx {
    fn try_lower_bind_heap_fresh_quick(
        &mut self,
        var: VarId,
        ty: &Ty,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        if let Some(dst) = self.try_lower_concat_str(value) {
            self.value_of.insert(var, dst);
            self.live_heap_handles.push(dst);
            return Ok(true);
        }
        if let Some(dst) = self.try_lower_concat_list(value) {
            self.value_of.insert(var, dst);
            self.live_heap_handles.push(dst);
            self.materialized_lists.insert(dst);
            return Ok(true);
        }
        if let Some(dst) = self.try_lower_tco_heap_acc_copy(value) {
            self.value_of.insert(var, dst);
            self.live_heap_handles.push(dst);
            self.seed_call_named_heap_drop_route(dst, ty);
            self.seed_call_named_heap_read_shape(dst, ty);
            return Ok(true);
        }
        if let IrExprKind::StringInterp { parts } = &value.kind {
            if let Some(dst) = self.try_lower_string_interp(parts) {
                self.value_of.insert(var, dst);
                self.live_heap_handles.push(dst);
                return Ok(true);
            }
            if crate::lower::strict_values() {
                return Err(LowerError::Unsupported(
                    "string interpolation outside the executable subset — \
                     deferring it would read back an empty string not in this \
                     brick"
                        .into(),
                ));
            }
        }
        if let Some(dst) = self.try_lower_str_list_literal(value) {
            self.value_of.insert(var, dst);
            self.live_heap_handles.push(dst);
            return Ok(true);
        }
        if let Some(dst) = self.try_lower_option_ctor(value, ty) {
            self.value_of.insert(var, dst);
            self.live_heap_handles.push(dst);
            return Ok(true);
        }
        Ok(false)
    }

    fn try_lower_tco_heap_acc_copy(&mut self, value: &IrExpr) -> Option<ValueId> {
        use almide_lang::types::constructor::TypeConstructorId;
        if !matches!(&value.ty,
            Ty::Applied(TypeConstructorId::Map, _) | Ty::Applied(TypeConstructorId::Set, _))
        {
            return None;
        }
        let IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, left, right } = &value.kind
        else {
            return None;
        };
        let empty_right = matches!(&right.kind, IrExprKind::EmptyMap)
            || matches!(&right.kind, IrExprKind::List { elements } if elements.is_empty());
        if !empty_right {
            return None;
        }
        let IrExprKind::Var { id } = &left.kind else { return None };
        let src = *self.value_of.get(id)?;
        let dst = self.fresh_value();
        self.ops.push(Op::Dup { dst, src });
        Some(dst)
    }

    fn try_lower_bind_heap_fresh_variant_honest_wall(
        &mut self,
        var: VarId,
        ty: &Ty,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        // HONEST-WALL SAFETY NET: a `some(<list>)` / `ok(<list>)` whose LIST payload the ctor
        // materializer DECLINED (an exotic element the scalar/String/literal arms don't cover —
        // e.g. a computed List[record]/List[List]) must NOT fall to the deferred Opaque `Alloc`
        // below, which would read `none` / `ok([])` (the some(computed)/ok(computed) silent
        // miscompile the adversarial fuzz surfaced). Wall instead — a wall is always safe, a
        // wrong byte never is.
        if let IrExprKind::OptionSome { expr }
        | IrExprKind::ResultOk { expr }
        | IrExprKind::ResultErr { expr } = &value.kind
        {
            use almide_lang::types::constructor::TypeConstructorId;
            let list_or_map_payload = matches!(&expr.ty,
                Ty::Applied(TypeConstructorId::List, _) | Ty::Applied(TypeConstructorId::Map, _));
            crate::trace::trace("ALMIDE_DBG_ELEM", || {
                format!(
                    "[ctor-net] {} payload kind {} (ty {:?})",
                    crate::lower::kind_name(&value.kind),
                    crate::lower::kind_name(&expr.kind),
                    expr.ty
                )
            });
            if list_or_map_payload
                || matches!(
                    expr.kind,
                    IrExprKind::Call { .. }
                        | IrExprKind::Tuple { .. }
                        | IrExprKind::If { .. }
                        | IrExprKind::Match { .. } | IrExprKind::UnwrapOr { .. }
                        | IrExprKind::Block { .. }
                        | IrExprKind::Record { .. } | IrExprKind::SpreadRecord { .. }
                        | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
                )
            {
                let payload_ty = expr.ty.clone();
                let payload = (**expr).clone();
                let tmp = self.fresh_synth_var();
                self.lower_bind(tmp, &payload_ty, &payload)?;
                if self
                    .value_of
                    .get(&tmp)
                    .is_some_and(|v| self.deferred_opaque_binds.contains(v))
                {
                    return Err(LowerError::Unsupported(
                        "some/ok/err payload whose materialization deferred cannot \
                         be faithfully wrapped in this brick (walled, not read as a \
                         zeroed ctor)"
                            .into(),
                    ));
                }
                let synth = IrExpr {
                    kind: IrExprKind::Var { id: tmp },
                    ty: payload_ty,
                    span: payload.span,
                    def_id: None,
                };
                let rebuilt_kind = match &value.kind {
                    IrExprKind::OptionSome { .. } => {
                        IrExprKind::OptionSome { expr: Box::new(synth) }
                    }
                    IrExprKind::ResultOk { .. } => {
                        IrExprKind::ResultOk { expr: Box::new(synth) }
                    }
                    _ => IrExprKind::ResultErr { expr: Box::new(synth) },
                };
                let rebuilt = IrExpr {
                    kind: rebuilt_kind,
                    ty: value.ty.clone(),
                    span: value.span,
                    def_id: value.def_id,
                };
                if let Some(dst) = self.try_lower_option_ctor(&rebuilt, ty) {
                    self.value_of.insert(var, dst);
                    self.live_heap_handles.push(dst);
                    return Ok(true);
                }
                return Err(LowerError::Unsupported(
                    "some/ok/err of an un-admitted heap call payload cannot be \
                     faithfully materialized in this brick (walled, not read as a \
                     zeroed ctor)"
                        .into(),
                ));
            }
        }
        Ok(false)
    }

    fn try_lower_bind_heap_fresh_tuple(&mut self, var: VarId, value: &IrExpr) -> Result<bool, LowerError> {
        if let IrExprKind::Tuple { elements } = &value.kind {
            if let Some(dst) = self.try_lower_scalar_tuple_construct(elements) {
                self.value_of.insert(var, dst);
                self.live_heap_handles.push(dst);
                return Ok(true);
            }
            let mark = self.ops.len();
            let lhh_mark = self.live_heap_handles.len();
            if let Some(dst) = self.try_lower_tuple_construct(elements) {
                self.value_of.insert(var, dst);
                self.live_heap_handles.push(dst);
                return Ok(true);
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
        }
        Ok(false)
    }

    fn try_lower_bind_heap_fresh_record(&mut self, var: VarId, value: &IrExpr) -> Result<bool, LowerError> {
        if let IrExprKind::Record { .. } = &value.kind {
            if let Some(dst) = self.try_lower_scalar_record_construct(value) {
                self.value_of.insert(var, dst);
                self.live_heap_handles.push(dst);
                return Ok(true);
            }
            if let IrExprKind::Record { name: Some(n), .. } = &value.kind {
                if self.variant_layouts.is_ctor_for(n.as_str(), &value.ty) {
                    return Err(LowerError::Unsupported(format!(
                        "variant record-ctor `{}` bound to a let/var cannot be \
                         faithfully materialized in this brick (a field outside the \
                         ctor subset)",
                        n.as_str()
                    )));
                }
            }
            let mark = self.ops.len();
            let lhh_mark = self.live_heap_handles.len();
            if let Some(dst) = self.try_lower_record_construct(value) {
                self.value_of.insert(var, dst);
                self.live_heap_handles.push(dst);
                return Ok(true);
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
        }
        Ok(false)
    }

    fn try_lower_bind_heap_fresh_spread_record(
        &mut self,
        var: VarId,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        if let IrExprKind::SpreadRecord { .. } = &value.kind {
            let mark = self.ops.len();
            let lhh_mark = self.live_heap_handles.len();
            if let Some(dst) = self.try_lower_spread_record_construct(value) {
                self.value_of.insert(var, dst);
                self.live_heap_handles.push(dst);
                return Ok(true);
            }
            self.ops.truncate(mark);
            self.live_heap_handles.truncate(lhh_mark);
        }
        Ok(false)
    }

    fn try_lower_bind_heap_fresh_scalar_list(
        &mut self,
        var: VarId,
        ty: &Ty,
        value: &IrExpr,
    ) -> Result<bool, LowerError> {
        if let Some(dst) = self.try_lower_scalar_list_construct(value) {
            self.value_of.insert(var, dst);
            self.live_heap_handles.push(dst);
            return Ok(true);
        }
        if let IrExprKind::List { elements } = &value.kind {
            use almide_lang::types::constructor::TypeConstructorId;
            let heap_elem_list = matches!(ty,
                Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && is_heap_ty(&a[0]));
            if heap_elem_list && !elements.is_empty() {
                if let Some(dst) = self.try_lower_record_list_literal(value) {
                    self.value_of.insert(var, dst);
                    return Ok(true);
                }
                return Err(LowerError::Unsupported(
                    "non-empty List[heap] literal with nested-ownership elements \
                     (a heap-field record/tuple, a list, a call result) cannot be \
                     faithfully materialized in this brick (walled, not emitted empty)"
                        .into(),
                ));
            }
        }
        Ok(false)
    }

    fn lower_bind_heap_fresh_opaque(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        if crate::lower::strict_values()
            && matches!(
                value.kind,
                IrExprKind::Try { .. }
                    | IrExprKind::Unwrap { .. }
                    | IrExprKind::UnwrapOr { .. }
                    | IrExprKind::ToOption { .. }
                    | IrExprKind::OptionalChain { .. }
            )
        {
            return Err(LowerError::Unsupported(format!(
                "{} heap bind outside the effect-unwrap desugar's reach (nested in \
                 a loop/if arm) cannot be faithfully materialized in this brick — \
                 deferring it would bind an empty value in place of the unwrapped \
                 payload",
                kind_name(&value.kind)
            )));
        }
        let init = alloc_init(value);
        let dst = self.fresh_value();
        let repr = repr_of(ty)?;
        if let IrExprKind::List { elements } = &value.kind {
            use almide_lang::types::constructor::TypeConstructorId;
            let scalar_elem_list = matches!(ty,
                Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && !is_heap_ty(&a[0]));
            if scalar_elem_list && !elements.is_empty() && matches!(init, Init::Opaque) {
                return Err(LowerError::Unsupported(
                    "non-empty scalar-element list literal with an element outside \
                     the executable subset cannot be faithfully materialized in this \
                     brick (walled, not emitted empty)"
                        .into(),
                ));
            }
        }
        if crate::lower::strict_values()
            && matches!(init, Init::Opaque)
            && !matches!(
                value.kind,
                IrExprKind::ClosureCreate { .. }
                    | IrExprKind::Lambda { .. }
                    | IrExprKind::Range { .. }
            )
        {
            if almide_base::env::flag("ALMIDE_DBG_BANG") {
                eprintln!(
                    "BIND-TERMINAL-WALL {} :: kind={} ty={:?}",
                    self.fn_name,
                    kind_name(&value.kind),
                    ty
                );
            }
            return Err(LowerError::Unsupported(format!(
                "{} heap bind cannot be faithfully materialized in this brick \
                 (walled, not deferred to an empty block the program could read)",
                kind_name(&value.kind)
            )));
        }
        let real_list = matches!(init, Init::IntList(_));
        self.value_of.insert(var, dst);
        if matches!(init, crate::Init::Empty) {
            self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(&value.ty));
        }
        self.ops.push(Op::Alloc { dst, repr, init });
        self.live_heap_handles.push(dst);
        if real_list {
            self.materialized_lists.insert(dst);
        }
        self.record_elided_calls(value);
        Ok(())
    }

    fn lower_bind_heap_call_named(&mut self, var: VarId, ty: &Ty, value: &IrExpr) -> Result<(), LowerError> {
        let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &value.kind else { unreachable!() };
        if self.variant_layouts.is_ctor_for(name.as_str(), &value.ty) {
            if let Some(dst) = self.try_lower_variant_ctor(value) {
                self.value_of.insert(var, dst);
                self.live_heap_handles.push(dst);
                return Ok(());
            }
            return Err(LowerError::Unsupported(format!(
                "variant constructor `{}` bound to a let/var cannot be faithfully \
                 materialized in this brick (a heap/recursive field — ADT brick 5)",
                name.as_str()
            )));
        }
        self.cow_mut_param_call_args(name.as_str(), args);
        let lowered = self.lower_call_args(args)?;
        let dst = self.fresh_value();
        let repr = repr_of(ty)?;
        self.value_of.insert(var, dst);
        self.ops.push(Op::CallFn {
            dst: Some(dst),
            name: name.as_str().to_string(),
            args: lowered,
            result: Some(repr),
        });
        self.live_heap_handles.push(dst);
        self.seed_call_named_heap_drop_route(dst, ty);
        self.seed_call_named_heap_read_shape(dst, ty);
        Ok(())
    }

    fn seed_call_named_heap_drop_route(&mut self, dst: ValueId, ty: &Ty) {
        if !self.seed_call_named_heap_drop_route_a(dst, ty) {
            self.seed_call_named_heap_drop_route_b(dst, ty);
        }
    }

    fn seed_call_named_heap_drop_route_a(&mut self, dst: ValueId, ty: &Ty) -> bool {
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
        if crate::lower::is_map_msv_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_msv".to_string());
            return true;
        }
        if crate::lower::is_map_msb_ty(ty) {
            self.value_drops.entry(dst).or_default().named_route = Some("map_msb".to_string());
            return true;
        }
        false
    }

}

include!("binds_p2_b_routes.rs");
