use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn tools_available() -> bool {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return false;
    }
    Command::new("wasmtime").arg("--version").output().is_ok()
}

fn build_wasm(source: &str, dir: &Path) -> std::path::PathBuf {
    let src_path = dir.join("dce_export.almd");
    let wasm_path = dir.join("dce_export.wasm");
    std::fs::write(&src_path, source).unwrap();
    let output = Command::new(almide_bin())
        .args([
            "build",
            src_path.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            wasm_path.to_str().unwrap(),
        ])
        .output()
        .expect("failed to build WASM");
    assert!(
        output.status.success(),
        "WASM build failed:\n{}",
        String::from_utf8_lossy(&output.stderr)
    );
    wasm_path
}

fn invoke_export(wasm: &Path, func: &str, arg: i64) -> Result<String, String> {
    let out = Command::new("wasmtime")
        .args(["--invoke", func, wasm.to_str().unwrap(), &arg.to_string()])
        .output()
        .expect("failed to run wasmtime");
    if out.status.success() {
        Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
    } else {
        Err(String::from_utf8_lossy(&out.stderr).trim().to_string())
    }
}

#[test]
fn exported_pub_fn_unreachable_from_main_is_callable() {
    if !tools_available() {
        eprintln!("skipping: almide or wasmtime unavailable");
        return;
    }
    let src = r#"
pub fn callback(x: Int) -> Int = x + 1

effect fn main() -> Unit = {
  println("main ran")
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let wasm = build_wasm(src, dir.path());
    match invoke_export(&wasm, "callback", 5) {
        Ok(v) => assert_eq!(v, "6", "exported callback returned the wrong value"),
        Err(e) => panic!(
            "exported `pub fn callback` trapped instead of returning 6 (#457 regression): {}",
            e
        ),
    }
}

#[test]
fn exported_pub_fn_reachable_from_main_still_works() {
    if !tools_available() {
        eprintln!("skipping: almide or wasmtime unavailable");
        return;
    }
    let src = r#"
pub fn callback(x: Int) -> Int = x + 1

effect fn main() -> Unit = {
  let _ = callback(0)
  println("main ran")
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let wasm = build_wasm(src, dir.path());
    match invoke_export(&wasm, "callback", 41) {
        Ok(v) => assert_eq!(v, "42", "reachable exported callback returned the wrong value"),
        Err(e) => panic!("reachable exported callback trapped: {}", e),
    }
}
