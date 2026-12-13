fn resolve_call_target_module_method(target: &CallTarget) -> Option<(Option<&str>, String)> {
    match target {
        CallTarget::Method { method, .. } => Some((None, method.as_str().to_string())),
        CallTarget::Module { module, func, .. } => {
            let m = module.as_str();
            if m == "list" || m == "option" || m == "result" {
                Some((Some(m), func.as_str().to_string()))
            } else {
                None
            }
        }
        CallTarget::Named { name } => {
            let s = name.as_str();
            if let Some(rest) = s.strip_prefix("almide_rt_list_") {
                Some((Some("list"), rest.to_string()))
            } else if let Some(rest) = s.strip_prefix("almide_rt_option_") {
                Some((Some("option"), rest.to_string()))
            } else if let Some(rest) = s.strip_prefix("almide_rt_result_") {
                Some((Some("result"), rest.to_string()))
            } else {
                None
            }
        }
        _ => None,
    }
}

fn resolve_elem_source(module: Option<&str>, name: &str) -> Option<(ElemSource, &'static [usize])> {
    match module {
        Some("option") if OPTION_INNER_METHODS.iter().any(|m| *m == name) => Some((ElemSource::OptionInner, &[0])),
        Some("result") if RESULT_OK_METHODS.iter().any(|m| *m == name) => Some((ElemSource::ResultOk, &[0])),
        Some("result") if RESULT_ERR_METHODS.iter().any(|m| *m == name) => Some((ElemSource::ResultErr, &[0])),
        _ if LIST_ELEM_FIRST_METHODS.iter().any(|m| *m == name) => Some((ElemSource::ListElem, &[0])),
        _ if LIST_ELEM_SECOND_METHODS.iter().any(|m| *m == name) => Some((ElemSource::ListElem, &[1])),
        _ if LIST_ELEM_BOTH_METHODS.iter().any(|m| *m == name) => Some((ElemSource::ListElem, &[0, 1])),
        _ => None,
    }
}

fn resolve_call_elem_ty(source: &ElemSource, args: &[IrExpr], vt: &VarTable) -> Option<Ty> {
    let a = args.first()?;
    match source {
        ElemSource::ListElem    => resolve_list_elem_ty(a, vt),
        ElemSource::OptionInner => resolve_option_inner_ty(a, vt),
        ElemSource::ResultOk    => resolve_result_ok_ty(a, vt),
        ElemSource::ResultErr   => resolve_result_err_ty(a, vt),
    }
}

fn resolve_fold_acc_ty(module: Option<&str>, name: &str, args: &[IrExpr], vt: &VarTable) -> Option<Ty> {
    if !(module == Some("list") && (name == "fold" || name == "scan")) {
        return None;
    }
    args.get(1).and_then(|a| {
        if !a.ty.has_unresolved_deep() {
            Some(a.ty.clone())
        } else if let IrExprKind::Var { id } = &a.kind {
            if (id.0 as usize) < vt.len() {
                let t = &vt.get(*id).ty;
                if !t.has_unresolved_deep() { Some(t.clone()) } else { None }
            } else { None }
        } else { None }
    })
}

fn apply_lambda_param_types(
    arg: &mut IrExpr,
    elem_param_indices: &[usize],
    elem_ty: &Ty,
    acc_ty: &Option<Ty>,
    vt: &mut VarTable,
) {
    let IrExprKind::Lambda { params, body, .. } = &mut arg.kind else { return };
    apply_lambda_param_types_update_params(params, elem_param_indices, elem_ty, acc_ty, vt);
    let body_ret = infer_body_result_ty(body, params);
    apply_lambda_fn_ty_wrapper(&mut arg.ty, elem_param_indices, elem_ty, acc_ty, body_ret);
}

