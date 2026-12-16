use std::path::Path;
use std::process::{Command, Output};

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn almide(args: &[&str], file: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide")).args(args).arg(file).output().expect("run almide")
}

fn emitted(dir: &Path, source: &str) -> String {
    let file = dir.join("main.almd");
    std::fs::write(&file, source).expect("write");
    let out = almide(&["emit"], &file);
    assert!(out.status.success(), "{}", text(&out));
    String::from_utf8(out.stdout).expect("utf-8")
}

fn built(dir: &Path, rust: &str, tests: bool) -> Command {
    let (rs, exe) = (dir.join("main.rs"), dir.join("main"));
    std::fs::write(&rs, rust).expect("write");
    let mut rustc = Command::new("rustc");
    rustc.arg("--edition=2021").arg(&rs).arg("-o").arg(&exe);
    if tests {
        rustc.arg("--test");
    }
    let out = rustc.output().expect("run rustc");
    assert!(out.status.success(), "{}", text(&out));
    let mut program = Command::new(exe);
    program.current_dir(dir);
    program
}

#[test]
fn an_unwrapped_bytes_call_is_lent_to_a_runtime_call() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rust = emitted(
        dir.path(),
        r#"import fs
import json

effect fn read_blob(path: String) -> Bytes = fs.read_bytes(path)!

effect fn main() -> Unit = {
  fs.write_text("blob.json", "{\"a\": 1}")!
  let v = json.parse(bytes.to_string_lossy(read_blob("blob.json")!)) |> result.map_err((e) => "bad: ${e}")!
  println(json.stringify(v))
  println(int.to_string(bytes.len(read_blob("blob.json")!)))
  println(int.to_string(bytes.len(fs.read_bytes("blob.json")!)))
  println(bytes.to_string_lossy(read_blob("absent") ?? bytes.from_list([104, 105])))
}
"#,
    );
    let out = built(dir.path(), &rust, false).output().expect("run");
    assert!(out.status.success(), "{}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "{\"a\":1}\n8\n8\nhi\n");
}

const ABORT_SITES: &str = r#"import testing

effect fn checked(n: Int) -> Result[Int, String] = if n > 1 then err("too big: ${n}") else ok(n)

test "a callback's failure ends the child" {
  testing.assert_aborts("invalid digit", () => {
    let r = ["x"] |> list.map((x) => int.parse(x)!)
    assert_eq(r, [0])
  })
}

test "a callback that meets no failure lets the site go on" {
  testing.assert_aborts("reached the end: 3", () => {
    let r = ["1", "2"] |> list.map((x) => int.parse(x)!)
    panic("reached the end: ${list.sum(r)}")
  })
}

test "an option and a nested callback" {
  testing.assert_aborts("too big: 2", () => {
    let r = [[1], [2]] |> list.map((xs) => xs |> list.map((x) => checked(x)!))
    assert_eq(r, [])
  })
}
"#;

#[test]
fn a_fallible_callback_in_an_abort_site_ends_the_child() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rust = emitted(dir.path(), ABORT_SITES);
    let out = built(dir.path(), &rust, true).output().expect("run");
    assert!(out.status.success(), "{}", text(&out));
    assert!(text(&out).contains("3 passed"), "{}", text(&out));
    let wasm = almide(&["test", "--target", "wasm"], &dir.path().join("main.almd"));
    assert!(wasm.status.success(), "{}", text(&wasm));
}

#[test]
fn a_closure_that_never_returns_is_spelled_with_its_return_type() {
    let dir = tempfile::tempdir().expect("tempdir");
    let rust = emitted(
        dir.path(),
        r#"fn pick(stop: Bool) -> () -> Int = {
  let stopper: () -> Int = () => panic("stopped")
  let one: () -> Int = () => 1
  if stop then stopper else one
}

type Hooks = { on_fail: (String) -> Int, go: () -> String }

effect fn main() -> Unit = {
  let quiet: () -> Unit = () => panic("never called")
  println(int.to_string(pick(false)()))
  if list.len([0]) > 1 then quiet() else ()
  let hooks = Hooks { on_fail: (s) => panic(s), go: () => { println("x"); panic("y") } }
  let steps = [(n: Int) => n + 1, (n: Int) => panic("no ${n}")]
  println(int.to_string(list.len(steps)))
  if list.len([0]) > 1 then println("${hooks.go()} ${hooks.on_fail("a")}") else ()
  println(int.to_string(pick(true)()))
}
"#,
    );
    assert!(
        rust.contains("Rc::new(move || -> i64 { almide_panic!"),
        "rustc 1.100 infers `!` for a closure whose body panics, so its return type has to be written"
    );
    let out = built(dir.path(), &rust, false).output().expect("run");
    assert!(!out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1\n2\n");
    assert!(text(&out).contains("stopped"), "{}", text(&out));
}
