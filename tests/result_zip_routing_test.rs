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

fn tool_available() -> bool {
    Command::new(almide_bin()).arg("--version").output().is_ok()
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok()
}

const MIXED_ZIP: &str = r#"fn main() -> Unit = {
  let y: Result[Float, String] = ok(1.0)
  let t: Result[String, String] = ok("abc")
  let r: (Float, String) = result.unwrap_or_else(result.zip(y, t), ((e) => (-42.5, "fallback")))
  println("r = ${r}")
}
"#;

const SCALAR_ZIP: &str = r#"fn main() -> Unit = {
  let y: Result[Int, String] = ok(7)
  let t: Result[Int, String] = ok(9)
  let r: (Int, Int) = result.unwrap_or_else(result.zip(y, t), ((e) => (-1, -2)))
  println("r = ${r}")
}
"#;

fn write_fixture(name: &str, src: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join("almide-zip-routing-test");
    std::fs::create_dir_all(&dir).unwrap();
    let p = dir.join(name);
    std::fs::write(&p, src).unwrap();
    p
}

#[test]
fn mixed_zip_runs_identically_on_both_targets() {
    if !tool_available() {
        eprintln!("skipping: almide binary unavailable");
        return;
    }
    let p = write_fixture("mixed_zip.almd", MIXED_ZIP);

    let native = Command::new(almide_bin()).arg("run").arg(&p).output().unwrap();
    let native_out = String::from_utf8_lossy(&native.stdout).to_string();
    assert!(
        native_out.contains("r = (1, \"abc\")"),
        "native must take the ok path:\n{native_out}"
    );

    if !wasmtime_available() {
        eprintln!("skipping wasm half: wasmtime unavailable");
        return;
    }
    let wasm = Command::new(almide_bin())
        .arg("run").arg(&p).arg("--target").arg("wasm")
        .output().unwrap();
    let wasm_out = String::from_utf8_lossy(&wasm.stdout).to_string();
    assert!(
        !wasm_out.contains("-42.5"),
        "wasm must not silently take the err path on ok inputs:\n{wasm_out}"
    );
    assert_eq!(
        native_out, wasm_out,
        "the graduated mixed zip must be byte-identical across targets"
    );
}

#[test]
fn scalar_zip_still_links_the_shim_on_wasm() {
    if !tool_available() || !wasmtime_available() {
        eprintln!("skipping: almide binary or wasmtime unavailable");
        return;
    }
    let p = write_fixture("scalar_zip.almd", SCALAR_ZIP);
    let wasm = Command::new(almide_bin())
        .arg("run").arg(&p).arg("--target").arg("wasm")
        .output().unwrap();
    let stdout = String::from_utf8_lossy(&wasm.stdout);
    assert!(
        stdout.contains("r = (7, 9)"),
        "scalar zip must keep executing on wasm:\n{stdout}\n{}",
        String::from_utf8_lossy(&wasm.stderr)
    );
}
