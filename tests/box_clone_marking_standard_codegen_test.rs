//! #5165: a top-level `let` of a recursive variant whose list field holds a
//! boxed field crashed the standard native codegen's binary before `main`.
//! The compiler marks every top-level value by cloning it inside a marking
//! window, where `AlmideList::clone` clones each element and drops the clone
//! at once; inside an `AlmideBox` clone walk, a nested box clone returns a
//! cell its queued step has not written yet, so that drop ran the drop glue
//! over uninitialised memory. A box dropped during a clone walk is now freed
//! after the walk has written every cell. `almide build` of these programs
//! takes the verified render, so the standard codegen's Rust (`almide emit`)
//! is built here directly, optimised as a `--release` build is, and compared
//! with `--target wasm`.
use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

/// The optimised standard codegen's stdout for `source`, and wasm's.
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
