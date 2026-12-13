fn set_call_name_arg_membership(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    let arg0_elem_is_heap = matches!(
        arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::Set, a)) if a.len() == 1 && is_heap_ty(&a[0])
    );
    if !(matches!(func, "contains" | "is_subset" | "is_disjoint" | "eq") && arg0_elem_is_heap) {
        return None;
    }
    let arg0_elem_is_string = matches!(
        arg_tys.first(),
        Some(Ty::Applied(TypeConstructorId::Set, a)) if a.len() == 1 && matches!(a[0], Ty::String)
    );
    Some(if arg0_elem_is_string {
        format!("set.{func}_str")
    } else {
        format!("set.{func}_x")
    })
}

#[derive(Copy, Clone)]
enum MapName {
    Suffix(&'static str),
    Full(&'static str),
    Refused(&'static str),
}

#[derive(Copy, Clone)]
struct MapRoute<'a> {
    func: &'a str,
    arg_tys: &'a [Ty],
    result_ty: &'a Ty,
    key_heap: bool,
    val_heap: bool,
    key_is_string: bool,
    val_is_string: bool,
    val_is_flat_list: bool,
    val_is_flat_ctor: bool,
    val_is_fn: bool,
    key_nullary: bool,
    key_scalar_rec: bool,
}

fn is_map_str_str(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a)
        if a.len() == 2 && matches!(a[0], Ty::String) && matches!(a[1], Ty::String))
}

fn is_map_str_scalar_tuple(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a)
        if a.len() == 2 && matches!(a[0], Ty::String)
            && matches!(&a[1], Ty::Tuple(ts)
                if !ts.is_empty() && ts.iter().all(|c| !is_heap_ty(c))))
}

fn is_map_scalar_val(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2 && !is_heap_ty(&a[1]))
}

fn is_map_str_val(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2 && matches!(a[1], Ty::String))
}

fn is_map_str_scalar_val(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a)
        if a.len() == 2 && matches!(a[0], Ty::String) && !is_heap_ty(&a[1]))
}

fn is_map_scalar_tuple_key_str_val(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2
        && matches!(&a[0], Ty::Tuple(ts)
            if !ts.is_empty() && ts.iter().all(|c| matches!(c, Ty::Int | Ty::Bool)))
        && matches!(a[1], Ty::String))
}

fn is_map_str_fn(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a)
        if a.len() == 2 && matches!(a[0], Ty::String) && matches!(a[1], Ty::Fn { .. }))
}

fn is_map_str_named(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a)
        if a.len() == 2 && matches!(a[0], Ty::String) && matches!(a[1], Ty::Named(..)))
}

fn is_map_str_int_list(t: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(t, Ty::Applied(TypeConstructorId::Map, a)
        if a.len() == 2
            && matches!(a[0], Ty::String)
            && matches!(&a[1], Ty::Applied(TypeConstructorId::List, b)
                if b.len() == 1 && matches!(b[0], Ty::Int)))
}

fn map_skv_special_route(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId;
    if func == "to_list" && arg_tys.first().is_some_and(is_map_str_scalar_val) {
        return Some("map.to_list_skv".to_string());
    }
    if func == "from_list" {
        if let Some(Ty::Applied(TypeConstructorId::List, a)) = arg_tys.first() {
            if a.len() == 1
                && matches!(&a[0], Ty::Tuple(ts) if ts.len() == 2
                    && matches!(ts[0], Ty::String) && !is_heap_ty(&ts[1]))
            {
                return Some("map.from_list_skv".to_string());
            }
        }
    }
    None
}

fn map_call_name(func: &str, arg_tys: &[Ty], result_ty: &Ty, map_key_nullary: bool, map_key_scalar_rec: bool) -> Option<String> {
    if let Some(name) = map_skv_special_route(func, arg_tys) {
        return Some(name);
    }
    let route = classify_map_route(func, arg_tys, result_ty, map_key_nullary, map_key_scalar_rec)?;
    let variant = map_variant_heap_key(route).or_else(|| map_variant_other(route));
    match variant {
        Some(MapName::Suffix(s)) => Some(format!("map.{func}{s}")),
        Some(MapName::Refused(s)) => Some(crate::lower::registry_sig::declared_refusal_or("map", func, format!("map.{func}{s}"))),
        Some(MapName::Full(name)) => Some(name.to_string()),
        None => None,
    }
}

