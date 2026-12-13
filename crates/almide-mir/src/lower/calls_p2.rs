enum ArgOutcome {
    Value(CallArg),
    Pushed,
}

struct ConcatListElemShape {
    scalar_elem: bool,
    heap_elem: bool,
    str_value_elem: bool,
    list_str_elem: bool,
    flat_list_elem: bool,
    record_elem: Option<String>,
    str_str_elem: bool,
    int_str_elem: bool,
    str_int_elem: bool,
    scalar_aggregate_elem: bool,
    flat_variant_elem: bool,
    rich_variant_elem: Option<String>,
    closure_elem: bool,
    list_scalar_aggregate_elem: bool,
    lenlist_elem: Option<crate::lower::CtorElemClass>,
    opt_record_elem: Option<String>,
}

impl ConcatListElemShape {
    fn matches_no_admitted_family(&self) -> bool {
        !self.scalar_elem && !self.heap_elem && !self.str_value_elem && !self.list_str_elem
            && !self.flat_list_elem && !self.str_str_elem && !self.int_str_elem
            && !self.str_int_elem && !self.scalar_aggregate_elem && !self.flat_variant_elem
            && !self.closure_elem && !self.list_scalar_aggregate_elem
            && self.rich_variant_elem.is_none() && self.record_elem.is_none()
            && self.lenlist_elem.is_none() && self.opt_record_elem.is_none()
    }
}

fn is_str_value_tuple_elem(elem_ty: &Ty) -> bool {
    matches!(elem_ty,
        Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String)
            && crate::lower::is_value_ty(&tys[1]))
}

fn is_list_str_elem(elem_ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(elem_ty,
        Ty::Applied(TypeConstructorId::List, a)
            if a.len() == 1 && (matches!(a[0], Ty::String) || is_flat_scalar_list_elem(&a[0])))
}

fn is_flat_scalar_list_elem(elem_ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(elem_ty,
        Ty::Applied(TypeConstructorId::List, a)
            if a.len() == 1 && !is_heap_ty(&a[0]))
}

fn is_str_flat_block_tuple_elem(elem_ty: &Ty) -> bool {
    let flat_snd = |t: &Ty| {
        matches!(t, Ty::String)
            || matches!(t, Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, b)
                if b.len() == 1 && !is_heap_ty(&b[0]))
    };
    matches!(elem_ty,
        Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String) && flat_snd(&tys[1]))
}

fn is_int_str_tuple_elem(elem_ty: &Ty) -> bool {
    matches!(elem_ty,
        Ty::Tuple(tys) if tys.len() == 2 && !is_heap_ty(&tys[0]) && matches!(tys[1], Ty::String))
}

fn is_str_int_tuple_elem(elem_ty: &Ty) -> bool {
    matches!(elem_ty,
        Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::String) && matches!(tys[1], Ty::Int))
}

impl LowerCtx {
    fn concat_operands_via_binds(&mut self, operands: &[IrExpr]) -> Option<Vec<CallArg>> {
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        let mut vars = Vec::with_capacity(operands.len());
        for operand in operands {
            let tmp = self.fresh_synth_var();
            if self.lower_bind(tmp, &operand.ty, operand).is_err() {
                vars.clear();
                break;
            }
            vars.push(IrExpr {
                kind: IrExprKind::Var { id: tmp },
                ty: operand.ty.clone(),
                span: operand.span,
                def_id: None,
            });
        }
        let deferred = self.ops[ops_mark..]
            .iter()
            .any(|op| matches!(op, Op::Alloc { init: crate::Init::Opaque, .. }));
        let args = if vars.len() == operands.len() && !deferred {
            self.lower_call_args(&vars).ok()
        } else {
            None
        };
        if args.is_none() {
            self.ops.truncate(ops_mark);
            self.live_heap_handles.truncate(lhh_mark);
            self.lifted.truncate(lifted_mark);
        }
        args
    }

