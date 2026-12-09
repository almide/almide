//! #5119: a project whose `almide.toml` writes no `[permissions]` table is
//! warned, not refused, in this release (#5099). The wasm test lane still
//! handed that empty grant to the certificate's caps witness, so `almide test`
//! rejected its own certificate ("which is a compiler bug") for every file
//! whose tested code reaches a capability. The caps witness now reads the
//! grant only when the table is enforced, as with no manifest at all.
use std::path::Path;
use std::process::{Command, Output};

const MANIFEST: &str = "[package]\nname = \"repro\"\nversion = \"0.1.0\"\n";

const MODULE: &str = r#"import random

effect fn roll() -> Int = random.int(1, 6)

test "roll is in range" {
  let r = roll()!
  assert(r >= 1 and r <= 6)
}
"#;

fn project() -> tempfile::TempDir {
    let td = tempfile::TempDir::new().unwrap();
    std::fs::create_dir(td.path().join("src")).unwrap();
    std::fs::write(td.path().join("almide.toml"), MANIFEST).unwrap();
    std::fs::write(td.path().join("src/mod.almd"), MODULE).unwrap();
    td
}

fn almide(dir: &Path, args: &[&str], enforce: bool) -> Output {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.args(args).current_dir(dir).env_remove("ALMIDE_ENFORCE_PERMISSIONS");
    if enforce {
        cmd.env("ALMIDE_ENFORCE_PERMISSIONS", "1");
    }
    cmd.output().expect("almide runs")
}

#[test]
fn a_project_with_no_table_runs_its_tests_on_the_wasm_lane_with_a_warning() {
    let td = project();
    let test = almide(td.path(), &["test"], false);
    let (out, err) = (String::from_utf8_lossy(&test.stdout), String::from_utf8_lossy(&test.stderr));
    assert!(!err.contains("certificate-rejected") && !err.contains("REJECT"), "the test lane rejected its own certificate:\n{out}\n{err}");
    assert!(test.status.success(), "test: {out}\n{err}");
    assert!(err.contains("warning: capability violation"), "the unwritten table should still be reported:\n{err}");
    assert!(out.contains("1 via WASM") || err.contains("1 via WASM"), "the file should run on the wasm lane:\n{out}\n{err}");
}

#[test]
fn the_enforcing_switch_still_refuses_a_project_with_no_table() {
    let td = project();
    let test = almide(td.path(), &["test"], true);
    let (out, err) = (String::from_utf8_lossy(&test.stdout), String::from_utf8_lossy(&test.stderr));
    assert!(!test.status.success(), "ALMIDE_ENFORCE_PERMISSIONS=1 should refuse it:\n{out}\n{err}");
    assert!(err.contains("error: capability violation"), "the refusal should be an error:\n{err}");
}
