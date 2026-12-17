use std::process::Command;

const PROBE: &str = r#"fn main() -> Unit = {
  println("before")
  var b = bytes.buf(2143289344)
  bytes.append_float(b, 1.5, F64Le)
  bytes.append_float(b, 1.5, F32Le)
  println("unreachable ${bytes.len(b)}")
}
"#;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
    let release = root.join("target/release/almide");
    if release.exists() {
        return release.to_str().unwrap().to_string();
    }
    env!("CARGO_BIN_EXE_almide").to_string()
}

#[test]
fn bump_head_wrap_is_the_defined_oom_abort() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("wrap.almd");
    std::fs::write(&src, PROBE).expect("write probe");
    let run = Command::new(almide_bin())
        .args(["run", "--target", "wasm"])
        .arg(&src)
        .output()
        .expect("spawn almide run --target wasm");
    let out = String::from_utf8_lossy(&run.stdout);
    let err = String::from_utf8_lossy(&run.stderr);
    assert_eq!(run.status.code(), Some(1), "exit 1 expected; stdout={out} stderr={err}");
    assert_eq!(out, "before\n", "output before the exhaustion survives");
    assert!(
        err.contains("Error: out of memory"),
        "the defined C-197 line expected, got: {err}"
    );
    assert!(
        !err.contains("out of bounds") && !err.contains("wasm trap"),
        "a raw trap is not a permitted form: {err}"
    );
}
