use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn run_native(dir: &std::path::Path, source: &str) -> (String, bool) {
    let file = dir.join("sep_run.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("run")
        .arg(&file)
        .output()
        .expect("run almide");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (text, out.status.success())
}

fn check(dir: &std::path::Path, source: &str) -> (String, bool) {
    let file = dir.join("sep.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (text, out.status.success())
}

const HELPERS: &str =
    "effect fn ea() -> Result[Int, String] = ok(1)\n\neffect fn eb() -> Result[Int, String] = ok(2)\n\n";

#[test]
fn semicolon_between_fan_block_arms_is_the_targeted_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (out, ok) = check(
        dir.path(),
        &format!("{HELPERS}effect fn main() -> Unit = {{\n  let (x, y) = fan {{ ea(); eb() }}\n  println(int.to_string(x + y))\n}}\n"),
    );
    assert!(!ok, "`;` between fan arms must fail, got:\n{out}");
    assert!(
        out.contains("separated by `,` or a newline, not `;`"),
        "must name the separator rule, got:\n{out}"
    );
    assert!(
        out.contains("parallel siblings"),
        "must explain WHY (siblings vs sequencing), got:\n{out}"
    );
}

#[test]
fn semicolon_between_head_arms_is_the_same_error() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (out, ok) = check(
        dir.path(),
        &format!("{HELPERS}effect fn main() -> Unit = {{\n  let (ra, rb) = fan.settle {{ ea(); eb() }}\n  println(int.to_string((ra ?? -1) + (rb ?? -1)))\n}}\n"),
    );
    assert!(!ok, "`;` between fan.settle arms must fail, got:\n{out}");
    assert!(out.contains("fan.settle arms are separated by"), "got:\n{out}");
}

#[test]
fn comma_separated_arms_parse_and_run() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (out, ok) = run_native(
        dir.path(),
        &format!(
            "{HELPERS}effect fn main() -> Unit = {{\n  let (x, y) = fan {{ ea(), eb() }}\n  let n = ea() ?? eb() ?? -1\n  let (ra, rb) = fan.settle {{\n    ea(),\n    eb(),\n  }}\n  println(int.to_string(x + y + n + (ra ?? -1) + (rb ?? -1)))\n}}\n"
        ),
    );
    assert!(ok, "comma forms must parse and run, got:\n{out}");
    assert!(out.contains('7'), "3 + 1 + 3 = 7, got:\n{out}");
}

#[test]
fn block_arm_internal_semicolons_stay_legal() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (out, ok) = run_native(
        dir.path(),
        &format!(
            "{HELPERS}effect fn main() -> Unit = {{\n  let (ra, rb) = fan.settle {{ {{ let t = ea()!; ok(t + 10) }}, eb() }}\n  println(int.to_string((ra ?? -1) + (rb ?? -1) - 2))\n}}\n"
        ),
    );
    assert!(ok, "block-arm internal `;` must stay legal, got:\n{out}");
    assert!(out.contains("11"), "got:\n{out}");
}

#[test]
fn the_hint_shows_where_semicolons_stay_legal() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (out, _) = check(
        dir.path(),
        &format!("{HELPERS}effect fn main() -> Unit = {{\n  let (ra, rb) = fan.settle {{ ea(); eb() }}\n  println(int.to_string((ra ?? -1) + (rb ?? -1)))\n}}\n"),
    );
    assert!(
        out.contains("{ let x = f(); g(x) }"),
        "the hint must show the block-arm form, got:\n{out}"
    );
}
