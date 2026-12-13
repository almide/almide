fn interp_option_to_string(inner: &Ty) -> (&'static str, &'static str) {
    interp_option_to_string_scalar(inner)
        .or_else(|| interp_option_to_string_list_int_string(inner))
        .or_else(|| interp_option_to_string_list_bool_float(inner))
        .or_else(|| interp_option_to_string_option_applied(inner))
        .or_else(|| interp_option_to_string_map_result_applied(inner))
        .or_else(|| interp_option_to_string_nested(inner))
        .unwrap_or(("option", "to_string_x"))
}

fn interp_option_to_string_scalar(inner: &Ty) -> Option<(&'static str, &'static str)> {
    match inner {
        Ty::Int => Some(("option", "to_string")),
        Ty::String => Some(("option", "to_string_s")),
        Ty::Float => Some(("option", "to_string_f")),
        Ty::Bool => Some(("option", "to_string_b")),
        _ => None,
    }
}

fn interp_option_to_string_list_int_string(inner: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::List, e) if e.len() == 1 && matches!(e[0], Ty::Int) => {
            Some(("option", "to_string_li"))
        }
        Ty::Applied(TypeConstructorId::List, e) if e.len() == 1 && matches!(e[0], Ty::String) => {
            Some(("option", "to_string_ls"))
        }
        _ => None,
    }
}

fn interp_option_to_string_list_bool_float(inner: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::List, e) if e.len() == 1 && matches!(e[0], Ty::Bool) => {
            Some(("option", "to_string_lb"))
        }
        Ty::Applied(TypeConstructorId::List, e) if e.len() == 1 && matches!(e[0], Ty::Float) => {
            Some(("option", "to_string_lf"))
        }
        _ => None,
    }
}

fn interp_option_to_string_option_applied(inner: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::Option, e) if e.len() == 1 && matches!(e[0], Ty::Int) => {
            Some(("option", "to_string_oi"))
        }
        Ty::Applied(TypeConstructorId::Option, e) if e.len() == 1 && matches!(e[0], Ty::Bool) => {
            Some(("option", "to_string_ob"))
        }
        Ty::Applied(TypeConstructorId::Option, e) if e.len() == 1 && matches!(e[0], Ty::String) => {
            Some(("option", "to_string_os"))
        }
        _ => None,
    }
}

fn interp_option_to_string_map_result_applied(inner: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::Map, e)
            if e.len() == 2 && matches!(e[0], Ty::String) && matches!(e[1], Ty::Int) =>
        {
            Some(("option", "to_string_msi"))
        }
        Ty::Applied(TypeConstructorId::Result, e)
            if e.len() == 2 && matches!(e[0], Ty::Int) && matches!(e[1], Ty::String) =>
        {
            Some(("option", "to_string_ri"))
        }
        Ty::Applied(TypeConstructorId::Result, e)
            if e.len() == 2 && matches!(e[0], Ty::String) && matches!(e[1], Ty::String) =>
        {
            Some(("option", "to_string_rs"))
        }
        _ => None,
    }
}

fn interp_option_to_string_nested(inner: &Ty) -> Option<(&'static str, &'static str)> {
    interp_option_to_string_nested_option(inner).or_else(|| interp_option_to_string_nested_result(inner))
}

fn interp_option_to_string_nested_option(inner: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::Option, e)
            if e.len() == 1
                && matches!(&e[0], Ty::Applied(TypeConstructorId::Option, e2)
                    if e2.len() == 1 && matches!(e2[0], Ty::Int)) =>
        {
            Some(("option", "to_string_ooi"))
        }
        Ty::Applied(TypeConstructorId::Option, e)
            if e.len() == 1
                && matches!(&e[0], Ty::Applied(TypeConstructorId::List, e2)
                    if e2.len() == 1 && matches!(e2[0], Ty::Int)) =>
        {
            Some(("option", "to_string_ooli"))
        }
        _ => None,
    }
}

