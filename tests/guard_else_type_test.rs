//! The else of a `guard` / `guard let` is held to the type it returns through:
//! the fn's, or the enclosing lambda's (#5223).
//!
//! `guard let x = r else E` took any `E`, and inside a lambda both forms did,
//! so a wrong type passed `almide check`. The native build then failed on
//! invalid Rust, and wasm refused the program or ran it wrong.
use std::process::Command;

/// `almide check`'s verdict and output on `src`.
fn check(src: &str) -> (bool, String) {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("t.almd");
    std::fs::write(&file, src).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("check").arg(&file).output().expect("almide check");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn refused(src: &str, expected: &str, got: &str) {
    let (ok, text) = check(src);
    let want = format!("type mismatch in guard else: expected {expected} but got {got}");
    assert!(!ok && text.contains("E001") && text.contains(&want), "want `{want}` for:\n{src}\n{text}");
}

fn accepted(src: &str) {
    let (ok, text) = check(src);
    assert!(ok, "refused:\n{src}\n{text}");
}

const MAIN: &str = "\nfn main() -> Unit = println(\"x\")\n";

#[test]
fn a_guard_let_else_of_another_type_is_refused() {
    refused(&format!("fn f(x: Int?) -> Int = {{\n  guard let n = x else \"text\"\n  n\n}}{MAIN}"), "Int", "String");
    refused(&format!("fn f(x: Int?) -> Int = {{\n  guard let n = x else println(\"none\")\n  n\n}}{MAIN}"), "Int", "Unit");
    refused(&format!("fn f(r: Result[Int, String]) -> Int = {{\n  guard let n = r else err(e) => e\n  n\n}}{MAIN}"), "Int", "String");
}

#[test]
fn a_guard_let_in_a_bound_block_is_held_to_the_fn() {
    let f = |e: &str| format!("fn f(x: Int?) -> String = {{\n  let k = {{\n    guard let n = x else {e}\n    n + 1\n  }}\n  \"${{k}}\"\n}}{MAIN}");
    refused(&f("-1"), "String", "Int");
    accepted(&f("\"none\""));
}

#[test]
fn a_lambdas_guard_else_is_held_to_the_lambda() {
    let plain = |e: &str| format!("fn f(xs: List[Int]) -> List[Int] = list.map(xs, (x) => {{\n  guard x > 1 else {e}\n  x\n}}){MAIN}");
    refused(&plain("\"text\""), "Int", "String");
    accepted(&plain("0"));
    accepted(&plain("panic(\"no\")"));
    let unwrap = |e: &str| format!("fn f(xs: List[Int?]) -> List[Int] = list.map(xs, (o) => {{\n  guard let x = o else {e}\n  x\n}}){MAIN}");
    refused(&unwrap("\"text\""), "Int", "String");
    accepted(&unwrap("0"));
}

/// A lambda with a `!` of its own returns through `Result[T, E]`.
#[test]
fn a_fallible_lambdas_guard_else_is_held_to_its_ok_side() {
    let f = |e: &str| {
        format!("fn f(xs: List[String]) -> List[Int]!String = list.map(xs, (s) => {{\n  guard s != \"\" else {e}\n  int.parse(s)! + 1\n}}){MAIN}")
    };
    refused(&f("\"text\""), "Int", "String");
    accepted(&f("0"));
    accepted(&f("err(\"empty\")"));
}

/// What was accepted and ran right stays accepted.
#[test]
fn the_elses_that_leave_another_way_stay_accepted() {
    accepted(&format!("fn f(x: Int?) -> Int = {{\n  guard let n = x else panic(\"no\")\n  n\n}}{MAIN}"));
    accepted(&format!("effect fn f(x: Int?) -> Int = {{\n  guard let n = x else err(\"no\")\n  n\n}}{MAIN}"));
    accepted(&format!("effect fn h() -> Int = 4\neffect fn f(x: Int?) -> Int = {{\n  guard let n = x else h()\n  n\n}}{MAIN}"));
    accepted(&format!("fn f(xs: List[Int?]) -> Int = {{\n  var t = 0\n  for x in xs {{\n    guard let n = x else continue\n    t = t + n\n  }}\n  t\n}}{MAIN}"));
}