fn classify_map_route<'a>(
    func: &'a str,
    arg_tys: &'a [Ty],
    result_ty: &'a Ty,
    map_key_nullary: bool,
    map_key_scalar_rec: bool,
) -> Option<MapRoute<'a>> {
    use almide_lang::types::constructor::TypeConstructorId;
    let map_kv = |ty: &Ty| match ty {
        Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2 => {
            Some((is_heap_ty(&a[0]), is_heap_ty(&a[1])))
        }
        _ => None,
    };
    let (key_heap, val_heap) = arg_tys.first().and_then(&map_kv).or_else(|| map_kv(result_ty))?;
    let subject = arg_tys.first().or(Some(result_ty));
    let val_is_string = subject.is_some_and(is_map_str_val);
    let key_is_string = matches!(
        subject,
        Some(Ty::Applied(TypeConstructorId::Map, a)) if a.len() == 2 && matches!(a[0], Ty::String)
    );
    let val_is_flat_list = matches!(
        subject,
        Some(Ty::Applied(TypeConstructorId::Map, a))
            if a.len() == 2 && matches!(&a[1],
                Ty::Applied(TypeConstructorId::List, e) if e.len() == 1 && !is_heap_ty(&e[0]))
    );
    let val_is_fn = matches!(
        subject,
        Some(Ty::Applied(TypeConstructorId::Map, a))
            if a.len() == 2 && matches!(a[1], Ty::Fn { .. })
    );
    let val_is_flat_ctor = matches!(
        subject,
        Some(Ty::Applied(TypeConstructorId::Map, a))
            if a.len() == 2
                && crate::lower::lenlist_elem_class(&a[1])
                    == Some(crate::lower::CtorElemClass::Flat)
    );
    Some(MapRoute {
        func, arg_tys, result_ty, key_heap, val_heap,
        key_is_string, val_is_string, val_is_flat_list, val_is_fn, val_is_flat_ctor,
        key_nullary: map_key_nullary, key_scalar_rec: map_key_scalar_rec,
    })
}

fn map_variant_heap_key(r: MapRoute<'_>) -> Option<MapName> {
    if !r.key_heap {
        return None;
    }
    if r.val_heap {
        if let Some(name) = map_heap_val_construction_route(r)
            .or_else(|| map_heap_val_nested_route(r))
            .or_else(|| map_heap_val_named_and_typechange_route(r))
        {
            return Some(name);
        }
        if !r.val_is_string {
            return Some(MapName::Refused("_hval_wall"));
        }
    }
    if r.key_is_string && r.func.starts_with("to_string") {
        return Some(MapName::Suffix(""));
    }
    if r.val_heap && r.key_is_string {
        return Some(if matches!(
            r.func,
            "new" | "set" | "remove" | "merge" | "update" | "upsert" | "filter" | "get"
                | "keys" | "values" | "len" | "is_empty" | "contains" | "all"
                | "any" | "count" | "fold" | "to_list"
        ) {
            MapName::Suffix("_str")
        } else {
            MapName::Refused("_str_wall")
        });
    }
    None
}

fn map_heap_val_construction_route(r: MapRoute<'_>) -> Option<MapName> {
    let MapRoute {
        func, result_ty, val_is_string, val_is_flat_list, val_is_fn, val_is_flat_ctor, ..
    } = r;
    match (r.key_heap, r.val_heap) {
    (true, true)
        if val_is_flat_list
            && matches!(
                func,
                "new" | "set" | "eq" | "len" | "contains" | "get" | "keys"
            ) =>
    {
        Some(MapName::Suffix("_hval"))
    }
    (true, true)
        if val_is_fn
            && matches!(func, "new" | "set" | "len" | "contains" | "get") =>
    {
        Some(MapName::Suffix("_hval"))
    }
    (true, true)
        if val_is_flat_ctor
            && matches!(func, "new" | "set" | "len" | "contains" | "keys") =>
    {
        Some(MapName::Suffix("_hval"))
    }
    (true, true) if func == "from_list" && is_map_str_fn(result_ty) => {
        Some(MapName::Suffix("_hval"))
    }
    (true, true) if func == "from_list" && is_map_str_str(result_ty) => {
        Some(MapName::Suffix("_str"))
    }
    (true, true) if !val_is_string && func == "from_list" && is_map_str_int_list(result_ty) => {
        Some(MapName::Suffix("_hval"))
    }
    (true, true) if func == "from_list" && is_map_str_flat_ctor(result_ty) => {
        Some(MapName::Suffix("_hval"))
    }
    _ => None,
    }
}

