struct DefuncResultShape {
    fold_acc_ty: Option<Ty>,
    str_value_tuple: bool,
    str_str_tuple: bool,
    value: bool,
    record_drop: Option<String>,
    matrix: bool,
}

struct DefuncLoopSt {
    acc_local: Option<ValueId>,
    result_list: Option<ValueId>,
    result_h: Option<ValueId>,
    cursor: Option<ValueId>,
    i_v: ValueId,
    one_v: ValueId,
    eight: ValueId,
    i8_v: ValueId,
    elem: ValueId,
    src_heap: bool,
    heap_fold_acc: bool,
    has_result_elem: bool,
    second: Option<(ValueId, VarId, Ty)>,
    fuse_index: Option<VarId>,
}

impl LowerCtx {
    fn lower_defunc_list_hof_inner(
        &mut self,
        func: &str,
        xs: &IrExpr,
        lambda: DefuncLambda<'_>,
        acc: DefuncAcc<'_>,
        fuse: DefuncFusion<'_>,
    ) -> Option<ValueId> {
        if fuse.index.is_none() && fuse.second.is_none() {
            if let Some(inner) = self.defunc_inner_map(xs).filter(|m| (!m.3 || func != "filter")
                && crate::native_fusion::mergeable(&m.2, lambda.body, acc.init, false)) {
                let marks = (self.ops.len(), self.live_heap_handles.len(), self.lifted.len(), self.value_of.clone());
                let acc2 = DefuncAcc { init: acc.init, result_elem: acc.result_elem.clone() };
                let lambda2 = DefuncLambda { params: lambda.params, body: lambda.body };
                let fuse2 = DefuncFusion { index: None, second: None };
                if let Some(v) = self.lower_defunc_list_hof_loop(func, xs, lambda2, acc2, fuse2, Some(&inner)) {
                    return Some(v);
                }
                self.rollback_scalar_loop(marks.0, marks.1, marks.2, marks.3);
            }
        }
        self.lower_defunc_list_hof_loop(func, xs, lambda, acc, fuse, None)
    }

