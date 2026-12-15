use std::path::Path;
use std::process::Command;

fn bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn run(args: &[&str], file: &Path) -> (bool, String) {
    let out = Command::new(bin())
        .args(args)
        .arg(file)
        .output()
        .expect("run almide check");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.success(), text)
}

fn both_modes(program: &str) -> (bool, bool, String) {
    let directory = tempfile::tempdir().expect("tempdir");
    let source = directory.path().join("subject.almd");
    std::fs::write(&source, program).expect("write subject");
    let (plain, _) = run(&["check"], &source);
    let (json, text) = run(&["check", "--json"], &source);
    (plain, json, text)
}

const CLEAN: &str = "fn main() -> Unit = println(string.to_upper(\"a\"))\n";
const TYPE_ERROR: &str = "fn main() -> Unit = println(string.to_upper(\"a\", \"b\"))\n";
const PARSE_ERROR: &str = "fn main( -> Unit = println(\"a\")\n";
const WARNING_ONLY: &str = "fn main() -> Unit = {\n  let unread = 1\n  println(\"a\")\n}\n";

#[test]
fn the_two_modes_agree_on_every_verdict() {
    for (label, program, expected) in [
        ("a clean program", CLEAN, true),
        ("a type error", TYPE_ERROR, false),
        ("a parse error", PARSE_ERROR, false),
        ("a warning with no error", WARNING_ONLY, true),
    ] {
        let (plain, json, text) = both_modes(program);
        assert_eq!(
            plain, json,
            "the modes disagree on {label}: plain accepted={plain}, --json accepted={json}\n{text}"
        );
        assert_eq!(
            json, expected,
            "{label} should be accepted={expected} and --json said {json}\n{text}"
        );
    }
}

#[test]
fn a_red_json_check_is_exactly_one_that_emitted_an_error_row() {
    for (label, program) in [
        ("a clean program", CLEAN),
        ("a type error", TYPE_ERROR),
        ("a parse error", PARSE_ERROR),
        ("a warning with no error", WARNING_ONLY),
    ] {
        let (_, accepted, text) = both_modes(program);
        let env: serde_json::Value = serde_json::from_str(text.trim())
            .unwrap_or_else(|e| panic!("--json output is not one JSON envelope ({e}): {text}"));
        assert_eq!(env["ok"], serde_json::Value::Bool(accepted), "{label}: `ok` follows the exit code\n{text}");
        let rows = env["diagnostics"].as_array().cloned().unwrap_or_default();
        let has_error_row = rows.iter().any(|r| r["level"] == "error");
        assert_eq!(
            !accepted, has_error_row,
            "{label}: exit-is-red={} but an error row was {}present\n{text}",
            !accepted,
            if has_error_row { "" } else { "not " }
        );
    }
}

#[test]
fn a_type_error_under_json_does_not_report_success() {
    let (plain, json, text) = both_modes(TYPE_ERROR);
    assert!(!plain, "the plain path must reject this program:\n{text}");
    assert!(
        !json,
        "#2350: --json reported success for a program it had just rejected\n{text}"
    );
    assert!(
        text.contains("E004"),
        "the payload should still carry the diagnostic:\n{text}"
    );
}

#[test]
fn a_clean_json_check_writes_nothing() {
    let (_, accepted, text) = both_modes(CLEAN);
    assert!(accepted, "the clean program must be accepted:\n{text}");
    assert_eq!(text.trim().lines().count(), 1, "a clean --json check emits exactly the envelope line:\n{text}");
    let env: serde_json::Value = serde_json::from_str(text.trim()).expect("the envelope is JSON");
    assert_eq!(env["ok"], true, "{text}");
    assert_eq!(env["diagnostics"], serde_json::json!([]), "a clean --json check emits no rows:\n{text}");
}
