use crate::types::FnSig;

pub use almide_lang::stdlib_info::{
    bundled_source as get_bundled_source,
    STDLIB_MODULES, BUNDLED_MODULES, AUTO_IMPORT_BUNDLED,
    is_stdlib_module, is_any_stdlib, is_bundled_module,
    resolve_ufcs_module, resolve_ufcs_candidates,
};

const NOT_USER_IMPORTABLE: &[&str] = &["prim"];

/// Whether a user file may name `module` at all (E085 refuses the rest).
/// The raw-pointer surface gate (`tests/raw_ptr_surface_test.rs`) reads the
/// user-callable stdlib through this, so the floor `prim` — which mints a
/// `RawPtr` from an `Int` — is excluded by the same declaration E085 uses.
pub fn is_user_nameable_module(module: &str) -> bool {
    !NOT_USER_IMPORTABLE.contains(&module)
}

/// Whether "Add `import X`" is the right hint for an unresolved `X`.
///
/// This used to be a hand-written list of twelve names, and it had drifted
/// both ways: `bytes` / `matrix` / `datetime` are auto-imported and could
/// never need the hint, while `hash`, `hex`, `url`, `base64`, `zlib`, `net`,
/// `path`, `args`, `html` and `mem` — all real modules that DO need an
/// `import` — were missing, so `hash.sha256(b)` reported "undefined variable
/// 'hash'" and told the reader to check the variable name. That is worse than
/// silence: it sends them looking for a typo'd binding when the fix is a line
/// at the top of the file.
///
/// So derive it. A module is suggestable exactly when it is a real stdlib
/// module, is NOT already reachable without an import, and is meant to be
/// written by a user. A module added to the registry tomorrow is covered the
/// day it lands, which a `matches!` arm never was.
pub fn is_import_suggestable(name: &str) -> bool {
    if NOT_USER_IMPORTABLE.contains(&name) { return false; }
    if !is_any_stdlib(name) && !is_bundled_module(name) { return false; }
    !is_auto_imported(name)
}

fn is_auto_imported(name: &str) -> bool {
    crate::import_table::TIER1_ALWAYS_ACCESSIBLE.contains(&name)
        || AUTO_IMPORT_BUNDLED.contains(&name)
}

/// Short description of a stdlib module (for error hints).
pub fn module_description(name: &str) -> &'static str {
    almide_lang::stdlib_info::MODULE_DESCRIPTIONS
        .iter()
        .find(|(m, _)| *m == name)
        .map(|(_, d)| *d)
        .unwrap_or("standard library module")
}


/// Resolve UFCS module by receiver type (compile-time resolution).
pub fn resolve_ufcs_by_type(method: &str, receiver_type: almide_lang::ast::ResolvedType) -> Option<&'static str> {
    use almide_lang::ast::ResolvedType;
    let candidates = resolve_ufcs_candidates(method);
    if candidates.is_empty() {
        return None;
    }
    let module = match receiver_type {
        ResolvedType::String => "string",
        ResolvedType::List => "list",
        ResolvedType::Map => "map",
        ResolvedType::Set => "set",
        ResolvedType::Int => "int",
        ResolvedType::Float => "float",
        ResolvedType::Result => "result",
        ResolvedType::Bytes => "bytes",
        ResolvedType::Matrix => "matrix",
        _ => return None,
    };
    if candidates.contains(&module) {
        Some(module)
    } else {
        None
    }
}

/// Minimum number of required parameters for a stdlib function.
pub fn min_params(module: &str, func: &str) -> Option<usize> {
    match (module, func) {
        ("string", "slice") => Some(2),
        _ => None,
    }
}