    fn defunc_inner_map(&self, xs: &IrExpr) -> Option<(IrExpr, VarId, IrExpr, bool)> {
        let IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func: f, .. }, args, .. } = &xs.kind else {
            return None;
        };
        if module.as_str() != "list" || f.as_str() != "map" || args.len() != 2 {
            return None;
        }
        let heap = is_heap_ty(list_elem_ty(&xs.ty)?);
        let (params, body) = match &args[1].kind {
            IrExprKind::Lambda { params, body, .. } => (params.clone(), (**body).clone()),
            IrExprKind::Var { id } => self.lambda_bindings.get(id).cloned()?,
            _ => return None,
        };
        (params.len() == 1).then(|| (args[0].clone(), params[0].0, body, heap))
    }

    fn lower_defunc_list_hof_loop(
        &mut self,
        func: &str,
        xs: &IrExpr,
        lambda: DefuncLambda<'_>,
        acc: DefuncAcc<'_>,
        fuse: DefuncFusion<'_>,
        inner: Option<&(IrExpr, VarId, IrExpr, bool)>,
    ) -> Option<ValueId> {
        let DefuncAcc { init, result_elem } = acc;
        let DefuncLambda { params, body } = lambda;
        let DefuncFusion { index: fuse_index, second: fuse_second } = fuse;
        use crate::PrimKind;
        let Some(shape) = self.classify_defunc_result_shape(func, init, &result_elem) else {
            crate::trace::trace("ALMIDE_DBG_ELEM", || {
                format!("[defunc] {func} result shape declined (elem {result_elem:?})")
            });
            return None;
        };
        let as_range;
        let hof_xs = xs;
        let xs = inner.map_or(xs, |m| &m.0);
        let xs = match &xs.kind {
            IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func: f, .. }, args, .. }
                if module.as_str() == "list" && f.as_str() == "range" && args.len() == 2
                    && matches!(args[0].ty, Ty::Int) && matches!(args[1].ty, Ty::Int) =>
            {
                as_range = IrExpr {
                    kind: IrExprKind::Range { start: Box::new(args[0].clone()), end: Box::new(args[1].clone()), inclusive: false },
                    ty: xs.ty.clone(),
                    span: xs.span,
                    def_id: None,
                };
                &as_range
            }
            _ => xs,
        };
        let mut range_unsigned = false;
        let (src_h, range_start_v, mut len_v) = if let IrExprKind::Range { start, end, inclusive } =
            &xs.kind
        {
            if !matches!(start.ty, Ty::Int) || !matches!(end.ty, Ty::Int) {
                return None;
            }
            let start_v = self.lower_scalar_value(start)?;
            let end_v = self.lower_scalar_value(end)?;
            let len = if func == "fold" {
                range_unsigned = true;
                self.int_range_count_unsigned(start_v, end_v, *inclusive)
            } else {
                self.int_range_count(start_v, end_v, *inclusive).2
            };
            (None, Some(start_v), len)
        } else {
            let list_v = match self.lower_call_args(std::slice::from_ref(xs)).ok()?.into_iter().next()? {
                CallArg::Handle(v) => v,
                _ => return None,
            };
            let h = self.fresh_value();
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![list_v] });
            let len = self.load_at_offset(h, 4, PrimKind::Load { width: 4 });
            (Some(h), None, len)
        };
        let second = match fuse_second {
            Some(pair) => {
                if src_h.is_none() {
                    return None;
                }
                let (s, min_len) = self.defunc_second_source(pair, len_v)?;
                len_v = min_len;
                Some(s)
            }
            None => None,
        };
        let (acc_local, result_list, result_h, cursor) =
            self.setup_defunc_state(func, init, &shape, len_v, result_elem.is_some())?;

        let i_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: i_v, value: 0 });
        let one_v = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: one_v, value: 1 });

        self.ops.push(Op::LoopStart);
        let cond_v = self.fresh_value();
        let cmp = if range_unsigned { IntOp::LtU } else { IntOp::Lt };
        self.ops.push(Op::IntBinOp { dst: cond_v, op: cmp, a: i_v, b: len_v });
        self.ops.push(Op::LoopBreakUnless { cond: cond_v });

        let i8_v = self.fresh_value();
        let eight = self.fresh_value();
        self.ops.push(Op::ConstInt { dst: eight, value: 8 });
        self.ops.push(Op::IntBinOp { dst: i8_v, op: IntOp::Mul, a: i_v, b: eight });
        let src_heap = matches!(&xs.ty,
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
                if a.len() == 1 && is_heap_ty(&a[0]));
        let elem = self.fresh_value();
        match (src_h, range_start_v) {
            (Some(h), _) => {
                let src_base = self.load_addr(h, 12);
                let src_addr = self.fresh_value();
                self.ops.push(Op::IntBinOp { dst: src_addr, op: IntOp::Add, a: src_base, b: i8_v });
                let read_kind = if src_heap { PrimKind::LoadHandle } else { PrimKind::Load { width: 8 } };
                self.ops.push(Op::Prim { kind: read_kind, dst: Some(elem), args: vec![src_addr] });
            }
            (None, Some(start_v)) => {
                self.ops.push(Op::IntBinOp { dst: elem, op: IntOp::Add, a: start_v, b: i_v });
            }
            (None, None) => unreachable!("source is a list handle or a range"),
        }
        let mut fused_mark = None;
        let (elem, src_heap) = match inner {
            Some((_, p, body, true)) => {
                self.value_of.insert(*p, elem);
                if src_heap {
                    if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a) = &xs.ty {
                        if a.len() == 1 && (matches!(&a[0], Ty::Tuple(_)) || self.aggregate_field_tys(&a[0]).is_some()) {
                            self.param_values.insert(elem);
                            self.materialized_aggregates.insert(elem);
                        }
                    }
                }
                let elem_param = if func == "fold" { params.get(1)?.0 } else { params.first()?.0 };
                let elem_ty = list_elem_ty(&hof_xs.ty)?.clone();
                fused_mark = Some(self.live_heap_handles.len());
                self.in_frame += 1;
                self.in_defunc_body += 1;
                let r = self.lower_bind_heap(elem_param, &elem_ty, body);
                self.in_defunc_body -= 1;
                self.in_frame -= 1;
                r.ok()?;
                (*self.value_of.get(&elem_param)?, false)
            }
            Some((_, p, body, false)) => {
                self.value_of.insert(*p, elem);
                if src_heap {
                    if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a) = &xs.ty {
                        if a.len() == 1 && (matches!(&a[0], Ty::Tuple(_)) || self.aggregate_field_tys(&a[0]).is_some()) {
                            self.param_values.insert(elem);
                            self.materialized_aggregates.insert(elem);
                        }
                    }
                }
                let mark = self.live_heap_handles.len();
                self.in_frame += 1;
                self.in_defunc_body += 1;
                self.scalar_loop_depth += 1;
                let v = self.lower_scalar_value(body);
                self.scalar_loop_depth -= 1;
                self.in_defunc_body -= 1;
                self.in_frame -= 1;
                let v = v?;
                self.drop_arm_locals(mark);
                (v, false)
            }
            None => (elem, src_heap),
        };

        let st = DefuncLoopSt {
            acc_local,
            result_list,
            result_h,
            cursor,
            i_v,
            one_v,
            eight,
            i8_v,
            elem,
            src_heap,
            heap_fold_acc: shape.fold_acc_ty.is_some(),
            has_result_elem: result_elem.is_some(),
            second,
            fuse_index,
        };
        self.bind_defunc_iter_params(func, params, hof_xs, &st);
        // A callback that leaves with an error leaves with the block being built, which the exit
        // releases like every other live handle. On wasm the unwritten slots are not yet values.
        let building: Vec<ValueId> = if crate::lower::owned_tco_slots() {
            let acc = st.acc_local.filter(|_| st.heap_fold_acc);
            st.result_list.into_iter().chain(acc).filter(|v| !self.live_heap_handles.contains(v)).collect()
        } else {
            Vec::new()
        };
        self.live_heap_handles.extend(building.iter().copied());
        let lowered = self.lower_defunc_body_value(func, body, params[0].0, result_elem.as_ref(), &st);
        self.live_heap_handles.retain(|v| !building.contains(v));
        let (body_v, cond_acc_handled) = lowered?;
        if !cond_acc_handled {
            self.store_defunc_iteration(func, &st, body_v)?;
        }
        if let Some(mark) = fused_mark {
            self.drop_arm_locals(mark);
        }

        let next_v = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: next_v, op: IntOp::Add, a: i_v, b: one_v });
        self.ops.push(Op::SetLocal { local: i_v, src: next_v });
        self.ops.push(Op::LoopEnd);

        self.finish_defunc_hof(func, &st)
    }

    fn classify_defunc_result_shape(
        &self,
        func: &str,
        init: Option<&IrExpr>,
        result_elem: &Option<Ty>,
    ) -> Option<DefuncResultShape> {
        let fold_acc_ty: Option<Ty> =
            if func == "fold" { init.map(|e| e.ty.clone()).filter(is_heap_ty) } else { None };
        let str_value_tuple = matches!(&result_elem,
            Some(Ty::Tuple(tys)) if tys.len() == 2
                && matches!(tys[0], Ty::String) && crate::lower::is_value_ty(&tys[1]));
        let str_str_tuple = matches!(&result_elem,
            Some(Ty::Tuple(tys)) if tys.len() == 2
                && matches!(tys[0], Ty::String) && matches!(tys[1], Ty::String));
        let value = matches!(&result_elem, Some(t) if crate::lower::is_value_ty(t));
        let record_drop: Option<String> =
            result_elem.as_ref().and_then(|t| self.record_or_anon_drop_type_name(t));
        let scalar_record = result_elem.as_ref().is_some_and(|t| {
            self.aggregate_field_tys(t)
                .is_some_and(|(_, tys)| !tys.is_empty() && tys.iter().all(|ft| !is_heap_ty(ft)))
        });
        let scalar_list = matches!(result_elem.as_ref(),
            Some(Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, b))
                if b.len() == 1 && !is_heap_ty(&b[0]));
        let scalar_option = matches!(result_elem.as_ref(),
            Some(Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, b))
                if b.len() == 1 && !is_heap_ty(&b[0]));
        let matrix = matches!(result_elem.as_ref(),
            Some(Ty::Matrix)
            | Some(Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _)))
            || matches!(result_elem.as_ref(),
                Some(Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, b))
                    if b.len() == 1 && matches!(&b[0],
                        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, c)
                            if c.len() == 1 && !is_heap_ty(&c[0])));
        if let Some(elem) = result_elem {
            if !matches!(elem, Ty::String)
                && !str_value_tuple
                && !str_str_tuple
                && !value
                && !scalar_list
                && !scalar_option
                && !matrix
                && !scalar_record
                && record_drop.is_none()
            {
                crate::trace::trace("ALMIDE_DBG_ELEM", || {
                    format!("[defunc] result element shape declined: {elem:?}")
                });
                return None;
            }
        }
        Some(DefuncResultShape { fold_acc_ty, str_value_tuple, str_str_tuple, value, record_drop, matrix })
    }

    fn defunc_second_source(
        &mut self,
        pair: &(IrExpr, VarId, Ty),
        len_a: ValueId,
    ) -> Option<((ValueId, VarId, Ty), ValueId)> {
        use crate::PrimKind;
        let (b_expr, p1, t1) = pair;
        let b_v = match self
            .lower_call_args(std::slice::from_ref(b_expr))
            .ok()?
            .into_iter()
            .next()?
        {
            CallArg::Handle(v) => v,
            _ => return None,
        };
        let bh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(bh), args: vec![b_v] });
        let len_b = self.load_at_offset(bh, 4, PrimKind::Load { width: 4 });
        let lt = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: lt, op: IntOp::Lt, a: len_a, b: len_b });
        let min_v = self.fresh_value();
        self.ops.push(Op::IfThen { cond: lt, dst: Some(min_v) });
        self.ops.push(Op::Else { val: Some(len_a) });
        self.ops.push(Op::EndIf { val: Some(len_b) });
        Some(((bh, *p1, t1.clone()), min_v))
    }

    fn setup_defunc_state(
        &mut self,
        func: &str,
        init: Option<&IrExpr>,
        shape: &DefuncResultShape,
        len_v: ValueId,
        has_result_elem: bool,
    ) -> Option<(Option<ValueId>, Option<ValueId>, Option<ValueId>, Option<ValueId>)> {
        match func {
            "fold" => {
                let init_expr = init?;
                if is_heap_ty(&init_expr.ty) {
                    let acc = self.seed_heap_fold_acc(init_expr)?;
                    Some((Some(acc), None, None, None))
                } else {
                    let init_v = self.lower_scalar_value(init_expr)?;
                    let acc = self.fresh_value();
                    self.ops.push(Op::ConstInt { dst: acc, value: 0 });
                    self.ops.push(Op::SetLocal { local: acc, src: init_v });
                    Some((Some(acc), None, None, None))
                }
            }
            "map" | "filter" => {
                let (dst, rh, cur) = self.alloc_defunc_result(func, len_v, shape, has_result_elem);
                Some((None, Some(dst), Some(rh), cur))
            }
            _ => None,
        }
    }

    fn seed_heap_fold_acc(&mut self, init_expr: &IrExpr) -> Option<ValueId> {
        let seeded = match &init_expr.kind {
            IrExprKind::LitStr { value: s } => {
                let acc = self.fresh_value();
                self.ops.push(Op::Alloc {
                    dst: acc,
                    repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
                    init: crate::Init::Str(s.clone()),
                });
                Some(acc)
            }
            IrExprKind::Var { id } => {
                let src = self.value_for(*id).ok()?;
                let acc = self.fresh_value();
                self.ops.push(Op::Dup { dst: acc, src });
                Some(acc)
            }
            IrExprKind::List { .. } => self
                .try_lower_str_list_literal(init_expr)
                .or_else(|| self.try_lower_scalar_list_construct(init_expr)),
            _ => None,
        };
        let acc = seeded?;
        if crate::lower::is_list_list_str_ty(&init_expr.ty) {
            self.value_drops.entry(acc).or_default().list_list_str = true;
        } else if let Some(rname) = self.record_or_anon_drop_type_name(&init_expr.ty) {
            self.value_drops.entry(acc).or_default().named_route = Some(rname);
        } else if crate::lower::is_lenlist_list_ty(&init_expr.ty) {
            self.value_drops.entry(acc).or_default().named_route = Some("list_lenlist".to_string());
        } else if is_heap_elem_list_ty(&init_expr.ty) {
            self.value_drops.entry(acc).or_default().flat_elems = true;
        }
        Some(acc)
    }

    fn alloc_defunc_result(
        &mut self,
        func: &str,
        len_v: ValueId,
        shape: &DefuncResultShape,
        has_result_elem: bool,
    ) -> (ValueId, ValueId, Option<ValueId>) {
        use crate::PrimKind;
        let dst = self.fresh_value();
        self.ops.push(Op::Alloc {
            dst,
            repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT },
            init: crate::Init::DynList { len: len_v },
        });
        let rh = self.fresh_value();
        self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(rh), args: vec![dst] });
        if shape.str_value_tuple {
            self.str_value_elem_lists.insert(dst);
        } else if shape.str_str_tuple {
            self.value_drops.entry(dst).or_default().str_str_elems = true;
        } else if shape.value {
            self.value_elem_lists.insert(dst);
        } else if shape.matrix {
            self.value_drops.entry(dst).or_default().list_list_str = true;
        } else if let Some(rname) = &shape.record_drop {
            self.value_drops.entry(dst).or_default().named_route = Some(format!("list_{rname}"));
        } else if has_result_elem {
            self.value_drops.entry(dst).or_default().flat_elems = true;
        }
        let cur = if func == "filter" {
            let c = self.fresh_value();
            self.ops.push(Op::ConstInt { dst: c, value: 0 });
            Some(c)
        } else {
            None
        };
        (dst, rh, cur)
    }

    fn bind_defunc_iter_params(
        &mut self,
        func: &str,
        params: &[(VarId, Ty)],
        xs: &IrExpr,
        st: &DefuncLoopSt,
    ) {
        
        let elem_param = if func == "fold" { params[1].0 } else { params[0].0 };
        self.value_of.insert(elem_param, st.elem);
        self.bind_defunc_second_elem(st);
        if st.src_heap {
            if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a) = &xs.ty {
                if a.len() == 1
                    && (matches!(&a[0], Ty::Tuple(_)) || self.aggregate_field_tys(&a[0]).is_some())
                {
                    self.param_values.insert(st.elem);
                    self.materialized_aggregates.insert(st.elem);
                }
            }
        }
        if func == "fold" {
            self.value_of.insert(params[0].0, st.acc_local.expect("acc_local is Some here: func == \"fold\" is the only path that reaches this branch"));
        }
        if let Some(i_var) = st.fuse_index {
            self.value_of.insert(i_var, st.i_v);
        }
    }

    fn bind_defunc_second_elem(&mut self, st: &DefuncLoopSt) {
        use crate::PrimKind;
        let Some((bh, p1, t1)) = &st.second else { return };
        let b_base = self.load_addr(*bh, 12);
        let b_addr = self.fresh_value();
        self.ops.push(Op::IntBinOp { dst: b_addr, op: IntOp::Add, a: b_base, b: st.i8_v });
        let b_elem = self.fresh_value();
        let b_read = if is_heap_ty(t1) { PrimKind::LoadHandle } else { PrimKind::Load { width: 8 } };
        self.ops.push(Op::Prim { kind: b_read, dst: Some(b_elem), args: vec![b_addr] });
        self.value_of.insert(*p1, b_elem);
        if is_heap_ty(t1) && (matches!(t1, Ty::Tuple(_)) || self.aggregate_field_tys(t1).is_some()) {
            self.param_values.insert(b_elem);
            self.materialized_aggregates.insert(b_elem);
        }
    }

    fn lower_defunc_body_value(
        &mut self,
        func: &str,
        body: &IrExpr,
        acc_param: VarId,
        result_elem: Option<&Ty>,
        st: &DefuncLoopSt,
    ) -> Option<(ValueId, bool)> {
        let body_mark = self.live_heap_handles.len();
        self.in_frame += 1;
        self.in_defunc_body += 1;
        let cond_acc_handled = func == "fold"
            && st.heap_fold_acc
            && st.acc_local.is_some()
            && {
                self.scalar_loop_depth += 1;
                let ok = self.try_lower_cond_heap_acc_fold(body, acc_param, st.acc_local.expect("acc_local is Some here: func == \"fold\" is the only path that reaches this branch"));
                self.scalar_loop_depth -= 1;
                ok
            };
        let body_v = if cond_acc_handled {
            Some(st.acc_local.expect("acc_local is Some here: func == \"fold\" is the only path that reaches this branch"))
        } else if let Some(elem_ty) = result_elem.filter(|_| func != "filter") {
            self.lower_heap_result_arm(body, elem_ty)
        } else if st.heap_fold_acc {
            self.scalar_loop_depth += 1;
            let v = self
                .try_lower_concat_str(body)
                .or_else(|| self.try_lower_concat_list(body))
                .or_else(|| self.try_lower_fold_acc_call(body));
            self.scalar_loop_depth -= 1;
            v
        } else {
            self.scalar_loop_depth += 1;
            let v = self.lower_scalar_value(body);
            self.scalar_loop_depth -= 1;
            v
        };
        self.in_defunc_body -= 1;
        self.in_frame -= 1;
        let body_v = body_v?;
        self.drop_arm_locals(body_mark);
        Some((body_v, cond_acc_handled))
    }
}

include!("defunc_hof_store.rs");
