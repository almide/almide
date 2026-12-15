use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq)]
enum SkipReason {
    NativeOnlyApi,
    CompileErrorFixture,
}

const GENUINE_SKIPS: &[(&str, SkipReason)] = &[
    ("spec/integration/extern/extern_test.almd", SkipReason::NativeOnlyApi),
    ("spec/integration/extern_c/extern_c_test.almd", SkipReason::NativeOnlyApi),
    ("spec/stdlib/net_test.almd", SkipReason::NativeOnlyApi),
    ("spec/stdlib/http_status_test.almd", SkipReason::NativeOnlyApi),
    ("spec/stdlib/http_call_test.almd", SkipReason::NativeOnlyApi),
    ("spec/lang/effect_intrinsic_tail_test.almd", SkipReason::NativeOnlyApi),
    ("spec/integration/modules/vis_mod_error_test.almd", SkipReason::CompileErrorFixture),
    ("spec/integration/modules/vis_local_error_test.almd", SkipReason::CompileErrorFixture),
    ("spec/integration/modules/phantom_dep_error_test.almd", SkipReason::CompileErrorFixture),
    ("spec/integration/modules/deep_phantom_test.almd", SkipReason::CompileErrorFixture),
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn almd_files(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        if p.is_dir() {
            almd_files(&p, out);
        } else if p.extension().is_some_and(|x| x == "almd") {
            out.push(p);
        }
    }
}

fn skipped_files() -> Vec<String> {
    let root = repo_root();
    let mut files = Vec::new();
    almd_files(&root.join("spec"), &mut files);
    let mut out: Vec<String> = files
        .iter()
        .filter(|p| {
            std::fs::read_to_string(p)
                .unwrap_or_default()
                .lines()
                .any(|l| l.trim_start().starts_with("// wasm:skip"))
        })
        .map(|p| {
            p.strip_prefix(&root)
                .unwrap_or(p)
                .to_string_lossy()
                .replace('\\', "/")
        })
        .collect();
    out.sort();
    out
}

#[test]
fn every_wasm_skip_is_a_declared_platform_limit() {
    let listed: std::collections::HashSet<&str> =
        GENUINE_SKIPS.iter().map(|(f, _)| *f).collect();
    let undeclared: Vec<String> = skipped_files()
        .into_iter()
        .filter(|f| !listed.contains(f.as_str()))
        .collect();
    assert!(
        undeclared.is_empty(),
        "these files skip the wasm leg without a declared platform reason: {undeclared:?}\n\
         A skip is for something wasm CANNOT do (an OS API, a `@extern` binding, a caught \
         panic, a compile-error fixture). If the wasm leg merely walls the shape, that is \
         subset debt (#812) — fix the wall rather than parking it here."
    );
}

#[test]
fn the_wasm_skip_ledger_has_no_stale_rows() {
    let actual: std::collections::HashSet<String> = skipped_files().into_iter().collect();
    let stale: Vec<&str> = GENUINE_SKIPS
        .iter()
        .map(|(f, _)| *f)
        .filter(|f| !actual.contains(*f))
        .collect();
    assert!(
        stale.is_empty(),
        "the ledger lists files that no longer skip the wasm leg: {stale:?}\n\
         Remove the row — the ledger only shrinks."
    );
}
