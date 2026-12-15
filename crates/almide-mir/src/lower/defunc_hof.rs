pub(crate) struct DefuncAcc<'a> {
    pub init: Option<&'a IrExpr>,
    pub result_elem: Option<Ty>,
}

#[derive(Copy, Clone)]
pub(crate) struct DefuncLambda<'a> {
    pub params: &'a [(VarId, Ty)],
    pub body: &'a IrExpr,
}

#[derive(Copy, Clone)]
pub(crate) struct DefuncFusion<'a> {
    pub index: Option<VarId>,
    pub second: Option<&'a (IrExpr, VarId, Ty)>,
}

impl LowerCtx {
    pub(crate) fn try_lower_defunc_list_hof(
        &mut self,
        func: &str,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        if crate::lower::owned_tco_slots() && crate::native_parallel_maps::is_wrapper(&self.fn_name) { return None; }
        let (_, _, _, lambda_body) = self.defunc_call_shape(func, args)?;
        let marks = (self.ops.len(), self.live_heap_handles.len(), self.lifted.len(), self.value_of.clone());
        let mut vars: Vec<VarId> = Vec::new();
        crate::lower::collect_heap_reassign_vars_in_expr(&lambda_body, &mut vars);
        self.precopy_borrowed_vars(vars);
        let result = self.try_lower_defunc_list_hof_routes(func, args, result_ty);
        if result.is_none() {
            self.rollback_scalar_loop(marks.0, marks.1, marks.2, marks.3);
        }
        result
    }

    fn try_lower_defunc_list_hof_routes(
        &mut self,
        func: &str,
        args: &[IrExpr],
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let (xs, init_idx, lambda_params, lambda_body) = self.defunc_call_shape(func, args)?;
        let (params, body) = (&lambda_params, &lambda_body);
        if func == "find" {
            return self.defunc_find_route(xs, params, body, result_ty);
        }
        if let Some(init) = init_idx.map(|ix| &args[ix]) {
            if let Some(dst) = self.defunc_acc_fold_routes(xs, params, body, init, result_ty) {
                return Some(dst);
            }
        }
        let (fuse_holder, fuse_index, fuse_second, fused_src) =
            detect_defunc_fusion(func, xs, params, body);
        let fused = fuse_holder.as_ref().map(|(p, b)| {
            (fused_src.expect("a fused source accompanies every fusion holder"), p.as_slice(), b)
        });
        let (xs, params, body) = fused.unwrap_or((xs, params.as_slice(), body));
        let gate = defunc_result_gate(func, result_ty)?;
        let expected_params = if func == "fold" { 2 } else { 1 };
        if params.len() != expected_params {
            return None;
        }

        let ops_mark = self.ops.len();
        let lhh_mark = self.live_heap_handles.len();
        let lifted_mark = self.lifted.len();
        let value_of_snapshot = self.value_of.clone();

        if let Some(init_e) = init_idx.map(|ix| &args[ix]) {
            if let Some(dst) = self.defunc_scalar_tuple_routes(
                xs, DefuncLambda { params, body }, init_e, fuse_index, result_ty,
            ) {
                return Some(dst);
            }
        }
        let result = self.run_defunc_route(
            func,
            xs,
            DefuncRoute {
                lambda: DefuncLambda { params, body },
                init: init_idx.map(|i| &args[i]),
                fuse: DefuncFusion { index: fuse_index, second: fuse_second.as_ref() },
                gate,
            },
        );
        if result.is_none() {
            crate::trace::trace("ALMIDE_DBG_ELEM", || {
                format!("[defunc] {func} route declined (rolled back)")
            });
            self.rollback_scalar_loop(ops_mark, lhh_mark, lifted_mark, value_of_snapshot);
        } else {
            self.last_call_had_unlifted_closure = false;
        }
        result
    }

