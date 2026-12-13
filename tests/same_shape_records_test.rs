use std::path::PathBuf;
use std::process::Command;

const EXPECTED: &str = "7.0 1.0 30.0 3.0
6.0 2.0 -1.0 8.0 8.0
30.0 10.0 3.0 3.0 4.5 0.0
3.5 4.0
Extent { w: 3, h: 6 }
Size { w: 1, h: 1 }";

fn integration() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("spec/integration")
}

fn almide(cwd: PathBuf, args: &[&str]) -> (bool, String, String) {
    let o = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(cwd)
        .args(args)
        .output()
        .expect("spawn almide");
    (
        o.status.success(),
        String::from_utf8_lossy(&o.stdout).to_string(),
        String::from_utf8_lossy(&o.stderr).to_string(),
    )
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn targets() -> Vec<&'static str> {
    if wasmtime_available() {
        vec!["rust", "wasm"]
    } else {
        eprintln!("wasmtime not on PATH — the wasm leg is skipped here (CI installs it)");
        vec!["rust"]
    }
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn a_record_literal_takes_its_slots_nominal_type_on_every_leg() {
    for target in targets() {
        let (ok, out, err) = almide(integration().join("same_shape_records"), &["run", "src/main.almd", "--target", target]);
        assert!(ok, "{target} run failed:\n{err}");
        assert_eq!(out.trim(), EXPECTED, "{target} leg");
    }
}

#[cfg_attr(debug_assertions, ignore = "compiles the program on every leg (CI: release-shape job)")]
#[test]
fn two_libraries_with_one_field_set_each_build_their_own_record_on_every_leg() {
    for target in targets() {
        let (ok, out, err) = almide(integration(), &["test", "modules/same_shape_records_test.almd", "--target", target]);
        assert!(ok, "{target} test failed:\n{out}\n{err}");
    }
}
