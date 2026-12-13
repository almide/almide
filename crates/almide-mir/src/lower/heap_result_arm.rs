impl LowerCtx {
    pub(crate) fn lower_heap_result_arm(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        self.in_frame += 1;
        self.unit_arm_depth += 1;
        let r = self.lower_heap_result_arm_unmarked(arm, result_ty);
        self.unit_arm_depth -= 1;
        self.in_frame -= 1;
        if let Some(dst) = r {
            self.aggregate_blocks.insert(dst, crate::render_native_rec::block_key(result_ty));
        }
        r
    }

    fn lower_heap_result_arm_unmarked(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a) =
            result_ty
        {
            if a.len() == 2
                && a[0] == arm.ty
                && is_heap_ty(&a[0])
                && matches!(
                    &arm.kind,
                    IrExprKind::LitStr { .. }
                        | IrExprKind::Var { .. }
                        | IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. }
                        | IrExprKind::Call { .. }
                )
            {
                let arm_mark = self.live_heap_handles.len();
                let piece = self.lower_result_str_piece(arm)?;
                let repr = repr_of(result_ty).ok()?;
                let obj = self.materialize_result_str(
                    piece,
                    repr,
                    false,
                    crate::lower::is_value_ty(&a[0]),
                );
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                return Some(obj);
            }
        }
        let out = self
            .lower_heap_result_arm_literal(arm, result_ty)
            .or_else(|| self.lower_heap_result_arm_option(arm, result_ty))
            .or_else(|| self.lower_heap_result_arm_result(arm, result_ty))
            .or_else(|| self.lower_heap_result_arm_ctrl(arm, result_ty))
            .or_else(|| self.lower_result_ctor_arm_via_bound_payload(arm, result_ty));
        if out.is_none() {
            crate::trace::trace("ALMIDE_DBG_ELEM", || {
                format!(
                    "[heap-if-arm] declined arm kind {} (result ty {:?})",
                    crate::lower::kind_name(&arm.kind),
                    result_ty
                )
            });
        }
        out
    }

    fn lower_heap_result_arm_literal(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        self.lower_heap_result_arm_literal_a(arm, result_ty)
            .or_else(|| self.lower_heap_result_arm_literal_b(arm, result_ty))
    }

    fn lower_heap_result_arm_literal_a(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }
                if *result_ty == arm.ty && expr.ty != arm.ty =>
            {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!(
                        "[heap-if-arm] declined payload-typed `e!` arm (arm ty {:?}, inner ty {:?})",
                        arm.ty, expr.ty
                    )
                });
                let arm_mark = self.live_heap_handles.len();
                let obj = self.lower_unwrap_by_return(arm).ok()??;
                self.live_heap_handles.retain(|h| *h != obj);
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => {
                self.lower_heap_result_arm(expr, result_ty)
            }
            IrExprKind::UnwrapOr { expr, fallback } => {
                let direct = self.speculate(|ctx| {
                    let arm_mark = ctx.live_heap_handles.len();
                    let obj = ctx.try_lower_option_unwrap_or(expr, fallback, false)?;
                    ctx.ops.push(Op::Consume { v: obj });
                    ctx.drop_arm_locals(arm_mark);
                    Some(obj)
                });
                if direct.is_some() || self.aggregate_field_tys(&arm.ty).is_none() {
                    return direct;
                }
                let m = if crate::lower::is_result_ty(&expr.ty) {
                    Self::unwrap_or_as_result_match(arm, expr, fallback)
                } else {
                    Self::unwrap_or_as_option_match(arm, expr, fallback)
                };
                self.speculate(|ctx| ctx.lower_heap_result_arm(&m, result_ty))
            }
            IrExprKind::LitStr { value } => {
                let repr = repr_of(result_ty).ok()?;
                let obj = self.fresh_value();
                self.ops.push(Op::Alloc { dst: obj, repr, init: Init::Str(value.clone()) });
                self.ops.push(Op::Consume { v: obj });
                Some(obj)
            }
            IrExprKind::Var { id }
                if !is_heap_ty(&arm.ty)
                    && matches!(result_ty,
                        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, a)
                            if a.len() == 2 && a[0] == arm.ty) =>
            {
                let payload = self.value_for(*id).ok()?;
                let repr = repr_of(result_ty).ok()?;
                let obj = self.materialize_result_ok(payload, repr);
                self.ops.push(Op::Consume { v: obj });
                Some(obj)
            }
            IrExprKind::Var { id } => {
                let arm_mark = self.live_heap_handles.len();
                let src = match self.value_or_global(*id) {
                    Ok(v) => v,
                    Err(_) => return None,
                };
                let dst = self.fresh_value();
                self.ops.push(Op::Dup { dst, src });
                self.ops.push(Op::Consume { v: dst });
                self.drop_arm_locals(arm_mark);
                Some(dst)
            }
            _ => None,
        }
    }

    fn lower_heap_result_arm_literal_b(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        self.lower_heap_result_arm_literal_b1(arm, result_ty)
            .or_else(|| self.lower_heap_result_arm_literal_b2(arm, result_ty))
    }

    fn lower_heap_result_arm_literal_b1(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. } => {
                let arm_mark = self.live_heap_handles.len();
                let obj = self.try_lower_concat_str(arm)?;
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, .. } => {
                let arm_mark = self.live_heap_handles.len();
                let obj = self.try_lower_concat_list(arm)?;
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            IrExprKind::StringInterp { parts } => {
                let arm_mark = self.live_heap_handles.len();
                let obj = self.try_lower_string_interp(parts)?;
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            IrExprKind::If { cond, then, else_ } => {
                let ops_mark = self.ops.len();
                let lhh_mark = self.live_heap_handles.len();
                let out = self.lower_heap_result_if_inner(cond, then, else_, result_ty);
                if out.is_none() {
                    self.ops.truncate(ops_mark);
                    self.live_heap_handles.truncate(lhh_mark);
                }
                out
            }
            _ => None,
        }
    }

    fn lower_heap_result_arm_literal_b2(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::List { elements } => {
                let arm_mark = self.live_heap_handles.len();
                let obj = if elements.is_empty() {
                    let repr = repr_of(result_ty).ok()?;
                    let dst = self.fresh_value();
                    self.ops.push(Op::Alloc { dst, repr, init: Init::IntList(vec![]) });
                    dst
                } else {
                    self.try_lower_str_list_literal(arm)
                        .or_else(|| self.try_lower_scalar_list_construct(arm))?
                };
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            IrExprKind::EmptyMap => {
                let obj = self.try_lower_scalar_list_slots(&[])?;
                self.ops.push(Op::Consume { v: obj });
                Some(obj)
            }
            IrExprKind::MapLiteral { entries } if entries.is_empty() => {
                let obj = self.try_lower_scalar_list_slots(&[])?;
                self.ops.push(Op::Consume { v: obj });
                Some(obj)
            }
            IrExprKind::Tuple { elements } => {
                let arm_mark = self.live_heap_handles.len();
                let obj = self
                    .try_lower_scalar_tuple_construct(elements)
                    .or_else(|| self.try_lower_tuple_construct(elements))?;
                self.aggregate_blocks.insert(obj, crate::render_native_rec::block_key(result_ty));
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            IrExprKind::Record { .. } => {
                let arm_mark = self.live_heap_handles.len();
                let obj = self
                    .try_lower_scalar_record_construct(arm)
                    .or_else(|| self.try_lower_record_construct(arm))?;
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            IrExprKind::SpreadRecord { .. } => {
                let arm_mark = self.live_heap_handles.len();
                let obj = self.try_lower_spread_record_construct(arm)?;
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(arm_mark);
                Some(obj)
            }
            _ => None,
        }
    }

    fn lower_heap_result_arm_option(&mut self, arm: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        match &arm.kind {
            IrExprKind::OptionSome { expr } => self.lower_heap_result_arm_some(expr, result_ty),
            IrExprKind::OptionNone if is_heap_elem_list_ty(result_ty) => {
                let repr = repr_of(result_ty).ok()?;
                let obj = self.materialize_opt_str_none(repr);
                self.ops.push(Op::Consume { v: obj });
                Some(obj)
            }
            IrExprKind::OptionNone => {
                let repr = repr_of(result_ty).ok()?;
                let obj = self.fresh_value();
                self.ops.push(Op::Alloc { dst: obj, repr, init: Init::OptNone });
                self.ops.push(Op::Consume { v: obj });
                Some(obj)
            }
            _ => None,
        }
    }

    fn lower_heap_result_arm_some(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        if let Some(selected) = self.arm_some_aggregate(expr, result_ty) {
            return selected;
        }
        let arm_mark = self.live_heap_handles.len();
        if is_heap_ty(&expr.ty) {
            let repr = repr_of(result_ty).ok()?;
            let piece = self.arm_some_heap_piece(expr)?;
            let obj = self.materialize_opt_str_some(piece, repr);
            self.ops.push(Op::Consume { v: obj });
            self.drop_arm_locals(arm_mark);
            return Some(obj);
        }
        let payload = self.lower_scalar_value(expr)?;
        let repr = repr_of(result_ty).ok()?;
        let obj = self.fresh_value();
        self.ops.push(Op::Alloc { dst: obj, repr, init: Init::OptSome { payload } });
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn arm_some_aggregate(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<Option<ValueId>> {
        if crate::lower::is_anon_tuple_list_elem(&expr.ty) {
            let mark = self.live_heap_handles.len();
            let obj = self.try_opt_nested_tuple_payload(expr, result_ty);
            return Some(obj.map(|obj| {
                self.ops.push(Op::Consume { v: obj });
                self.drop_arm_locals(mark);
                obj
            }));
        }
        if self.variant_ctor_of(expr).is_some() {
            return Some(self.arm_some_variant_ctor(expr, result_ty));
        }
        Some(match &expr.kind {
            IrExprKind::Record { .. } if self.aggregate_field_tys(&expr.ty).is_some() => {
                self.arm_some_record(expr, result_ty)
            }
            IrExprKind::Tuple { .. }
                if matches!(&expr.ty,
                    Ty::Tuple(tys) if tys.len() == 2
                        && matches!(tys[0], Ty::String) && matches!(tys[1], Ty::String)) =>
            {
                self.arm_some_str_str_tuple(expr, result_ty)
            }
            _ if matches!(&expr.ty,
                Ty::Tuple(tys) if tys.len() == 2
                    && matches!(tys[0], Ty::Int) && matches!(tys[1], Ty::String)) =>
            {
                self.arm_some_int_str_tuple(expr, result_ty)
            }
            IrExprKind::Tuple { .. }
                if matches!(&expr.ty,
                    Ty::Tuple(tys) if !tys.is_empty() && tys.iter().all(|t| !is_heap_ty(t))) =>
            {
                self.arm_some_scalar_tuple(expr, result_ty)
            }
            IrExprKind::Tuple { .. }
                if matches!(&expr.ty,
                    Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String)
                        && !is_heap_ty(&tys[1])) =>
            {
                self.arm_some_str_scalar_tuple(expr, result_ty)
            }
            _ => return None,
        })
    }

    fn arm_some_record(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let piece = self
            .try_lower_record_construct(expr)
            .or_else(|| self.try_lower_scalar_record_construct(expr))?;
        let obj = match self.record_or_anon_drop_type_name(&expr.ty) {
            Some(drop_fn) => self.materialize_opt_aggregate_some(piece, repr, drop_fn),
            None => self.materialize_opt_str_some(piece, repr),
        };
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
    }

    fn arm_some_variant_ctor(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let name = self.variant_ctor_of(expr)?;
        let type_name = self.variant_layouts.lookup_ctor_for(name, &expr.ty)?.0.to_string();
        let needs_rec = self.variant_layouts.needs_recursive_drop(&type_name, &|rn| {
            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
        });
        let piece = self.try_lower_variant_ctor(expr)?;
        let obj = if needs_rec {
            self.materialize_opt_aggregate_some(piece, repr, type_name)
        } else {
            self.materialize_opt_str_some(piece, repr)
        };
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
            
            
    }

    fn arm_some_str_str_tuple(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let IrExprKind::Tuple { elements } = &expr.kind else { return None };
        let elements = elements.clone();
        let piece = self.try_lower_tuple_construct(&elements)?;
        let obj = self.materialize_opt_str_some(piece, repr);
        self.value_drops.entry(obj).or_default().named_route = Some("opt_str_str".to_string());
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
            
            
    }

    fn arm_some_int_str_tuple(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let piece = self.lower_owned_heap_field(expr)?;
        let obj = self.materialize_opt_int_str_some(piece, repr);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
            
            
    }

    fn arm_some_scalar_tuple(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let IrExprKind::Tuple { elements } = &expr.kind else { return None };
        let elements = elements.clone();
        let piece = self.try_lower_scalar_tuple_construct(&elements)?;
        let obj = self.materialize_opt_str_some(piece, repr);
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
            
            
    }

    fn arm_some_str_scalar_tuple(&mut self, expr: &IrExpr, result_ty: &Ty) -> Option<ValueId> {
        let arm_mark = self.live_heap_handles.len();
        let repr = repr_of(result_ty).ok()?;
        let IrExprKind::Tuple { elements } = &expr.kind else { return None };
        let elements = elements.clone();
        let piece = self.try_lower_tuple_construct(&elements)?;
        let obj = self.materialize_opt_str_some(piece, repr);
        self.value_drops.entry(obj).or_default().named_route = Some("opt_str_int".to_string());
        self.ops.push(Op::Consume { v: obj });
        self.drop_arm_locals(arm_mark);
        Some(obj)
            
            
    }

    fn arm_some_heap_piece(&mut self, expr: &IrExpr) -> Option<ValueId> {
        Some(match &expr.kind {
            IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::IndexAccess { .. }
                if crate::lower::owned_tco_slots() => {
                let mark = self.live_heap_handles.len();
                let p = self.lower_owned_heap_field(expr)?;
                self.live_heap_handles.retain(|h| *h != p);
                self.drop_arm_locals(mark);
                p
            }
            IrExprKind::OptionSome { .. } | IrExprKind::OptionNone
            | IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. } => {
                let mark = self.live_heap_handles.len();
                let p = self.try_lower_option_ctor(expr, &expr.ty)?;
                self.live_heap_handles.retain(|h| *h != p);
                self.drop_arm_locals(mark);
                p
            }

            IrExprKind::Var { id } => {
                let src = self.value_for(*id).ok()?;
                let p = self.fresh_value();
                self.ops.push(Op::Dup { dst: p, src });
                p
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } => {
                let arm_mark = self.live_heap_handles.len();
                let lowered = self.lower_call_args(args).ok()?;
                let pr = repr_of(&expr.ty).ok()?;
                let p = self.fresh_value();
                self.ops.push(Op::CallFn {
                    dst: Some(p),
                    name: name.as_str().to_string(),
                    args: lowered,
                    result: Some(pr),
                });
                self.drop_arm_locals(arm_mark);
                p
            }
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                if is_heap_ty(&expr.ty) =>
            {
                let arm_mark = self.live_heap_handles.len();
                let p = self
                    .lower_pure_module_value_call(module.as_str(), func.as_str(), args, &expr.ty)
                    .ok()?;
                self.live_heap_handles.retain(|h| *h != p);
                self.drop_arm_locals(arm_mark);
                p
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatStr, .. } | IrExprKind::StringInterp { .. } => {
                let arm_mark = self.live_heap_handles.len();
                let p = match &expr.kind {
                    IrExprKind::StringInterp { parts } => self.try_lower_string_interp(parts)?,
                    _ => self.try_lower_concat_str(expr)?,
                };
                self.live_heap_handles.retain(|h| *h != p);
                self.drop_arm_locals(arm_mark);
                p
            }
            IrExprKind::BinOp { op: almide_ir::BinOp::ConcatList, .. } => {
                let arm_mark = self.live_heap_handles.len();
                let p = self.try_lower_concat_list(expr)?;
                self.live_heap_handles.retain(|h| *h != p);
                self.drop_arm_locals(arm_mark);
                p
            }
            IrExprKind::LitStr { value } => {
                let pr = repr_of(&expr.ty).ok()?;
                let p = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: p,
                    repr: pr,
                    init: Init::Str(value.clone()),
                });
                p
            }
            IrExprKind::List { elements } if Self::is_scalar_list_ty(&expr.ty) => {
                self.try_lower_scalar_list_slots(elements)?
            }
            IrExprKind::List { .. } => {
                let arm_mark = self.live_heap_handles.len();
                let p = self.try_lower_str_list_literal(expr)?;
                self.live_heap_handles.retain(|h| *h != p);
                self.drop_arm_locals(arm_mark);
                p
            }
            _ => return None,
        })
    }
}

include!("heap_result_diverge.rs");
