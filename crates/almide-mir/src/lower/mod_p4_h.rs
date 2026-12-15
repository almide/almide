fn value_synthetic_names(ty: &Ty, registry: &RecordLayouts, out: &mut Vec<String>) {
    match ty {
        Ty::Record { .. } | Ty::Tuple(_) | Ty::Named(..) if resolve_aggregate(ty, registry).is_some() => {
            aggregate_synthetic_names(ty, registry, out);
        }
        _ => {
            if let Some((m, f)) = display_leaf_call(ty) {
                out.push(format!("{m}.{f}"));
            }
        }
    }
}

fn aggregate_synthetic_names(ty: &Ty, registry: &RecordLayouts, out: &mut Vec<String>) {
    let Some((type_name, is_tuple, fields)) = resolve_aggregate(ty, registry) else {
        return;
    };
    if !is_tuple && type_name.is_none() {
        return;
    }
    let mut concat_parts = 2;
    for (idx, _) in fields.iter().enumerate() {
        if idx > 0 {
            concat_parts += 1;
        }
        if !is_tuple {
            concat_parts += 1;
        }
        concat_parts += 1;
    }
    for _ in 0..concat_parts {
        out.push("__str_concat".to_string());
    }
    for (_, fty) in &fields {
        value_synthetic_names(fty, registry, out);
    }
}

/// Count the synthetic `CallFn`s [`desugar_string_interp`] yields for `parts` — the
/// `ConcatStr` and `module.to_string`-family call NODES of the desugared tree. The corpus
/// gate adds exactly this to its IR call count for each interp (it counts the same tree),
/// so the MIR calls the lowering emits are 1:1 backed. `None` (a part with no admitted
/// Display) ⇒ 0 (the interp stays Opaque, lowering emits no synthetic call).
pub fn interp_str_synthetic_call_count(parts: &[IrStringPart], registry: &RecordLayouts) -> usize {
    interp_synthetic_call_names(parts, registry).len()
}

/// The SYNTHETIC call names [`desugar_string_interp`] introduces for `parts`: one
/// `__str_concat` per TOP-LEVEL fold step (= `parts.len()`: K parts over the `""` seed ⇒ K
/// concats) and, per non-passthrough part, the Display wrappers it adds — a scalar part one
/// `<module>.to_string`, a RECORD/TUPLE part the full recursive `__str_concat` + field-
/// formatter set ([`aggregate_synthetic_names`]). It DOES NOT include the operands' OWN
/// inner calls (a `${g(x)}` callee) — those live in the original part exprs and are reached
/// separately by `count_ir_calls`'s descent, so no double count. Empty (a `None` desugar —
/// a part with no admitted Display) ⇒ the interp stays Opaque, crediting none.
pub fn interp_synthetic_call_names(parts: &[IrStringPart], registry: &RecordLayouts) -> Vec<String> {
    if desugar_string_interp(parts, registry).is_none() {
        return Vec::new();
    }
    let mut names = Vec::with_capacity(parts.len() * 2);
    for _ in 0..parts.len() {
        names.push("__str_concat".to_string());
    }
    for p in parts {
        push_synthetic_call_names_for_part(p, registry, &mut names);
    }
    names
}

fn push_synthetic_call_names_for_part(p: &IrStringPart, registry: &RecordLayouts, names: &mut Vec<String>) {
    let IrStringPart::Expr { expr } = p else {
        return;
    };
    if matches!(expr.ty, Ty::String) {
        return;
    }
    if matches!(expr.ty, Ty::Record { .. } | Ty::Tuple(_) | Ty::Named(..))
        && resolve_aggregate(&expr.ty, registry).is_some()
    {
        push_synthetic_call_names_for_aggregate_part(expr, registry, names);
    } else if let Some(n) = container_repr_name(&expr.ty, registry) {
        names.push(n);
    } else {
        value_synthetic_names(&expr.ty, registry, names);
    }
}

fn push_synthetic_call_names_for_aggregate_part(expr: &IrExpr, registry: &RecordLayouts, names: &mut Vec<String>) {
    if let Ty::Record { fields } = &expr.ty {
        names.push(format!(
            "__repr_{}",
            crate::lower::anon_record_drop_name(fields)
        ));
    } else if aggregate_part_expandable(expr, registry) {
        aggregate_synthetic_names(&expr.ty, registry, names);
    } else if let Ty::Named(name, _) = &expr.ty {
        names.push(format!(
            "__repr_rec_{}",
            crate::lower::drop_fn_ident(name.as_str())
        ));
    } else {
        names.push("compound.to_string".to_string());
    }
}

