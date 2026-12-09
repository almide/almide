//! ADR-0040 D2 (C-469, ALS-R12): a `kv` store belongs to the package whose
//! source names it.
//!
//! The same literal in a dependency and in the application names two stores,
//! every module of the application names one, and a dependency reaches the
//! application's store only through a handle it was handed. Measured on
//! native and on the embedded wasm host, which must print the same lines.

use std::path::Path;
use std::process::Command;

/// `ALMIDE_BIN` lets the cells run against another build; the default is this
/// workspace's binary.
fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn write(path: &Path, content: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, content).expect("write");
}

fn run(dir: &Path, extra: &[&str]) -> (bool, String) {
    let mut args = vec!["run", "src/main.almd"];
    args.extend_from_slice(extra);
    let out = Command::new(almide()).current_dir(dir).args(&args).output().expect("run almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

const DEP: &str = r#"import kv

let counts = kv.store("counts")

effect fn bump() -> Int = kv.incr(counts, "hits", 1)!

effect fn peek() -> String? = kv.get(counts, "hits")!

// Works on whatever store it is handed.
effect fn bump_in(s: KvStore) -> Int = kv.incr(s, "hits", 10)!
"#;

const OTHER: &str = r#"import kv

let counts = kv.store("counts")

effect fn peek() -> String? = kv.get(counts, "hits")!
"#;

const MAIN: &str = r#"import dep
import kv
import self.other

let counts = kv.store("counts")

effect fn main() -> Unit = {
  println("app: ${kv.incr(counts, "hits", 1)!}")
  println("dep: ${dep.bump()!}")
  println("dep: ${dep.bump()!}")
  println("app sees: ${kv.get(counts, "hits")!}")
  println("another module of the app sees: ${other.peek()!}")
  println("dep sees: ${dep.peek()!}")
  println("handed the app's store, dep adds 10: ${dep.bump_in(counts)!}")
  println("app sees: ${kv.get(counts, "hits")!}")
  println("dep sees: ${dep.peek()!}")
}
"#;

const EXPECTED: &str = "app: 1
dep: 1
dep: 2
app sees: some(\"1\")
another module of the app sees: some(\"1\")
dep sees: some(\"2\")
handed the app's store, dep adds 10: 11
app sees: some(\"11\")
dep sees: some(\"2\")
";

fn project(root: &Path) -> std::path::PathBuf {
    let dep = root.join("dep");
    let app = root.join("app");
    write(&dep.join("almide.toml"), "[package]\nname = \"dep\"\nversion = \"0.1.0\"\n");
    write(&dep.join("src").join("mod.almd"), DEP);
    write(&app.join("almide.toml"), "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ndep = { path = \"../dep\" }\n\n[permissions]\nallow = [\"IO.stdout\", \"KV\"]\nkv = [\"counts\"]\n\n[permissions.of.dep]\nallow = [\"KV\"]\nkv = [\"counts\"]\n");
    write(&app.join("src").join("other.almd"), OTHER);
    write(&app.join("src").join("main.almd"), MAIN);
    app
}

#[test]
fn the_same_store_name_in_a_dependency_is_another_store_on_native() {
    let root = tempfile::tempdir().expect("tempdir");
    let (ok, out) = run(&project(root.path()), &[]);
    assert!(ok, "the project did not run:\n{out}");
    assert_eq!(out, EXPECTED);
}

#[test]
fn the_same_store_name_in_a_dependency_is_another_store_on_the_embedded_wasm_host() {
    let root = tempfile::tempdir().expect("tempdir");
    let (ok, out) = run(&project(root.path()), &["--target", "wasm"]);
    assert!(ok, "the project did not run:\n{out}");
    assert_eq!(out, EXPECTED);
}

/// The negative control of the two cells above: a dependency that builds the
/// application's store id for itself is refused, so the separation they
/// measure is not one a package can undo. `kv.__store_of` is what `kv.store`
/// is lowered to, with the calling package first.
#[test]
fn a_dependency_cannot_name_the_applications_store() {
    let root = tempfile::tempdir().expect("tempdir");
    let app = project(root.path());
    write(
        &root.path().join("dep").join("src").join("mod.almd"),
        "import kv\n\nlet stolen = kv.__store_of(\"\", \"counts\")\n\neffect fn bump() -> Int = kv.incr(stolen, \"hits\", 1)!\n\neffect fn peek() -> String? = kv.get(stolen, \"hits\")!\n\neffect fn bump_in(s: KvStore) -> Int = kv.incr(s, \"hits\", 10)!\n",
    );
    let (ok, out) = run(&app, &[]);
    assert!(!ok, "a dependency named the application's store:\n{out}");
    assert!(out.contains("E420") && out.contains("kv.__store_of"), "{out}");
}
