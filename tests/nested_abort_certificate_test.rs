const PRELUDE: &str = r#"
fn mk(s: String) -> Result[String, String] = if s == "" then err("empty") else ok(s + "x")
fn boom(s: String) -> Result[String, String] = if s == "z" then panic("boom") else mk(s)
fn cmp(a: String, b: String) -> Int = string.len(a) - string.len(b)
effect fn main() -> Unit = {
  match app("q", "r") { ok(n) => println("ok ${n}"), err(e) => println("err ${e}") }
  match app("q", "") { ok(n) => println("ok ${n}"), err(e) => println("err ${e}") }
  match app("", "z") { ok(n) => println("ok ${n}"), err(e) => println("err ${e}") }
}
"#;

fn both(app: &str, want_out: &str, want_err: &str, want_code: i32) {
    let src = format!("{PRELUDE}{app}\n");
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("p.almd");
    std::fs::write(&file, &src).expect("source");
    for target in ["rust", "wasm"] {
        let out = std::process::Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["run", "--target", target])
            .arg(&file)
            .env("ALMIDE_CERTIFY_OWNERSHIP", "fail")
            .env("ALMIDE_VERBOSE", "1")
            .output()
            .expect("almide run");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!err.contains("walled") && !err.contains("certificate-rejected"), "{target}: {err}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), want_out, "{target}: {err}");
        assert!(err.contains(want_err), "{target}: {err}");
        assert_eq!(out.status.code(), Some(want_code), "{target}: {err}");
    }
}

#[test]
fn two_aborting_match_arguments_in_a_let() {
    both(
        r#"fn app(s: String, t: String) -> Result[Int, String] = {
  let n = cmp((match mk(s) { ok(v) => v, err(e) => panic("first " + e) }), (match mk(t) { ok(v) => v, err(e) => panic("second " + e) }))
  ok(n)
}"#,
        "ok 0\n",
        "PANIC: second empty",
        1,
    );
}

#[test]
fn an_aborting_match_in_the_ok_arm_of_another() {
    both(
        r#"fn app(s: String, t: String) -> Result[Int, String] = match mk(s) {
  err(e) => panic("outer " + e),
  ok(a) => match mk(t) { err(e) => panic(a + " inner " + e), ok(b) => ok(cmp(a + b, b)) },
}"#,
        "ok 2\n",
        "PANIC: qx inner empty",
        1,
    );
}

#[test]
fn an_abort_in_the_arm_that_aborts() {
    both(
        r#"fn app(s: String, t: String) -> Result[Int, String] = match mk(t) {
  ok(b) => ok(cmp(s, b)),
  err(e) => {
    let h = match mk(s) { ok(v) => v, err(x) => panic(x) }
    panic(h + " " + e)
  },
}"#,
        "ok -1\n",
        "PANIC: qx empty",
        1,
    );
}

#[test]
fn an_err_arm_in_a_call_argument_leaves_in_argument_order() {
    both(
        r#"fn app(s: String, t: String) -> Result[Int, String] = {
  let n = cmp((match mk(s) { ok(v) => v, err(e) => err("left " + e) }), (match boom(t) { ok(v) => v, err(e) => err("right " + e) }))
  ok(n)
}"#,
        "ok 0\nerr right empty\nerr left empty\n",
        "",
        0,
    );
    both(
        r#"fn app(s: String, t: String) -> Result[Int, String] = ok(
  cmp(string.to_upper(match mk(t) { ok(v) => v, err(e) => panic("left " + e) }), (match mk(s) { ok(v) => v, err(e) => err("right " + e) })),
)"#,
        "ok 0\n",
        "PANIC: left empty",
        1,
    );
    both(
        r#"fn app(s: String, t: String) -> Result[Int, String] = {
  let n = string.len(string.to_upper(s)) + cmp((match mk(t) { ok(v) => v, err(e) => err("under " + e) }), s)
  ok(n * 2)
}"#,
        "ok 4\nerr under empty\nok 4\n",
        "",
        0,
    );
}
