pub(crate) fn native_sig_kind(
    t: &almide_lang::types::Ty,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Option<crate::render_native::NativeSigKind> {
    if let Some(k) = native_lane_sig_kind(t) {
        return Some(k);
    }
    if let Some(k) = native_block_sig_kind(t, record_layouts, variant_layouts) {
        return Some(k);
    }
    native_rec_sig_kind(t)
}

fn native_lane_sig_kind(t: &almide_lang::types::Ty) -> Option<crate::render_native::NativeSigKind> {
    use almide_lang::types::Ty;
    use crate::render_native::NativeSigKind;

    match t {
        Ty::Never => Some(NativeSigKind::Never),
        t if crate::render_native_rec::is_f64_scalar(t) => Some(NativeSigKind::F64),
        t if crate::lower::narrow_int_width(t).is_some() => {
            let (bits, signed) = crate::lower::narrow_int_width(t)?;
            Some(NativeSigKind::Narrow { bits: bits as u8, signed })
        }
        t if crate::render_native_rec::is_lane_scalar(t) => Some(NativeSigKind::I64),
        Ty::Unit => Some(NativeSigKind::I64),
        Ty::String => Some(NativeSigKind::Str),
        t if is_native_result_ty(t) => Some(NativeSigKind::Res),
        t if is_string_result_ty(t) => Some(NativeSigKind::ResStr),
        _ => None,
    }
}

fn native_list_sig_kind(t: &almide_lang::types::Ty) -> Option<crate::render_native::NativeSigKind> {
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    use crate::render_native::NativeSigKind;

    match t {
        Ty::Applied(TypeConstructorId::List, a)
            if a.len() == 1 && (crate::render_native_rec::is_lane_scalar(&a[0]) || a[0] == Ty::Unit) =>
        {
            Some(NativeSigKind::ListI64)
        }
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 && matches!(a[0], Ty::String) => {
            Some(NativeSigKind::ListStr)
        }
        Ty::Tuple(es)
            if !es.is_empty()
                && es.iter().all(crate::render_native_rec::is_lane_scalar)
                && crate::render_native_rec::rec_index(&crate::render_native_rec::block_key(t)).is_none() =>
        {
            Some(NativeSigKind::ListI64)
        }
        t if is_scalar_option(t) => Some(NativeSigKind::Opt),
        _ => None,
    }
}

fn native_block_sig_kind(
    t: &almide_lang::types::Ty,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Option<crate::render_native::NativeSigKind> {
    if let Some(k) = native_list_sig_kind(t) {
        return Some(k);
    }
    if let Some(k) = native_flat_named_sig_kind(t, record_layouts, variant_layouts) {
        return Some(k);
    }
    native_closure_sig_kind(t, record_layouts, variant_layouts)
}

fn native_flat_named_sig_kind(
    t: &almide_lang::types::Ty,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Option<crate::render_native::NativeSigKind> {
    use almide_lang::types::Ty;
    use crate::render_native::NativeSigKind;

    match t {
        Ty::Named(n, args)
            if args.is_empty()
                && crate::render_native_rec::rec_index(n.as_str()).is_none()
                && record_layouts
                    .get(n.as_str())
                    .is_some_and(|(_, ftys)| ftys.iter().all(|(_, ft)| !crate::lower::is_heap_ty(ft))) =>
        {
            Some(NativeSigKind::ListI64)
        }
        Ty::Named(n, args)
            if args.is_empty()
                && crate::render_native_rec::rec_index(n.as_str()).is_none()
                && variant_layouts.by_type.get(n.as_str()).is_some_and(|layout| {
                    layout.cases.iter().all(|c| c.fields.iter().all(|(_, ft)| !crate::lower::is_heap_ty(ft)))
                }) =>
        {
            Some(NativeSigKind::ListI64)
        }
        _ => None,
    }
}

fn native_closure_sig_kind(
    t: &almide_lang::types::Ty,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Option<crate::render_native::NativeSigKind> {
    let _ = (record_layouts, variant_layouts);
    if !matches!(t, almide_lang::types::Ty::Fn { .. }) { return None; }
    crate::render_native_rec::rec_index(&crate::render_native_rec::block_key(t))
        .filter(|i| crate::render_native_rec::closure_sig(*i).is_some())
        .map(crate::render_native::NativeSigKind::Rec)
}

fn native_rec_sig_kind(t: &almide_lang::types::Ty) -> Option<crate::render_native::NativeSigKind> {
    use almide_lang::types::constructor::TypeConstructorId;
    use almide_lang::types::Ty;
    use crate::render_native::NativeSigKind;

    match t {
        t if crate::lower::is_value_ty(t) => Some(NativeSigKind::Rec(crate::render_native_rec::value_index())),
        Ty::Named(n, args) if args.is_empty() => crate::render_native_rec::rec_index(n.as_str()).map(NativeSigKind::Rec),
        Ty::Named(_, _) if crate::render_native_rec::is_scalar_instance(t) => Some(NativeSigKind::ListI64),
        Ty::Named(_, _) => crate::render_native_rec::rec_index(&crate::render_native_rec::tuple_key(t)).map(NativeSigKind::Rec),
        Ty::Bytes => Some(NativeSigKind::Rec(crate::render_native_rec::bytes_index())),
        t if crate::render_native_rec::is_matrix_ty(t) => Some(NativeSigKind::Rec(crate::render_native_rec::matrix_index())),
        Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, _) => heap_carrier_of(t).map(NativeSigKind::Rec),
        Ty::Applied(TypeConstructorId::Map, _) => native_map_of(t).map(NativeSigKind::Rec),
        Ty::Applied(TypeConstructorId::Set, _) => native_set_of(t).map(NativeSigKind::Rec),
        Ty::Tuple(_) | Ty::Record { .. } | Ty::Applied(TypeConstructorId::List, _) => {
            crate::render_native_rec::rec_index(&crate::render_native_rec::tuple_key(t)).map(NativeSigKind::Rec)
        }
        _ => None,
    }
}

type NativeSig = (Vec<crate::render_native::NativeSigKind>, Option<crate::render_native::NativeSigKind>);

fn build_native_sig_table(
    ir: &almide_ir::IrProgram,
    functions: &[crate::MirFunction],
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
    keep: &dyn Fn(&str) -> bool,
) -> Result<crate::render_native::NativeSigs, LowerError> {
    let mut sigs: crate::render_native::NativeSigs = Default::default();
    declare_native_ir_sigs(ir, record_layouts, variant_layouts, &mut sigs, keep);
    widen_native_sigs_to_lane(functions, &mut sigs);
    declare_native_lambda_sigs(functions, record_layouts, variant_layouts, &mut sigs)?;
    declare_native_eq_sigs(functions, record_layouts, variant_layouts, &mut sigs)?;
    Ok(sigs)
}

fn declare_native_ir_sigs(
    ir: &almide_ir::IrProgram,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
    sigs: &mut crate::render_native::NativeSigs,
    keep: &dyn Fn(&str) -> bool,
) {
    use almide_lang::types::Ty;
    use crate::render_native::NativeSigKind;
    let abi = almide_ir::effect_abi::effect_abi_facts(ir);
    for func in &ir.functions {
        if func.is_test || !keep(func.name.as_str()) {
            continue;
        }
        let params: Option<Vec<_>> = func.params.iter().map(|p| native_sig_kind(&p.ty, record_layouts, variant_layouts)).collect();
        let ret = if returns_lifted_carrier(func) {
            Some(Some(NativeSigKind::Res))
        } else if abi.auto_wrap.contains(func.name.as_str()) {
            native_sig_kind(&Ty::result(func.ret_ty.clone(), Ty::String), record_layouts, variant_layouts).map(Some)
        } else if matches!(func.ret_ty, Ty::Unit) {
            Some(None)
        } else {
            native_sig_kind(&func.ret_ty, record_layouts, variant_layouts).map(Some)
        };
        if let (Some(ps), Some(r)) = (params, ret) {
            sigs.insert(func.name.as_str().to_string(), (ps, r));
        }
    }
}

fn widen_native_sigs_to_lane(functions: &[crate::MirFunction], sigs: &mut crate::render_native::NativeSigs) {
    use crate::render_native::NativeSigKind;
    let fn_values: std::collections::BTreeSet<&str> = functions
        .iter()
        .flat_map(|f| f.ops.iter())
        .filter_map(|op| match op {
            crate::Op::FuncRef { name, .. } => Some(name.as_str()),
            _ => None,
        })
        .collect();
    for (name, (ps, r)) in sigs.iter_mut() {
        let scalar = |k: &NativeSigKind| matches!(k, NativeSigKind::I64 | NativeSigKind::F64 | NativeSigKind::Narrow { .. });
        if fn_values.contains(name.as_str()) || !ps.iter().chain(r.iter()).all(scalar) {
            ps.iter_mut().for_each(|k| *k = k.lane());
            *r = r.map(NativeSigKind::lane);
        }
    }
}

fn declare_native_lambda_sigs(
    functions: &[crate::MirFunction],
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
    sigs: &mut crate::render_native::NativeSigs,
) -> Result<(), LowerError> {
    for f in functions {
        if !f.name.starts_with("__lambda_") {
            continue;
        }
        if let Some(sig) = heap_lambda_native_sig(f, record_layouts, variant_layouts) {
            sigs.insert(f.name.clone(), sig);
            continue;
        }
        let sig = scalar_lambda_native_sig(f)?;
        sigs.insert(f.name.clone(), sig);
    }
    Ok(())
}

fn heap_lambda_native_sig(
    f: &crate::MirFunction,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Option<NativeSig> {
    use crate::render_native::NativeSigKind;
    let (ptys, rty) = crate::lambda_sigs::get(&f.name)?;
    if ptys.len() + 1 != f.params.len() {
        return None;
    }
    let ps: Option<Vec<_>> = ptys.iter().map(|t| native_sig_kind(t, record_layouts, variant_layouts)).collect();
    let ret = if matches!(rty, almide_lang::types::Ty::Unit) {
        Some(None)
    } else {
        native_sig_kind(&rty, record_layouts, variant_layouts).map(Some)
    };
    let (Some(ps), Some(ret)) = (ps, ret) else { return None };
    let closure_ty = almide_lang::types::Ty::Fn { params: ptys, ret: Box::new(rty), is_effect: false };
    let mut all = vec![native_sig_kind(&closure_ty, record_layouts, variant_layouts)?];
    all.extend(ps.into_iter().map(NativeSigKind::lane));
    Some((all, ret.map(NativeSigKind::lane)))
}

fn scalar_lambda_native_sig(f: &crate::MirFunction) -> Result<NativeSig, LowerError> {
    let mut ps = vec![crate::render_native::NativeSigKind::ListI64];
    for p in &f.params[1..] {
        match p.repr {
            crate::Repr::Scalar { .. } => {
                ps.push(crate::render_native::NativeSigKind::I64)
            }
            _ => {
                return Err(LowerError::Unsupported(format!(
                    "native: lambda `{}` heap param — outside the closures slab (declared {:?})",
                    f.name, crate::lambda_sigs::get(&f.name)
                )))
            }
        }
    }
    Ok((ps, Some(crate::render_native::NativeSigKind::I64)))
}

fn declare_native_eq_sigs(
    functions: &[crate::MirFunction],
    records: &crate::lower::RecordLayouts,
    variants: &crate::lower::VariantLayouts,
    sigs: &mut crate::render_native::NativeSigs,
) -> Result<(), LowerError> {
    use crate::render_native::NativeSigKind;
    for f in functions {
        if !f.name.starts_with("__eq_") || sigs.contains_key(&f.name) { continue; }
        let params: Option<Vec<_>> = f.params.iter().map(|p| {
            let key = f.aggregate_blocks.get(&p.value)?;
            crate::render_native_rec::declared_kind(key)
                .map(crate::render_native_closure::arg_kind)
                .or_else(|| native_sig_kind(
                    &almide_lang::types::Ty::Named(key.as_str().into(), vec![].into()), records, variants))
        }).collect();
        let params = params.ok_or_else(|| LowerError::at(None, format!(
            "native: equality helper `{}` has an unsupported declared operand type", f.name)))?;
        sigs.insert(f.name.clone(), (params, Some(NativeSigKind::I64)));
    }
    Ok(())
}
