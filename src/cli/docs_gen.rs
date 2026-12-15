use std::path::{Path, PathBuf};
use crate::{err, out};

#[path = "docs_gen_counts.rs"]
mod counts;
#[path = "docs_gen_bytes_matrix.rs"]
mod bytes_matrix;

const LLMS_TXT: &str = "llms.txt";
const DIAGNOSTICS_DIR: &str = "docs/diagnostics";

pub fn cmd_docs_gen(check: bool) {
    if !check {
        err(&format!("error: `almide docs-gen` currently only supports `--check`."));
        err(&format!("       Full regeneration is deferred — almide#1483 tracks the LLM-surface gate."));
        std::process::exit(2);
    }

    let llms = match std::fs::read_to_string(LLMS_TXT) {
        Ok(s) => s,
        Err(e) => {
            err(&format!("error: cannot read `{}`: {}", LLMS_TXT, e));
            std::process::exit(2);
        }
    };

    let mut drifts: Vec<String> = Vec::new();

    drifts.extend(check_version(&llms));
    drifts.extend(check_diagnostic_codes(&llms));
    drifts.extend(check_auto_imported(&llms));
    drifts.extend(check_diagnostic_registry_bijection());
    drifts.extend(check_stdlib_fn_count());
    drifts.extend(check_numeric_conversion_matrix());
    drifts.extend(check_numeric_protocol_matrix());
    drifts.extend(check_builtin_conformance_matrix());
    drifts.extend(check_bytes_io_matrix());

    if drifts.is_empty() {
        out(&format!("docs-gen: ok (version, llms.txt diagnostic refs, auto-imported, registry bijection, stdlib count, numeric matrix, numeric protocol matrix, built-in conformance matrix, bytes IO matrix)"));
        return;
    }

    err(&format!("docs-gen: {} drift(s) detected in `{}`:", drifts.len(), LLMS_TXT));
    for d in &drifts {
        err(&format!("  - {}", d));
    }
    err(&format!("\nEdit `llms.txt` to match, or bump the source if the doc is the authority."));
    std::process::exit(1);
}

fn check_version(llms: &str) -> Vec<String> {
    let version = env!("CARGO_PKG_VERSION");
    if !llms.contains(version) {
        vec![format!("Cargo.toml version `{}` not mentioned anywhere in llms.txt", version)]
    } else {
        vec![]
    }
}

fn check_diagnostic_codes(llms: &str) -> Vec<String> {
    let mut drifts = Vec::new();
    let codes = match collect_diagnostic_codes() {
        Ok(c) => c,
        Err(e) => {
            drifts.push(format!("cannot read {}: {}", DIAGNOSTICS_DIR, e));
            return drifts;
        }
    };
    for code in &codes {
        if !llms.contains(code) {
            drifts.push(format!("diagnostic code `{}` (file `{}/{}.md`) not referenced in llms.txt", code, DIAGNOSTICS_DIR, code));
        }
    }
    drifts
}

fn check_auto_imported(llms: &str) -> Vec<String> {
    let auto_bundled: Vec<&str> = almide_lang::stdlib_info::AUTO_IMPORT_BUNDLED
        .iter().copied().collect();
    let mut drifts = Vec::new();
    for m in &auto_bundled {
        if !llms.contains(m) {
            drifts.push(format!(
                "auto-imported stdlib module `{}` (from AUTO_IMPORT_BUNDLED) not mentioned in llms.txt",
                m
            ));
        }
    }
    drifts
}

fn check_diagnostic_registry_bijection() -> Vec<String> {
    let mut drifts = Vec::new();
    let emitted = match collect_emitted_codes() {
        Ok(v) => v,
        Err(e) => { drifts.push(format!("cannot scan source for with_code(...): {}", e)); return drifts; }
    };
    let documented = match collect_diagnostic_codes() {
        Ok(v) => v,
        Err(e) => { drifts.push(format!("cannot read {}: {}", DIAGNOSTICS_DIR, e)); return drifts; }
    };
    let emitted_set: std::collections::HashSet<&String> = emitted.iter().collect();
    let documented_set: std::collections::HashSet<&String> = documented.iter().collect();

    for code in &emitted {
        if !documented_set.contains(code) {
            drifts.push(format!("code `{}` is emitted (via `with_code`) but has no `docs/diagnostics/{}.md`", code, code));
        }
    }
    for code in &documented {
        if !emitted_set.contains(code) {
            drifts.push(format!("doc `docs/diagnostics/{}.md` exists but the code is never emitted (`with_code(\"{}\")` not found in source)", code, code));
        }
    }
    drifts
}