    pub(crate) fn try_lower_concat_str(&mut self, value: &IrExpr) -> Option<ValueId> {
        use almide_ir::BinOp;
        let IrExprKind::BinOp { op: BinOp::ConcatStr, left, right } = &value.kind else {
            return None;
        };
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let arg_exprs = [(**left).clone(), (**right).clone()];
        let args = match self.lower_call_args(&arg_exprs) {
            Ok(a) => a,
            Err(_) => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                self.concat_operands_via_binds(&arg_exprs)?
            }
        };
        let dst = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(dst),
            name: "__str_concat".to_string(),
            args,
            result: Some(Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }),
        });
        if self.in_interp == 0 && crate::charge_probe::charges_wanted() {
            self.ops.push(Op::ChargeDyn { site: 0, src: dst });
        }
        Some(dst)
    }

    pub(crate) fn try_lower_concat_list(&mut self, value: &IrExpr) -> Option<ValueId> {
        use almide_ir::BinOp;
        use almide_lang::types::constructor::TypeConstructorId;
        let IrExprKind::BinOp { op: BinOp::ConcatList, left, right } = &value.kind else {
            return None;
        };
        let elem_ty = match &value.ty {
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => a[0].clone(),
            _ => return None,
        };
        let shape = self.classify_concat_list_elem(&elem_ty);
        if shape.matches_no_admitted_family() {
            return self.try_lower_owned_list_concat(value, left, right, &elem_ty);
        }
        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let arg_exprs = [(**left).clone(), (**right).clone()];
        let args = match self.lower_concat_list_operands(&arg_exprs, &elem_ty, &shape) {
            Some(a) => a,
            None => {
                self.ops.truncate(ops_mark);
                self.live_heap_handles.truncate(lhh_mark);
                return None;
            }
        };
        let dst = self.fresh_value();
        let name = if shape.scalar_elem { crate::lower::LIST_CONCAT } else { crate::lower::LIST_CONCAT_RC };
        self.ops.push(Op::CallFn {
            dst: Some(dst),
            name: name.to_string(),
            args,
            result: Some(Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }),
        });
        self.register_concat_list_result_drop(shape, &elem_ty, dst);
        Some(dst)
    }

    fn classify_concat_list_elem(&self, elem_ty: &Ty) -> ConcatListElemShape {
        let scalar_elem = !is_heap_ty(elem_ty);
        let heap_elem =
            is_heap_ty(elem_ty) && (matches!(elem_ty, Ty::String | Ty::Bytes) || crate::lower::is_value_ty(elem_ty));
        let record_elem = self.record_or_anon_drop_type_name(elem_ty);
        let flat_variant_elem = self.variant_layouts.is_flat_variant_ty(elem_ty);
        let rich_variant_elem = self.variant_layouts.is_rich_variant_ty(elem_ty, &|rn| {
            crate::lower::canonical_record_key(&self.record_layouts, rn).is_some()
        });
        let closure_elem = matches!(elem_ty, Ty::Fn { .. });
        let lenlist_elem = crate::lower::lenlist_elem_class(elem_ty);
        let opt_record_elem = (|| {
            use almide_lang::types::constructor::TypeConstructorId as TC;
            if let Ty::Applied(TC::Option, oa) = elem_ty {
                if let [Ty::Named(n, args)] = &oa[..] {
                    if args.is_empty()
                        && self.custom_variant_type_name(&oa[0]).is_none()
                        && self.aggregate_field_tys(&oa[0]).is_some()
                    {
                        return Some(n.as_str().to_string());
                    }
                }
            }
            None
        })();
        ConcatListElemShape {
            scalar_elem,
            heap_elem,
            str_value_elem: is_str_value_tuple_elem(elem_ty),
            list_str_elem: is_list_str_elem(elem_ty),
            flat_list_elem: is_flat_scalar_list_elem(elem_ty),
            record_elem,
            str_str_elem: is_str_flat_block_tuple_elem(elem_ty),
            int_str_elem: is_int_str_tuple_elem(elem_ty),
            str_int_elem: is_str_int_tuple_elem(elem_ty),
            scalar_aggregate_elem: self.is_scalar_aggregate_elem(elem_ty),
            flat_variant_elem,
            rich_variant_elem,
            closure_elem,
            list_scalar_aggregate_elem: self.is_list_scalar_aggregate_elem(elem_ty),
            lenlist_elem,
            opt_record_elem,
        }
    }

    fn is_scalar_aggregate_elem(&self, elem_ty: &Ty) -> bool {
        self.aggregate_field_tys(elem_ty)
            .and_then(|(_, tys)| crate::lower::layout::scalar_slots(&tys))
            .is_some()
    }

    fn is_list_scalar_aggregate_elem(&self, elem_ty: &Ty) -> bool {
        matches!(elem_ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a) if a.len() == 1)
            && match elem_ty {
                Ty::Applied(_, a) => self
                    .aggregate_field_tys(&a[0])
                    .and_then(|(_, tys)| crate::lower::layout::scalar_slots(&tys))
                    .is_some(),
                _ => false,
            }
    }

    fn lower_concat_list_operands(
        &mut self,
        arg_exprs: &[IrExpr; 2],
        elem_ty: &Ty,
        shape: &ConcatListElemShape,
    ) -> Option<Vec<CallArg>> {
        if shape.record_elem.is_some() || shape.scalar_aggregate_elem {
            let mut out: Vec<CallArg> = Vec::with_capacity(arg_exprs.len());
            let mut ok = true;
            for a in arg_exprs {
                if !self.lower_forced_literal_concat_operand(a, elem_ty, shape, &mut out) {
                    ok = false;
                    break;
                }
            }
            if ok { Some(out) } else { None }
        } else {
            self.lower_call_args(arg_exprs).ok()
        }
    }

    fn lower_forced_literal_concat_operand(
        &mut self,
        a: &IrExpr,
        elem_ty: &Ty,
        shape: &ConcatListElemShape,
        out: &mut Vec<CallArg>,
    ) -> bool {
        if matches!(a.kind, IrExprKind::List { .. }) {
            match self.try_lower_record_list_literal_as(a, Some(elem_ty)) {
                Some(d) => {
                    out.push(CallArg::Handle(d));
                    true
                }
                None if shape.record_elem.is_some()
                    && !matches!(&a.kind, IrExprKind::List { elements } if elements.is_empty()) =>
                {
                    false
                }
                None => match self.lower_call_args(std::slice::from_ref(a)) {
                    Ok(mut la) => {
                        out.append(&mut la);
                        true
                    }
                    Err(_) => false,
                },
            }
        } else {
            match self.lower_call_args(std::slice::from_ref(a)) {
                Ok(mut la) => {
                    out.append(&mut la);
                    true
                }
                Err(_) => false,
            }
        }
    }

    fn register_concat_list_result_drop(
        &mut self,
        shape: ConcatListElemShape,
        elem_ty: &Ty,
        dst: ValueId,
    ) {
        if self.register_concat_list_block_or_tuple_drop(&shape, elem_ty, dst) {
            return;
        }
        self.register_concat_list_nested_or_variant_drop(shape, dst);
    }

    fn register_concat_list_block_or_tuple_drop(
        &mut self,
        shape: &ConcatListElemShape,
        elem_ty: &Ty,
        dst: ValueId,
    ) -> bool {
        if shape.heap_elem {
            if crate::lower::is_value_ty(elem_ty) {
                self.value_elem_lists.insert(dst);
            } else {
                self.value_drops.entry(dst).or_default().flat_elems = true;
            }
            return true;
        }
        if shape.flat_variant_elem {
            self.value_drops.entry(dst).or_default().flat_elems = true;
            return true;
        }
        if shape.str_value_elem {
            self.str_value_elem_lists.insert(dst);
            return true;
        }
        if shape.str_str_elem {
            self.value_drops.entry(dst).or_default().str_str_elems = true;
            return true;
        }
        if shape.int_str_elem {
            self.value_drops.entry(dst).or_default().named_route = Some("list_int_str".to_string());
            return true;
        }
        if shape.str_int_elem {
            self.value_drops.entry(dst).or_default().named_route = Some("list_str_int".to_string());
            return true;
        }
        if shape.scalar_aggregate_elem {
            self.value_drops.entry(dst).or_default().flat_elems = true;
            return true;
        }
        if let Some(class) = &shape.lenlist_elem {
            match class {
                crate::lower::CtorElemClass::Flat => {
                    self.value_drops.entry(dst).or_default().flat_elems = true;
                }
                crate::lower::CtorElemClass::LenLoop => {
                    self.value_drops.entry(dst).or_default().named_route = Some("list_lenlist".to_string());
                }
            }
            return true;
        }
        if let Some(rname) = &shape.opt_record_elem {
            self.value_drops.entry(dst).or_default().named_route =
                Some(format!("list_opt_{}", crate::lower::drop_fn_ident(rname)));
            return true;
        }
        false
    }

    fn register_concat_list_nested_or_variant_drop(
        &mut self,
        shape: ConcatListElemShape,
        dst: ValueId,
    ) {
        if shape.list_str_elem || shape.list_scalar_aggregate_elem {
            self.value_drops.entry(dst).or_default().list_list_str = true;
            return;
        }
        if shape.flat_list_elem {
            self.value_drops.entry(dst).or_default().flat_elems = true;
            return;
        }
        if shape.closure_elem {
            self.value_drops.entry(dst).or_default().named_route = Some("list_closure".to_string());
            return;
        }
        if let Some(vname) = shape.rich_variant_elem {
            self.value_drops.entry(dst).or_default().named_route = Some(format!("list_{vname}"));
            return;
        }
        if let Some(rname) = shape.record_elem {
            self.value_drops.entry(dst).or_default().named_route = Some(format!("list_{rname}"));
        }
    }

    pub(crate) fn try_lower_string_interp(&mut self, parts: &[IrStringPart]) -> Option<ValueId> {
        // SAFETY GATE: "expandable" is a STATIC over-approximation (a `Var` need not denote a
        // materialized block — e.g. `let p = f()` is an Opaque call result). Reading its fields
        // would print garbage. So when the desugar WOULD expand a part but the var is NOT in
        // `materialized_aggregates` at lowering time, route the WHOLE interp to the compound WALL
        // — padded to the gate's synthetic-call count so `mir == ir` still holds (the extra calls
        // are pure elided markers; the one unlinked `compound.to_string` walls the function).
        if self.first_unmaterialized_expand_part(parts) {
            return Some(self.lower_interp_compound_wall(parts));
        }
        let tree = crate::lower::desugar_string_interp(parts, &self.record_layouts)?;
        self.in_interp += 1;
        let out = self.try_lower_concat_str(&tree);
        self.in_interp -= 1;
        if out.is_none() {
            crate::trace::trace("ALMIDE_DBG_ELEM", || format!("[interp] lowering declined: {parts:?}"));
        }
        out
    }

    fn first_unmaterialized_expand_part(&self, parts: &[IrStringPart]) -> bool {
        parts.iter().any(|p| {
            let IrStringPart::Expr { expr } = p else { return false };
            if !crate::lower::aggregate_part_expandable(expr, &self.record_layouts) {
                return false;
            }
            let materialized = match &expr.kind {
                IrExprKind::Var { id } => self
                    .value_of
                    .get(id)
                    .is_some_and(|v| self.materialized_aggregates.contains(v)),
                _ => false,
            };
            !materialized
        })
    }

    fn lower_interp_compound_wall(&mut self, parts: &[IrStringPart]) -> ValueId {
        let gate_count = crate::lower::interp_synthetic_call_names(parts, &self.record_layouts).len();
        let mut emitted = 0usize;
        let dst = self.fresh_value();
        self.ops.push(Op::CallFn {
            dst: Some(dst),
            name: "compound.to_string".to_string(),
            args: Vec::new(),
            result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }),
        });
        emitted += 1;
        while emitted < gate_count {
            self.ops.push(Op::CallFn {
                dst: None,
                name: "__str_concat".to_string(),
                args: Vec::new(),
                result: None,
            });
            emitted += 1;
        }
        dst
    }

    pub(crate) fn lower_call_args(&mut self, args: &[IrExpr]) -> Result<Vec<CallArg>, LowerError> {
        let mut out = Vec::with_capacity(args.len());
        for a in args {
            self.lower_call_arg_into(a, &mut out)?;
        }
        Ok(out)
    }

    fn lower_call_arg_into(
        &mut self,
        a: &IrExpr,
        out: &mut Vec<CallArg>,
    ) -> Result<(), LowerError> {
        let mut outcome = None;
        if outcome.is_none() {
            outcome = self.lower_call_arg_leaf(a, out)?;
        }
        if outcome.is_none() {
            outcome = self.lower_call_arg_aggregate(a, out)?;
        }
        if outcome.is_none() {
            outcome = self.lower_call_arg_operator(a, out)?;
        }
        if outcome.is_none() {
            outcome = self.lower_call_arg_call(a, out)?;
        }
        match outcome {
            Some(ArgOutcome::Value(arg)) => {
                out.push(arg);
                Ok(())
            }
            Some(ArgOutcome::Pushed) => Ok(()),
            None => Err(LowerError::shaped(
                a.span,
                WallShape::CallArgument,
                format!("call argument {} not in this brick", kind_name(&a.kind)),
            )),
        }
    }
}

include!("calls_arg.rs");