fn interp_option_to_string_nested_result(inner: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match inner {
        Ty::Applied(TypeConstructorId::Result, e)
            if e.len() == 2
                && matches!(&e[0], Ty::Applied(TypeConstructorId::List, e2)
                    if e2.len() == 1 && matches!(e2[0], Ty::Int))
                && matches!(e[1], Ty::String) =>
        {
            Some(("option", "to_string_rli"))
        }
        _ => None,
    }
}

fn interp_result_to_string(ok: &Ty, err: &Ty) -> (&'static str, &'static str) {
    interp_result_to_string_scalar(ok, err)
        .or_else(|| interp_result_to_string_list_int_string(ok, err))
        .or_else(|| interp_result_to_string_list_bool_float(ok, err))
        .or_else(|| interp_result_to_string_option_applied(ok, err))
        .or_else(|| interp_result_to_string_map_applied(ok, err))
        .or_else(|| interp_result_to_string_nested(ok, err))
        .unwrap_or(("result", "to_string_x"))
}

fn interp_result_to_string_scalar(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    match (ok, err) {
        (Ty::Int, Ty::String) => Some(("result", "to_string")),
        (Ty::String, Ty::String) => Some(("result", "to_string_ss")),
        (Ty::Bool, Ty::String) => Some(("result", "to_string_b")),
        (Ty::Float, Ty::String) => Some(("result", "to_string_f")),
        _ => None,
    }
}

fn interp_result_to_string_list_int_string(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (ok, err) {
        (Ty::Applied(TypeConstructorId::List, e), Ty::String)
            if e.len() == 1 && matches!(e[0], Ty::Int) =>
        {
            Some(("result", "to_string_li"))
        }
        (Ty::Applied(TypeConstructorId::List, e), Ty::String)
            if e.len() == 1 && matches!(e[0], Ty::String) =>
        {
            Some(("result", "to_string_ls"))
        }
        _ => None,
    }
}

fn interp_result_to_string_list_bool_float(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (ok, err) {
        (Ty::Applied(TypeConstructorId::List, e), Ty::String)
            if e.len() == 1 && matches!(e[0], Ty::Bool) =>
        {
            Some(("result", "to_string_lb"))
        }
        (Ty::Applied(TypeConstructorId::List, e), Ty::String)
            if e.len() == 1 && matches!(e[0], Ty::Float) =>
        {
            Some(("result", "to_string_lf"))
        }
        _ => None,
    }
}

fn interp_result_to_string_option_applied(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (ok, err) {
        (Ty::Applied(TypeConstructorId::Option, e), Ty::String)
            if e.len() == 1 && matches!(e[0], Ty::Int) =>
        {
            Some(("result", "to_string_oi"))
        }
        (Ty::Applied(TypeConstructorId::Option, e), Ty::String)
            if e.len() == 1 && matches!(e[0], Ty::String) =>
        {
            Some(("result", "to_string_os"))
        }
        _ => None,
    }
}

fn interp_result_to_string_map_applied(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (ok, err) {
        (Ty::Applied(TypeConstructorId::Map, e), Ty::String)
            if e.len() == 2 && matches!(e[0], Ty::String) && matches!(e[1], Ty::Int) =>
        {
            Some(("result", "to_string_msi"))
        }
        _ => None,
    }
}

fn interp_result_to_string_nested(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    interp_result_to_string_nested_result(ok, err).or_else(|| interp_result_to_string_nested_option(ok, err))
}

fn interp_result_to_string_nested_result(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (ok, err) {
        (Ty::Applied(TypeConstructorId::Result, e), Ty::String)
            if e.len() == 2 && matches!(e[0], Ty::Int) && matches!(e[1], Ty::String) =>
        {
            Some(("result", "to_string_ri"))
        }
        _ => None,
    }
}