const ALIASES: &[(&str, &str, &str)] = &[
    ("set", "size", "set.len"),
    ("list", "size", "list.len"),
    ("map", "size", "map.len"),
    ("string", "size", "string.len"),
    ("set", "count", "set.len"),
    ("list", "count", "list.len"),
    ("map", "count", "map.len"),
    ("string", "length", "string.len"),
    ("list", "length", "list.len"),
    ("map", "length", "map.len"),
    ("set", "length", "set.len"),
    ("list", "skip", "list.drop"),
    ("string", "to_int", "int.parse"),
    ("string", "to_integer", "int.parse"),
    ("string", "parse_int", "int.parse"),
    ("string", "to_float", "float.parse"),
    ("string", "parse_float", "float.parse"),
    ("int", "from_string", "int.parse"),
    ("int", "from_str", "int.parse"),
    ("float", "from_string", "float.parse"),
    ("float", "from_str", "float.parse"),
    ("string", "char_code", "string.to_codepoint"),
    ("string", "char_code_at", "string.to_codepoint"),
    ("string", "code_at", "string.to_codepoint"),
    ("string", "char_at_code", "string.to_codepoint"),
    ("string", "ord", "string.to_codepoint"),
    ("string", "to_lowercase", "string.to_lower"),
    ("string", "lowercase", "string.to_lower"),
    ("string", "lower", "string.to_lower"),
    ("string", "to_uppercase", "string.to_upper"),
    ("string", "uppercase", "string.to_upper"),
    ("string", "upper", "string.to_upper"),
    ("string", "substring", "string.slice"),
    ("string", "substr", "string.slice"),
    ("list", "push", "list.concat (use [xs, [x]] or xs + [x])"),
    ("list", "append", "list.concat (use [xs, [x]] or xs + [x])"),
    ("list", "has", "list.contains"),
    ("list", "includes", "list.contains"),
    ("list", "find_index", "list.index_of"),
    ("string", "includes", "string.contains"),
    ("string", "has", "string.contains"),
    ("string", "index", "string.index_of"),
    ("string", "all", "string.to_list + list.all"),
    ("string", "get_char", "string.get"),
    ("string", "charAt", "string.get"),
    ("string", "from_char", "string.from_codepoint"),
    ("string", "from_char_code", "string.from_codepoint"),
    ("string", "chr", "string.from_codepoint"),
    ("list", "foldLeft", "list.fold"),
    ("list", "foldRight", "list.fold"),
    ("list", "reduce", "list.fold"),
    ("list", "foldl", "list.fold"),
    ("list", "foldr", "list.fold"),
    ("list", "empty", "[] (empty list literal)"),
    ("list", "new", "[] (empty list literal)"),
    ("list", "head", "list.first"),
    ("map", "new", "[:] (empty map literal)"),
    ("map", "empty", "[:] (empty map literal)"),
    ("map", "has_key", "map.contains"),
    ("map", "has", "map.contains"),
    ("map", "includes", "map.contains"),
    ("int", "sqrt", "math.sqrt(float.from(n))"),
];

pub(crate) fn suggest_alias(module: &str, func: &str) -> Option<&'static str> {
    if let Some((_, _, fix)) = ALIASES.iter().find(|(m, f, _)| *m == module && *f == func) {
        return Some(fix);
    }
    match comparison_operator_of(module, func)? {
        ">" => Some("a > b (operator)"),
        "<" => Some("a < b (operator)"),
        ">=" => Some("a >= b (operator)"),
        "<=" => Some("a <= b (operator)"),
        "==" => Some("a == b (operator)"),
        "!=" => Some("a != b (operator)"),
        _ => None,
    }
}

/// Canonical mapping: `<module>.<func>` → operator string, for LLM
/// hallucinations like `int.gt(a, b)` that should be `a > b`. This is the
/// single source of truth — `suggest_alias`, `try_snippet_for_alias`, and
/// `almide fix`'s Call-to-Binary rewrite all derive from here.
///
/// `==` and `!=` apply to any type in Almide (structural equality), so
/// we cover int/float/string/bool for those; ordering ops are numeric
/// only (int/float).
pub fn comparison_operator_of(module: &str, func: &str) -> Option<&'static str> {
    match (module, func) {
        ("int" | "float", "gt") => Some(">"),
        ("int" | "float", "lt") => Some("<"),
        ("int" | "float", "gte" | "ge") => Some(">="),
        ("int" | "float", "lte" | "le") => Some("<="),
        ("int" | "float" | "string" | "bool", "eq") => Some("=="),
        ("int" | "float" | "string" | "bool", "neq" | "ne") => Some("!="),
        _ => None,
    }
}

