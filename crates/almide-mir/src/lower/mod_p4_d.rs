
fn list_call_name_modifiers(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    if let Some(name) = list_call_name_element_modifiers(func, arg_tys) {
        return Some(name);
    }
    list_call_name_preserving_combinators(func, result_ty)
}

fn list_call_name_element_modifiers(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "set" | "insert" | "remove_at" | "swap" | "update") {
        return None;
    }
    let Some(Ty::Applied(TypeConstructorId::List, s)) = arg_tys.first() else { return None };
    if s.len() == 1 && matches!(s[0], Ty::String) {
        return Some(format!("list.{func}_str"));
    }
    if s.len() == 1 && is_value_ty(&s[0]) {
        return Some(format!("list.{func}_value"));
    }
    if s.len() == 1 && is_heap_ty(&s[0]) {
        return Some(format!("list.{func}_heapelem"));
    }
    None
}

fn list_call_name_preserving_combinators(func: &str, result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "filter" | "reverse" | "take" | "drop" | "slice" | "unique" | "dedup" | "intersperse") {
        return None;
    }
    let Ty::Applied(TypeConstructorId::List, args) = result_ty else { return None };
    if args.len() == 1
        && matches!(func, "take" | "drop")
        && matches!(&args[0], Ty::Applied(TypeConstructorId::List, e)
            if e.len() == 1 && matches!(e[0], Ty::String))
    {
        return Some(format!("list.{func}_liststr"));
    }
    if args.len() == 1 && matches!(args[0], Ty::String) {
        return Some(format!("list.{func}_str"));
    }
    if args.len() == 1
        && matches!(args[0], Ty::Float)
        && matches!(func, "unique" | "dedup")
    {
        return Some(format!("list.{func}_float"));
    }
    if args.len() == 1 && is_heap_ty(&args[0]) {
        if func == "filter" {
            return Some("list.filter_rc".to_string());
        }
        if matches!(func, "unique" | "dedup") && !is_flat_scalar_block_ty(&args[0]) {
            return Some(format!("list.{func}_x"));
        }
        return Some(format!("list.{func}_hshare"));
    }
    None
}

fn list_call_name_accessors(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    if let Some(name) = list_call_name_accessors_option_result(func, result_ty) {
        return Some(name);
    }
    if let Some(name) = list_call_name_partition(func, arg_tys) {
        return Some(name);
    }
    if let Some(name) = list_call_name_search(func, arg_tys) {
        return Some(name);
    }
    list_call_name_closure_passthrough(func, arg_tys)
}

fn list_call_name_accessors_option_result(func: &str, result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "get" | "first" | "last" | "find") {
        return None;
    }
    let Ty::Applied(TypeConstructorId::Option, args) = result_ty else { return None };
    if args.len() == 1 && is_value_ty(&args[0]) && matches!(func, "get" | "first" | "last") {
        return Some(format!("list.{func}_value"));
    }
    if func == "find"
        && args.len() == 1
        && matches!(&args[0],
            Ty::Tuple(tys) if tys.len() == 2 && matches!(tys[0], Ty::Int) && matches!(tys[1], Ty::String))
    {
        return Some("list.find_int_str".to_string());
    }
    if args.len() == 1
        && matches!(func, "get" | "first" | "last")
        && matches!(&args[0], Ty::Applied(TypeConstructorId::List, e)
            if e.len() == 1 && matches!(e[0], Ty::String))
    {
        return Some(format!("list.{func}_liststr"));
    }
    list_accessor_heap_share_name(func, args)
}

fn list_accessor_heap_share_name(func: &str, args: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if args.len() == 1
        && matches!(func, "get" | "first" | "last")
        && is_heap_ty(&args[0])
        && !matches!(args[0], Ty::String)
        && !is_value_ty(&args[0])
        && !matches!(&args[0], Ty::Applied(TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Set, _))
    {
        return Some(format!("list.{func}_value"));
    }
    if args.len() == 1 && matches!(args[0], Ty::String) {
        return Some(format!("list.{func}_str"));
    }
    if args.len() == 1
        && matches!(args[0], Ty::Float)
        && matches!(func, "unique" | "dedup")
    {
        return Some(format!("list.{func}_float"));
    }
    if args.len() == 1
        && matches!(func, "get" | "first" | "last")
        && is_flat_scalar_block_ty(&args[0])
    {
        return Some(format!("list.{func}_hshare"));
    }
    if args.len() == 1 && is_heap_ty(&args[0]) {
        return Some(format!("list.{func}_x"));
    }
    None
}