/// Is a WHOLE interpolation DESUGARABLE (every part has an admitted Display)? When true, the
/// lowering folds it to a `ConcatStr` chain; when false, it stays the deferred Opaque.
/// (Desugarable does NOT imply LINKABLE — a Float part desugars but float.to_string is
/// unlinked, so the function walls at render. Use the registry to split proven-vs-walled;
/// this predicate only answers "does the lowering fold it".)
pub fn interp_str_desugarable(parts: &[IrStringPart], registry: &RecordLayouts) -> bool {
    desugar_string_interp(parts, registry).is_some()
}

pub(crate) fn base_stdlib_fn_name(func: &str) -> &str {
    almide_ir::mono_base_or_self(func)
}

/// The layout facts the routers cannot compute themselves (they are free fns
/// without layout access); the `LowerCtx` computes them per call
/// ([`LowerCtx::router_hints`]). `Default` is "no layout says otherwise" —
/// what the router gate drives with.
#[derive(Clone, Copy, Debug, Default)]
pub struct RouterHints {
    /// Is the Map KEY type (of the first-arg/result Map) a NULLARY-ONLY
    /// variant? Gates the `_vtag` tag-normalized map family.
    pub map_key_nullary: bool,
    /// Is the Map KEY an all-Int/Bool-field record? Gates the `_srec` twin.
    pub map_key_scalar_rec: bool,
    /// Is `list.enumerate`'s source element a RICH named variant the drop
    /// generator covers? Gates `list.enumerate_h` (#1496); any other rich
    /// element keeps the honest `_x` wall.
    pub enum_rich_variant: bool,
}

pub(crate) fn list_heap_call_name(module: &str, func: &str, arg_tys: &[Ty], result_ty: &Ty, hints: RouterHints) -> String {
    let func = base_stdlib_fn_name(func);
    if let Some(name) = crate::lower::registry_sig::declared_collection_route(module, func, arg_tys, result_ty) { return name; }
    let routed = routers_call_name(module, func, arg_tys, result_ty, hints);
    let routed = crate::lower::registry_sig::refuse_unless_fits(module, func, routed, arg_tys);
    crate::lower::registry_sig::declared_route_or(module, func, routed)
}

/// The routers' own verdict for a stdlib call — the typed twin they choose, or
/// the plain `module.func` name when every router declines — BEFORE the #2184
/// signature check in [`list_heap_call_name`]. Public for the router gate
/// (`tests/router_signature_gate.rs`), which drives it over a type lattice and
/// counts how often the routers alone would have mislinked.
pub fn routers_call_name(module: &str, func: &str, arg_tys: &[Ty], result_ty: &Ty, hints: RouterHints) -> String {
    let func = base_stdlib_fn_name(func);
    let routed = list_heap_call_name_special_cases(module, func, arg_tys, result_ty).or_else(
        || list_heap_call_name_module_routed(module, func, arg_tys, result_ty, hints),
    );
    routed.unwrap_or_else(|| format!("{module}.{func}"))
}

fn list_heap_call_name_special_cases(
    module: &str,
    func: &str,
    arg_tys: &[Ty],
    result_ty: &Ty,
) -> Option<String> {
    if module == "random" && matches!(func, "choice" | "shuffle") {
        return Some(random_call_name(func, arg_tys));
    }
    if module == "fan" && func == "map" {
        return Some(fan_map_call_name(arg_tys, result_ty));
    }
    if module == "fan" && func == "any_map" {
        return Some(fan_any_call_name(arg_tys, result_ty));
    }
    if func == "fold" && matches!(module, "list" | "map" | "set") && is_heap_ty(result_ty) {
        return Some(heap_fold_call_name(module, arg_tys, result_ty));
    }
    if module == "fs" && func == "__fallible_fold_lines" {
        return Some(fallible_fold_lines_call_name(arg_tys));
    }
    if module == "fs" && matches!(func, "fold_lines" | "fold_lines_chunked" | "fold_lines_range") {
        return Some(fold_lines_call_name(func, arg_tys));
    }
    None
}

fn list_heap_call_name_module_routed(
    module: &str,
    func: &str,
    arg_tys: &[Ty],
    result_ty: &Ty,
    hints: RouterHints,
) -> Option<String> {
    let RouterHints { map_key_nullary, map_key_scalar_rec, enum_rich_variant } = hints;
    match module {
        "list" => list_call_name(func, arg_tys, result_ty, enum_rich_variant),
        "set" => set_call_name(func, arg_tys, result_ty),
        "map" => map_call_name(func, arg_tys, result_ty, map_key_nullary, map_key_scalar_rec),
        "result" | "option" if func == "unwrap_or" => unwrap_or_call_name(module, arg_tys),
        "option" => option_call_name(func, arg_tys, result_ty),
        "result" => result_call_name(func, arg_tys, result_ty),
        _ => None,
    }
}

