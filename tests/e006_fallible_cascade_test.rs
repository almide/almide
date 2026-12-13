use std::process::Command;

fn check(dir: &std::path::Path, source: &str) -> String {
    let file = dir.join("case.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

fn e006_hint(out: &str) -> String {
    out.split("error[E006]").nth(1)
        .and_then(|rest| rest.lines().find(|l| l.trim_start().starts_with("hint:")))
        .unwrap_or_default()
        .to_string()
}

const BANG_STEP: &str = "propagate the call's error with `!`";

#[test]
fn a_fallible_call_in_a_pure_fn_reports_one_error_naming_both_steps() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "import fs\n\
         fn body() -> String = fs.read_text(\"x\")\n\
         effect fn main() -> Unit = println(body())\n",
    );
    assert_eq!(count(&out, "error[E006]"), 1, "{out}");
    assert_eq!(count(&out, "error[E001]"), 0, "the cascade E001 is the E006's residue:\n{out}");
    let hint = e006_hint(&out);
    assert!(hint.contains("effect fn") && hint.contains("`fs.read_text(..)!`"), "{hint}");
}

#[test]
fn the_let_and_argv_reader_cascades_are_dropped_too() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "import fs\n\
         import args\n\
         fn body() -> String = {\n\
         \x20 let s: String = fs.read_text(\"x\")\n\
         \x20 s\n\
         }\n\
         fn verbose() -> Bool = args.has_flag(\"v\")\n\
         effect fn main() -> Unit = println(\"x\")\n",
    );
    assert_eq!(count(&out, "error[E006]"), 2, "{out}");
    assert_eq!(count(&out, "error[E001]"), 0, "{out}");
    assert!(out.contains("`args.has_flag(..)!`"), "the argv hint keeps naming `!`:\n{out}");
}

#[test]
fn an_unrelated_or_unfixed_mismatch_is_still_reported() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "import fs\n\
         fn body() -> String = {\n\
         \x20 let n: Int = \"oops\"\n\
         \x20 fs.read_text(\"x\")\n\
         }\n\
         fn size() -> Int = fs.read_text(\"x\")\n\
         effect fn main() -> Unit = println(\"x\")\n",
    );
    assert_eq!(count(&out, "error[E006]"), 2, "{out}");
    assert_eq!(count(&out, "type mismatch in let n: expected Int but got String"), 1, "{out}");
    assert_eq!(count(&out, "type mismatch in fn 'size': expected Int but got Result[String, String]"), 1, "{out}");
    assert_eq!(count(&out, "error[E001]"), 2, "{out}");
}

#[test]
fn a_consumed_result_keeps_the_plain_hint() {
    for body in [
        "fs.read_text(\"x\")!",
        "(fs.read_text(\"x\"))!",
        "fs.read_text(\"x\") ?? \"\"",
        "match fs.read_text(\"x\") { ok(s) => s, err(_) => \"\" }",
    ] {
        let dir = tempfile::tempdir().expect("tempdir");
        let out = check(
            dir.path(),
            &format!("import fs\nfn body() -> String = {body}\neffect fn main() -> Unit = println(\"x\")\n"),
        );
        let hint = e006_hint(&out);
        assert!(hint.contains("Mark the calling function as `effect fn`"), "{body}: {out}");
        assert!(!hint.contains(BANG_STEP), "{body}: the hint asks for a `!` the call does not need:\n{out}");
    }
}

#[test]
fn infallible_and_lambda_callees_keep_their_hints() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "import io\n\
         import fs\n\
         fn line() -> String = (io.read_line() ?? \"\")\n\
         fn all() -> List[String] = list.map([\"a\"], (p) => fs.read_text(p))\n\
         effect fn main() -> Unit = println(\"x\")\n",
    );
    assert_eq!(count(&out, "error[E006]"), 2, "{out}");
    assert_eq!(count(&out, BANG_STEP), 0, "{out}");
    assert!(out.contains("A lambda inherits its context's effect capability"), "{out}");
}

#[test]
fn a_top_level_let_keeps_the_plain_hint() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "effect fn tick() -> Int = 1\n\
         let seed = tick()\n\
         effect fn main() -> Unit = println(int.to_string(seed))\n",
    );
    assert_eq!(count(&out, "error[E006]"), 1, "{out}");
    assert_eq!(count(&out, BANG_STEP), 0, "{out}");
}