    #[allow(clippy::type_complexity)]
    fn defunc_call_shape<'a>(
        &self,
        func: &str,
        args: &'a [IrExpr],
    ) -> Option<(&'a IrExpr, Option<usize>, Vec<(VarId, Ty)>, IrExpr)> {
        let (xs, lambda_idx, init_idx) = match func {
            "map" | "filter" | "flat_map" | "filter_map" | "find" if args.len() == 2 => {
                (&args[0], 1usize, None)
            }
            "fold" if args.len() == 3 => (&args[0], 2usize, Some(1usize)),
            _ => return None,
        };
        let (params, body) = match &args[lambda_idx].kind {
            IrExprKind::Lambda { params, body, .. } => (params.clone(), (**body).clone()),
            IrExprKind::Var { id } => self.lambda_bindings.get(id).cloned()?,
            _ => return None,
        };
        Some((xs, init_idx, params, body))
    }

    fn run_defunc_route(
        &mut self,
        func: &str,
        xs: &IrExpr,
        route: DefuncRoute<'_>,
    ) -> Option<ValueId> {
        let DefuncRoute { lambda, init, fuse, gate } = route;
        let DefuncLambda { params, body } = lambda;
        if gate.str_acc {
            self.lower_defunc_str_acc_hof(xs, params, body)
        } else if gate.filter_map_heap {
            match gate.result_elem.as_ref() {
                Some(elem) => self.lower_defunc_filter_map_hof(xs, params, body, elem),
                None => None,
            }
        } else {
            self.lower_defunc_list_hof_inner(
                func,
                xs,
                DefuncLambda { params, body },
                DefuncAcc { init, result_elem: gate.result_elem },
                fuse,
            )
        }
    }

    fn defunc_find_route(
        &mut self,
        xs: &IrExpr,
        params: &[(VarId, Ty)],
        body: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let f_ops = self.ops.len();
        let f_lhh = self.live_heap_handles.len();
        let f_lifted = self.lifted.len();
        let f_vo = self.value_of.clone();
        if let Some(dst) = self.try_lower_defunc_find(xs, params, body, result_ty) {
            self.last_call_had_unlifted_closure = false;
            return Some(dst);
        }
        self.rollback_scalar_loop(f_ops, f_lhh, f_lifted, f_vo);
        None
    }

    fn defunc_acc_fold_routes(
        &mut self,
        xs: &IrExpr,
        params: &[(VarId, Ty)],
        body: &IrExpr,
        init: &IrExpr,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let tup_mark = self.ops.len();
        let tup_lhh = self.live_heap_handles.len();
        let tup_lifted = self.lifted.len();
        let tup_vo = self.value_of.clone();
        if let Some(dst) = self.try_lower_defunc_tuple_acc_fold(xs, params, body, init, result_ty) {
            self.last_call_had_unlifted_closure = false;
            return Some(dst);
        }
        self.rollback_scalar_loop(tup_mark, tup_lhh, tup_lifted, tup_vo);
        let rec_mark = self.ops.len();
        let rec_lhh = self.live_heap_handles.len();
        let rec_lifted = self.lifted.len();
        let rec_vo = self.value_of.clone();
        if let Some(dst) = self.try_lower_defunc_record_acc_fold(xs, params, body, init, result_ty) {
            self.last_call_had_unlifted_closure = false;
            return Some(dst);
        }
        self.rollback_scalar_loop(rec_mark, rec_lhh, rec_lifted, rec_vo);
        None
    }

    fn defunc_scalar_tuple_routes(
        &mut self,
        xs: &IrExpr,
        lambda: DefuncLambda<'_>,
        init_e: &IrExpr,
        fuse_index: Option<VarId>,
        result_ty: &Ty,
    ) -> Option<ValueId> {
        let DefuncLambda { params, body } = lambda;
        if matches!(result_ty, Ty::Tuple(ts) if ts.len() == 2
            && !is_heap_ty(&ts[0]) && !is_heap_ty(&ts[1]))
        {
            if let Some(dst) = self.try_lower_defunc_scalar_tuple_fold(
                xs, DefuncLambda { params, body }, init_e, fuse_index, result_ty,
            ) {
                return Some(dst);
            }
        }
        self.try_lower_defunc_opt_tuple_fold(
            xs, DefuncLambda { params, body }, init_e, fuse_index, result_ty,
        )
    }
}

