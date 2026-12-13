use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

const INTERP_PLUS_SINGLETON_TUPLE: &str = r#"
effect fn main() -> Unit = {
  println("${true}")
  let t = (5,)
  println(int.to_string(t.0))
}
"#;

const SINGLETON_TUPLE_CONTROL: &str = r#"
effect fn main() -> Unit = {
  let t = (5,)
  println(int.to_string(t.0))
}
"#;

fn run_native(name: &str, src_text: &str) -> (bool, String, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join(name);
    std::fs::write(&src, src_text).expect("write fixture");
    let out = Command::new(almide())
        .args(["run", src.to_str().unwrap()])
        .output()
        .expect("run almide");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn interpolation_plus_singleton_tuple_runs_native() {
    let (ok, stdout, stderr) = run_native("interp_1tuple.almd", INTERP_PLUS_SINGLETON_TUPLE);
    assert!(ok, "native run failed (1-tuple scalarized to bare i64 again? E0610):\n{stderr}");
    assert_eq!(stdout, "true\n5\n", "wrong output (wasm leg prints exactly this)");
}

#[test]
fn singleton_tuple_control_still_runs_native() {
    let (ok, stdout, stderr) = run_native("control_1tuple.almd", SINGLETON_TUPLE_CONTROL);
    assert!(ok, "native control run failed:\n{stderr}");
    assert_eq!(stdout, "5\n");
}

#[test]
fn v0_emission_keeps_singleton_tuple_repr() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("emit_1tuple.almd");
    std::fs::write(&src, INTERP_PLUS_SINGLETON_TUPLE).expect("write fixture");
    let out = Command::new(almide())
        .args([src.to_str().unwrap(), "--target", "rust"])
        .output()
        .expect("emit rust");
    assert!(out.status.success(), "emit failed:\n{}", String::from_utf8_lossy(&out.stderr));
    let code = String::from_utf8_lossy(&out.stdout);
    assert!(
        code.contains("(5i64,)"),
        "1-tuple literal lost its trailing comma (scalarizes to i64 in Rust)"
    );
    assert!(
        code.contains("(i64,)"),
        "1-tuple type annotation lost its trailing comma (scalarizes to i64 in Rust)"
    );
    assert!(
        !code.contains("let t: (i64) ="),
        "the exact #1267 broken shape is back: `let t: (i64) = ...`"
    );
}