fn interp_result_to_string_nested_option(ok: &Ty, err: &Ty) -> Option<(&'static str, &'static str)> {
    use almide_lang::types::constructor::TypeConstructorId;
    match (ok, err) {
        (Ty::Applied(TypeConstructorId::Option, e), Ty::String)
            if e.len() == 1
                && matches!(&e[0], Ty::Applied(TypeConstructorId::List, e2)
                    if e2.len() == 1 && matches!(e2[0], Ty::String)) =>
        {
            Some(("result", "to_string_osl"))
        }
        (Ty::Applied(TypeConstructorId::Option, e), Ty::String)
            if e.len() == 1
                && matches!(&e[0], Ty::Applied(TypeConstructorId::List, e2)
                    if e2.len() == 1 && matches!(e2[0], Ty::Int)) =>
        {
            Some(("result", "to_string_oli"))
        }
        _ => None,
    }
}

fn field_displayable(ty: &Ty, registry: &RecordLayouts) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    match ty {
        Ty::Int | Ty::Bool | Ty::Float | Ty::String => true,
        Ty::Float32 | Ty::Float64 => true,
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => !is_heap_ty(&a[0]),
        Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => {
            interp_option_to_string_scalar(&a[0]).is_some()
        }
        Ty::Record { .. } | Ty::Tuple(_) | Ty::Named(..) => match resolve_aggregate(ty, registry) {
            Some((_, _, fields)) => fields.iter().all(|(_, t)| !is_heap_ty(t)),
            None => false,
        },
        _ => false,
    }
}

pub(crate) fn aggregate_part_expandable(expr: &IrExpr, registry: &RecordLayouts) -> bool {
    if !matches!(expr.kind, IrExprKind::Var { .. }) {
        return false;
    }
    match resolve_aggregate(&expr.ty, registry) {
        Some((_, _, fields)) => fields.iter().all(|(_, t)| field_displayable(t, registry)),
        None => false,
    }
}

fn interp_part_leaf(p: &IrStringPart, registry: &RecordLayouts) -> Option<IrExpr> {
    match p {
        IrStringPart::Lit { value } => Some(lit_str(value)),
        IrStringPart::Expr { expr } => interp_part_leaf_expr(expr, registry),
    }
}

fn interp_part_leaf_expr(expr: &IrExpr, registry: &RecordLayouts) -> Option<IrExpr> {
    if matches!(expr.ty, Ty::String) {
        return Some(expr.clone());
    }
    if matches!(expr.ty, Ty::Record { .. } | Ty::Tuple(_) | Ty::Named(..))
        && resolve_aggregate(&expr.ty, registry).is_some()
    {
        return interp_part_leaf_aggregate(expr, registry);
    }
    if matches!(&expr.ty, Ty::Named(..)) && resolve_aggregate(&expr.ty, registry).is_none() {
        return interp_part_leaf_variant(expr, registry);
    }
    if container_repr_name(&expr.ty, registry).is_some() {
        return interp_part_leaf_container(expr, registry);
    }
    if matches!(&expr.ty,
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
            if a.len() == 1
                && matches!(&a[0], Ty::Tuple(ts)
                    if crate::lower::tuple_repr_ident(ts).is_some()
                        && !(ts.len() == 2
                            && matches!(ts[0], Ty::String)
                            && matches!(ts[1], Ty::Int))))
    {
        return interp_part_leaf_scalar_tuple_list_container(expr);
    }
    if matches!(&expr.ty,
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a)
            if a.len() == 1
                && matches!(&a[0], Ty::Tuple(ts) if crate::lower::tuple_repr_ident(ts).is_some()))
    {
        return interp_part_leaf_scalar_tuple_option_container(expr);
    }
    if matches!(&expr.ty,
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
            if a.len() == 1 && matches!(a[0], Ty::Record { .. }))
    {
        return interp_part_leaf_anon_record_list(expr);
    }
    interp_part_leaf_fallback(expr)
}

