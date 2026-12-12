//! `process.exit` with a computed code needs `Abort` and nothing else (#5225).
//!
//! The range rule's guard prints why it refuses a code. The build judged
//! `[permissions]` after the guard was put in and counted its line as
//! `IO.stderr`; `check` judged before and refused that grant as unreached, so
//! no manifest passed both.
use std::process::{Command, Output};

fn almide(allow: &str, body: &str, args: &[&str]) -> Output {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::create_dir_all(dir.path().join("src")).expect("mkdir");
    std::fs::write(
        dir.path().join("almide.toml"),
        format!("[package]\nname = \"mb\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{allow}]\n"),
    )
    .expect("manifest");
    std::fs::write(dir.path().join("src/main.almd"), format!("import process\n\neffect fn main() -> Unit = {{\n{body}}}\n")).expect("main");
    Command::new(env!("CARGO_BIN_EXE_almide")).args(args).arg("src/main.almd").current_dir(dir.path()).output().expect("almide")
}

fn text(o: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&o.stdout), String::from_utf8_lossy(&o.stderr))
}

const COMPUTED: &str = "  let code = some(3)\n  process.exit(code ?? 1)\n";
const RUNS: [&[&str]; 2] = [&["run"], &["run", "--target", "wasm"]];

#[test]
fn abort_alone_passes_check_and_both_builds() {
    let checked = almide("\"Abort\"", COMPUTED, &["check"]);
    assert!(checked.status.success(), "{}", text(&checked));
    for run in RUNS {
        let ran = almide("\"Abort\"", COMPUTED, run);
        assert_eq!(ran.status.code(), Some(3), "{run:?}: {}", text(&ran));
    }
}

/// The guard still says why, under a grant that names no stream.
#[test]
fn a_code_out_of_range_still_says_why() {
    let exit = "  let code = some(300)\n  process.exit(code ?? 1)\n";
    let printing = format!("  println(\"x\")\n{exit}");
    for (allow, body) in [("\"Abort\"", exit), ("\"Abort\", \"IO.stdout\"", &printing)] {
        for run in RUNS {
            let ran = almide(allow, body, run);
            assert_eq!(ran.status.code(), Some(1), "{allow} {run:?}: {}", text(&ran));
            assert!(text(&ran).contains("Error: exit code must be in 0..=255"), "{allow} {run:?}: {}", text(&ran));
        }
    }
}

/// A line the author wrote is counted as before, in the same program.
#[test]
fn an_eprintln_of_the_authors_own_still_needs_its_grant() {
    let body = format!("  eprintln(\"bye\")\n{COMPUTED}");
    for run in RUNS {
        let ran = almide("\"Abort\"", &body, run);
        assert!(!ran.status.success() && text(&ran).contains("IO.stderr"), "{run:?}: {}", text(&ran));
    }
    let ran = almide("\"Abort\", \"IO.stderr\"", &body, RUNS[0]);
    assert_eq!(ran.status.code(), Some(3), "{}", text(&ran));
}
