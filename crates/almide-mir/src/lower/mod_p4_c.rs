fn result_call_name_heap_ok_input(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if func == "flatten" {
        let base_ok = matches!(arg_tys.first(), Some(Ty::Applied(TC::Result, a))
            if matches!(&a[0], Ty::Applied(TC::Result, i)
                if i.len() == 2 && !is_heap_ty(&i[0]) && matches!(i[1], Ty::String))
                && matches!(a[1], Ty::String));
        return Some(if base_ok {
            "result.flatten".to_string()
        } else {
            "result.flatten_x".to_string()
        });
    }
    let ss_in = matches!(arg_tys.first(), Some(Ty::Applied(TC::Result, a))
        if matches!(a[0], Ty::String) && matches!(a[1], Ty::String));
    let ss_res = matches!(result_ty, Ty::Applied(TC::Result, a)
        if a.len() == 2 && matches!(a[0], Ty::String) && matches!(a[1], Ty::String));
    let has_h = match func {
        "map" | "map_err" | "flat_map" => ss_in && ss_res,
        "unwrap_or_else" => {
            matches!(arg_tys.first(), Some(Ty::Applied(TC::Result, a))
                if a.len() == 2 && is_heap_ty(&a[1]))
                && is_heap_ty(result_ty)
        }
        "to_option" => true,
        "filter" => true,
        "to_err_option" => ss_in,
        _ => false,
    };
    Some(if has_h { format!("result.{func}_h") } else { format!("result.{func}_x") })
}

fn result_call_name_scalar_in_heap_out(func: &str, result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let err_is_string = matches!(result_ty, Ty::Applied(TC::Result, a)
        if a.len() == 2 && matches!(a[1], Ty::String));
    if func == "map" && err_is_string {
        return Some("result.map_s2h".to_string());
    }
    Some(format!("result.{func}_x"))
}

fn result_call_name(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    match func {
        "is_ok" | "is_err"
            if matches!(arg_tys.first(), Some(Ty::Applied(TC::Result, a))
                if a.len() == 2 && is_heap_ty(&a[0])) =>
        {
            Some(format!("result.{func}_h"))
        }
        "filter" if !matches!(arg_tys.get(2), Some(Ty::String)) => {
            Some("result.filter_x".to_string())
        }
        "map_err" if matches!(arg_tys.get(1), Some(Ty::Fn { ret, .. }) if !is_heap_ty(ret)) => {
            Some("result.map_err_x".to_string())
        }
        "zip" if matches!(
            (arg_tys.first(), arg_tys.get(1)),
            (
                Some(Ty::Applied(TC::Result, a)),
                Some(Ty::Applied(TC::Result, b)),
            ) if a.len() == 2 && b.len() == 2
                && matches!(a[0], Ty::Float) && matches!(a[1], Ty::String)
                && matches!(b[0], Ty::String) && matches!(b[1], Ty::String)
        ) =>
        {
            Some("result.zip_fs".to_string())
        }
        "unwrap_or_else" if matches!(
            arg_tys.first(),
            Some(Ty::Applied(TC::Result, a)) if a.len() == 2
                && matches!(&a[0], Ty::Tuple(ts) if ts.len() == 2
                    && matches!(ts[0], Ty::Float) && matches!(ts[1], Ty::String))
                && matches!(a[1], Ty::String)
        ) =>
        {
            Some("result.unwrap_or_else_fs".to_string())
        }
        "zip" if arg_tys.iter().take(2).any(|t| matches!(t, Ty::Applied(TC::Result, a)
                if a.len() == 2 && is_heap_ty(&a[0]))) =>
        {
            Some("result.zip_x".to_string())
        }
        "map" | "map_err" | "flat_map" | "unwrap_or_else" | "to_option"
        | "to_err_option" | "filter" | "or_else" | "flatten" | "to_list" | "zip"
            if matches!(arg_tys.first(), Some(Ty::Applied(TC::Result, a))
                if a.len() == 2 && is_heap_ty(&a[0])) =>
        {
            result_call_name_heap_ok_input(func, arg_tys, result_ty)
        }
        "map" | "map_err" | "flat_map"
            if matches!(result_ty, Ty::Applied(TC::Result, a)
                if a.len() == 2 && is_heap_ty(&a[0])) =>
        {
            result_call_name_scalar_in_heap_out(func, result_ty)
        }
        _ => result_collection_call_name(func, arg_tys, result_ty),
    }
}

