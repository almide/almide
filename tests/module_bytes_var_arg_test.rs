//! #5211: a module variable of type `Bytes` / `Matrix` passed straight to a
//! function of another module. A module variable stores the raw block, and a
//! user fn's parameter is `&AlmideRcCow<..>`; the standard native codegen
//! wrapped the argument for a fn of the same file only, so rustc refused the
//! program (E0308). `almide build` ships that codegen only when the verified
//! render walls the program (almide/zstd did), so its Rust (`almide emit`) is
//! built here directly and compared with `run` on both targets.
use std::path::{Path, PathBuf};
use std::process::Command;

const EXPECTED: &str = "0 -1\n2 8\n3 1\n5 2\n2\n";

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

fn fixture() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/integration/module_bytes_var_arg/src/main.almd")
}

#[test]
fn a_bytes_module_variable_reaches_an_imported_fn_on_the_standard_codegen() {
    let emitted = Command::new(almide_bin()).arg("emit").arg(fixture()).output().unwrap();
    assert!(emitted.status.success(), "{}", String::from_utf8_lossy(&emitted.stderr));
    let dir = tempfile::tempdir().unwrap();
    let (rs, exe) = (dir.path().join("main.rs"), dir.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let out = Command::new(&exe).output().unwrap();
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED);
}

#[test]
fn a_bytes_module_variable_reaches_an_imported_fn_on_both_targets() {
    for target in ["rust", "wasm"] {
        let out = Command::new(almide_bin()).arg("run").arg(fixture()).args(["--target", target]).output().unwrap();
        assert!(out.status.success(), "{target}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{target}");
    }
}