fn interp_part_leaf_aggregate(expr: &IrExpr, registry: &RecordLayouts) -> Option<IrExpr> {
    if !(matches!(expr.ty, Ty::Record { .. } | Ty::Tuple(_) | Ty::Named(..))
        && resolve_aggregate(&expr.ty, registry).is_some())
    {
        return None;
    }
    if let Ty::Record { fields } = &expr.ty {
        Some(IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Named {
                    name: sym(&format!(
                        "__repr_{}",
                        crate::lower::anon_record_drop_name(fields)
                    )),
                },
                args: vec![expr.clone()],
                type_args: Vec::new(),
            },
            ty: Ty::String,
            span: None,
            def_id: None,
        })
    } else if aggregate_part_expandable(expr, registry) {
        display_aggregate(expr, &expr.ty, registry)
    } else if let Ty::Named(name, _) = &expr.ty {
        Some(IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Named {
                    name: sym(&format!(
                        "__repr_rec_{}",
                        crate::lower::drop_fn_ident(name.as_str())
                    )),
                },
                args: vec![expr.clone()],
                type_args: Vec::new(),
            },
            ty: Ty::String,
            span: None,
            def_id: None,
        })
    } else {
        Some(to_string_call("compound", "to_string", expr.clone()))
    }
}

fn interp_part_leaf_variant(expr: &IrExpr, registry: &RecordLayouts) -> Option<IrExpr> {
    if !(matches!(&expr.ty, Ty::Named(..)) && resolve_aggregate(&expr.ty, registry).is_none()) {
        return None;
    }
    let Ty::Named(name, targs) = &expr.ty else { unreachable!() };
    let rname = if targs.is_empty() {
        format!("__repr_{}", crate::lower::drop_fn_ident(name.as_str()))
    } else {
        format!("__repr_{}", crate::lower::repr_inst_ident(name.as_str(), targs))
    };
    Some(IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Named { name: sym(&rname) },
            args: vec![expr.clone()],
            type_args: Vec::new(),
        },
        ty: Ty::String,
        span: None,
        def_id: None,
    })
}

fn interp_part_leaf_container(expr: &IrExpr, registry: &RecordLayouts) -> Option<IrExpr> {
    let name = container_repr_name(&expr.ty, registry)?;
    Some(IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Named { name: sym(&name) },
            args: vec![expr.clone()],
            type_args: Vec::new(),
        },
        ty: Ty::String,
        span: None,
        def_id: None,
    })
}

fn interp_part_leaf_scalar_tuple_list_container(expr: &IrExpr) -> Option<IrExpr> {
    if !matches!(&expr.ty,
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
            if a.len() == 1
                && matches!(&a[0], Ty::Tuple(ts)
                    if crate::lower::tuple_repr_ident(ts).is_some()
                        && !(ts.len() == 2
                            && matches!(ts[0], Ty::String)
                            && matches!(ts[1], Ty::Int))))
    {
        return None;
    }
    let Ty::Applied(_, a) = &expr.ty else { unreachable!() };
    let Ty::Tuple(ts) = &a[0] else { unreachable!() };
    let key = crate::lower::tuple_repr_ident(ts).expect("this arm's guard already proved tuple_repr_ident(ts).is_some() for the same ts");
    Some(IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Named { name: sym(&format!("__repr_list_tup_{key}")) },
            args: vec![expr.clone()],
            type_args: Vec::new(),
        },
        ty: Ty::String,
        span: None,
        def_id: None,
    })
}

fn interp_part_leaf_scalar_tuple_option_container(expr: &IrExpr) -> Option<IrExpr> {
    if !matches!(&expr.ty,
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, a)
            if a.len() == 1
                && matches!(&a[0], Ty::Tuple(ts)
                    if crate::lower::tuple_repr_ident(ts).is_some()))
    {
        return None;
    }
    let Ty::Applied(_, a) = &expr.ty else { unreachable!() };
    let Ty::Tuple(ts) = &a[0] else { unreachable!() };
    let key = crate::lower::tuple_repr_ident(ts).expect("this arm's guard already proved tuple_repr_ident(ts).is_some() for the same ts");
    Some(IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Named { name: sym(&format!("__repr_opt_tup_{key}")) },
            args: vec![expr.clone()],
            type_args: Vec::new(),
        },
        ty: Ty::String,
        span: None,
        def_id: None,
    })
}