fn list_call_name_partition(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "partition" {
        return None;
    }
    let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() else { return None };
    if a.len() != 1 {
        return None;
    }
    if !is_heap_ty(&a[0]) {
        return Some("list.partition".to_string());
    }
    if matches!(a[0], Ty::String) || is_flat_scalar_block_ty(&a[0]) {
        return Some("list.partition_rc".to_string());
    }
    Some("list.partition_x".to_string())
}

fn list_call_name_search(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "contains" | "index_of") {
        return None;
    }
    let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() else { return None };
    if a.len() == 1 && matches!(a[0], Ty::Float) {
        return Some(format!("list.{func}_float"));
    }
    if a.len() != 1 || !is_heap_ty(&a[0]) {
        return None;
    }
    if matches!(a[0], Ty::String) {
        return Some(format!("list.{func}_str"));
    }
    if is_flat_scalar_block_ty(&a[0]) {
        return Some(format!("list.{func}_hshare"));
    }
    Some(format!("list.{func}_x"))
}

fn list_call_name_closure_passthrough(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(func, "all" | "any" | "count" | "fold") {
        return None;
    }
    let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() else { return None };
    if a.len() == 1 && is_heap_ty(&a[0]) {
        return Some(format!("list.{func}_str"));
    }
    None
}

fn set_call_name(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    if let Some(name) = set_call_name_srec_tuple(func, arg_tys, result_ty) {
        return Some(name);
    }
    if let Some(name) = set_call_name_result_keyed(func, result_ty) {
        return Some(name);
    }
    if let Some(name) = set_call_name_map(func, arg_tys, result_ty) {
        return Some(name);
    }
    if let Some(name) = set_call_name_passthrough(func, arg_tys) {
        return Some(name);
    }
    set_call_name_arg_membership(func, arg_tys)
}

fn set_call_name_srec_tuple(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let tup_set = |t: &Ty| {
        matches!(t, Ty::Applied(TypeConstructorId::Set, a) if a.len() == 1
            && matches!(&a[0], Ty::Tuple(ts)
                if !ts.is_empty() && ts.iter().all(|c| matches!(c, Ty::Int | Ty::Bool))))
    };
    if matches!(func, "from_list" | "insert" | "contains")
        && (arg_tys.first().is_some_and(tup_set) || tup_set(result_ty))
    {
        return Some(format!("set.{func}_srec"));
    }
    None
}

fn set_call_name_result_keyed(func: &str, result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if !matches!(
        func,
        "from_list" | "to_list" | "union" | "intersection" | "difference"
            | "new" | "insert" | "remove" | "symmetric_difference" | "filter"
    ) {
        return None;
    }
    let result_elem_is_heap = matches!(
        result_ty,
        Ty::Applied(TypeConstructorId::Set | TypeConstructorId::List, a)
            if a.len() == 1 && is_heap_ty(&a[0])
    );
    if !result_elem_is_heap {
        return None;
    }
    let result_elem_is_string = matches!(
        result_ty,
        Ty::Applied(TypeConstructorId::Set | TypeConstructorId::List, a)
            if a.len() == 1 && matches!(a[0], Ty::String)
    );
    Some(if result_elem_is_string {
        format!("set.{func}_str")
    } else {
        format!("set.{func}_x")
    })
}

fn set_call_name_map(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func != "map" {
        return None;
    }
    let result_elem_is_heap = matches!(
        result_ty,
        Ty::Applied(TypeConstructorId::Set | TypeConstructorId::List, a)
            if a.len() == 1 && is_heap_ty(&a[0])
    );
    if !result_elem_is_heap {
        return None;
    }
    let result_elem_is_string = matches!(
        result_ty,
        Ty::Applied(TypeConstructorId::Set | TypeConstructorId::List, a)
            if a.len() == 1 && matches!(a[0], Ty::String)
    );
    let subj_scalar = matches!(arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::Set, a)) if a.len() == 1 && !is_heap_ty(&a[0]));
    Some(if result_elem_is_string && subj_scalar {
        "set.map_i2s".to_string()
    } else {
        "set.map_x".to_string()
    })
}

fn set_call_name_passthrough(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let arg0_elem_is_heap = matches!(
        arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::Set, a)) if a.len() == 1 && is_heap_ty(&a[0])
    );
    if matches!(func, "all" | "any" | "fold") && arg0_elem_is_heap {
        return Some(format!("set.{func}_str"));
    }
    None
}
