#[test]
fn result_family_is_a_total_function_of_the_type() {
    use crate::lower::{result_family, ResultFamily};
    let res = |ok: Ty, err: Ty| Ty::Applied(TypeConstructorId::Result, vec![ok, err].into());
    assert_eq!(result_family(&res(Ty::Unit, Ty::String)), ResultFamily::HeapOk);
    assert_eq!(result_family(&res(Ty::String, Ty::String)), ResultFamily::HeapOk);
    assert_eq!(
        result_family(&res(Ty::Applied(TypeConstructorId::List, vec![Ty::Int].into()), Ty::String)),
        ResultFamily::HeapOk
    );
    assert_eq!(
        result_family(&res(Ty::Applied(TypeConstructorId::List, vec![Ty::String].into()), Ty::String)),
        ResultFamily::HeapOk
    );
    assert_eq!(result_family(&res(Ty::Int, Ty::String)), ResultFamily::Scalar);
    assert_eq!(result_family(&res(Ty::Float, Ty::String)), ResultFamily::Scalar);
    assert_eq!(result_family(&res(Ty::Bool, Ty::String)), ResultFamily::Scalar);
    assert_eq!(result_family(&res(Ty::Int, Ty::Int)), ResultFamily::Scalar);
}

#[test]
fn one_mapper_name_covers_all_nine_pairings_and_the_type_splits_them() {
    use crate::lower::{is_self_host_materialized_result_fn, result_family, ResultFamily};
    assert!(is_self_host_materialized_result_fn("fan", "any_map"));
    let res = |ok: Ty| Ty::Applied(TypeConstructorId::Result, vec![ok, Ty::String].into());
    assert_eq!(result_family(&res(Ty::Int)), ResultFamily::Scalar);
    assert_eq!(result_family(&res(Ty::Float)), ResultFamily::Scalar);
    assert_eq!(result_family(&res(Ty::String)), ResultFamily::HeapOk);
}

#[test]
fn the_merged_name_set_survives_the_historical_name_mangling_incidents() {
    use crate::lower::is_self_host_materialized_result_fn;
    assert!(is_self_host_materialized_result_fn("result", "__almd_mono7_or_else__Int_cString_cString"));
    assert!(is_self_host_materialized_result_fn("fs", "__fallible_fold_lines"));
    for f in ["copy", "append_text", "append_bytes", "remove", "write_bytes", "write_text", "mkdir_p", "rename", "remove_all"] {
        assert!(is_self_host_materialized_result_fn("fs", f), "fs.{f} must be in the merged set");
    }
    assert!(!is_self_host_materialized_result_fn("fan", "nonexistent"));
    assert!(is_self_host_materialized_result_fn("http", "get"));
    assert!(!is_self_host_materialized_result_fn("http", "serve"));
}

#[test]
fn every_registry_result_fn_is_in_the_materialized_set() {
    use crate::lower::is_self_host_materialized_result_fn;
    use crate::lower::registry_sig::{registered_call_names, registry_signature};
    const NOT_YET: &[&str] = &[];
    let member = |module: &str, func: &str| {
        is_self_host_materialized_result_fn(module, func)
            || func.match_indices('_').any(|(i, _)| i > 0 && is_self_host_materialized_result_fn(module, &func[..i]))
    };
    let mut missing = Vec::new();
    for name in registered_call_names() {
        let Some((module, func)) = name.split_once('.') else { continue };
        let Some(sig) = registry_signature(name) else { continue };
        if !matches!(&sig.ret, Ty::Applied(TypeConstructorId::Result, _)) || NOT_YET.contains(&name) {
            continue;
        }
        if !member(module, func) {
            missing.push(name);
        }
    }
    assert!(missing.is_empty(), "registry Result fns missing from the materialized set: {missing:?}");
    for name in NOT_YET {
        let Some((module, func)) = name.split_once('.') else { continue };
        assert!(!member(module, func), "{name} is in the set now — drop it from NOT_YET");
    }
}

#[test]
fn caseless_type_names_spell_distinct_helper_idents() {
    assert_ne!(sanitize_ty_ident("住所"), sanitize_ty_ident("場所"));
    assert_ne!(sanitize_ty_ident("色"), sanitize_ty_ident("形"));
    assert_eq!(sanitize_ty_ident("varlib.Pigment"), "varlib_Pigment");
    assert!(sanitize_ty_ident("住所").chars().all(|c| c.is_ascii_alphanumeric() || c == '_'));
    let named = |n: &str| Ty::Named(almide_base::intern::sym(n), Default::default());
    assert_ne!(repr_inst_ident("R", &[named("住所")]), repr_inst_ident("R", &[named("場所")]));
}
