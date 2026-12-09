//! #5024: an operand of `r.f = v`, `xs[i] = v` or `m[k] = v` that can write
//! the statement's own target is bound first on the standard native codegen
//! too, as on wasm and the verified native render (#5018). Before, `m[k] =
//! grow(m, ..)` rendered as `m.insert(k, grow(&mut m, ..))` and rustc refused
//! it (E0499). `almide emit` is the standard codegen, which `almide run`
//! ships only when the verified render walls, so its Rust is built here
//! directly and compared with `--target wasm`.
use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")))
}

/// The standard codegen's stdout for `source`, and wasm's.
fn standard_and_wasm(source: &Path) -> (String, String) {
    let emitted = Command::new(almide_bin()).arg("emit").arg(source).output().unwrap();
    assert!(emitted.status.success(), "{}", String::from_utf8_lossy(&emitted.stderr));
    let dir = tempfile::tempdir().unwrap();
    let (rs, exe) = (dir.path().join("main.rs"), dir.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let native = Command::new(&exe).output().unwrap();
    assert!(native.status.success(), "{}", String::from_utf8_lossy(&native.stderr));
    let wasm = Command::new(almide_bin()).arg("run").arg(source).args(["--target", "wasm"]).output().unwrap();
    assert!(wasm.status.success(), "{}", String::from_utf8_lossy(&wasm.stderr));
    (String::from_utf8(native.stdout).unwrap(), String::from_utf8(wasm.stdout).unwrap())
}

#[test]
fn map_entry_operand_that_writes_the_map_builds_and_agrees_with_wasm() {
    const SOURCE: &str = r#"fn grow(mut m: Map[String, Int], k: String) -> Int = {
  m[k] = 1
  map.len(m)
}

fn growk(mut m: Map[String, Int], k: String) -> String = {
  m[k] = 2
  k
}

fn add(mut xs: List[Int], x: Int) -> Int = {
  list.push(xs, x)
  list.len(xs)
}

fn main() -> Unit = {
  var m: Map[String, Int] = ["a": 0]
  m["a"] = grow(m, "b")
  println("${map.len(m)} ${map.get(m, "a") ?? -1}")
  var mk: Map[String, Int] = [:]
  mk[growk(mk, "b")] = 5
  println("${map.get(mk, "b") ?? -1} ${map.len(mk)}")
  var xs = [1]
  xs[0] = add(xs, 7)
  println("${xs}")
}
"#;
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("main.almd");
    std::fs::write(&source, SOURCE).unwrap();
    let (native, wasm) = standard_and_wasm(&source);
    assert_eq!(native, "2 2\n5 1\n[2, 7]\n");
    assert_eq!(native, wasm);
}

/// The corpus fixture of the rule, every place shape it pins.
#[test]
fn own_target_fixture_builds_on_the_standard_codegen() {
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/wasm_cross/assign_operand_writes_own_target.almd");
    let (native, wasm) = standard_and_wasm(&source);
    assert_eq!(native, wasm);
}