/// Rich multi-line `try:` snippet for well-known LLM hallucinations that
/// don't map to a single clean function name (conversion-wrappers,
/// operator forms). `suggest_alias` returns free-text for these cases
/// (suppressing the default "fn(...)" try: snippet); this table provides
/// a concrete fix template instead.
pub fn try_snippet_for_alias(module: &str, func: &str) -> Option<&'static str> {
    if (module, func) == ("int", "sqrt") {
        return Some(
            "// Almide has math.sqrt; int.sqrt doesn't exist.\n\
             // Convert → sqrt → (optionally) convert back:\n\
             let root_f = math.sqrt(float.from(n))          // Float\n\
             let root_i = int.from_saturating(root_f)       // Int (truncates)\n\
             // — or inline: int.from_saturating(math.sqrt(float.from(n)))"
        );
    }
    if comparison_operator_of(module, func).is_some() {
        return Some(
            "// Almide uses operators, not comparison functions:\n\
             //   int.gt(a, b)   →  a > b\n\
             //   int.lt(a, b)   →  a < b\n\
             //   int.gte(a, b)  →  a >= b\n\
             //   int.lte(a, b)  →  a <= b\n\
             //   int.eq(a, b)   →  a == b\n\
             //   int.neq(a, b)  →  a != b\n\
             // (same for float, string, bool — == and != work on any type)"
        );
    }
    None
}

/// Names of built-in effect functions (not module-scoped).
pub fn builtin_effect_fns() -> Vec<&'static str> {
    vec!["println", "eprintln", "panic"]
}

/// Return the TOML-declared fn names for a stdlib module.
///
/// This is the **dispatch** list: fns that still live in
/// `stdlib/defs/<m>.toml` and therefore feed `arg_transforms` /
/// `rt_<m>_<f>` codegen. The main-crate prune logic uses it to
/// decide which bundled fns to drop (bundled fns whose name
/// collides with TOML are dropped unless they override with
/// `@inline_rust` / `@wasm_intrinsic`).
///
/// Reflection paths (outline, docs-gen) that want the complete
/// user-visible surface should call this fn. Post Stdlib Declarative
/// Unification, every stdlib module lives in `stdlib/<m>.almd`, so
/// the TOML-generated table is no longer a source — all names flow
/// through `bundled_sigs`.
pub fn module_functions(module: &str) -> Vec<&'static str> {
    crate::bundled_sigs::module_fn_names(module)
}

/// Kept as an alias so callers that still reach for "the union of
/// TOML + bundled names" stay compiling. With TOML gone, the union is
/// just the bundled set.
pub fn module_functions_all(module: &str) -> Vec<&'static str> {
    module_functions(module)
}

/// The module's surface minus its `@deprecated` fns and its `__` internal
/// carriers: what a suggestion may name. A "did you mean" that steers a
/// writer onto a deprecated spelling (`list.lengt` → `list.length`, #3085)
/// hands them the next warning; one onto `int.__to_uint16` names a fn the
/// writer is not meant to call.
pub fn module_functions_current(module: &str) -> Vec<&'static str> {
    module_functions(module)
        .into_iter()
        .filter(|f| !f.starts_with("__"))
        .filter(|f| crate::bundled_sigs::lookup_deprecation(module, f).is_none())
        .collect()
}

pub fn same_name_elsewhere(func: &str, except: &str) -> Vec<(&'static str, FnSig)> {
    let mut seen = std::collections::BTreeSet::new();
    BUNDLED_MODULES.iter().chain(STDLIB_MODULES.iter()).copied()
        .filter(|m| *m != except && seen.insert(*m))
        .filter(|m| module_functions_current(m).contains(&func))
        .filter_map(|m| lookup_sig(m, func).map(|sig| (m, sig)))
        .collect()
}

pub fn same_name_elsewhere_hint(module: &str, func: &str) -> Option<String> {
    let found = same_name_elsewhere(func, module);
    if found.is_empty() {
        return None;
    }
    let shown: Vec<String> = found.iter().map(|(m, sig)| {
        let params: Vec<String> = sig.params.iter().map(|(n, t)| format!("{}: {}", n, t.display())).collect();
        format!("`{}.{}({}) -> {}`", m, func, params.join(", "), sig.ret.display())
    }).collect();
    Some(format!(
        "No function '{func}' in module '{module}'. The same name is {}: {}. Call it only if the argument types match; otherwise write it with the functions `{module}` has",
        if found.len() == 1 { "in another module" } else { "in other modules" },
        shown.join(", ")
    ))
}