fn result_collection_call_name(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    match func {
        "partition" => {
            let ok = matches!(arg_tys.first(), Some(Ty::Applied(TC::List, e))
                if e.len() == 1
                    && matches!(&e[0], Ty::Applied(TC::Result, re)
                        if re.len() == 2 && !is_heap_ty(&re[0]) && matches!(re[1], Ty::String)));
            Some(if ok { "result.partition".to_string() } else { "result.partition_x".to_string() })
        }
        "collect_map" => {
            let ok = matches!(result_ty, Ty::Applied(TC::Result, oe)
                if oe.len() == 2
                    && matches!(&oe[0], Ty::Applied(TC::List, u) if u.len() == 1 && !is_heap_ty(&u[0]))
                    && matches!(&oe[1], Ty::Applied(TC::List, e) if e.len() == 1 && matches!(e[0], Ty::String)));
            Some(if ok {
                "result.collect_map".to_string()
            } else {
                "result.collect_map_x".to_string()
            })
        }
        _ => None,
    }
}

fn random_call_name(func: &str, arg_tys: &[Ty]) -> String {
    use almide_lang::types::constructor::TypeConstructorId;
    if let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() {
        if a.len() == 1 && !is_heap_ty(&a[0]) {
            return format!("random.{func}");
        }
        if a.len() == 1 && matches!(a[0], Ty::String) {
            return format!("random.{func}_str");
        }
        if matches!(func, "choice" | "shuffle")
            && matches!(&a[..], [Ty::Tuple(ts)]
                if ts.len() == 2 && matches!(ts[0], Ty::String) && matches!(ts[1], Ty::String))
        {
            return format!("random.{func}_pair");
        }
    }
    format!("random.{func}_x")
}

pub(crate) fn fan_map_call_name(arg_tys: &[Ty], result_ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId;
    fn elem_of(t: Option<&Ty>) -> Option<&Ty> {
        match t {
            Some(Ty::Applied(TypeConstructorId::List, e)) if e.len() == 1 => Some(&e[0]),
            _ => None,
        }
    }
    let a = elem_of(arg_tys.first());
    let b = match result_ty {
        Ty::Applied(TypeConstructorId::Result, r) if r.len() == 2 => elem_of(Some(&r[0])),
        _ => None,
    };
    let sfx = fan_pair_suffix(a, b);
    format!("fan.map{sfx}")
}

fn fan_pair_suffix(a: Option<&Ty>, b: Option<&Ty>) -> &'static str {
    match (a, b) {
        (Some(Ty::Int), Some(Ty::Int)) => "",
        (Some(Ty::Int), Some(Ty::String)) => "_is",
        (Some(Ty::String), Some(Ty::String)) => "_ss",
        (Some(Ty::String), Some(Ty::Int)) => "_si",
        (Some(Ty::Int), Some(Ty::Float)) => "_if",
        (Some(Ty::Float), Some(Ty::Int)) => "_fi",
        (Some(Ty::Float), Some(Ty::Float)) => "_ff",
        (Some(Ty::Float), Some(Ty::String)) => "_fs",
        (Some(Ty::String), Some(Ty::Float)) => "_sf",
        _ => "_x",
    }
}

fn fan_any_call_name(arg_tys: &[Ty], result_ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId;
    fn elem_of(t: Option<&Ty>) -> Option<&Ty> {
        match t {
            Some(Ty::Applied(TypeConstructorId::List, e)) if e.len() == 1 => Some(&e[0]),
            _ => None,
        }
    }
    let a = elem_of(arg_tys.first());
    let b = match result_ty {
        Ty::Applied(TypeConstructorId::Result, r) if r.len() == 2 => Some(&r[0]),
        _ => None,
    };
    let sfx = fan_pair_suffix(a, b);
    format!("fan.any_map{sfx}")
}

fn heap_fold_call_name(module: &str, arg_tys: &[Ty], result_ty: &Ty) -> String {
    if let Some(name) = heap_fold_call_name_ols(module, arg_tys, result_ty) {
        return name;
    }
    if let Some(name) = heap_fold_call_name_msi(module, arg_tys, result_ty) {
        return name;
    }
    if let Some(name) = heap_fold_call_name_map_str_acc(module, arg_tys, result_ty) {
        return name;
    }
    if let Some(name) = heap_fold_call_name_hrec(module, arg_tys, result_ty) {
        return name;
    }
    if let Some(name) = heap_fold_call_name_hsca(module, arg_tys, result_ty) {
        return name;
    }
    crate::lower::registry_sig::declared_refusal_or(module, "fold", format!("{module}.fold_hacc"))
}

