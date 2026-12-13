use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn almide_test(dir: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(almide_bin()).arg("test").args(args).current_dir(dir).output().expect("spawn almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.code().unwrap_or(-1), text)
}

fn project(files: &[(&str, &str)]) -> tempfile::TempDir {
    project_under("", files)
}

fn project_under(permissions: &str, files: &[(&str, &str)]) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::write(dir.path().join("almide.toml"), format!("[package]\nname = \"z\"\nversion = \"0.1.0\"\n{permissions}")).expect("manifest");
    for (name, src) in files {
        std::fs::write(dir.path().join(name), src).expect("fixture");
    }
    dir
}

const WALLED: &str = "fn later(n: Int) -> Int = todo(\"later\")\n\n\
test \"an unreachable typed hole\" {\n  let n = 1\n  if n > 5 then assert_eq(later(n), 0) else ()\n  assert_eq(n, 1)\n}\n";

const DECLARED: &str = "// wasm:skip — pinned by tests/wasm_test_skip_verdict_test.rs\n\
test \"declared\" {\n  assert_eq(1, 1)\n}\n";

const RUNS: &str = "test \"runs\" {\n  assert_eq(2, 2)\n}\n";

const NO_HOST: &str = "@extern(wasm, \"obsid\", \"set_state\")\nfn set_state(s: String) -> Unit\n\n\
fn maybe(n: Int) -> Unit = if n > 5 then set_state(\"x\") else ()\n\n\
test \"does not reach the host\" {\n  maybe(1)\n  assert_eq(1, 1)\n}\n";

#[test]
fn a_run_that_skipped_every_file_ran_nothing_and_exits_5() {
    for (name, src, kind) in [("walled_test.almd", WALLED, "1 walled"), ("declared_test.almd", DECLARED, "1 declared")] {
        let dir = project(&[(name, src)]);
        let (code, out) = almide_test(dir.path(), &[name, "--target", "wasm"]);
        assert_eq!(code, 5, "[{name}] a run that executed no test is not a pass:\n{out}");
        assert!(out.contains("no test ran: 1 file(s) were skipped"), "[{name}] the message says why:\n{out}");
        assert!(out.contains(&format!("1 skipped: {kind}")), "[{name}] the summary names the kind:\n{out}");
        assert!(out.contains("0 tests in 1 file, 1 file skipped"), "[{name}] skipped versus run:\n{out}");
        let (code, out) = almide_test(dir.path(), &[name, "--target", "wasm", "--allow-no-tests"]);
        assert_eq!(code, 0, "[{name}] --allow-no-tests opts out:\n{out}");
        let (code, out) = almide_test(dir.path(), &[name, "--target", "rust"]);
        assert_eq!(code, 0, "[{name}] native runs it:\n{out}");
        assert!(out.contains("1 test in 1 file"), "[{name}]\n{out}");
    }
}

#[test]
fn a_skip_beside_a_test_that_ran_stays_green() {
    let dir = project(&[("walled_test.almd", WALLED), ("declared_test.almd", DECLARED), ("runs_test.almd", RUNS)]);
    let (code, out) = almide_test(dir.path(), &[".", "--target", "wasm"]);
    assert_eq!(code, 0, "one test ran, so the skips are benign:\n{out}");
    assert!(out.contains("1 passed, 0 failed, 2 skipped: 1 walled, 1 declared"), "{out}");
    assert!(out.contains("1 test in 3 files, 2 files skipped"), "{out}");
}

#[test]
fn a_missing_host_import_is_not_a_miscompile() {
    let dir = project_under("\n[permissions]\nnative = [\".\"]\n", &[("web_test.almd", NO_HOST)]);
    let (code, out) = almide_test(dir.path(), &["web_test.almd", "--target", "rust"]);
    assert_eq!(code, 0, "native runs the file:\n{out}");
    let (code, out) = almide_test(dir.path(), &["web_test.almd"]);
    assert_eq!(code, 0, "the native fallback runs the file:\n{out}");
    assert!(!out.contains("miscompile") && !out.contains("WASM TRAP"), "nothing was miscompiled:\n{out}");
    assert!(
        out.contains("imports `obsid.set_state`") && out.contains("has no host for it") && out.contains("--host js"),
        "the note names the import and what serves it:\n{out}"
    );
    assert!(out.contains("its tests run on the native fallback"), "{out}");
    assert!(out.contains("1 test in 1 file"), "{out}");
    let (code, out) = almide_test(dir.path(), &["web_test.almd", "--target", "wasm"]);
    assert_eq!(code, 1, "the wasm lane cannot run this file:\n{out}");
    assert!(out.contains("FAIL web_test.almd (the embedded wasm host cannot run it)"), "{out}");
    assert!(out.contains("imports `obsid.set_state`") && out.contains("// wasm:skip"), "{out}");
    assert!(!out.contains("miscompile"), "{out}");
    let main_src = NO_HOST.replace("test \"does not reach the host\" {\n  maybe(1)\n  assert_eq(1, 1)\n}\n", "fn main() -> Unit = maybe(1)\n");
    std::fs::write(dir.path().join("main.almd"), main_src).expect("main");
    let out = Command::new(almide_bin()).args(["run", "main.almd", "--target", "wasm"]).current_dir(dir.path()).output().expect("run");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success() && stderr.contains("imports `obsid.set_state`") && stderr.contains("has no host for it"), "`run --target wasm` gives the same refusal:\n{stderr}");
}
