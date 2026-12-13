use std::path::{Path, PathBuf};
use std::process::Command;

fn almide_bin() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn available() -> bool {
    let ok = Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success());
    if !ok && std::env::var_os("ALMIDE_EXPECT_TOOLS").is_some() {
        panic!("ALMIDE_EXPECT_TOOLS is set but wasmtime is not on PATH");
    }
    ok
}

const HOSTILE: &str = "A\\u{1b}[31mB\\u{202e}C\\nD";
const SHOWN: &str = "A\\u{1b}[31mB\\u{202e}C\\nD";
const HOSTILE_LINE: &str = "A\\u{1b}[31mB\\u{202e}C";
const OTHER: &str = "x\\u{85}y\\u{2066}";

fn raw_class(c: char) -> bool {
    c != '\n' && almide_base::err_text::almide_rt_errtext_is_escaped(c)
}

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("almide-4262-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    d
}

fn run(args: &[&str], cwd: &Path) -> (i32, String) {
    let out = Command::new(almide_bin())
        .current_dir(cwd)
        .env("NO_COLOR", "1")
        .args(args)
        .output()
        .expect("spawn almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap_or(-1), text)
}

fn check_route(route: &str, rc: i32, out: &str, want: &[&str]) {
    check_route_n(route, rc, out, want, false)
}

fn block(out: &str) -> &str {
    out.find("Error: assertion failed").map_or("", |i| &out[i..])
}

fn check_route_n(route: &str, rc: i32, out: &str, want: &[&str], ends_on_found: bool) {
    assert_ne!(rc, 0, "{route}: a failing assert passed:\n{out}");
    for w in want {
        assert!(out.contains(w), "{route}: the operand is not shown as `{w}`:\n{out}");
    }
    let raw: Vec<String> = out.chars().filter(|c| raw_class(*c)).map(|c| format!("U+{:04X}", c as u32)).collect();
    assert!(raw.is_empty(), "{route}: raw control/bidi characters reached the output: {raw:?}\n{}", out.escape_debug());
    if ends_on_found {
        assert!(block(out).trim_end().ends_with(&format!("  found: {SHOWN}")), "{route}: the block does not end on the found line:\n{out}");
    }
}

#[test]
fn a_program_abort_shows_its_operands_escaped_on_both_legs() {
    if !available() {
        return;
    }
    let d = dir("prog");
    std::fs::write(
        d.join("prog.almd"),
        format!("fn main() -> Unit = {{\n  let h = \"{HOSTILE}\"\n  assert_eq(h, \"{OTHER}\")\n}}\n"),
    )
    .unwrap();
    let want = format!("Error: assertion failed\n  at: line 3\n  expected: {OTHER}\n  found: {SHOWN}");
    let (rc, native) = run(&["run", "prog.almd"], &d);
    check_route_n("run native", rc, &native, &[&want], true);
    let (rc, wasm) = run(&["run", "prog.almd", "--target", "wasm"], &d);
    check_route_n("run wasm", rc, &wasm, &[&want], true);
    assert_eq!(block(&native), block(&wasm), "the two legs print different failure blocks");
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_test_lane_failure_shows_the_same_operands_on_every_lane() {
    if !available() {
        return;
    }
    let d = dir("test");
    std::fs::write(
        d.join("eq_test.almd"),
        format!("test \"eq\" {{\n  let h = \"{HOSTILE}\"\n  assert_eq(h, \"{OTHER}\")\n}}\n"),
    )
    .unwrap();
    std::fs::write(d.join("ne_test.almd"), format!("test \"ne\" {{\n  let h = \"{HOSTILE_LINE}\"\n  assert_ne(h, h)\n}}\n")).unwrap();
    for lane in [&[][..], &["--target", "rust"][..], &["--target", "wasm"][..]] {
        let route = format!("almide test {}", lane.join(" "));
        let mut args = vec!["test", "eq_test.almd"];
        args.extend_from_slice(lane);
        let (rc, out) = run(&args, &d);
        let found = if out.contains(&format!("found:    {SHOWN}")) { format!("found:    {SHOWN}") } else { format!("found: {SHOWN}") };
        check_route(&format!("{route} (assert_eq)"), rc, &out, &[&format!("expected: {OTHER}"), &found]);
        let mut args = vec!["test", "ne_test.almd"];
        args.extend_from_slice(lane);
        let (rc, out) = run(&args, &d);
        check_route(&format!("{route} (assert_ne)"), rc, &out, &[&format!("expected: != {HOSTILE_LINE}")]);
    }
    let _ = std::fs::remove_dir_all(&d);
}

#[test]
fn a_bytes_operand_shows_its_octets_on_every_route() {
    if !available() {
        return;
    }
    let d = dir("bytes");
    std::fs::write(
        d.join("prog.almd"),
        "fn main() -> Unit = {\n  let a = bytes.from_list([1, 2])\n  assert_eq(a, bytes.from_list([1, 3]))\n}\n",
    )
    .unwrap();
    let want = "Error: assertion failed\n  at: line 3\n  expected: [1, 3]\n  found: [1, 2]";
    let (rc, native) = run(&["run", "prog.almd"], &d);
    check_route("run native", rc, &native, &[want]);
    let (rc, wasm) = run(&["run", "prog.almd", "--target", "wasm"], &d);
    check_route("run wasm", rc, &wasm, &[want]);
    assert_eq!(block(&native), block(&wasm), "the two legs print different failure blocks");
    std::fs::write(
        d.join("eq_test.almd"),
        "test \"eq\" {\n  let a = bytes.from_list([1, 2])\n  assert_eq(a, bytes.from_list([1, 3]))\n}\n",
    )
    .unwrap();
    std::fs::write(d.join("ne_test.almd"), "test \"ne\" {\n  let a = bytes.from_list([7])\n  assert_ne(a, a)\n}\n").unwrap();
    for lane in [&[][..], &["--target", "rust"][..], &["--target", "wasm"][..]] {
        let route = format!("almide test {}", lane.join(" "));
        let mut args = vec!["test", "eq_test.almd"];
        args.extend_from_slice(lane);
        let (rc, out) = run(&args, &d);
        let want: &[&str] = if out.contains("item 1 differs") {
            &["- 3", "+ 2"]
        } else if out.contains("found:    [1, 2]") {
            &["expected: [1, 3]", "found:    [1, 2]"]
        } else {
            &["expected: [1, 3]", "found: [1, 2]"]
        };
        check_route(&format!("{route} (assert_eq)"), rc, &out, want);
        let mut args = vec!["test", "ne_test.almd"];
        args.extend_from_slice(lane);
        let (rc, out) = run(&args, &d);
        check_route(&format!("{route} (assert_ne)"), rc, &out, &["expected: != [7]"]);
    }
    let _ = std::fs::remove_dir_all(&d);
}
