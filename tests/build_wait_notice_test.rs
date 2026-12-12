#![cfg(target_os = "linux")]

use fs2::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::time::{Duration, Instant};

const HOLD: Duration = Duration::from_secs(4);
const NOTICE: &str = "Waiting for another almide build to finish in";

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn closed_dir(path: &Path) {
    use std::os::unix::fs::DirBuilderExt;
    std::fs::DirBuilder::new().recursive(true).mode(0o700).create(path).unwrap();
}

fn program(dir: &Path, name: &str, word: &str) -> PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, format!("effect fn main() -> Unit = {{\n  println(\"{word}\")\n}}\n")).unwrap();
    path
}

fn while_another_build_holds(run_dir: &Path, build: impl FnOnce() -> Output) -> (Output, Duration) {
    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(run_dir.join(".almide-build.lock"))
        .unwrap();
    lock.lock_exclusive().unwrap();
    let release = std::thread::spawn(move || {
        std::thread::sleep(HOLD);
        drop(lock);
    });
    let started = Instant::now();
    let out = build();
    let waited = started.elapsed();
    release.join().unwrap();
    (out, waited)
}

#[test]
fn a_build_that_waits_for_the_lock_says_so_on_a_terminal_and_nowhere_else() {
    let scratch = tempfile::tempdir().unwrap();
    let run_dir = scratch.path().join("run");
    closed_dir(&run_dir);

    let quiet = program(scratch.path(), "quiet.almd", "quiet");
    let (out, waited) = while_another_build_holds(&run_dir, || {
        Command::new(almide())
            .arg("run")
            .arg(&quiet)
            .env("ALMIDE_RUN_PROJECT_DIR", &run_dir)
            .output()
            .unwrap()
    });
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(out.status.success(), "the build after the wait failed:\n{stderr}");
    assert_eq!(String::from_utf8_lossy(&out.stdout), "quiet\n");
    assert!(waited >= HOLD, "the build did not wait for the lock: {waited:?}");
    assert!(!stderr.contains(NOTICE), "a captured stderr got the terminal's notice:\n{stderr}");

    let shown = program(scratch.path(), "shown.almd", "shown");
    let line = format!("{} run {}", almide(), shown.display());
    let (out, waited) = while_another_build_holds(&run_dir, || {
        Command::new("script")
            .args(["-q", "-e", "-c", &line, "/dev/null"])
            .env("ALMIDE_RUN_PROJECT_DIR", &run_dir)
            .output()
            .expect("util-linux `script` runs the build on a pseudo-terminal")
    });
    let seen = String::from_utf8_lossy(&out.stdout);
    assert!(out.status.success(), "the build on a terminal failed:\n{seen}");
    assert!(waited >= HOLD, "the build did not wait for the lock: {waited:?}");
    let notice = format!("{NOTICE} {}", run_dir.display());
    assert_eq!(seen.matches(&notice).count(), 1, "the notice is said once, naming the dir:\n{seen}");
    assert!(seen.contains("shown"), "the program did not run after the wait:\n{seen}");
}
