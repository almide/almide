use std::path::{Path, PathBuf};
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn run(dir: &Path, args: &[&str]) -> (bool, String) {
    let o = Command::new(almide()).current_dir(dir).args(args).output().expect("spawn almide");
    (
        o.status.success(),
        format!("{}\n{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr)),
    )
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn cheatsheet_package() -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(
        root.join("src/t.almd"),
        "type T =\n  | V(Int)\n  | A(T, T)\n\nfn size(t: T) -> Int = match t {\n  V(_) => 1,\n  A(f, a) => size(f) + size(a),\n}\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/classifier.almd"),
        "import self.t.{T}\n\nlet NUMBERS = [1, 2, 3]\nlet ZERO = V(0)\n\nfn classify(n: Int) -> String = if n > 1 then \"big\" else \"small\"\n",
    )
    .unwrap();
    std::fs::write(
        root.join("src/main.almd"),
        "import self.t.{T, V, A, size}\nimport self.classifier.{classify, NUMBERS, ZERO}\n\n\
         fn mk() -> T = A(V(1), ZERO)\n\n\
         effect fn main() -> Unit = {\n  println(\"${NUMBERS |> list.map((n) => classify(n))} ${size(mk())}\")\n}\n",
    )
    .unwrap();
    dir
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn selective_ctor_and_let_imports_run_on_every_leg() {
    let integration = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("spec/integration");
    let file = "modules/selective_ctor_let_test.almd";
    let (ok, out) = run(&integration, &["test", file, "--target", "rust"]);
    assert!(ok, "native leg failed:\n{out}");
    if !wasmtime_available() {
        eprintln!("wasmtime not on PATH — the wasm leg is skipped here (CI installs it)");
        return;
    }
    let (ok, out) = run(&integration, &["test", file, "--target", "wasm"]);
    assert!(ok, "wasm leg failed:\n{out}");
}

fn let_values_project() -> tempfile::TempDir {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("selvar/src")).unwrap();
    std::fs::copy(
        root.join("spec/integration/modules/selvar/src/mod.almd"),
        dir.path().join("selvar/src/mod.almd"),
    )
    .expect("copy the selvar module");
    std::fs::copy(
        root.join("tests/fixtures/selective_import/let_values_test.almd"),
        dir.path().join("let_values_test.almd"),
    )
    .expect("copy the let-values fixture");
    dir
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn selectively_imported_ctor_and_fn_valued_lets_run_on_every_leg() {
    let dir = let_values_project();
    let (ok, out) = run(dir.path(), &["test", "let_values_test.almd", "--target", "rust"]);
    assert!(ok, "native leg failed:\n{out}");
    assert!(out.contains("2 tests"), "both tests must run:\n{out}");
    if !wasmtime_available() {
        eprintln!("wasmtime not on PATH — the wasm leg is skipped here (CI installs it)");
        return;
    }
    let (ok, out) = run(dir.path(), &["test", "let_values_test.almd", "--target", "wasm"]);
    assert!(ok, "wasm leg failed:\n{out}");
}

#[test]
fn the_cheatsheet_selective_import_form_checks_clean() {
    let pkg = cheatsheet_package();
    let (ok, out) = run(pkg.path(), &["check", "src/main.almd"]);
    assert!(ok, "the documented `import self.m.{{f, NUMBERS}}` form must check:\n{out}");
    assert!(!out.contains("E003"), "a selectively imported let must bind its bare name:\n{out}");
    assert!(!out.contains("unused import"), "a bare type / ctor spelling uses its selective import:\n{out}");
}

#[cfg_attr(debug_assertions, ignore = "compiles the program (CI: release-shape job)")]
#[test]
fn the_cheatsheet_selective_import_form_runs() {
    let pkg = cheatsheet_package();
    let (ok, out) = run(pkg.path(), &["run", "src/main.almd"]);
    assert!(ok, "native run failed (the #3384 shape ICEd in IR verify):\n{out}");
    assert!(out.contains("[\"small\", \"big\", \"big\"] 2"), "unexpected output:\n{out}");
    if !wasmtime_available() {
        return;
    }
    let (ok, out) = run(pkg.path(), &["run", "src/main.almd", "--target", "wasm"]);
    assert!(ok, "wasm run failed:\n{out}");
    assert!(out.contains("[\"small\", \"big\", \"big\"] 2"), "unexpected wasm output:\n{out}");
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn selectively_imported_fn_as_a_value_runs_on_every_leg() {
    let integration = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("spec/integration");
    let file = "modules/selective_fn_value_test.almd";
    let (ok, out) = run(&integration, &["test", file, "--target", "rust"]);
    assert!(ok, "native leg failed:\n{out}");
    assert!(out.contains("3 tests"), "all three tests must run:\n{out}");
    if !wasmtime_available() {
        eprintln!("wasmtime not on PATH — the wasm leg is skipped here (CI installs it)");
        return;
    }
    let (ok, out) = run(&integration, &["test", file, "--target", "wasm"]);
    assert!(ok, "wasm leg failed:\n{out}");
}

#[cfg_attr(debug_assertions, ignore = "compiles the program (CI: release-shape job)")]
#[test]
fn a_package_selective_fn_import_passes_as_a_value() {
    let dir = tempfile::tempdir().expect("tempdir");
    let root = dir.path();
    std::fs::create_dir_all(root.join("src")).unwrap();
    std::fs::write(root.join("almide.toml"), "[package]\nname = \"p\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(root.join("src/common.almd"), "fn items() -> List[Int] = [1, 2, 3]\n").unwrap();
    std::fs::write(
        root.join("src/main.almd"),
        "import self.common.{items}\n\n\
         fn call(f: () -> List[Int]) -> Int = list.len(f())\n\n\
         effect fn main() -> Unit = {\n  println(\"n=${call(items)} direct=${list.len(items())}\")\n}\n",
    )
    .unwrap();
    let (ok, out) = run(root, &["check", "src/main.almd"]);
    assert!(ok && !out.contains("E003"), "a selectively imported fn must be a value:\n{out}");
    assert!(!out.contains("unused import"), "naming the fn as a value uses its import:\n{out}");
    let (ok, out) = run(root, &["run", "src/main.almd"]);
    assert!(ok && out.contains("n=3 direct=3"), "native run:\n{out}");
    if !wasmtime_available() {
        return;
    }
    let (ok, out) = run(root, &["run", "src/main.almd", "--target", "wasm"]);
    assert!(ok && out.contains("n=3 direct=3"), "wasm run:\n{out}");
}