fn is_map_str_flat_ctor(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(ty, Ty::Applied(TypeConstructorId::Map, a) if a.len() == 2
        && matches!(a[0], Ty::String)
        && crate::lower::lenlist_elem_class(&a[1]) == Some(crate::lower::CtorElemClass::Flat))
}

fn is_msv_family_inner(v: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId;
    matches!(v, Ty::Applied(TypeConstructorId::Map, b)
        if b.len() == 2 && matches!(b[0], Ty::String)
            && matches!(b[1], Ty::String | Ty::Bool | Ty::Int | Ty::Float))
        || matches!(v, Ty::Applied(TypeConstructorId::Option, o)
            if o.len() == 1 && matches!(o[0], Ty::String))
        || matches!(v, Ty::Applied(TypeConstructorId::Result, e)
            if e.len() == 2 && matches!(e[1], Ty::String)
                && (!is_heap_ty(&e[0]) || matches!(e[0], Ty::String)))
        || matches!(v, Ty::Tuple(ts)
            if !ts.is_empty() && ts.iter().all(|t| matches!(t, Ty::String)))
}

fn map_heap_val_nested_route(r: MapRoute<'_>) -> Option<MapName> {
    use almide_lang::types::constructor::TypeConstructorId;
    let MapRoute { func, arg_tys, result_ty, .. } = r;
    match (r.key_heap, r.val_heap) {
    (true, true)
        if func == "remove"
            && matches!(arg_tys.first(), Some(Ty::Applied(TypeConstructorId::Map, a))
                if a.len() == 2 && matches!(a[0], Ty::String)
                    && is_msv_family_inner(&a[1])) =>
    {
        Some(MapName::Suffix("_msv"))
    }
    (true, true)
        if func == "from_list"
            && matches!(result_ty, Ty::Applied(TypeConstructorId::Map, a)
                if a.len() == 2 && matches!(a[0], Ty::String)
                    && is_msv_family_inner(&a[1])) =>
    {
        Some(MapName::Suffix("_msv"))
    }
    (true, true)
        if func == "from_list"
            && crate::lower::is_map_mlo_ty(result_ty) =>
    {
        Some(MapName::Suffix("_mlo"))
    }
    (true, true) if func == "to_string_hval" => Some(MapName::Suffix("")),
    (true, true) if func == "to_string_mlo" => Some(MapName::Suffix("")),
    _ => None,
    }
}

fn map_heap_val_named_and_typechange_route(r: MapRoute<'_>) -> Option<MapName> {
    let MapRoute { func, arg_tys, result_ty, key_is_string, key_scalar_rec: map_key_scalar_rec, .. } = r;
    match (r.key_heap, r.val_heap) {
    (true, true) if func == "from_list" && is_map_str_named(result_ty) => {
        Some(MapName::Suffix("_hobj"))
    }
    (true, true)
        if matches!(func, "new" | "set" | "get")
            && (arg_tys.first().is_some_and(is_map_str_named) || is_map_str_named(result_ty)) =>
    {
        Some(MapName::Suffix("_hobj"))
    }
    (true, true)
        if map_key_scalar_rec
            && matches!(func, "from_list" | "get")
            && (arg_tys.first().is_some_and(is_map_str_val) || is_map_str_val(result_ty)) =>
    {
        Some(MapName::Suffix("_srec"))
    }
    (true, true) if func == "to_list" && arg_tys.first().is_some_and(is_map_str_scalar_tuple) => {
        Some(MapName::Suffix("_hvalt"))
    }
    (true, true) if key_is_string && func == "map" && is_map_str_scalar_val(result_ty) => {
        Some(MapName::Suffix("_str2skv"))
    }
    _ => None,
    }
}

fn map_variant_other(r: MapRoute<'_>) -> Option<MapName> {
    if r.key_heap {
        map_variant_other_heap_key(r)
    } else {
        map_variant_other_scalar_key(r)
    }
}

const SKV_FUNCS: &[&str] = &[
    "new", "set", "remove", "filter", "get", "keys", "values", "len", "is_empty",
    "contains", "all", "any", "count", "fold", "eq", "find", "update", "merge", "map",
    "upsert",
];