fn apply_lambda_param_types_update_params(
    params: &mut [(VarId, Ty)],
    elem_param_indices: &[usize],
    elem_ty: &Ty,
    acc_ty: &Option<Ty>,
    vt: &mut VarTable,
) {
    for &pidx in elem_param_indices {
        if let Some((vid, pty)) = params.get_mut(pidx) {
            if pty.has_unresolved_deep() {
                *pty = elem_ty.clone();
                if (vid.0 as usize) < vt.len() && vt.get(*vid).ty.has_unresolved_deep() {
                    vt.entries[vid.0 as usize].ty = elem_ty.clone();
                }
            }
        }
    }
    if let Some(a_ty) = acc_ty {
        if let Some((vid, pty)) = params.get_mut(0) {
            if pty.has_unresolved_deep() {
                *pty = a_ty.clone();
                if (vid.0 as usize) < vt.len() && vt.get(*vid).ty.has_unresolved_deep() {
                    vt.entries[vid.0 as usize].ty = a_ty.clone();
                }
            }
        }
    }
}

fn apply_lambda_fn_ty_wrapper(
    arg_ty: &mut Ty,
    elem_param_indices: &[usize],
    elem_ty: &Ty,
    acc_ty: &Option<Ty>,
    body_ret: Option<Ty>,
) {
    let Ty::Fn { params: fparams, ret } = arg_ty else { return };
    for &pidx in elem_param_indices {
        if let Some(fp) = fparams.get_mut(pidx) {
            if fp.has_unresolved_deep() { *fp = elem_ty.clone(); }
        }
    }
    if let Some(a_ty) = acc_ty {
        if let Some(fp) = fparams.get_mut(0) {
            if fp.has_unresolved_deep() { *fp = a_ty.clone(); }
        }
        if ret.has_unresolved_deep() { **ret = a_ty.clone(); }
    }
    if ret.has_unresolved_deep() {
        if let Some(r) = body_ret { **ret = r; }
    }
}

fn resolve_call_lambdas(target: &CallTarget, args: &mut Vec<IrExpr>, vt: &mut VarTable) {
    let Some((module, name)) = resolve_call_target_module_method(target) else { return };
    let bare_name = almide_ir::mono_base_or_self(&name).to_string();
    let name = bare_name.as_str();

    let Some((source, elem_param_indices)) = resolve_elem_source(module, name) else { return };
    let Some(elem_ty) = resolve_call_elem_ty(&source, args.as_slice(), vt) else { return };
    let acc_ty = resolve_fold_acc_ty(module, name, args.as_slice(), vt);

    for arg in args.iter_mut() {
        apply_lambda_param_types(arg, elem_param_indices, &elem_ty, &acc_ty, vt);
    }
}

fn resolve_option_inner_ty(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    if let Some(inner) = extract_applied_arg(&expr.ty, 0) {
        if !inner.has_unresolved_deep() { return Some(inner); }
    }
    if let IrExprKind::Var { id } = &expr.kind {
        if (id.0 as usize) < vt.len() {
            if let Some(inner) = extract_applied_arg(&vt.get(*id).ty, 0) {
                if !inner.has_unresolved_deep() { return Some(inner); }
            }
        }
    }
    None
}

fn resolve_result_ok_ty(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    if let Some(inner) = extract_applied_arg(&expr.ty, 0) {
        if !inner.has_unresolved_deep() { return Some(inner); }
    }
    if let IrExprKind::Var { id } = &expr.kind {
        if (id.0 as usize) < vt.len() {
            if let Some(inner) = extract_applied_arg(&vt.get(*id).ty, 0) {
                if !inner.has_unresolved_deep() { return Some(inner); }
            }
        }
    }
    None
}

fn resolve_result_err_ty(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    if let Some(inner) = extract_applied_arg(&expr.ty, 1) {
        if !inner.has_unresolved_deep() { return Some(inner); }
    }
    if let IrExprKind::Var { id } = &expr.kind {
        if (id.0 as usize) < vt.len() {
            if let Some(inner) = extract_applied_arg(&vt.get(*id).ty, 1) {
                if !inner.has_unresolved_deep() { return Some(inner); }
            }
        }
    }
    None
}

fn extract_applied_arg(ty: &Ty, idx: usize) -> Option<Ty> {
    if let Ty::Applied(_, args) = ty {
        args.get(idx).cloned()
    } else {
        None
    }
}

