fn container_repr_name(ty: &Ty, registry: &RecordLayouts) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    match ty {
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => {
            container_repr_name_list(&a[0], registry)
        }
        Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1 => {
            container_repr_name_option(&a[0], registry)
        }
        Ty::Applied(TypeConstructorId::Map, a)
            if a.len() == 2 && matches!(a[0], Ty::String) =>
        {
            let (n, _is_rec) = container_repr_named(&a[1], registry)?;
            let n_fn = crate::lower::drop_fn_ident(&n);
            Some(format!("__repr_map_{n_fn}"))
        }
        _ => None,
    }
}

fn container_repr_named(t: &Ty, registry: &RecordLayouts) -> Option<(String, bool)> {
    let Ty::Named(n, _) = t else { return None };
    Some((n.as_str().to_string(), resolve_aggregate(t, registry).is_some()))
}

fn container_repr_name_list(elem: &Ty, registry: &RecordLayouts) -> Option<String> {
    if let Ty::Named(n, args) = elem {
        if !args.is_empty() && resolve_aggregate(elem, registry).is_none() {
            return Some(format!("__repr_list_{}", crate::lower::repr_inst_ident(n.as_str(), args)));
        }
    }
    let (n, is_rec) = container_repr_named(elem, registry)?;
    let n_fn = crate::lower::drop_fn_ident(&n);
    Some(if is_rec { format!("__repr_list_rec_{n_fn}") } else { format!("__repr_list_{n_fn}") })
}

fn container_repr_name_option(payload: &Ty, registry: &RecordLayouts) -> Option<String> {
    if let Ty::Named(n, args) = payload {
        if !args.is_empty() && resolve_aggregate(payload, registry).is_none() {
            return Some(format!("__repr_opt_{}", crate::lower::repr_inst_ident(n.as_str(), args)));
        }
    }
    let (n, is_rec) = container_repr_named(payload, registry)?;
    let n_fn = crate::lower::drop_fn_ident(&n);
    if !is_rec {
        if matches!(payload, Ty::Named(vn, _) if !matches!(vn.as_str(), "Option" | "Result" | "Value")) {
            return Some(format!("__repr_opt_{n_fn}"));
        }
        return None;
    }
    Some(format!("__repr_opt_rec_{n_fn}"))
}
