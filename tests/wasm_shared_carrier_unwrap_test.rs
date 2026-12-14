use std::path::PathBuf;
use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn scratch(tag: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-shared-carrier-{}-{tag}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn prints(tag: &str, source: &str, wasm_flags: &[&str], expected: &str) {
    let dir = scratch(tag);
    let src = dir.join("prog.almd");
    std::fs::write(&src, source).unwrap();
    for wasm in [false, true] {
        let mut cmd = Command::new(almide());
        cmd.arg("run").arg(&src);
        if wasm {
            cmd.args(["--target", "wasm"]).args(wasm_flags);
        }
        let out = cmd.output().expect("almide");
        let (stdout, stderr) = (String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(stdout, expected, "{tag} on wasm={wasm}:\n{stderr}");
        assert!(out.status.success(), "{tag} on wasm={wasm}:\n{stderr}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}

const SHARED: &str = r#"fn f(x: String) -> Option[Option[String]] = some(some(x + "!"))

fn g(x: Option[Option[String]]) -> Option[Option[String]] = x

fn m(y: Option[Option[String]]) -> Option[String] = g(y)!

fn r(x: String) -> Result[String, String] = ok(x + "?")

fn same(x: Result[String, String]) -> Result[String, String] = x

fn opt(y: Result[String, String]) -> String = same(y)? ?? "z"

fn res(y: Result[String, String]) -> Result[String, String] = ok(same(y)! + ".")

fn main() -> Unit = {
  let y = f("ab")
  let a = m(y)
  let b = m(y)
  println("${a ?? "none"} ${b ?? "none"}")
  let s = r("cd")
  println("${opt(s)} ${opt(s)} ${res(s) ?? "-"} ${res(s) ?? "-"}")
}
"#;

const ISSUE: &str = r#"fn f(x: String) -> Option[Option[String]] = some(some(x + "!"))
fn m(n: Int) -> Option[String] = (match n { _ => (f("ab"), 1).0 })!

effect fn main() -> Unit = println(m(1) ?? "none")
"#;

#[test]
fn unwrapping_a_carrier_another_owner_still_holds_keeps_its_payload_alive() {
    prints("shared", SHARED, &[], "ab! ab!\ncd? cd? cd?. cd?.\n");
}

#[test]
fn a_bang_on_a_field_of_a_tuple_built_in_a_match_arm_reads_a_live_block() {
    prints("issue", ISSUE, &["--allow-incomplete-verification"], "ab!\n");
}
