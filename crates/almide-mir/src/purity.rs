/// The stdlib sources that are parts of a module (`float_parse` serves
/// `float.parse`) and whose every function is a pure data transformation
/// (reaches no host capability). A public module says so itself, with
/// `effects = "pure"` on its `// @module` line; [`is_pure_module`] reads both.
/// Kept SORTED for auditability; the drift gate re-derives the effectful set
/// from `stdlib/*.almd` and fails if any name here ever declares an `effect fn`.
pub const PURE_MODULES: &[&str] = &[
    "base64_encode",
    "bytes_append_multi",
    "bytes_array",
    "bytes_core",
    "bytes_ct",
    "bytes_cursor",
    "bytes_f16",
    "bytes_mutate",
    "bytes_split",
    "bytes_string",
    "codec_decode",
    "codec_encode",
    "datetime_arith",
    "datetime_calendar",
    "datetime_format",
    "datetime_parse_iso",
    "env_os",
    "fan_any",
    "fan_map",
    "ffi_bridge",
    "float64_convert",
    "float_bits",
    "float_convert",
    "float_core",
    "float_extra",
    "float_fmod",
    "float_parse",
    "float_round",
    "float_saturating",
    "float_to_string",
    "hash_impl",
    "hex_encode",
    "http_request",
    "http_response",
    "int16_convert",
    "int32_convert",
    "int64_convert",
    "int8_convert",
    "int_bitcount",
    "int_bits",
    "int_bounds",
    "int_checked",
    "int_hex",
    "int_rotate",
    "int_scalar",
    "int_sized",
    "int_to_float",
    "int_to_string",
    "int_wrap",
    "json_ctor",
    "json_get_typed",
    "json_parse",
    "json_path",
    "list_anyall",
    "list_chunk",
    "list_concat",
    "list_dedup",
    "list_enumerate",
    "list_filter",
    "list_filter_rc",
    "list_filter_str",
    "list_filtermap",
    "list_find",
    "list_find_int_str",
    "list_flatmap",
    "list_flatten",
    "list_fold",
    "list_fold_float",
    "list_fold_hrec",
    "list_fold_hsca",
    "list_fold_ols",
    "list_foldf",
    "list_get",
    "list_get_str",
    "list_heapelem",
    "list_hshare",
    "list_intersperse",
    "list_is_empty",
    "list_len",
    "list_make",
    "list_map",
    "list_map_s2h",
    "list_map_str",
    "list_modify",
    "list_ord_compound",
    "list_pairs",
    "list_partition",
    "list_pop",
    "list_reduce",
    "list_reverse",
    "list_reverse_str",
    "list_scan",
    "list_search",
    "list_sort",
    "list_sort_by_keys",
    "list_sort_by_str_key",
    "list_sort_float",
    "list_sortby",
    "list_sortby_float",
    "list_str",
    "list_sum",
    "list_take_drop",
    "list_takedrop_str",
    "list_to_string",
    "list_to_string_b",
    "list_to_string_f",
    "list_to_string_ll",
    "list_to_string_lo",
    "list_to_string_lob",
    "list_to_string_lr",
    "list_to_string_lsi",
    "list_to_string_s",
    "list_unique",
    "list_uniqueby",
    "list_whilep",
    "list_zipwith",
    "map_core",
    "map_fold_hacc",
    "map_hobj",
    "map_hval",
    "map_if",
    "map_ivh",
    "map_mlo",
    "map_msv",
    "map_skv",
    "map_str",
    "map_to_string",
    "map_typechange",
    "map_vkey",
    "math_atan",
    "math_exp",
    "math_float",
    "math_fpow",
    "math_int",
    "math_lgamma",
    "math_log",
    "math_tanh",
    "math_trig",
    "matrix_arith",
    "matrix_core",
    "matrix_ext",
    "matrix_fused",
    "matrix_shape",
    "option_collect",
    "option_collect_map",
    "option_map",
    "option_pred",
    "option_to_string",
    "option_to_string_b",
    "option_to_string_f",
    "option_to_string_lf",
    "option_to_string_li",
    "option_to_string_ls",
    "option_to_string_msi",
    "option_to_string_nested",
    "option_to_string_oi",
    "option_to_string_s",
    "option_unwrap_or_str",
    "regex_engine",
    "result_collect",
    "result_core",
    "result_map",
    "result_to_string",
    "set_core",
    "set_str",
    "set_to_string",
    "set_to_string_s",
    "string_byte_slice",
    "string_capitalize",
    "string_chars",
    "string_class",
    "string_cmp",
    "string_codepoint",
    "string_concat",
    "string_eq",
    "string_err_text",
    "string_first_last",
    "string_from_codepoint",
    "string_is_digit",
    "string_is_empty",
    "string_join",
    "string_len",
    "string_lines",
    "string_mutate",
    "string_pad",
    "string_quote",
    "string_repeat",
    "string_reverse",
    "string_search",
    "string_slice",
    "string_slice2",
    "string_take_drop",
    "string_to_int",
    "string_to_lower",
    "string_to_upper",
    "string_trim",
    "testing_assert",
    "uint16_convert",
    "uint32_convert",
    "uint64_convert",
    "uint8_convert",
    "value_core",
    "value_utils",
    "zlib_inflate",
];

