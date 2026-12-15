use std::path::{Path, PathBuf};
use std::process::Command;

const ISSUE_MODULE: &str = "type Cfg = { a: Int, b: Int }\nfn mk() -> Cfg = Cfg { a: 1, b: 2 }\n";
const ISSUE_ENTRY: &str = "import m\neffect fn main() -> Unit = println(\"${m.mk()}\")\n";
const ISSUE_EXPECTED: &str = "Cfg { a: 1, b: 2 }";

const SHAPES_MODULE: &str = "type Cfg = { a: Int, b: Int }
type Pt: Repr = { x: Int, y: Int }
type Shape = | Circle(Int) | Rect { w: Int, h: Int } | Dot
type Outer = { name: String, cfg: Cfg }
fn mk() -> Cfg = Cfg { a: 1, b: 2 }
fn mk_pt() -> Pt = Pt { x: 1, y: 2 }
fn circle(r: Int) -> Shape = Circle(r)
fn rect(w: Int, h: Int) -> Shape = Rect { w: w, h: h }
fn dot() -> Shape = Dot
fn outer() -> Outer = Outer { name: \"x\", cfg: mk() }
";
const SHAPES_ENTRY: &str = "import m
effect fn main() -> Unit = {
  println(\"${m.mk()}\")
  println(m.Pt.repr(m.mk_pt()))
  println(\"${m.mk_pt()}\")
  println(\"${m.circle(3)}\")
  println(\"${m.rect(3, 4)}\")
  println(\"${m.dot()}\")
  println(\"${m.outer()}\")
  println(\"${[m.mk(), m.mk()]}\")
}
";
const SHAPES_EXPECTED: &str = "Cfg { a: 1, b: 2 }
Pt { x: 1, y: 2 }
Pt { x: 1, y: 2 }
Circle(3)
Rect { w: 3, h: 4 }
Dot
Outer { name: \"x\", cfg: Cfg { a: 1, b: 2 } }
[Cfg { a: 1, b: 2 }, Cfg { a: 1, b: 2 }]";

const INTERP_SHAPES_ENTRY: &str = "import m
effect fn main() -> Unit = {
  println(\"${m.mk()}\")
  println(m.Pt.repr(m.mk_pt()))
  println(\"${m.mk_pt()}\")
  println(\"${m.outer()}\")
  println(\"${[m.mk(), m.mk()]}\")
}
";
const INTERP_SHAPES_EXPECTED: &str = "Cfg { a: 1, b: 2 }
Pt { x: 1, y: 2 }
Pt { x: 1, y: 2 }
Outer { name: \"x\", cfg: Cfg { a: 1, b: 2 } }
[Cfg { a: 1, b: 2 }, Cfg { a: 1, b: 2 }]";

fn almide_bin() -> String {
    env!("CARGO_BIN_EXE_almide").to_string()
}

fn project(tag: &str, module: &str, entry: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-module-type-repr-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("m")).expect("mkdir");
    std::fs::write(root.join("m/mod.almd"), module).expect("write module");
    std::fs::write(root.join("main.almd"), entry).expect("write entry");
    root
}

fn run(entry: &Path, target: &str) -> (bool, String, String) {
    let mut cmd = Command::new(almide_bin());
    cmd.args(["run", entry.to_str().unwrap(), "--target", target]);
    let o = cmd.output().expect("spawn almide run");
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

fn run_interp(entry: &Path) -> almide_interp::RunOutcome {
    let source = std::fs::read_to_string(entry).expect("read entry");
    let ir = almide::wasm_leg::lower_to_ir(entry.to_str().unwrap(), &source).expect("front failed");
    almide_interp::Interpreter::new(&ir).run_main()
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

#[test]
fn interp_prints_the_declared_name() {
    let root = project("interp", ISSUE_MODULE, ISSUE_ENTRY);
    let out = run_interp(&root.join("main.almd"));
    assert_eq!(out.status, almide_interp::RunStatus::Ok, "interp leg: {}", out.stderr);
    assert_eq!(out.stdout.trim(), ISSUE_EXPECTED, "interp leg");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn interp_derived_repr_and_record_list_print_the_declared_name() {
    let root = project("interp-shapes", SHAPES_MODULE, INTERP_SHAPES_ENTRY);
    let out = run_interp(&root.join("main.almd"));
    assert_eq!(out.status, almide_interp::RunStatus::Ok, "interp leg: {}", out.stderr);
    assert_eq!(out.stdout.trim(), INTERP_SHAPES_EXPECTED, "interp leg");
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn every_compiled_leg_prints_the_declared_name() {
    let root = project("compiled", ISSUE_MODULE, ISSUE_ENTRY);
    let entry = root.join("main.almd");
    let (ok, out, err) = run(&entry, "rust");
    assert!(ok, "native run failed:\n{err}");
    assert_eq!(out.trim(), ISSUE_EXPECTED, "native leg");
    if !wasmtime_available() {
        eprintln!("wasmtime not on PATH — the wasm legs are skipped here (CI installs it)");
        return;
    }
    let (ok, out, err) = run(&entry, "wasm");
    assert!(ok, "wasm run failed:\n{err}");
    assert_eq!(out.trim(), ISSUE_EXPECTED, "wasm leg");
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn derived_repr_and_record_list_agree_on_native_and_structural_wasm() {
    let root = project("compiled-shapes", SHAPES_MODULE, SHAPES_ENTRY);
    let entry = root.join("main.almd");
    let (ok, out, err) = run(&entry, "rust");
    assert!(ok, "native run failed:\n{err}");
    assert_eq!(out.trim(), SHAPES_EXPECTED, "native leg");
    if !wasmtime_available() {
        eprintln!("wasmtime not on PATH — the wasm leg is skipped here (CI installs it)");
        return;
    }
    let (ok, out, err) = run(&entry, "wasm");
    assert!(ok, "structural wasm run failed:\n{err}");
    assert_eq!(out.trim(), SHAPES_EXPECTED, "structural wasm leg");
    let _ = std::fs::remove_dir_all(&root);
}