fn refresh_lambda_fn_ty(expr: &mut IrExpr, _vt: &VarTable) {
    let IrExprKind::Lambda { params, body, .. } = &expr.kind else { return };
    let Ty::Fn { params: fparams, ret } = &expr.ty else { return };
    let (new_fparams, params_changed) = refresh_lambda_fn_ty_params(params, fparams);
    let (new_ret, ret_changed) = refresh_lambda_fn_ty_ret(ret, body, params);
    if params_changed || ret_changed {
        expr.ty = Ty::Fn { params: new_fparams, ret: new_ret };
    }
}

fn refresh_lambda_fn_ty_params(params: &[(VarId, Ty)], fparams: &[Ty]) -> (Vec<Ty>, bool) {
    let mut new_fparams = fparams.to_vec();
    let mut changed = false;
    for (i, (_, pty)) in params.iter().enumerate() {
        if let Some(fp) = new_fparams.get_mut(i) {
            if fp.has_unresolved_deep() && !pty.has_unresolved_deep() {
                *fp = pty.clone();
                changed = true;
            }
        }
    }
    (new_fparams, changed)
}

fn refresh_lambda_fn_ty_ret(ret: &Ty, body: &IrExpr, params: &[(VarId, Ty)]) -> (Box<Ty>, bool) {
    if ret.has_unresolved_deep() {
        if let Some(r) = infer_body_result_ty(body, params) {
            return (Box::new(r), true);
        }
    }
    (Box::new(ret.clone()), false)
}

fn resolve_list_elem_ty(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    resolve_list_elem_ty_direct(expr)
        .or_else(|| resolve_list_elem_ty_var_table(expr, vt))
        .or_else(|| resolve_list_elem_ty_tuple_index(expr, vt))
        .or_else(|| resolve_list_elem_ty_zip(expr, vt))
}

fn resolve_list_elem_ty_direct(expr: &IrExpr) -> Option<Ty> {
    let elem = extract_list_elem(&expr.ty)?;
    if elem.has_unresolved_deep() { return None; }
    Some(elem)
}

fn resolve_list_elem_ty_var_table(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    let vid = match &expr.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::EnvLoad { env_var, .. } => Some(*env_var),
        _ => None,
    };
    let id = vid?;
    if !((id.0 as usize) < vt.len()) { return None; }
    let elem = extract_list_elem(&vt.get(id).ty)?;
    if elem.has_unresolved_deep() { return None; }
    Some(elem)
}

fn resolve_list_elem_ty_tuple_index(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    let IrExprKind::TupleIndex { object, index } = &expr.kind else { return None };
    let tuple_elem = resolve_tuple_elem_ty(object, *index, vt)?;
    let elem = extract_list_elem(&tuple_elem)?;
    if elem.has_unresolved_deep() { return None; }
    Some(elem)
}

fn resolve_list_elem_ty_zip(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    let zip_args: Option<&Vec<IrExpr>> = match &expr.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
            if module.as_str() == "list" && func.as_str() == "zip" => Some(args),
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            if name.as_str() == "almide_rt_list_zip" => Some(args),
        IrExprKind::RuntimeCall { symbol, args }
            if symbol.as_str() == "almide_rt_list_zip" => Some(args),
        _ => None,
    };
    let args = zip_args?;
    if args.len() < 2 { return None; }
    let a = resolve_list_elem_ty(&args[0], vt);
    let b = resolve_list_elem_ty(&args[1], vt);
    if let (Some(a), Some(b)) = (a, b) {
        Some(Ty::Tuple(vec![a, b].into()))
    } else {
        None
    }
}

fn extract_list_elem(ty: &Ty) -> Option<Ty> {
    if let Ty::Applied(_, args) = ty {
        args.first().cloned()
    } else {
        None
    }
}

fn resolve_tuple_elem_ty(object: &IrExpr, index: usize, vt: &VarTable) -> Option<Ty> {
    let ty = match &object.kind {
        IrExprKind::Var { id } if (id.0 as usize) < vt.len() => &vt.get(*id).ty,
        IrExprKind::EnvLoad { env_var, .. } if (env_var.0 as usize) < vt.len() => {
            &vt.get(*env_var).ty
        }
        _ => &object.ty,
    };
    if let Ty::Tuple(elems) = ty {
        return elems.get(index).cloned();
    }
    None
}

