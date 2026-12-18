//! The forms of the numbers `bytes` reads and writes (#5509).
//!
//! Sixteen functions (`get_int`, `try_get_int`, `read_int`, `put_float`, …) take the form as their last
//! argument, a constructor of `IntForm` or `FloatForm` written at the call.
//! The checker refuses any other argument (E139), and lowering replaces the
//! call with the function for that form (`get_u32_le`), so no form is chosen
//! at run time. A program written with the width in the name (`get_u32_le`) is
//! moved to the ten by `almide fix` (E138); so is one calling a list-shaped
//! function `bytes` no longer has (`bytes.filter`).

/// The integer forms: (constructor, the suffix of the function for it).
pub const INT_FORMS: [(&str, &str); 12] = [
    ("U8", "u8"), ("I8", "i8"),
    ("U16Le", "u16_le"), ("U16Be", "u16_be"), ("I16Le", "i16_le"), ("I16Be", "i16_be"),
    ("U32Le", "u32_le"), ("U32Be", "u32_be"), ("I32Le", "i32_le"), ("I32Be", "i32_be"),
    ("I64Le", "i64_le"), ("I64Be", "i64_be"),
];

/// The float forms: (constructor, the suffix of the function for it).
pub const FLOAT_FORMS: [(&str, &str); 6] = [
    ("F16Le", "f16_le"), ("F16Be", "f16_be"), ("F32Le", "f32_le"), ("F32Be", "f32_be"),
    ("F64Le", "f64_le"), ("F64Be", "f64_be"),
];

/// A function that takes a form: its verb, whether it takes a float form,
/// and whether it reads an array.
pub fn form_fn(name: &str) -> Option<(&'static str, bool, bool)> {
    Some(match name {
        "get_int" => ("get", false, false),
        "get_float" => ("get", true, false),
        "next_int" => ("next", false, false),
        "next_float" => ("next", true, false),
        "put_int" => ("put", false, false),
        "put_float" => ("put", true, false),
        "append_int" => ("append", false, false),
        "append_float" => ("append", true, false),
        "get_int_array" => ("get", false, true),
        "get_float_array" => ("get", true, true),
        "read_int" => ("read_next", false, false),
        "read_float" => ("read_next", true, false),
        "try_get_int" => ("try_get", false, false),
        "try_get_float" => ("try_get", true, false),
        "try_get_int_array" => ("try_get", false, true),
        "try_get_float_array" => ("try_get", true, true),
        _ => return None,
    })
}

/// The suffix of a form written as `ctor` (or `bytes.ctor`), when it is a
/// form of the kind `float` says. An array read has no one-byte form.
pub fn form_suffix(ctor: &str, float: bool, array: bool) -> Option<&'static str> {
    let ctor = ctor.rsplit('.').next().unwrap_or(ctor);
    let forms: &[(&str, &str)] = if float { &FLOAT_FORMS } else { &INT_FORMS };
    let (_, suffix) = forms.iter().find(|(c, _)| *c == ctor)?;
    if array && matches!(*suffix, "u8" | "i8") {
        return None;
    }
    Some(suffix)
}

/// The function a call with a constant form becomes: `get_int` with `U32Le`
/// is `get_u32_le`.
pub fn specialized(name: &str, ctor: &str) -> Option<String> {
    let (verb, float, array) = form_fn(name)?;
    let suffix = form_suffix(ctor, float, array)?;
    Some(if array { format!("{verb}_{suffix}_array") } else { format!("{verb}_{suffix}") })
}

/// A function named for its width (`get_u32_le`, `put_f64_be_array`): the
/// function that replaces it and the form to pass.
pub fn folded(name: &str) -> Option<(String, &'static str)> {
    let (verb, rest) = name.split_once('_')?;
    if !matches!(verb, "get" | "next" | "put" | "append") {
        return None;
    }
    let (suffix, array) = match rest.strip_suffix("_array") {
        Some(s) if verb == "get" => (s, true),
        Some(_) => return None,
        None => (rest, false),
    };
    let (ctor, float) = INT_FORMS.iter().find(|(_, s)| *s == suffix).map(|(c, _)| (*c, false))
        .or_else(|| FLOAT_FORMS.iter().find(|(_, s)| *s == suffix).map(|(c, _)| (*c, true)))?;
    if array && matches!(suffix, "u8" | "i8") {
        return None;
    }
    let kind = if float { "float" } else { "int" };
    // A width getter answered an Option: its place is the read that still
    // does, `try_get_int`; `get_int` stops outside the bytes instead.
    let verb = if verb == "get" { "try_get" } else { verb };
    Some((if array { format!("{verb}_{kind}_array") } else { format!("{verb}_{kind}") }, ctor))
}

/// The list-shaped functions `bytes` no longer has, and whether each answered
/// `Bytes`: `bytes.f(b, ..)` is `list.f(bytes.to_list(b), ..)`, wrapped in
/// `bytes.from_list(..)` when it did.
pub const LIST_SHAPED: [(&str, bool); 33] = [
    ("all", false), ("any", false), ("count", false), ("dedup", true), ("drop_while", true),
    ("enumerate", false), ("filter", true), ("filter_map", false), ("find", false),
    ("find_index", false), ("find_map", false), ("fold", false), ("group_by", false),
    ("intersperse", true), ("max", false), ("max_by", false), ("max_with", false), ("min", false),
    ("min_by", false), ("min_with", false), ("partition", false), ("product", false),
    ("reduce", false), ("scan", false), ("sort", false), ("sort_by", false), ("sort_with", false),
    ("sum", false), ("take_while", true), ("unique", true), ("unique_by", true), ("zip", false),
    ("zip_with", false),
];

/// `bytes.max_by` and `bytes.max_with` kept the last of equal largest bytes,
/// where `list.max_by` and `list.max_with` keep the first: their rewrite
/// reads the list from the back.
pub fn reads_from_back(name: &str) -> bool {
    matches!(name, "max_by" | "max_with")
}

pub fn list_shaped(name: &str) -> Option<bool> {
    LIST_SHAPED.iter().find(|(n, _)| *n == name).map(|(_, b)| *b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_width_name_folds_to_a_form_and_back() {
        for verb in ["get", "next", "put", "append"] {
            for (ctor, suffix) in INT_FORMS.iter().chain(FLOAT_FORMS.iter()) {
                let old = format!("{verb}_{suffix}");
                let (new, form) = folded(&old).expect(&old);
                assert_eq!(form, *ctor);
                let now = if verb == "get" { format!("try_{old}") } else { old.clone() };
                assert_eq!(specialized(&new, form).as_deref(), Some(now.as_str()));
            }
        }
        assert_eq!(folded("get_u32_le_array"), Some(("try_get_int_array".to_string(), "U32Le")));
        assert_eq!(specialized("get_int_array", "U32Le").as_deref(), Some("get_u32_le_array"));
        assert_eq!(folded("get_u8_array"), None);
        assert_eq!(specialized("get_int_array", "U8"), None);
        assert_eq!(specialized("get_int", "F64Le"), None);
        assert_eq!(specialized("get_float", "bytes.F64Le").as_deref(), Some("get_f64_le"));
        assert_eq!(folded("get_bool"), None);
    }
}