struct DefuncGate {
    str_acc: bool,
    filter_map_heap: bool,
    result_elem: Option<Ty>,
}

struct DefuncRoute<'a> {
    lambda: DefuncLambda<'a>,
    init: Option<&'a IrExpr>,
    fuse: DefuncFusion<'a>,
    gate: DefuncGate,
}

fn list_elem_ty(result_ty: &Ty) -> Option<&Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    match result_ty {
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => Some(&a[0]),
        _ => None,
    }
}

fn defunc_heap_elem_result(func: &str, result_ty: &Ty) -> bool {
    matches!(func, "map" | "filter") && list_elem_ty(result_ty).is_some_and(is_heap_ty)
}

fn defunc_str_acc_result(func: &str, result_ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(func, "flat_map" | "filter_map")
        && matches!(list_elem_ty(result_ty), Some(Ty::String))
        || (func == "flat_map"
            && matches!(list_elem_ty(result_ty),
                Some(Ty::Matrix | Ty::Applied(TypeConstructorId::Matrix, _))))
}

fn defunc_filter_map_heap_result(func: &str, result_ty: &Ty) -> bool {
    func == "filter_map"
        && list_elem_ty(result_ty)
            .is_some_and(|e| is_heap_ty(e) && !matches!(e, Ty::String))
}

fn defunc_result_gate(func: &str, result_ty: &Ty) -> Option<DefuncGate> {
    let heap_elem = defunc_heap_elem_result(func, result_ty);
    let native_option = crate::lower::owned_tco_slots() && func == "filter_map"
        && matches!(list_elem_ty(result_ty), Some(Ty::String));
    let str_acc = defunc_str_acc_result(func, result_ty) && !native_option;
    let filter_map_heap = defunc_filter_map_heap_result(func, result_ty) || native_option;
    let scalar_list_result = list_elem_ty(result_ty).is_some_and(|e| !is_heap_ty(e));
    let result_ok = match func {
        "map" | "filter" => heap_elem || scalar_list_result,
        "fold" => true,
        "flat_map" => str_acc,
        "filter_map" => str_acc || filter_map_heap,
        _ => false,
    };
    if !result_ok {
        return None;
    }
    let result_elem: Option<Ty> = if heap_elem || filter_map_heap {
        list_elem_ty(result_ty).cloned()
    } else {
        None
    };
    Some(DefuncGate { str_acc, filter_map_heap, result_elem })
}

#[allow(clippy::type_complexity)]
fn detect_defunc_fusion<'a>(
    func: &str,
    xs: &'a IrExpr,
    params: &[(VarId, Ty)],
    body: &IrExpr,
) -> (
    Option<(Vec<(VarId, Ty)>, IrExpr)>,
    Option<VarId>,
    Option<(IrExpr, VarId, Ty)>,
    Option<&'a IrExpr>,
) {
    if func == "map" {
        if let Some((real, i_var, key_var, key_ty, tail)) = detect_enum_map_fusion(xs, params, body)
        {
            return (Some((vec![(key_var, key_ty)], tail)), Some(i_var), None, Some(real));
        }
        if let Some((a, b, p0, t0, p1, t1, new_body)) = detect_zip_map_fusion(xs, params, body) {
            return (
                Some((vec![(p0, t0)], new_body)),
                None,
                Some((b.clone(), p1, t1)),
                Some(a),
            );
        }
    } else if func == "fold" {
        if let Some((real, i_var, acc_param, key_var, key_ty, tail)) =
            detect_enum_fold_fusion(xs, params, body)
        {
            return (
                Some((vec![acc_param, (key_var, key_ty)], tail)),
                Some(i_var),
                None,
                Some(real),
            );
        }
    }
    (None, None, None, None)
}

include!("defunc_hof_inner.rs");
