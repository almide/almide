fn unwrap_or_call_name_option(arg_tys: &[Ty]) -> Option<String> {
    unwrap_or_call_name_option_string(arg_tys)
        .or_else(|| unwrap_or_call_name_option_value_family(arg_tys))
        .or_else(|| unwrap_or_call_name_option_flat_scalar(arg_tys))
        .or_else(|| unwrap_or_call_name_option_heap_fallback(arg_tys))
}

fn unwrap_or_call_name_option_string(arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let Some(Ty::Applied(TypeConstructorId::Option, a)) = arg_tys.first() else { return None };
    if a.len() == 1 && matches!(a[0], Ty::String) {
        return Some("option.unwrap_or_str".to_string());
    }
    None
}

fn unwrap_or_call_name_option_value_family(arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let Some(Ty::Applied(TypeConstructorId::Option, a)) = arg_tys.first() else { return None };
    if a.len() == 1 && is_value_ty(&a[0]) {
        return Some("option.value_unwrap_or".to_string());
    }
    if a.len() == 1
        && matches!(&a[0], Ty::Applied(TypeConstructorId::List, e)
            if e.len() == 1 && is_value_ty(&e[0]))
    {
        return Some("option.listvalue_unwrap_or".to_string());
    }
    if a.len() == 1
        && matches!(&a[0], Ty::Applied(TypeConstructorId::List, e)
            if e.len() == 1 && matches!(e[0], Ty::String))
    {
        return Some("option.liststr_unwrap_or".to_string());
    }
    None
}

fn unwrap_or_call_name_option_flat_scalar(arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let Some(Ty::Applied(TypeConstructorId::Option, a)) = arg_tys.first() else { return None };
    if a.len() == 1
        && (matches!(&a[0], Ty::Applied(TypeConstructorId::List, e)
                if e.len() == 1 && !is_heap_ty(&e[0]))
            || matches!(&a[0], Ty::Tuple(ts) if !ts.is_empty() && ts.iter().all(|t| !is_heap_ty(t)))
            || matches!(&a[0], Ty::Applied(TypeConstructorId::Option, e)
                if e.len() == 1 && !is_heap_ty(&e[0]))
            || matches!(a[0], Ty::Bytes))
    {
        return Some("option.listint_unwrap_or".to_string());
    }
    None
}

fn unwrap_or_call_name_option_heap_fallback(arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let Some(Ty::Applied(TypeConstructorId::Option, a)) = arg_tys.first() else { return None };
    if a.len() == 1 && is_heap_ty(&a[0]) {
        return Some("option.unwrap_or_hx".to_string());
    }
    None
}

fn list_call_name(func: &str, arg_tys: &[Ty], result_ty: &Ty, enum_rich_variant: bool) -> Option<String> {
    list_call_name_flat_map_heap(func, result_ty)
        .or_else(|| list_call_name_hof_combinators(func, arg_tys, result_ty))
        .or_else(|| list_call_name_source_keyed(func, arg_tys, result_ty, enum_rich_variant))
        .or_else(|| list_call_name_ordering(func, arg_tys, result_ty))
        .or_else(|| list_call_name_transform(func, arg_tys, result_ty))
        .or_else(|| list_call_name_modifiers(func, arg_tys, result_ty))
        .or_else(|| list_call_name_accessors(func, arg_tys, result_ty))
}

fn list_call_name_flat_map_heap(func: &str, result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "flat_map" {
        return None;
    }
    let Ty::Applied(TypeConstructorId::List, args) = result_ty else { return None };
    if args.len() != 1 {
        return None;
    }
    if matches!(args[0], Ty::String) {
        return Some("list.flat_map_str".to_string());
    }
    if is_heap_ty(&args[0]) {
        return Some("list.flat_map_h".to_string());
    }
    None
}

fn list_call_name_hof_combinators(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    list_call_name_group_by(func, arg_tys, result_ty)
        .or_else(|| list_call_name_zip_with(func, arg_tys, result_ty))
        .or_else(|| list_call_name_scan(func, arg_tys))
        .or_else(|| list_call_name_unique_by(func, arg_tys))
}

