use std::collections::HashMap;
use almide_lang::types::Ty;

pub(super) type MonoKey = (String, String);

pub(super) struct BoundedParam {
    pub(super) param_idx: usize,
    pub(super) type_var: String,
}

pub(super) fn bindings_all_concrete(bindings: &HashMap<String, Ty>) -> bool {
    !bindings.is_empty() && bindings.values().all(|ty| {
        !ty.any_child_recursive(&|t| matches!(t, Ty::Unknown | Ty::TypeVar(_) | Ty::OpenRecord { .. }))
    })
}

pub(super) fn mangle_suffix(bindings: &HashMap<String, Ty>) -> String {
    let mut entries: Vec<(&String, &Ty)> = bindings.iter().collect();
    entries.sort_by_key(|(k, _)| (*k).clone());
    almide_ir::mono_name::mangle_ty_list(entries.iter().map(|(_, ty)| *ty))
}

pub(super) fn module_mono_suffix(bounds: &[BoundedParam], bindings: &HashMap<String, Ty>) -> String {
    let mut names: Vec<String> =
        bounds.iter().map(|b| b.type_var.clone()).collect::<std::collections::HashSet<_>>()
            .into_iter().collect();
    names.sort();
    names.iter()
        .map(|n| bindings.get(n).map_or_else(|| UNBOUND.to_string(), almide_ir::mono_name::mangle_ty))
        .collect::<Vec<_>>()
        .join("_c")
}

const UNBOUND: &str = "_q";

pub(super) fn ty_to_name(ty: &Ty) -> Option<String> {
    match ty {
        Ty::Named(name, _) => Some(name.to_string()),
        Ty::Int => Some("Int".into()),
        Ty::Float => Some("Float".into()),
        Ty::Int8 => Some("Int8".into()),
        Ty::Int16 => Some("Int16".into()),
        Ty::Int32 => Some("Int32".into()),
        Ty::UInt8 => Some("UInt8".into()),
        Ty::UInt16 => Some("UInt16".into()),
        Ty::UInt32 => Some("UInt32".into()),
        Ty::UInt64 => Some("UInt64".into()),
        Ty::Float32 => Some("Float32".into()),
        Ty::String => Some("String".into()),
        Ty::Bool => Some("Bool".into()),
        Ty::Bytes => Some("Bytes".into()),
        Ty::Matrix => Some("Matrix".into()),
        Ty::Unit => Some("Unit".into()),
        _ => None,
    }
}

pub(super) fn ty_contains_typevar(ty: &Ty, name: &str) -> bool {
    ty.any_child_recursive(&|t| match t {
        Ty::TypeVar(n) => n == name,
        Ty::Named(n, args) => n == name && args.is_empty(),
        _ => false,
    })
}

pub(super) fn has_typevar(ty: &Ty) -> bool {
    ty.any_child_recursive(&|t| {
        matches!(t, Ty::TypeVar(_))
            || matches!(t, Ty::Named(n, args) if args.is_empty() && n.len() <= 2 && n.chars().next().map_or(false, |c| c.is_uppercase()))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use almide_lang::types::TypeConstructorId;

    fn bounds(vars: &[&str]) -> Vec<BoundedParam> {
        vars.iter()
            .enumerate()
            .map(|(i, v)| BoundedParam { param_idx: i, type_var: (*v).to_string() })
            .collect()
    }

    fn bind(pairs: &[(&str, Ty)]) -> HashMap<String, Ty> {
        pairs.iter().map(|(k, t)| ((*k).to_string(), t.clone())).collect()
    }

    fn result_of(payload: Ty) -> Ty {
        Ty::Applied(TypeConstructorId::Result, vec![payload, Ty::String].into())
    }

    #[test]
    fn open_rows_wait_for_the_callers_concrete_shape() {
        let row = Ty::OpenRecord { fields: vec![("name".into(), Ty::String)] };
        assert!(!bindings_all_concrete(&bind(&[("__open_0", row.clone())])));
        assert!(!bindings_all_concrete(&bind(&[("T", Ty::list(row))])));
        let record = Ty::Record { fields: vec![("name".into(), Ty::String)] };
        assert!(bindings_all_concrete(&bind(&[("__open_0", record)])));
        assert!(!bindings_all_concrete(&bind(&[("T", result_of(Ty::Unknown))])));
    }

    #[test]
    fn compound_bindings_do_not_share_a_key() {
        let b = bounds(&["A", "E"]);
        let tuple_site = module_mono_suffix(
            &b,
            &bind(&[("A", Ty::Tuple(vec![Ty::Bool, Ty::String].into())), ("E", Ty::String)]),
        );
        let nested_site = module_mono_suffix(
            &b,
            &bind(&[("A", result_of(Ty::Float)), ("E", Ty::String)]),
        );
        assert_ne!(tuple_site, nested_site, "two payload types shared one specialization");
        assert_eq!(tuple_site, "Tup_lBool_cString_r_cString");
        assert_eq!(nested_site, "Result_lFloat_cString_r_cString");
    }

    #[test]
    fn function_bindings_do_not_share_a_key() {
        let b = bounds(&["F"]);
        let to_bool = module_mono_suffix(
            &b,
            &bind(&[("F", Ty::Fn { is_effect: false, params: vec![Ty::Int], ret: Box::new(Ty::Bool) })]),
        );
        let to_string = module_mono_suffix(
            &b,
            &bind(&[("F", Ty::Fn { is_effect: false, params: vec![Ty::Int], ret: Box::new(Ty::String) })]),
        );
        assert_ne!(to_bool, to_string);
    }

    #[test]
    fn scalar_bindings_keep_their_plain_names() {
        assert_eq!(
            module_mono_suffix(&bounds(&["A", "E"]), &bind(&[("A", Ty::Int), ("E", Ty::String)])),
            "Int_cString"
        );
    }

    #[test]
    fn an_unbound_variable_still_occupies_its_slot() {
        let s = module_mono_suffix(&bounds(&["A", "E"]), &bind(&[("E", Ty::String)]));
        assert_eq!(s, "_q_cString");
    }
}