fn interp_part_leaf_anon_record_list(expr: &IrExpr) -> Option<IrExpr> {
    if !matches!(&expr.ty,
        Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, a)
            if a.len() == 1 && matches!(a[0], Ty::Record { .. }))
    {
        return None;
    }
    let Ty::Applied(_, a) = &expr.ty else { unreachable!() };
    let Ty::Record { fields } = &a[0] else { unreachable!() };
    Some(IrExpr {
        kind: IrExprKind::Call {
            target: CallTarget::Named {
                name: sym(&format!(
                    "__repr_list_{}",
                    crate::lower::anon_record_drop_name(fields)
                )),
            },
            args: vec![expr.clone()],
            type_args: Vec::new(),
        },
        ty: Ty::String,
        span: None,
        def_id: None,
    })
}

fn interp_part_leaf_fallback(expr: &IrExpr) -> Option<IrExpr> {
    let (module, func) = interp_to_string_call(&expr.ty)?;
    Some(to_string_call(module, func, expr.clone()))
}

/// Desugar a STRING INTERPOLATION `"…${e}…"` into a left-nested `ConcatStr` fold,
/// seeded by an empty `""` literal: `(((("" ++ p0) ++ p1) … ) ++ p_{K-1})`. Each
/// part is wrapped in its type's `to_string` ([`interp_part_leaf`]) — a Lit/String
/// part is a no-call leaf, every other part a single `module.to_string` call.
/// Concatenating with the leading `""` is byte-identical to v0's `emit_string_interp`
/// (`"" ++ bytes == bytes`), so the folded String matches v0 in EVERY position.
///
/// This is the SINGLE source the lowering ([`LowerCtx::try_lower_string_interp`])
/// AND the corpus caps gate (`count_ir_calls` in classify_corpus) BOTH consult: the
/// gate counts the call NODES of the very tree the lowering emits, so the synthetic
/// MIR `Op::CallFn`s are 1:1 backed by IR call nodes — `mir_calls == ir_calls` for an
/// in-profile interp BY CONSTRUCTION (no `mir > ir` over-count, no spurious caps
/// taint). Soundness rests on one invariant: when this returns `Some(tree)`, every
/// leaf lowers to exactly one `CallFn` (a pure `module.to_string`, admitted by
/// `purity::is_pure`) or a no-call passthrough — so `try_lower_concat_str` never
/// rolls back. Returns `None` (the interp stays the deferred Opaque, credited 0 by
/// the gate) iff a part has no admitted `to_string` module — a memory-safe defer.
///
/// THE WALL DOES THE HEAVY LIFTING: a part whose `to_string` is UNLINKED (Float /
/// compound — registered in `PURE_MODULES` but not in the self-host runtime) still
/// desugars to a real `CallFn`, so the enclosing function emits an unlinked call and
/// the render wall (`try_render_wasm_program`) REJECTS it as `Unsupported`. Such a
/// function is OUT of profile, so it can never contribute a `count != lower`
/// mismatch — the only IN-profile interps are the fully-linkable ones (Lit/String/
/// Int/Bool), where `count == lower` is trivially exact.
pub fn desugar_string_interp(parts: &[IrStringPart], registry: &RecordLayouts) -> Option<IrExpr> {
    let mut acc = lit_str("");
    for p in parts {
        let leaf = interp_part_leaf(p, registry)?;
        acc = IrExpr {
            kind: IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                left: Box::new(acc),
                right: Box::new(leaf),
            },
            ty: Ty::String,
            span: None,
            def_id: None,
        };
    }
    Some(acc)
}