fn map_variant_other_heap_key(r: MapRoute<'_>) -> Option<MapName> {
    map_variant_skv_rows(r).or_else(|| map_variant_vkey_rows(r))
}

fn map_variant_skv_rows(r: MapRoute<'_>) -> Option<MapName> {
    let MapRoute { func, result_ty, key_heap, val_heap, key_is_string, .. } = r;
    match (key_heap, val_heap) {
    (true, false) if key_is_string && func == "map" && is_map_str_str(result_ty) => {
        Some(MapName::Suffix("_skv2str"))
    }
    (true, false) if key_is_string && func == "map" && is_map_str_scalar_tuple(result_ty) => {
        Some(MapName::Suffix("_skv2hvalt"))
    }
    (true, false) if key_is_string && func == "map" && !is_map_scalar_val(result_ty) => {
        Some(MapName::Refused("_skv_wall"))
    }
    (true, false) if key_is_string => Some(if SKV_FUNCS.contains(&func) {
        MapName::Suffix("_skv")
    } else {
        MapName::Refused("_skv_wall")
    }),
        _ => None,
    }
}

fn map_variant_vkey_rows(r: MapRoute<'_>) -> Option<MapName> {
    let MapRoute {
        func, arg_tys, result_ty, key_heap, val_heap,
        key_nullary: map_key_nullary, ..
    } = r;
    match (key_heap, val_heap) {
    (true, false)
        if map_key_nullary
            && matches!(func, "from_list" | "get")
            && (arg_tys.first().is_some_and(is_map_scalar_val)
                || is_map_scalar_val(result_ty)) =>
    {
        Some(MapName::Suffix("_vtag"))
    }
    (true, true) | (true, false)
        if (arg_tys.first().is_some_and(is_map_scalar_tuple_key_str_val)
            || is_map_scalar_tuple_key_str_val(result_ty))
            && matches!(func, "from_list" | "get" | "set" | "contains" | "len") =>
    {
        if func == "len" {
            return Some(MapName::Full("map.len_str"));
        }
        Some(MapName::Suffix("_srec"))
    }
    (true, true) | (true, false) => Some(MapName::Refused("_key_wall")),
        _ => None,
    }
}

fn map_variant_other_scalar_key(r: MapRoute<'_>) -> Option<MapName> {
    use almide_lang::types::constructor::TypeConstructorId;
    let MapRoute { func, arg_tys, result_ty, key_heap, val_heap, .. } = r;
    match (key_heap, val_heap) {
    (false, true) if func == "to_string_ivh" => Some(MapName::Suffix("")),
    (false, true)
        if {
            let is_ivh = |t: &Ty| {
                matches!(t, Ty::Applied(TypeConstructorId::Map, a)
                    if a.len() == 2
                        && matches!(a[0], Ty::Int | Ty::Bool)
                        && matches!(a[1], Ty::String))
            };
            (arg_tys.first().is_some_and(is_ivh) || is_ivh(result_ty))
                && matches!(func, "new" | "set" | "eq" | "from_list" | "len" | "get")
        } =>
    {
        Some(MapName::Suffix("_ivh"))
    }
    (false, true)
        if func == "map"
            && matches!(result_ty, Ty::Applied(TypeConstructorId::Map, a)
                if a.len() == 2
                    && matches!(a[0], Ty::Int | Ty::Bool)
                    && !is_heap_ty(&a[1])) =>
    {
        Some(MapName::Suffix("_ivh2core"))
    }
    (false, true) => Some(MapName::Refused("_ivh_wall")),
    (false, false)
        if func == "from_list"
            && matches!(result_ty, Ty::Applied(TypeConstructorId::Map, a)
                if a.len() == 2
                    && matches!(a[0], Ty::Int)
                    && matches!(a[1], Ty::Float)) =>
    {
        Some(MapName::Suffix("_if"))
    }
    (false, false) if func == "to_string_if" => Some(MapName::Suffix("")),
    (false, false)
        if func == "map"
            && matches!(result_ty, Ty::Applied(TypeConstructorId::Map, a)
                if a.len() == 2 && is_heap_ty(&a[1])) =>
    {
        Some(MapName::Suffix("_x"))
    }
        _ => None,
    }
}
