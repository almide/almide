use almide::interface::FunctionExport;

/// The numbers `bytes` reads and writes, after Bytes 2.0 (#5509): one function
/// per verb, the form an argument written at the call. Each with its number of
/// parameters.
const VERBS: &[(&str, usize)] = &[
    ("get_int", 3),
    ("try_get_int", 3),
    ("get_float", 3),
    ("try_get_float", 3),
    ("next_int", 3),
    ("next_float", 3),
    ("get_int_array", 4),
    ("try_get_int_array", 4),
    ("get_float_array", 4),
    ("try_get_float_array", 4),
    ("put_int", 4),
    ("put_float", 4),
    ("append_int", 3),
    ("append_float", 3),
    ("read_int", 2),
    ("read_float", 2),
    ("get_bool", 2),
    ("try_get_bool", 2),
    ("next_bool", 2),
    ("put_bool", 3),
    ("append_bool", 2),
];

/// The widths and orders a form names; a public function spelled with one
/// (`get_u32_le`) is a width-named function Bytes 2.0 folded away.
const WIDTHS: &[&str] = &["u8", "i8", "u16", "i16", "u32", "i32", "u64", "i64", "f16", "f32", "f64"];

fn is_width_named(name: &str) -> bool {
    let Some(rest) = ["get_", "try_get_", "next_", "put_", "append_", "read_"].iter().find_map(|op| name.strip_prefix(op)) else {
        return false;
    };
    let rest = rest.strip_suffix("_array").unwrap_or(rest);
    let rest = rest.strip_suffix("_le").or_else(|| rest.strip_suffix("_be")).unwrap_or(rest);
    WIDTHS.contains(&rest)
}

pub(super) fn check(functions: &[FunctionExport]) -> Vec<String> {
    let mut drifts = Vec::new();
    for &(name, arity) in VERBS {
        match functions.iter().find(|f| f.name == name) {
            None => drifts.push(format!("bytes IO surface: `bytes.{name}` is a verb of the surface but missing")),
            Some(f) if f.params.len() != arity => drifts.push(format!(
                "bytes IO surface: `bytes.{name}` takes {} parameters, the surface declares {arity}",
                f.params.len()
            )),
            Some(_) => {}
        }
    }
    for f in functions {
        if is_width_named(&f.name) {
            drifts.push(format!(
                "bytes IO surface: `bytes.{}` is named for a width; the surface takes the form as an argument (`get_int(b, at, U32Le)`)",
                f.name
            ));
        }
    }
    drifts
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_surface_names_each_verb_once() {
        let mut names: Vec<&str> = VERBS.iter().map(|v| v.0).collect();
        names.sort();
        names.dedup();
        assert_eq!(names.len(), VERBS.len());
    }

    #[test]
    fn width_named_spellings_are_recognized() {
        for n in ["get_u64_le", "put_f32_le_array", "append_u8", "next_i16_be", "try_get_u32_le", "read_f64_be"] {
            assert!(is_width_named(n), "{n}");
        }
        for n in ["get", "get_int", "append_bytes", "next_bytes", "get_bool", "read_bytes", "put", "append"] {
            assert!(!is_width_named(n), "{n}");
        }
    }
}