fn option_call_name(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    option_call_name_to_list(func, arg_tys)
        .or_else(|| option_call_name_closure_result_repr(func, arg_tys, result_ty))
}

fn option_call_name_to_list(func: &str, arg_tys: &[Ty]) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if func != "to_list" {
        return None;
    }
    if let Some(Ty::Applied(TC::Option, a)) = arg_tys.first() {
        if a.len() == 1 && is_heap_ty(&a[0]) {
            if matches!(a[0], Ty::String) || is_flat_scalar_block_ty(&a[0]) {
                return Some("option.to_list_rc".to_string());
            }
            return Some("option.to_list_x".to_string());
        }
    }
    None
}

fn option_call_name_closure_result_repr(func: &str, arg_tys: &[Ty], result_ty: &Ty) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let heap_option =
        |t: &Ty| matches!(t, Ty::Applied(TC::Option, a) if a.len() == 1 && is_heap_ty(&a[0]));
    match func {
        "map" if heap_option(result_ty) => Some("option.map_h".to_string()),
        "filter" if heap_option(result_ty) => Some("option.filter_h".to_string()),
        "flatten" if heap_option(result_ty) => Some("option.flatten_h".to_string()),
        "or_else" if heap_option(result_ty) => Some("option.or_else_h".to_string()),
        "to_result"
            if matches!(arg_tys.first(), Some(Ty::Applied(TC::Option, a))
                if a.len() == 1 && is_heap_ty(&a[0]))
                && matches!(arg_tys.get(1), Some(Ty::String)) =>
        {
            Some("option.to_result_h".to_string())
        }
        "to_result"
            if matches!(arg_tys.get(1),
                Some(Ty::Named(..) | Ty::Variant { .. }
                    | Ty::Applied(TC::UserDefined(_), _))) =>
        {
            let scalar_a = matches!(arg_tys.first(), Some(Ty::Applied(TC::Option, a))
                if a.len() == 1 && !is_heap_ty(&a[0]));
            if scalar_a {
                Some("option.to_result_ve".to_string())
            } else {
                Some("option.to_result__custom_e_heap_payload".to_string())
            }
        }
        "to_result" if !matches!(arg_tys.get(1), Some(Ty::String)) => {
            Some("option.to_result__unsupported_e".to_string())
        }
        "unwrap_or_else" if is_heap_ty(result_ty) => {
            Some("option.unwrap_or_else_h".to_string())
        }
        _ => None,
    }
}

fn fallible_fold_lines_call_name(arg_tys: &[Ty]) -> String {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let msi_acc = matches!(arg_tys.get(1),
        Some(Ty::Applied(TC::Map, a)) if a.len() == 2
            && matches!(a[0], Ty::String) && matches!(a[1], Ty::Int));
    if msi_acc {
        "fs.__fallible_fold_lines_msi".to_string()
    } else if matches!(arg_tys.get(1), Some(Ty::Int)) {
        "fs.__fallible_fold_lines_i".to_string()
    } else {
        "fs.__fallible_fold_lines_x".to_string()
    }
}

fn fold_lines_call_name(func: &str, arg_tys: &[Ty]) -> String {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let init_idx = match func { "fold_lines" => 1, "fold_lines_chunked" => 2, _ => 3 };
    let msi_acc = matches!(arg_tys.get(init_idx),
        Some(Ty::Applied(TC::Map, a)) if a.len() == 2
            && matches!(a[0], Ty::String) && matches!(a[1], Ty::Int));
    let ls_acc = matches!(arg_tys.get(init_idx),
        Some(Ty::Applied(TC::List, a)) if a.len() == 1 && matches!(a[0], Ty::String));
    let int_acc = matches!(arg_tys.get(init_idx), Some(Ty::Int));
    let s_acc = matches!(arg_tys.get(init_idx), Some(Ty::String));
    if msi_acc {
        format!("fs.{func}_msi")
    } else if ls_acc {
        format!("fs.{func}_ls")
    } else if int_acc {
        format!("fs.{func}_i")
    } else if s_acc {
        format!("fs.{func}_s")
    } else {
        format!("fs.{func}_x")
    }
}