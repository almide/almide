use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

fn standard_and_wasm(source: &Path) -> (String, String) {
    let emitted = Command::new(almide_bin()).arg("emit").arg(source).output().unwrap();
    assert!(emitted.status.success(), "{}", String::from_utf8_lossy(&emitted.stderr));
    let dir = tempfile::tempdir().unwrap();
    let (rs, exe) = (dir.path().join("main.rs"), dir.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").args(["--edition=2021", "-O"]).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let native = Command::new(&exe).output().unwrap();
    assert!(native.status.success(), "native run failed: {:?}\n{}", native.status, String::from_utf8_lossy(&native.stderr));
    let wasm = Command::new(almide_bin()).arg("run").arg(source).args(["--target", "wasm"]).output().unwrap();
    assert!(wasm.status.success(), "{}", String::from_utf8_lossy(&wasm.stderr));
    (String::from_utf8(native.stdout).unwrap(), String::from_utf8(wasm.stdout).unwrap())
}

const SOURCE: &str = r#"type Rule =
  | Tok(String)
  | Seq(List[Rule])
  | Opt(Rule)
  | Eps

fn tok(s: String) -> Rule = Tok(s)
fn seq(xs: List[Rule]) -> Rule = Seq(xs)
fn opt(x: Rule) -> Rule = Opt(x)

fn nest(r: Rule, n: Int) -> Rule = if n == 0 then r else nest(opt(seq([r, tok("x")])), n - 1)

let ident = tok("identifier")
let tname = tok("type_name")
let qualified = seq([opt(seq([ident, tok(".")])), tname])
let rules = [qualified, opt(qualified), seq([opt(opt(tname)), qualified, Eps])]
let deep = seq([nest(qualified, 2000), opt(qualified)])

fn size(r: Rule) -> Int = match r {
  Tok(_) => 1,
  Seq(xs) => list.fold(xs, 0, (a, x) => a + size(x)),
  Opt(x) => 1 + size(x),
  Eps => 0,
}

effect fn main() -> Unit = {
  println(int.to_string(size(qualified)))
  println(int.to_string(list.fold(rules, 0, (a, r) => a + size(r))))
  println(int.to_string(size(deep)))
}
"#;

#[test]
fn top_level_recursive_value_with_a_boxed_field_in_a_list_runs_and_agrees_with_wasm() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.almd");
    std::fs::write(&source, SOURCE).unwrap();
    let (native, wasm) = standard_and_wasm(&source);
    assert_eq!(native, "4\n16\n4009\n");
    assert_eq!(native, wasm);
}