fn collect_emitted_codes() -> Result<Vec<String>, String> {
    let mut codes = std::collections::BTreeSet::new();
    let mut scan = |_path: &Path, contents: &str| {
        for mat in contents.match_indices("with_code(\"") {
            let start = mat.0 + "with_code(\"".len();
            let rest = &contents[start..];
            let end = rest.find('"').unwrap_or(0);
            if end == 0 { continue; }
            let code = &rest[..end];
            if code.len() > 1 && !code[1..].bytes().all(|b| b.is_ascii_digit()) {
                continue;
            }
            if looks_like_diag_code(code) {
                codes.insert(code.to_string());
            } else if !code.is_empty() {
                codes.insert(code.to_string());
            }
        }
        for mat in contents.match_indices("error[E") {
            let start = mat.0 + "error[".len();
            let rest = &contents[start..];
            let end = rest.find(']').unwrap_or(0);
            if end == 0 || end > 5 { continue; }
            let code = &rest[..end];
            if looks_like_diag_code(code)
                && code[1..].bytes().all(|b| b.is_ascii_digit())
            {
                codes.insert(code.to_string());
            }
        }
    };
    walk_rs_files(Path::new("crates"), &mut scan)?;
    walk_rs_files(Path::new("src"), &mut scan)?;
    Ok(codes.into_iter().collect())
}

fn walk_rs_files(
    dir: &Path,
    f: &mut impl FnMut(&Path, &str),
) -> Result<(), String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("read_dir {}: {}", dir.display(), e))?;
    for entry in entries.flatten() {
        let p = entry.path();
        if p.is_dir() {
            let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
            if name == "target" || name == ".git" { continue; }
            walk_rs_files(&p, f)?;
        } else if p.extension().and_then(|s| s.to_str()) == Some("rs") {
            if let Ok(text) = std::fs::read_to_string(&p) {
                f(&p, &text);
            }
        }
    }
    Ok(())
}

fn collect_diagnostic_codes() -> Result<Vec<String>, String> {
    let dir = Path::new(DIAGNOSTICS_DIR);
    let entries = std::fs::read_dir(dir)
        .map_err(|e| format!("read_dir {}: {}", dir.display(), e))?;
    let mut codes: Vec<String> = Vec::new();
    for entry in entries.flatten() {
        let path: PathBuf = entry.path();
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
        if looks_like_diag_code(stem) {
            codes.push(stem.to_string());
        }
    }
    codes.sort();
    Ok(codes)
}

fn looks_like_diag_code(s: &str) -> bool {
    s.len() == 4
        && s.starts_with('E')
        && s[1..].chars().all(|c| c.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn diag_code_shape() {
        assert!(looks_like_diag_code("E001"));
        assert!(looks_like_diag_code("E013"));
        assert!(looks_like_diag_code("E999"));
        assert!(!looks_like_diag_code("E0001"));
        assert!(!looks_like_diag_code("README"));
        assert!(!looks_like_diag_code("E01"));
        assert!(!looks_like_diag_code(""));
    }
}

fn check_stdlib_fn_count() -> Vec<String> {
    let mut drifts = Vec::new();
    let mut modules: Vec<String> = match std::fs::read_dir("docs/stdlib") {
        Ok(rd) => rd
            .filter_map(|e| {
                let p = e.ok()?.path();
                (p.extension()? == "md").then(|| p.file_stem()?.to_str().map(str::to_string))?
            })
            .filter(|m| m != "README")
            .collect(),
        Err(e) => return vec![format!("cannot read docs/stdlib: {e}")],
    };
    modules.sort();
    modules.retain(|m| almide_lang::time_units::clock_type_of_module(m).is_none());
    let mut total = 0usize;
    for m in &modules {
        let (file, bundled_module) = super::compile::resolve_module_to_file(m);
        let (program, source_text, checker) =
            super::compile::parse_and_typecheck_for_compile(&file, bundled_module.as_deref());
        let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);
        let iface = almide::interface::extract(&ir, m, Some(&source_text));
        total += iface.functions.iter().filter(|f| !f.name.starts_with("__")).count();
    }
    let want = format!("{} functions across {} modules", total, modules.len());
    let stamp = match counts::load_stamp() {
        Ok(stamp) => stamp,
        Err(error) => return vec![error],
    };
    for doc in [
        "README.md",
        "README.ja.md",
        "README.zh-CN.md",
        "docs/benchmarks/README.md",
        "docs/status.md",
        "docs/how-it-works.md",
        "docs/written-in-almide.md",
        "docs/SPEC.md",
        "docs/wasm/WASM-OUTPUT.md",
    ] {
        let Ok(text) = std::fs::read_to_string(doc) else {
            drifts.push(format!("cannot read {doc}"));
            continue;
        };
        drifts.extend(counts::check_claims(&text, &want, &stamp)
            .into_iter().map(|error| format!("{doc}: {error}")));
    }
    drifts
}

fn module_function_names(m: &str) -> std::collections::HashSet<String> {
    let (file, bundled_module) = super::compile::resolve_module_to_file(m);
    let (program, source_text, checker) =
        super::compile::parse_and_typecheck_for_compile(&file, bundled_module.as_deref());
    let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);
    let iface = almide::interface::extract(&ir, m, Some(&source_text));
    iface.functions.iter().map(|f| f.name.clone()).collect()
}