/// Look up a stdlib function's type signature. Since the Stdlib
/// Declarative Unification arc landed, every stdlib module is
/// `@inline_rust`-bundled `.almd`, so the lookup delegates straight
/// to `bundled_sigs` — the generated TOML table is no longer in play.
pub fn lookup_sig(module: &str, func: &str) -> Option<FnSig> {
    lookup_bundled_sig(module, func)
}

fn lookup_bundled_sig(module: &str, func: &str) -> Option<FnSig> {
    crate::bundled_sigs::lookup(module, func)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_missing_function_names_the_module_that_has_it() {
        let hint = same_name_elsewhere_hint("list", "transpose").expect("matrix.transpose exists");
        assert!(hint.contains("`matrix.transpose(m: Matrix) -> Matrix`"), "{hint}");
        assert!(same_name_elsewhere_hint("list", "no_such_function_anywhere").is_none());
        assert!(same_name_elsewhere("len", "list").iter().all(|(m, _)| *m != "list"));
    }

    #[test]
    fn alias_table_has_no_duplicate_keys() {
        let mut seen = std::collections::HashSet::new();
        for (module, func, fix) in ALIASES {
            assert!(
                seen.insert((*module, *func)),
                "duplicate alias key {module}.{func} (second row suggests {fix})"
            );
        }
    }

    #[test]
    fn alias_suggestions_are_non_empty() {
        for (module, func, fix) in ALIASES {
            assert!(!fix.is_empty(), "empty suggestion for {module}.{func}");
        }
    }

    #[test]
    fn alias_targets_resolve_in_the_registry() {
        let mut bad = Vec::new();
        for (module, func, fix) in ALIASES {
            if fix.contains(' ') || fix.contains('(') {
                continue;
            }
            let Some((m, f)) = fix.split_once('.') else {
                bad.push(format!("{module}.{func} -> {fix}: not module.fn"));
                continue;
            };
            if !module_functions_all(m).contains(&f) {
                bad.push(format!("{module}.{func} -> {fix}: no such function"));
            }
        }
        assert!(bad.is_empty(), "alias rows pointing at nothing:\n{}", bad.join("\n"));
    }

    #[test]
    fn stdlib_module_descriptions_are_complete() {
        let missing: Vec<&str> = BUNDLED_MODULES
            .iter()
            .copied()
            .filter(|m| module_description(m) == "standard library module")
            .collect();
        assert!(missing.is_empty(), "modules without a description: {missing:?}");
    }

    #[test]
    fn stdlib_module_descriptions_have_no_stale_rows() {
        let stale: Vec<&str> = almide_lang::stdlib_info::MODULE_DESCRIPTIONS
            .iter()
            .map(|(m, _)| *m)
            .filter(|m| !BUNDLED_MODULES.contains(m) && !STDLIB_MODULES.contains(m))
            .collect();
        assert!(stale.is_empty(), "descriptions for unknown modules: {stale:?}");
    }

    #[test]
    fn every_module_needing_an_import_is_suggestable() {
        for m in BUNDLED_MODULES.iter().chain(STDLIB_MODULES.iter()).copied() {
            if NOT_USER_IMPORTABLE.contains(&m) {
                assert!(!is_import_suggestable(m), "{m} is internal but suggestable");
                continue;
            }
            assert_eq!(
                is_import_suggestable(m), !is_auto_imported(m),
                "{m}: suggestable={} but auto-imported={}",
                is_import_suggestable(m), is_auto_imported(m)
            );
        }
        for m in ["hash", "hex", "url", "base64", "zlib", "net", "path", "args", "html"] {
            assert!(is_import_suggestable(m), "{m} still gets no import hint");
        }
        for m in ["bytes", "matrix", "datetime", "string", "list"] {
            assert!(!is_import_suggestable(m), "{m} is auto-imported and needs no hint");
        }
    }

    #[test]
    fn internal_modules_have_no_user_facing_doc_page() {
        let docs = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../docs/stdlib");
        for m in NOT_USER_IMPORTABLE {
            let page = docs.join(format!("{m}.md"));
            assert!(
                !page.exists(),
                "{m} is marked internal but docs/stdlib/{m}.md exists — it is user-facing"
            );
        }
    }
}