fn heap_fold_call_name_ols(module: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let is_ols_acc = matches!(result_ty,
        Ty::Applied(TypeConstructorId::Option, a) if a.len() == 1
            && matches!(&a[0], Ty::Applied(TypeConstructorId::List, b)
                if b.len() == 1 && matches!(b[0], Ty::String)));
    let src_is_list_str = matches!(arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::List, e)) if e.len() == 1 && matches!(e[0], Ty::String));
    if module == "list" && is_ols_acc && src_is_list_str {
        return Some("list.fold_ols".to_string());
    }
    let src_is_set_str = matches!(arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::Set, e)) if e.len() == 1 && matches!(e[0], Ty::String));
    if is_heap_ty(result_ty) {
        if module == "list" && src_is_list_str {
            return Some("list.fold_str_hacc".to_string());
        }
        if module == "set" && src_is_set_str {
            return Some("set.fold_str_hacc".to_string());
        }
    }
    None
}

fn heap_fold_call_name_msi(module: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let is_msi_acc = matches!(result_ty,
        Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2
            && matches!(a[0], Ty::String) && matches!(a[1], Ty::Int));
    if !is_msi_acc {
        return None;
    }
    let src_is_list_str = matches!(arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::List, e)) if e.len() == 1 && matches!(e[0], Ty::String));
    if module == "list" && src_is_list_str {
        return Some("list.fold_str_msi".to_string());
    }
    if module == "map" {
        if let Some(Ty::Applied(TypeConstructorId::Map, s)) = arg_tys.first() {
            if s.len() == 2 && matches!(s[0], Ty::String) {
                if matches!(s[1], Ty::String) {
                    return Some("map.fold_str_msi".to_string());
                }
                if matches!(s[1], Ty::Int) {
                    return Some("map.fold_skv_msi".to_string());
                }
            }
        }
    }
    None
}

fn heap_fold_call_name_map_str_acc(module: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !(module == "map" && is_heap_ty(result_ty)) {
        return None;
    }
    if let Some(Ty::Applied(TypeConstructorId::Map, s)) = arg_tys.first() {
        if s.len() == 2 && matches!(s[0], Ty::String) {
            return match s[1] {
                Ty::String => Some("map.fold_str_sacc".to_string()),
                _ if !is_heap_ty(&s[1]) => Some("map.fold_skv_hacc".to_string()),
                _ => None,
            };
        }
    }
    None
}

fn heap_fold_call_name_hrec(module: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let elem_is_heap = matches!(arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::List, e)) if e.len() == 1 && is_heap_ty(&e[0]));
    if module == "list" && elem_is_heap && is_heap_ty(result_ty) {
        return Some("list.fold_hrec".to_string());
    }
    None
}

fn heap_fold_call_name_hsca(module: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let elem_is_int_bool = matches!(arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::List, e)) if e.len() == 1 && matches!(e[0], Ty::Int | Ty::Bool));
    if module == "list" && elem_is_int_bool && is_heap_ty(result_ty) {
        return Some("list.fold_hsca".to_string());
    }
    None
}

fn unwrap_or_call_name(module: &str, arg_tys: &[Ty]) -> Option<String> {
    if module == "result" {
        return unwrap_or_call_name_result(arg_tys);
    }
    if module == "option" {
        return unwrap_or_call_name_option(arg_tys);
    }
    None
}

fn is_flat_scalar_ok_payload(ok: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    matches!(ok, Ty::Tuple(ts) if !ts.is_empty() && ts.iter().all(|t| !is_heap_ty(t)))
        || matches!(ok, Ty::Applied(TC::List | TC::Option, e)
            if e.len() == 1 && !is_heap_ty(&e[0]))
        || matches!(ok, Ty::Bytes)
}

fn unwrap_or_call_name_result(arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let Some(Ty::Applied(TypeConstructorId::Result, a)) = arg_tys.first() else { return None };
    if a.len() == 2 && is_value_ty(&a[0]) {
        return Some("result.value_unwrap_or".to_string());
    }
    if a.len() == 2
        && matches!(&a[0], Ty::Applied(TypeConstructorId::List, e)
            if e.len() == 1 && is_value_ty(&e[0]))
    {
        return Some("result.list_value_unwrap_or".to_string());
    }
    if a.len() == 2 && matches!(a[0], Ty::String) {
        return Some("result.str_unwrap_or".to_string());
    }
    if a.len() == 2 && is_flat_scalar_ok_payload(&a[0]) {
        return Some("result.flat_unwrap_or".to_string());
    }
    if a.len() == 2 && is_heap_ty(&a[0]) {
        return Some("result.unwrap_or_hx".to_string());
    }
    None
}
