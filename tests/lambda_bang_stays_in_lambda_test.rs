//! #5210: a `!` in a lambda leaves the LAMBDA. Two native renders sent it to
//! the caller instead: the verified render when it lowered a direct call of a
//! let-bound lambda as the lambda's body (`main` ended with `Error: ..`), and
//! the standard codegen in a test, where every `!` was spelled `.unwrap()`,
//! the form of the test body's own `!`. The second is what `almide test`
//! builds when the verified render walls the file (almide/zstd did), so its
//! Rust (`almide emit`) is built here directly with `rustc --test`.
use std::path::Path;
use std::process::{Command, Output};

const MAIN: &str = r#"fn half(n: Int) -> Int! = if n % 2 == 0 then ok(n / 2) else err("odd ${n}")

fn sized(n: Int) -> Result[Bytes, String] = if n > 9 then err("big ${n}") else ok(bytes.zeros(n))

fn bytes_of(r: Result[Bytes, String]) -> String = match r {
  ok(b) => "ok ${bytes.len(b)}",
  err(e) => "err ${e}",
}

fn int_of(r: Result[Int, String]) -> String = match r {
  ok(n) => "ok ${n}",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  let guarded: effect (Int) -> Bytes = (want) => {
    guard want < 0 else err("enough")!
    bytes.zeros(1)
  }
  println("${bytes_of(guarded(1))}, ${bytes_of(guarded(-1))}")
  let arm: effect (Int) -> Bytes = (n) => if n < 0 then bytes.zeros(2) else sized(n)!
  println("${bytes_of(arm(12))}, ${bytes_of(arm(4))}, ${bytes_of(arm(-1))}")
  let scalar: effect (Int) -> Int = (n) => if n < 0 then 1 else half(n)!
  println("${int_of(scalar(3))}, ${int_of(scalar(4))}")
  let result: (Int) -> Result[Int, String] = (n) => {
    let x = half(n)!
    ok(x + 1)
  }
  println("${int_of(result(3))}, ${int_of(result(4))}")
  println("end")
}
"#;

const EXPECTED: &str = "err enough, ok 1\nerr big 12, ok 4, ok 2\nerr odd 3, ok 2\nerr odd 3, ok 3\nend\n";

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The output of the standard codegen's Rust for `source`, built with `flags`.
fn standard(source: &Path, flags: &[&str]) -> Output {
    let emitted = Command::new(almide_bin()).arg("emit").arg(source).output().unwrap();
    assert!(emitted.status.success(), "{}", text(&emitted));
    let dir = tempfile::tempdir().unwrap();
    let (rs, exe) = (dir.path().join("main.rs"), dir.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

#[test]
fn a_called_lambdas_err_is_its_result_in_main_on_every_route() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.almd");
    std::fs::write(&source, MAIN).unwrap();
    for target in ["rust", "wasm"] {
        let out = Command::new(almide_bin()).arg("run").arg(&source).args(["--target", target]).output().unwrap();
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{target}");
    }
    let out = standard(&source, &[]);
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED);
}

#[test]
fn a_lambdas_err_does_not_end_the_test_on_the_standard_codegen() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/lang/lambda_bang_stays_in_lambda_test.almd");
    let out = standard(&fixture, &["--test"]);
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("6 passed; 0 failed"), "{}", text(&out));
}

/// L9: a test's lambda with no failure channel keeps the unwrap, nested in one
/// that has a channel too.
#[test]
fn a_channel_less_lambda_in_a_test_still_unwraps() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("l9_test.almd");
    std::fs::write(&source, r#"fn half(n: Int) -> Int! = if n % 2 == 0 then ok(n / 2) else err("odd ${n}")

test "plain" {
  assert_eq(list.map([2, 4], (n) => half(n)!), [1, 2])
}

test "nested" {
  let f: (Int) -> Result[List[Int], String] = (n) => {
    let first = half(n)!
    ok(list.map([first, 6], (m) => half(m)!))
  }
  assert_eq(f(8), ok([2, 3]))
  assert_eq(f(3), err("odd 3"))
}
"#).unwrap();
    for target in ["rust", "wasm"] {
        let out = Command::new(almide_bin()).arg("test").arg(&source).args(["--target", target]).output().unwrap();
        assert!(out.status.success(), "{target}: {}", text(&out));
    }
    let out = standard(&source, &["--test"]);
    assert!(out.status.success(), "{}", text(&out));
}
