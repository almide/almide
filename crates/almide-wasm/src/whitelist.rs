pub(crate) const SIZED_CONVERT_VERIFIED: &[&str] = &[
    "float64_to_string",
    "float_to_float64", "float_to_int",
    "float_to_uint64", "float_to_uint64_saturating",
    "int16_max_value", "int16_min_value",
    "int16_to_string",
    "int32_max_value", "int32_min_value",
    "int32_to_string",
    "int64_max_value", "int64_min_value",
    "int64_to_string",
    "int8_max_value", "int8_min_value",
    "int8_to_string",
    "int_from_int16", "int_from_int32",
    "int_from_int64", "int_from_int8", "int_from_uint16", "int_from_uint32", "int_from_uint64",
    "int_from_uint64_saturating", "int_from_uint8", "int_max_value", "int_min_value",
    "int_to_int16", "int_to_int16_saturating", "int_to_int32", "int_to_int32_saturating",
    "int_to_int64", "int_to_int8", "int_to_int8_saturating", "int_to_uint16",
    "int_to_uint16_saturating", "int_to_uint32", "int_to_uint32_saturating", "int_to_uint64",
    "int_to_uint64_saturating", "int_to_uint8", "int_to_uint8_saturating", "uint16_max_value",
    "uint16_min_value",
    "uint16_to_string",
    "uint32_max_value", "uint32_min_value",
    "uint32_to_string",
    "uint64_max_value", "uint64_min_value", "uint64_to_float64",
    "uint64_to_string",
    "uint8_max_value", "uint8_min_value",
    "uint8_to_string",
];

pub(crate) const SCALAR_TEXT_VERIFIED: &[&str] = &[
    "float_abs", "float_floor", "float_round", "float_is_nan", "float_from_float64",
    "float_from_float32", "float_to_float32",
    "int_to_hex", "int_rotate_left", "int_rotate_right", "hash_fnv1a32",
    "int_pop_count", "int_count_trailing_zeros", "int_count_leading_zeros", "int_bit_width",
    "int_log2_floor", "int_log2_ceil", "int_next_power_of_two", "int_prev_power_of_two",
    "int_byte_swap", "int_bit_reverse", "int_bits_to_f32", "int_to_float32",
    "hash_sha256", "hash_sha256_hex", "hex_encode", "hex_encode_upper",
    "string_contains", "string_count", "string_trim_start", "string_trim_end",
    "string_is_alpha", "string_is_digit", "string_is_alphanumeric_uni", "string_is_upper",
    "string_is_lower",
    "base64_encode", "base64_encode_url",
    "datetime_add_days", "datetime_add_hours", "datetime_add_minutes", "datetime_add_seconds", "datetime_day", "datetime_format", "datetime_hour", "datetime_minute", "datetime_month", "datetime_second", "datetime_to_iso", "datetime_weekday", "datetime_year",
    "string_is_whitespace",
];

pub(crate) const SCALAR_TEXT_SUM_BUILDERS: &[&str] = &[
    "string_index_of", "string_last_index_of", "base64_decode", "base64_decode_url", "hex_decode",
];

pub(crate) const CODEC_ENCODE_VERIFIED: &[&str] = &[
    "__encode_list_int", "__encode_list_float", "__encode_list_bool", "__encode_list_string",
    "__encode_option_int", "__encode_option_float", "__encode_option_bool",
    "__encode_option_string",
    "__decode_list_int", "__decode_list_float", "__decode_list_bool", "__decode_list_string",
    "__decode_option_int", "__decode_option_float", "__decode_option_bool",
    "__decode_option_string", "__decode_default_int", "__decode_default_float",
    "__decode_default_bool", "__decode_default_string",
    "__decode_default_list_int", "__decode_default_list_float",
    "__decode_default_list_bool", "__decode_default_list_string",
];

pub(crate) const BYTES_FAMILY_VERIFIED: &[&str] = &[
    "bytes_append_f32_be", "bytes_append_f32_le", "bytes_append_f64_be", "bytes_append_f64_le",
    "bytes_append_i16_be", "bytes_append_i16_le", "bytes_append_i32_be", "bytes_append_i32_le",
    "bytes_append_i64_be", "bytes_append_i64_le", "bytes_append_u16_be", "bytes_append_u16_le",
    "bytes_append_u32_be", "bytes_append_u32_le", "bytes_read_f16_le_array",
    "bytes_read_f32_be_array", "bytes_read_f32_le_array", "bytes_read_f64_be_array",
    "bytes_read_f64_le_array", "bytes_read_i16_be_array", "bytes_read_i16_le_array",
    "bytes_read_i32_be_array", "bytes_read_i32_le_array", "bytes_read_i64_be_array",
    "bytes_read_i64_le_array", "bytes_read_u16_be_array",
    "bytes_read_u16_le_array", "bytes_read_u32_be_array", "bytes_read_u32_le_array",
    "bytes_write_bool",
    "bytes_cmp", "bytes_contains", "bytes_ends_with", "bytes_eof",
    "bytes_insert", "bytes_is_empty", "bytes_is_valid_utf8", "bytes_map_each",
    "bytes_remove_at", "bytes_reverse", "bytes_skip", "bytes_starts_with", "bytes_xor",
];

