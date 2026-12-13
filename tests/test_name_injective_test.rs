use std::process::Command;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn almide_test(name: &str, source: &str, extra: &[&str]) -> (i32, String) {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join(name);
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide_bin())
        .arg("test")
        .arg(&file)
        .args(extra)
        .current_dir(dir.path())
        .output()
        .expect("spawn almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap_or(-1), text)
}

const COLLIDING: &str = "// wasm:skip\n\
test \"a b\" {\n  assert_eq(1, 1)\n}\n\n\
test \"a_b\" {\n  assert_eq(2, 2)\n}\n\n\
test \"a-b\" {\n  assert_eq(3, 3)\n}\n";

#[test]
fn labels_that_fold_alike_build_and_run_natively() {
    let (code, out) = almide_test("collide_test.almd", COLLIDING, &[]);
    assert_eq!(code, 0, "three distinct tests must build on the native harness:\n{out}");
    assert!(!out.contains("E0428"), "no fn may be defined twice:\n{out}");
    assert!(out.contains("3 tests"), "all three tests ran:\n{out}");
}

#[test]
fn a_failing_look_alike_is_reported_under_its_own_label() {
    let src = "test \"a b\" {\n  assert_eq(1, 1)\n}\n\n\
test \"a_b\" {\n  assert_eq(2, 2)\n}\n\n\
test \"a-b\" {\n  assert_eq(3, 4)\n}\n";
    let (code, out) = almide_test("collide_fail_test.almd", src, &[]);
    assert_ne!(code, 0, "the failing test fails the run:\n{out}");
    assert!(!out.contains("could not build"), "the native re-run must build:\n{out}");
    assert!(!out.contains("E0428"), "no fn may be defined twice:\n{out}");
    assert!(out.contains("test: a-b"), "the failure names `a-b`:\n{out}");
}

#[test]
fn native_failures_in_where_cases_name_the_case() {
    let src = "// wasm:skip\n\
test \"sum\" where [\n  \"one\" [n = 1],\n  \"two\" [n = 2],\n] {\n  assert_eq(n, 1)\n}\n";
    let (code, out) = almide_test("cases_test.almd", src, &[]);
    assert!(!out.contains("error["), "the fixture compiles:\n{out}");
    assert_ne!(code, 0, "case `two` fails:\n{out}");
    assert!(out.contains("test: sum / two"), "the failing case is named:\n{out}");
}

#[test]
fn run_filter_selects_by_label() {
    let (code, out) = almide_test("collide_filter_test.almd", COLLIDING, &["--run", "a_b"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("1 test in 1 file (2 filtered out)"), "only `a_b` itself is selected:\n{out}");
    let (code, out) = almide_test("collide_filter_space_test.almd", COLLIDING, &["--run", "a b"]);
    assert_eq!(code, 0, "{out}");
    assert!(out.contains("1 test in 1 file (2 filtered out)"), "`a b` (with the space) selects its own test:\n{out}");
}