/// Is every function of the stdlib module or module part `module` a pure data
/// transformation? A first-order `<module>.<func>` call into one lowers into
/// the value-semantics subset with an empty (and therefore complete)
/// capability witness. `prim` is the floor the bodies are written over: its
/// ops are not calls this predicate answers for.
pub fn is_pure_module(module: &str) -> bool {
    module != "prim" && (almide_lang::stdlib_info::PURE_MODULES.contains(&module) || PURE_MODULES.contains(&module))
}

/// Is `module` a provably-pure stdlib data module (reaches no host capability)?
/// A pure module ([`is_pure_module`]) is admitted whole; any other module's `func` is
/// admitted when its declarations derive it host-free (see the module doc).
pub fn is_pure(module: &str, func: &str) -> bool {
    is_pure_module(module)
        || is_pure_fn_in_impure_module(module, func)
        || almide_lang::stdlib_info::is_runtime_backed_repr(module, func)
        || almide_lang::stdlib_info::is_runtime_backed_eq(module, func)
}

fn is_pure_fn_in_impure_module(module: &str, func: &str) -> bool {
    crate::host_ops::host_op(module, func).is_none()
        && !almide_ir::host_reach::serving_bodies(module, func).is_empty()
        && if almide_ir::effect::stdlib_declares(module, func) {
            let cats = almide_ir::effect::stdlib_call_effect(module, func);
            cats.is_empty() || almide_ir::effect::only_halts(&cats)
        } else {
            !almide_ir::host_reach::stdlib_fn_reaches_category(module, func)
        }
        && !almide_ir::host_reach::stdlib_fn_reaches_host(module, func)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pure_modules_admit_data_transforms() {
        assert!(is_pure("string", "trim"));
        assert!(is_pure("list", "len"));
        assert!(is_pure("json", "parse"));
        assert!(is_pure("path", "join"));
        assert!(is_pure("zlib", "inflate"));
        assert!(is_pure("zlib", "gunzip_max"));
        assert!(!is_pure("zlib", "inflat"));
    }

    #[test]
    fn effectful_and_impure_plain_modules_are_walled() {
        for m in [
            "args", "fs", "http", "net", "io", "env", "process", "random", "zlib",
        ] {
            assert!(!is_pure(m, "anything"), "{m} must be walled (effectful)");
        }
        for m in ["datetime", "testing"] {
            assert!(!is_pure(m, "now"), "{m} must be walled (impure-plain)");
        }
    }

    #[test]
    fn per_function_admission_is_derived_from_declarations() {
        assert!(is_pure("datetime", "add_days"));
        assert!(is_pure("http", "status"));
        assert!(!is_pure("datetime", "now"));
        assert!(!is_pure("random", "int"));
        assert!(!is_pure("http", "__http_response_reaches_net"));
    }

    #[test]
    fn an_undeclared_registry_twin_is_judged_by_its_body() {
        assert!(is_pure("testing", "assert_ok_sc"));
        assert!(is_pure("testing", "assert_err_sc"));
        assert!(!is_pure("testing", "assert_ok_zz_no_body"));
        assert!(!is_pure("fs", "assert_ok_sc"));
    }

    #[test]
    fn the_generic_handle_fns_are_not_pure() {
        for f in ["read", "read_exact", "read_to_end", "write", "close"] {
            assert!(!is_pure("io", f), "io.{f} reads or writes a handle");
        }
    }

    #[test]
    fn pure_modules_list_is_sorted_and_unique() {
        let mut sorted = PURE_MODULES.to_vec();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(
            sorted.as_slice(),
            PURE_MODULES,
            "PURE_MODULES must be sorted + unique"
        );
    }
}