pub(crate) const BYTES_FAMILY_SUM: &[&str] = &[
    "bytes_read_bool_at", "bytes_read_f16_le_at", "bytes_read_f32_be_at", "bytes_read_f32_le_at",
    "bytes_read_f64_be_at", "bytes_read_f64_le_at", "bytes_read_i16_be_at", "bytes_read_i16_le_at",
    "bytes_read_i32_be_at", "bytes_read_i32_le_at", "bytes_read_i64_be_at", "bytes_read_i64_le_at",
    "bytes_read_u16_be_at",
    "bytes_read_u16_le_at", "bytes_read_u32_be_at", "bytes_read_u32_le_at", "bytes_read_u8_at",
    "bytes_take_at",
    "bytes_index_of",
    "regex_is_match", "regex_full_match", "regex_find_all", "regex_replace",
    "regex_replace_first", "regex_split",
    "regex_check", "regex_new", "regex_index_of", "regex_scan",
    "ffi_address", "ffi_load", "ffi_store",
    "http_json", "http_with_headers",
    "http_status", "http_body", "http_body_bytes", "http_set_header",
    "http_status_code", "http_headers_flat", "http_header_values",
    "http_new_request", "http_req_method", "http_req_path", "http_req_body",
    "http_req_with_params", "http_req_with_path", "http_set_body",
    "http_req_header_values", "http_req_headers_flat", "http_req_set_header", "http_req_set_body",
    "random_int",
    "random_bytes",
    "json_path_index",
    "value_set_path_steps",
    "http_get_header", "http_req_header", "http_param",
    "regex_find", "regex_captures",
    "zlib_gunzip", "zlib_inflate", "zlib_decompress",
    "zlib_deflate", "zlib_deflate_level", "zlib_compress", "zlib_compress_level",
    "zlib_gzip",
];

pub(crate) const HTTP_CALL_SUM: &[&str] = &[
    "__hc_start_impl", "__hc_poll_impl",
    "__hc_read_new_impl", "__hc_wait_impl", "__hc_cancel_impl",
];

pub(crate) const HTTP_SERVE_SUM: &[&str] = &[
    "http_serve", "http_serve_with", "http_req_method", "http_req_path", "http_req_body", "http_req_header",
];

pub(crate) const PROCESS_SUM: &[&str] = &[
    "__process_exec_impl", "__process_output_impl", "__process_run_impl",
    "__process_kill_impl", "__process_pid_impl",
];

pub(crate) const MATH_VERIFIED: &[&str] = &[
    "math_atan", "math_choose", "math_cos", "math_e", "math_exp",
    "math_factorial", "math_fpow", "math_log", "math_log10",
    "math_log2", "math_log_gamma", "math_pi", "math_pow",
    "math_sign", "math_sin", "math_sqrt", "math_tan", "math_tanh",
];

pub(crate) const SIZED_CONVERT_SUM_BUILDERS: &[&str] = &[
    "int_from_uint64_checked", "int_to_int16_checked", "int_to_int32_checked",
    "int_to_int8_checked", "int_to_uint16_checked", "int_to_uint32_checked",
    "int_to_uint64_checked", "int_to_uint8_checked",
];

pub(crate) const MATRIX_COMPOSITIONS: &[&str] = &[
    "matrix_mul_scaled",
    "matrix_append_rows",
];

const TIERS: &[(&[&str], bool)] = &[
    (SIZED_CONVERT_VERIFIED, false),
    (SIZED_CONVERT_SUM_BUILDERS, true),
    (SCALAR_TEXT_VERIFIED, false),
    (SCALAR_TEXT_SUM_BUILDERS, true),
    (MATH_VERIFIED, false),
    (CODEC_ENCODE_VERIFIED, true),
    (BYTES_FAMILY_VERIFIED, false),
    (BYTES_FAMILY_SUM, true),
    (HTTP_CALL_SUM, true),
    (HTTP_SERVE_SUM, true),
    (PROCESS_SUM, true),
    (MATRIX_COMPOSITIONS, false),
];

pub(crate) fn tier_of(impl_fn: &str) -> Option<bool> {
    admission_table().get(impl_fn).copied().or_else(|| almide_types::implements::prim_free(impl_fn).then_some(true))
}

fn admission_table() -> &'static std::collections::HashMap<&'static str, bool> {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<&'static str, bool>> = std::sync::OnceLock::new();
    TABLE.get_or_init(|| {
        let mut table = std::collections::HashMap::new();
        for (members, exempt) in TIERS {
            for f in members.iter() {
                *table.entry(*f).or_insert(false) |= *exempt;
            }
        }
        for f in crate::calls::VERIFIED_SUM_BUILDERS {
            table.insert(*f, true);
        }
        for f in crate::calls::VERIFIED {
            table.insert(*f, false);
        }
        table
    })
}

pub(crate) fn impl_of_surface(surface: &str) -> Option<&'static str> {
    static TABLE: std::sync::OnceLock<std::collections::HashMap<&'static str, &'static str>> = std::sync::OnceLock::new();
    TABLE
        .get_or_init(|| {
            let mut table = std::collections::HashMap::new();
            for (impl_fn, surface) in almide_types::self_host_registry::self_host_runtime().iter().flat_map(|(_, maps)| maps.iter()) {
                table.entry(*surface).or_insert(*impl_fn);
            }
            table
        })
        .get(surface)
        .copied()
}

/// Can a self-host registry implementation be resolved through its surface
/// at all — is it in a whitelist tier (`calls::VERIFIED`, `calls::VERIFIED_SUM_BUILDERS`,
/// [`tier_of`])? One that is not is never called through its
/// surface (`Emitter::resolve_qualified`), so the wasm link need not load it
/// for that surface (#4458).
pub fn registry_impl_admitted(impl_fn: &str) -> bool {
    tier_of(impl_fn).is_some()
}