fn list_call_name_group_by(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "group_by" {
        return None;
    }
    let ok = matches!(arg_tys.first(), Some(Ty::Applied(TypeConstructorId::List, e))
            if e.len() == 1 && !is_heap_ty(&e[0]))
        && matches!(result_ty, Ty::Applied(TypeConstructorId::Map, a)
            if a.len() == 2
                && matches!(a[0], Ty::String)
                && matches!(&a[1], Ty::Applied(TypeConstructorId::List, b)
                    if b.len() == 1 && !is_heap_ty(&b[0])));
    Some(if ok { "list.group_by".to_string() } else { "list.group_by_x".to_string() })
}

fn list_call_name_zip_with(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    if func != "zip_with" {
        return None;
    }
    fn elem(t: Option<&Ty>) -> Option<&Ty> {
        use almide_lang::types::constructor::TypeConstructorId;
        match t {
            Some(Ty::Applied(TypeConstructorId::List, e)) if e.len() == 1 => Some(&e[0]),
            _ => None,
        }
    }
    let a = elem(arg_tys.first());
    let b = elem(arg_tys.get(1));
    let c = elem(Some(result_ty));
    Some(match (a, b, c) {
        (Some(_), Some(_), Some(z)) if !is_heap_ty(z) => "list.zip_with".to_string(),
        (Some(Ty::String), Some(Ty::String), Some(Ty::String)) => "list.zip_with_str".to_string(),
        _ => "list.zip_with_x".to_string(),
    })
}

fn list_call_name_scan(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "scan" {
        return None;
    }
    let elem_scalar = matches!(arg_tys.first(), Some(Ty::Applied(TypeConstructorId::List, e))
        if e.len() == 1 && !is_heap_ty(&e[0]));
    Some(match (elem_scalar, arg_tys.get(1)) {
        (true, Some(a)) if !is_heap_ty(a) => "list.scan".to_string(),
        (true, Some(Ty::String)) => "list.scan_str".to_string(),
        _ => "list.scan_x".to_string(),
    })
}

fn list_call_name_unique_by(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "unique_by" {
        return None;
    }
    let elem_scalar = matches!(arg_tys.first(), Some(Ty::Applied(TypeConstructorId::List, e))
        if e.len() == 1 && !is_heap_ty(&e[0]));
    let key_ty = match arg_tys.get(1) {
        Some(Ty::Fn { ret, .. }) => Some(ret.as_ref()),
        _ => None,
    };
    Some(match (elem_scalar, key_ty) {
        (true, Some(k)) if !is_heap_ty(k) => "list.unique_by".to_string(),
        (true, Some(Ty::String)) => "list.unique_by_sk".to_string(),
        _ => "list.unique_by_x".to_string(),
    })
}

fn list_call_name_source_keyed(func: &str, arg_tys: &[Ty], result_ty: &Ty, enum_rich_variant: bool) -> Option<String> {
    list_call_name_drop_end(func, arg_tys)
        .or_else(|| list_call_name_enumerate_source(func, arg_tys, enum_rich_variant))
        .or_else(|| list_call_name_pop(func, arg_tys))
        .or_else(|| list_call_name_zip(func, arg_tys))
        .or_else(|| list_call_name_repeat(func, arg_tys))
        .or_else(|| list_call_name_flatten(func, result_ty))
}

fn list_call_name_drop_end(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "drop_end" | "take_end") {
        return None;
    }
    if let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() {
        if a.len() == 1 {
            if matches!(a[0], Ty::String) {
                return Some(format!("list.{func}_str"));
            }
            if crate::lower::is_value_ty(&a[0]) {
                return Some(format!("list.{func}_value"));
            }
            if is_heap_ty(&a[0]) {
                return Some(format!("list.{func}_heapelem"));
            }
        }
    }
    None
}

fn list_call_name_enumerate_source(func: &str, arg_tys: &[Ty], enum_rich_variant: bool) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "enumerate" {
        return None;
    }
    if let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() {
        if a.len() == 1 {
            if !is_heap_ty(&a[0]) {
                return Some("list.enumerate".to_string());
            }
            if matches!(a[0], Ty::String) {
                return Some("list.enumerate_str".to_string());
            }
            if enum_rich_variant {
                return Some("list.enumerate_h".to_string());
            }
            return Some("list.enumerate_x".to_string());
        }
    }
    None
}

