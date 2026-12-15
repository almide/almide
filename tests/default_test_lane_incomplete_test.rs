use std::process::Command;

const PROGRAM: &str = r#"fn try_first(xs: List[Int]) -> Int? = list.first(xs)?

test "the first of a list" {
  assert_eq(try_first([20, 30]), some(20))
  assert_eq(try_first([]), none)
}
"#;

const NOTE: &str = "its wasm certificate is INCOMPLETE, so the wasm module was not run; the file runs on the native lane";

fn almide(dir: &std::path::Path, args: &[&str]) -> (bool, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(args).current_dir(dir).output().expect("almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn an_incomplete_wasm_certificate_sends_the_default_lane_to_native_and_explicit_wasm_still_refuses() {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("first_test.almd"), PROGRAM).expect("the program is written");

    let (ok, out) = almide(dir.path(), &["test", "first_test.almd"]);
    assert!(ok, "the default lane stopped on the INCOMPLETE file:\n{out}");
    assert!(out.contains(NOTE), "the default lane must say why the file ran on native:\n{out}");
    assert!(out.contains("UNCERTIFIED"), "the note names the uncertified function(s):\n{out}");
    assert!(out.contains("1 via native fallback"), "the file must run on the native lane:\n{out}");
    assert!(!out.contains("error[certificate-incomplete]"), "{out}");

    let (ok, out) = almide(dir.path(), &["test", "--target", "wasm", "first_test.almd"]);
    assert!(!ok, "an explicit --target wasm must still refuse the INCOMPLETE module:\n{out}");
    assert!(out.contains("error[certificate-incomplete]") && out.contains("the module was not run"), "{out}");
    assert!(!out.contains(NOTE), "{out}");

    let (ok, out) = almide(dir.path(), &["test", "--target", "wasm", "--allow-incomplete-verification", "first_test.almd"]);
    assert!(ok, "the flag lets the module run on wasm:\n{out}");
    assert!(out.contains("warning[verification-incomplete]"), "{out}");
}