fn check_bytes_io_matrix() -> Vec<String> {
    let (file, bundled_module) = super::compile::resolve_module_to_file("bytes");
    let (program, source_text, checker) =
        super::compile::parse_and_typecheck_for_compile(&file, bundled_module.as_deref());
    let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);
    let iface = almide::interface::extract(&ir, "bytes", Some(&source_text));
    bytes_matrix::check(&iface.functions)
}

fn check_builtin_conformance_matrix() -> Vec<String> {
    let mut seen: std::collections::HashMap<&str, std::collections::HashSet<String>> = std::collections::HashMap::new();
    let mut drifts = Vec::new();
    for r in almide::canonicalize::protocols::builtin_conformance_requirements() {
        let names = seen.entry(r.module).or_insert_with(|| module_function_names(r.module));
        if !names.contains(&r.function) {
            drifts.push(format!(
                "built-in conformance: `{}` conforms to {} but does not define `{}.{}`",
                r.module, r.protocol, r.module, r.function
            ));
        }
    }
    drifts
}

fn check_numeric_protocol_matrix() -> Vec<String> {
    const INTEGERS: &[(&str, bool, bool)] = &[
        ("int", true, true),
        ("int8", true, true), ("int16", true, true), ("int32", true, true), ("int64", true, true),
        ("uint8", false, true), ("uint16", false, true), ("uint32", false, true), ("uint64", false, true),
        ("bigint", true, false),
    ];
    const INTEGER: &[&str] = &[
        "compare", "min", "max", "clamp", "to_string", "parse", "parse_radix", "to_string_radix",
        "floor_div", "modulo", "pow", "is_even", "is_odd", "bit_length",
        "band", "bor", "bxor", "bnot", "bshl", "bshr",
    ];
    const FIXED_WIDTH: &[&str] = &[
        "min_value", "max_value",
        "count_leading_zeros", "count_trailing_zeros", "count_ones", "byte_swap",
        "wrap_add", "wrap_sub", "wrap_mul", "rotate_left", "rotate_right",
    ];
    const SIGNED: &[&str] = &["abs", "sign"];
    const FLOATS: &[&str] = &["float", "float32", "float64"];
    const FLOATING: &[&str] = &[
        "compare", "min", "max", "clamp", "to_string", "parse",
        "is_nan", "is_infinite", "is_finite",
        "abs", "floor", "ceil", "round", "trunc", "signum",
        "to_bits", "from_bits", "infinity", "nan", "epsilon", "max_value", "min_value",
    ];

    let mut drifts = Vec::new();
    let mut require = |m: &str, names: &[&str]| {
        let surface = module_function_names(m);
        for f in names {
            if !surface.contains(*f) {
                drifts.push(format!("numeric protocol matrix: `{m}.{f}` is a requirement of a protocol `{m}` conforms to, but missing"));
            }
        }
    };
    for (m, signed, fixed) in INTEGERS {
        let mut names: Vec<&str> = INTEGER.to_vec();
        if *signed { names.extend_from_slice(SIGNED); }
        if *fixed { names.extend_from_slice(FIXED_WIDTH); }
        require(m, &names);
    }
    for m in FLOATS {
        require(m, FLOATING);
    }
    drifts
}

fn check_numeric_conversion_matrix() -> Vec<String> {
    const INTEGERS: &[&str] = &["int", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32", "uint64"];
    const FLOATS: &[&str] = &["float", "float32", "float64"];

    let mut expect_present: Vec<(&str, String)> = Vec::new();
    let mut expect_absent: Vec<(&str, String)> = Vec::new();
    for m in INTEGERS {
        for f in ["from", "from_checked", "from_saturating", "from_wrapping", "min_value", "max_value"] {
            expect_present.push((*m, f.to_string()));
        }
    }
    for m in FLOATS {
        for f in ["from", "from_checked"] {
            expect_present.push((*m, f.to_string()));
        }
    }
    for m in INTEGERS.iter().chain(FLOATS) {
        for d in INTEGERS.iter().chain(FLOATS).filter(|d| *d != m) {
            for f in [format!("to_{d}"), format!("to_{d}_checked"), format!("to_{d}_saturating"), format!("from_{d}")] {
                expect_absent.push((*m, f));
            }
        }
    }

    let mut drifts = Vec::new();
    let mut surface: std::collections::HashMap<&str, std::collections::HashSet<String>> =
        std::collections::HashMap::new();
    for (m, _) in expect_present.iter().chain(&expect_absent) {
        surface.entry(*m).or_insert_with(|| module_function_names(m));
    }
    for (m, f) in &expect_present {
        if !surface[m].contains(f) {
            drifts.push(format!("numeric matrix: `{m}.{f}` is required but missing"));
        }
    }
    for (m, f) in &expect_absent {
        if surface[m].contains(f) {
            drifts.push(format!("numeric matrix: `{m}.{f}` is a point-wise conversion cell; build the value with `{}.from` / `from_checked` instead", f.trim_start_matches("to_").trim_start_matches("from_").trim_end_matches("_checked").trim_end_matches("_saturating")));
        }
    }
    drifts
}