fn list_call_name_pop(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "pop" {
        return None;
    }
    if let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() {
        if a.len() == 1 && !is_heap_ty(&a[0]) {
            return Some("list.pop".to_string());
        }
    }
    Some("list.pop_x".to_string())
}

fn list_call_name_zip_elem(t: &Ty) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    match t {
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => Some(a[0].clone()),
        _ => None,
    }
}

fn list_call_name_zip_is_flat_heap(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::String)
        || matches!(t, Ty::Applied(TypeConstructorId::List, b)
            if b.len() == 1 && !is_heap_ty(&b[0]))
}

fn list_call_name_zip_variant(ea: &Ty, eb: &Ty) -> &'static str {
    if !is_heap_ty(ea) && !is_heap_ty(eb) {
        return "list.zip";
    }
    if list_call_name_zip_is_flat_heap(ea) && list_call_name_zip_is_flat_heap(eb) {
        return "list.zip_rc";
    }
    if !is_heap_ty(ea) && is_heap_ty(eb) {
        return "list.zip_sh";
    }
    if is_heap_ty(ea) && !is_heap_ty(eb) {
        return "list.zip_hs";
    }
    "list.zip_h"
}

fn list_call_name_zip(func: &str, arg_tys: &[Ty]) -> Option<String> {
    if func != "zip" || arg_tys.len() != 2 {
        return None;
    }
    let (Some(ea), Some(eb)) =
        (list_call_name_zip_elem(&arg_tys[0]), list_call_name_zip_elem(&arg_tys[1]))
    else {
        return None;
    };
    Some(list_call_name_zip_variant(&ea, &eb).to_string())
}

fn list_call_name_repeat(func: &str, arg_tys: &[Ty]) -> Option<String> {
    if func != "repeat" {
        return None;
    }
    if let Some(t) = arg_tys.first() {
        if is_heap_ty(t) {
            return Some("list.repeat_rc".to_string());
        }
    }
    None
}

fn list_call_name_flatten(func: &str, result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "flatten" {
        return None;
    }
    if let Ty::Applied(TypeConstructorId::List, inner) = result_ty {
        if inner.len() == 1 && is_heap_ty(&inner[0]) {
            return Some("list.flatten_rc".to_string());
        }
    }
    None
}

fn list_call_name_ordering(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    let _ = result_ty;
    if matches!(func, "sort" | "min" | "max") {
        if let Some(r) = list_call_name_sort_min_max(func, arg_tys) {
            return Some(r);
        }
    }
    if func == "sort_by" {
        if let Some(r) = list_call_name_sort_by(arg_tys) {
            return Some(r);
        }
    }
    None
}

fn list_call_name_sort_min_max_heap_name(func: &str, elem: &Ty) -> String {
    match list_call_name_sort_min_max_heap_suffix(elem) {
        Some("lstr") if func == "sort" => "list.sort_x".to_string(),
        Some(s) => format!("list.{func}_{s}"),
        None => format!("list.{func}_x"),
    }
}

fn list_call_name_sort_min_max(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() else { return None };
    if a.len() != 1 {
        return None;
    }
    if a[0] == Ty::Float {
        return Some(format!("list.{func}_float"));
    }
    if matches!(a[0], Ty::String) {
        return Some(format!("list.{func}_str"));
    }
    if is_heap_ty(&a[0]) {
        return Some(list_call_name_sort_min_max_heap_name(func, &a[0]));
    }
    None
}

fn is_sort_min_max_scalar_nf(t: &Ty) -> bool {
    matches!(t, Ty::Int | Ty::Bool)
}
fn is_sort_min_max_scalar_pair_tuple(ts: &[Ty]) -> bool {
    ts.len() == 2 && is_sort_min_max_scalar_nf(&ts[0]) && is_sort_min_max_scalar_nf(&ts[1])
}
fn is_sort_min_max_scalar_str_tuple(ts: &[Ty]) -> bool {
    ts.len() == 2 && is_sort_min_max_scalar_nf(&ts[0]) && matches!(ts[1], Ty::String)
}
fn is_sort_min_max_scalar_list(e: &[Ty]) -> bool {
    e.len() == 1 && is_sort_min_max_scalar_nf(&e[0])
}
fn is_sort_min_max_string_list(e: &[Ty]) -> bool {
    e.len() == 1 && matches!(e[0], Ty::String)
}
fn is_sort_min_max_scalar_option(o: &[Ty]) -> bool {
    o.len() == 1 && is_sort_min_max_scalar_nf(&o[0])
}