fn infer_body_result_ty(expr: &IrExpr, params: &[(VarId, Ty)]) -> Option<Ty> {
    match &expr.kind {
        IrExprKind::BinOp { op, left, right } => {
            let from_params = resolve_via_tuple_index(left, params)
                .or_else(|| resolve_via_tuple_index(right, params));
            if from_params.is_some() { return from_params; }
            op.result_ty().or_else(|| {
                if !left.ty.is_unresolved() { Some(left.ty.clone()) }
                else if !right.ty.is_unresolved() { Some(right.ty.clone()) }
                else { None }
            })
        }
        IrExprKind::Block { expr: Some(tail), .. } => infer_body_result_ty(tail, params),
        IrExprKind::If { then, else_, .. } => {
            infer_body_result_ty(then, params)
                .filter(|t| !t.is_unresolved())
                .or_else(|| infer_body_result_ty(else_, params))
        }
        IrExprKind::Match { arms, .. } => {
            arms.iter().find_map(|arm|
                infer_body_result_ty(&arm.body, params).filter(|t| !t.is_unresolved())
            )
        }
        IrExprKind::Call { .. } => {
            if !expr.ty.is_unresolved() { Some(expr.ty.clone()) } else { None }
        }
        IrExprKind::LitInt { .. } => Some(Ty::Int),
        IrExprKind::LitFloat { .. } => Some(Ty::Float),
        IrExprKind::LitBool { .. } => Some(Ty::Bool),
        IrExprKind::LitStr { .. } => Some(Ty::String),
        _ => {
            if !expr.ty.is_unresolved() { Some(expr.ty.clone()) } else { None }
        }
    }
}

fn resolve_via_tuple_index(expr: &IrExpr, params: &[(VarId, Ty)]) -> Option<Ty> {
    if let IrExprKind::TupleIndex { object, index } = &expr.kind {
        if let IrExprKind::Var { id } = &object.kind {
            if let Some((_, ty)) = params.iter().find(|(vid, _)| vid == id) {
                if let Ty::Tuple(elems) = ty {
                    return elems.get(*index).cloned();
                }
            }
        }
    }
    None
}

fn compute_stdlib_call_ret(target: &CallTarget, args: &[IrExpr], vt: &VarTable) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    let (module, func): (&str, &str) = match target {
        CallTarget::Module { module, func, .. } => (module.as_str(), func.as_str()),
        CallTarget::Named { name } => {
            let s = name.as_str();
            let rest = s.strip_prefix("almide_rt_")?;
            let under = rest.find('_')?;
            let module = &rest[..under];
            let func = &rest[under + 1..];
            return compute_stdlib_call_ret_inner(module, func, args, vt);
        }
        _ => return None,
    };
    compute_stdlib_call_ret_inner(module, func, args, vt)
}

fn compute_stdlib_call_ret_inner(module: &str, func: &str, args: &[IrExpr], vt: &VarTable) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    if module != "list" { return None; }
    let list_elem = |idx: usize| -> Option<Ty> {
        let arg = args.get(idx)?;
        resolve_list_elem_ty(arg, vt)
    };
    let list_of = |t: Ty| Ty::Applied(TCI::List, vec![t].into());
    match func {
        "zip" => {
            let a = list_elem(0)?;
            let b = list_elem(1)?;
            Some(list_of(Ty::Tuple(vec![a, b].into())))
        }
        "enumerate" => {
            let elem = list_elem(0)?;
            Some(list_of(Ty::Tuple(vec![Ty::Int, elem].into())))
        }
        "map" | "filter_map" | "flat_map" => None,
        "filter" | "take_while" | "drop_while"
        | "take" | "drop" | "reverse" | "sort" | "sort_by"
        | "dedup" | "slice" | "chunks" | "intersperse" => list_elem(0).map(list_of),
        "fold" => {
            let init = args.get(1)?;
            if !init.ty.has_unresolved_deep() { Some(init.ty.clone()) } else { None }
        }
        "any" | "all" => Some(Ty::Bool),
        "count" | "len" => Some(Ty::Int),
        "first" | "last" | "find" => {
            let elem = list_elem(0)?;
            Some(Ty::Applied(TCI::Option, vec![elem].into()))
        }
        _ => None,
    }
}
