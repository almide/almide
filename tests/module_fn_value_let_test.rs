use std::path::PathBuf;
use std::process::Command;

fn integration() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("spec/integration")
}

fn run_test(target: &str) -> (bool, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(integration())
        .args(["test", "modules/module_fn_value_let_test.almd", "--target", target])
        .output()
        .expect("spawn almide test");
    (
        o.status.success(),
        format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
    )
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn a_module_fn_valued_let_is_called_through_its_value_on_every_leg() {
    let (ok, out) = run_test("rust");
    assert!(ok, "native leg failed:\n{out}");
    if !wasmtime_available() {
        eprintln!("wasmtime not on PATH — the wasm leg is skipped here (CI installs it)");
        return;
    }
    let (ok, out) = run_test("wasm");
    assert!(ok, "wasm leg failed:\n{out}");
}
