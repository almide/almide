use std::fs;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

const REPRO_1431: &str = r#"effect fn e0(x: Int) -> Int = {
  match err("charlie") {
    ok(_v) => println("no"),
    err(_e) => println("yes"),
  }
  7
}

effect fn main() -> Unit = {
  match e0(0) {
    ok(_v) => println("done"),
    err(_e) => println("bad"),
  }
}
"#;

#[test]
fn invalid_emitted_wasm_is_a_named_wall_never_bytes_on_disk() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("repro1431.almd");
    let out = dir.path().join("repro1431.wasm");
    fs::write(&src, REPRO_1431).expect("write repro");

    let result = Command::new(almide())
        .args([
            "build",
            src.to_str().unwrap(),
            "--target",
            "wasm",
            "-o",
            out.to_str().unwrap(),
        ])
        .output()
        .expect("run almide build --target wasm");

    if result.status.success() {
        let bytes = fs::read(&out).expect("built wasm must exist on success");
        wasmparser::validate(&bytes)
            .expect("build succeeded but wrote invalid wasm — emit-time validation is not running");
    } else {
        let stderr = String::from_utf8_lossy(&result.stderr);
        assert!(
            stderr.contains("emitted wasm failed validation — this is an Almide bug"),
            "build failed, but not through the named validation wall; stderr:\n{stderr}"
        );
        assert!(
            stderr.contains("offset") && stderr.contains("function"),
            "the validation wall must locate the failure (offset + function); stderr:\n{stderr}"
        );
        assert!(
            !out.exists(),
            "the wall fired but invalid bytes still reached disk"
        );
    }
}