fn list_call_name_sort_min_max_heap_suffix(elem: &Ty) -> Option<&'static str> {
    use almide_lang::types::constructor::TypeConstructorId;
    match elem {
        Ty::Tuple(ts) if is_sort_min_max_scalar_pair_tuple(ts) => Some("tss"),
        Ty::Tuple(ts) if is_sort_min_max_scalar_str_tuple(ts) => Some("tsstr"),
        Ty::Applied(TypeConstructorId::List, e) if is_sort_min_max_scalar_list(e) => Some("lint"),
        Ty::Applied(TypeConstructorId::List, e) if is_sort_min_max_string_list(e) => Some("lstr"),
        Ty::Applied(TypeConstructorId::Option, o) if is_sort_min_max_scalar_option(o) => Some("oint"),
        _ => None,
    }
}

fn list_call_name_sort_by_has_heap_elem(arg_tys: &[Ty]) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::List, a)) if a.len() == 1 && is_heap_ty(&a[0]))
}

fn list_call_name_sort_by(arg_tys: &[Ty]) -> Option<String> {
    let Some(Ty::Fn { ret, .. }) = arg_tys.get(1) else { return None };
    let heap_elem = list_call_name_sort_by_has_heap_elem(arg_tys);
    if **ret == Ty::Float {
        return Some(if heap_elem {
            "list.sort_by_float_rc".to_string()
        } else {
            "list.sort_by_float".to_string()
        });
    }
    if **ret == Ty::String {
        return Some(if heap_elem {
            "list.sort_by_str_key_rc".to_string()
        } else {
            "list.sort_by_str_key".to_string()
        });
    }
    if is_heap_ty(ret) {
        return Some("list.sort_by_x".to_string());
    }
    if heap_elem {
        return Some("list.sort_by_rc".to_string());
    }
    None
}

fn list_call_name_transform(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    list_call_name_map(func, arg_tys, result_ty)
        .or_else(|| list_call_name_enumerate_str_source(func, arg_tys))
        .or_else(|| list_call_name_str_elem_combinators(func, arg_tys))
        .or_else(|| list_call_name_heap_elem_combinators(func, arg_tys))
}

fn list_call_name_map(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "map" {
        return None;
    }
    if let Ty::Applied(TypeConstructorId::List, rargs) = result_ty {
        if rargs.len() == 1 && is_heap_ty(&rargs[0]) {
            let src_heap = matches!(
                arg_tys.first(),
                Some(Ty::Applied(TypeConstructorId::List, s)) if s.len() == 1 && is_heap_ty(&s[0])
            );
            return Some(if src_heap { "list.map_str".to_string() } else { "list.map_s2h".to_string() });
        }
    }
    None
}

fn list_call_name_enumerate_str_source(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "enumerate" {
        return None;
    }
    if let Some(Ty::Applied(TypeConstructorId::List, s)) = arg_tys.first() {
        if s.len() == 1 && matches!(s[0], Ty::String) {
            return Some("list.enumerate_str".to_string());
        }
    }
    None
}

fn list_call_name_str_elem_combinators(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "take_while" | "drop_while" | "chunk" | "window" | "reduce") {
        return None;
    }
    if let Some(Ty::Applied(TypeConstructorId::List, s)) = arg_tys.first() {
        if s.len() == 1 && matches!(s[0], Ty::String) {
            return Some(format!("list.{func}_str"));
        }
    }
    None
}

fn list_call_name_heap_elem_combinators(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "chunk" | "window" | "take_while" | "drop_while" | "reduce") {
        return None;
    }
    if let Some(Ty::Applied(TypeConstructorId::List, s)) = arg_tys.first() {
        if s.len() == 1 && is_heap_ty(&s[0]) {
            return Some(format!("list.{func}_heapelem"));
        }
    }
    None
}
