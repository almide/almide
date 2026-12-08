//! #5108: `value.__value_to_bytes` calls its sibling `__stringify` (an
//! `@intrinsic`) by its bare name. When the effect flow does not hold that
//! fn, the bare call went unclassified and was charged every capability, so
//! `almide test` refused a `[permissions]` table that `check` and `grant`
//! accept (and walled the file off the wasm lane). The sibling is judged by
//! its stdlib declaration, as `value.__stringify` is.
use std::path::Path;
use std::process::{Command, Output};

const MANIFEST: &str = "[package]\nname = \"r2\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"Net.fetch\", \"IO.stdout\"]\nnet = [\"*\"]\n";

const MAIN: &str = r#"import http
import json

effect fn main() -> Unit = {
  let req = http.set_body_bytes(http.new_request("PUT", "http://127.0.0.1:1/", "", []), bytes.from_list([1]))
  match http.send(req) {
    ok(r) => println(json.stringify(json.parse("[1]") ?? value.array([]))),
    err(e) => println(e),
  }
}

test "one" {
  assert_eq(1, 1)
}
"#;

fn almide(dir: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).args(args).current_dir(dir).output().expect("almide runs")
}

#[test]
fn a_bare_stdlib_sibling_call_is_judged_by_its_declaration_on_the_test_lane() {
    let td = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(td.path().join("src")).unwrap();
    std::fs::write(td.path().join("almide.toml"), MANIFEST).unwrap();
    std::fs::write(td.path().join("src/main.almd"), MAIN).unwrap();

    let check = almide(td.path(), &["check", "src/main.almd"]);
    assert!(check.status.success(), "check: {}", String::from_utf8_lossy(&check.stderr));

    let test = almide(td.path(), &["test"]);
    let (out, err) = (String::from_utf8_lossy(&test.stdout), String::from_utf8_lossy(&test.stderr));
    assert!(test.status.success(), "test: {out}\n{err}");
    assert!(!err.contains("capability violation") && !err.contains("unclassified call"), "test refused the table check accepts:\n{err}");
    assert!(out.contains("1 via WASM") || err.contains("1 via WASM"), "the file should run on the wasm lane:\n{out}\n{err}");
}
