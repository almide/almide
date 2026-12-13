use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn check(dir: &std::path::Path, name: &str, source: &str) -> String {
    let file = dir.join(name);
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

fn count(haystack: &str, needle: &str) -> usize {
    haystack.matches(needle).count()
}

#[test]
fn an_undefined_call_under_a_bang_reports_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "cascade.almd",
        "import random\n\
         effect fn main() -> Unit = {\n\
        \x20 let xs = [1, 2, 3, 4, 5]\n\
        \x20 println(\"${random.sample(xs, 3)!}\")\n\
         }\n",
    );
    assert_eq!(count(&out, "error[E002]"), 1, "the real defect must still be reported:\n{out}");
    assert_eq!(
        count(&out, "error[E025]"),
        0,
        "E025 fired on the Unknown that E002's own recovery created:\n{out}"
    );
    assert!(out.contains("1 error(s) found"), "{out}");
}

#[test]
fn an_undefined_call_without_a_bang_also_reports_once() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "plain.almd",
        "fn main() -> Unit = {\n\
        \x20 let v = list.nope([1, 2, 3])\n\
        \x20 println(\"${v}\")\n\
         }\n",
    );
    assert_eq!(count(&out, "error[E002]"), 1, "{out}");
    assert_eq!(count(&out, "error[E025]"), 0, "{out}");
}

#[test]
fn a_genuine_unconstrained_slot_still_reports_e025() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "genuine.almd",
        "fn main() -> Unit = {\n\
        \x20 let xs = []\n\
        \x20 println(\"${list.len(xs)}\")\n\
         }\n",
    );
    assert_eq!(count(&out, "error[E002]"), 0, "no recovery is involved here:\n{out}");
    assert_eq!(count(&out, "error[E025]"), 1, "E025 must survive for the real case:\n{out}");
    assert!(
        out.contains("Rust E0282"),
        "the hint's deliberate citation must survive:\n{out}"
    );
}

#[test]
fn a_slot_left_open_by_a_rejected_fan_map_callback_reports_no_e025() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "fan_map.almd",
        "pub fn par(xs: List[Int]) -> List[Int] = fan.map(xs, (x) => x * 2)\n\n\
         effect fn main() -> Unit = println(\"x\")\n",
    );
    assert_eq!(
        count(&out, "fan.map callback must return Result"),
        1,
        "the callback's own error must still be reported:\n{out}"
    );
    assert_eq!(
        count(&out, "error[E025]"),
        0,
        "E025 fired on the slot the rejected callback left open:\n{out}"
    );
}

#[test]
fn a_genuine_slot_beside_an_unrelated_error_still_reports_e025() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "both.almd",
        "pub fn par(xs: List[Int]) -> List[Int] = fan.map(xs, (x) => x * 2)\n\n\
         fn main() -> Unit = {\n\
        \x20 let xs = []\n\
        \x20 println(\"${list.len(xs)}\")\n\
         }\n",
    );
    assert_eq!(count(&out, "fan.map callback must return Result"), 1, "{out}");
    assert_eq!(count(&out, "error[E025]"), 1, "the independent slot must still be refused:\n{out}");
}
