use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn repl(session: &str) -> (String, Duration) {
    let started = Instant::now();
    let mut child = Command::new(almide_bin())
        .arg("repl")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn almide repl");
    child
        .stdin
        .as_mut()
        .expect("stdin")
        .write_all(session.as_bytes())
        .expect("write session");
    let out = child.wait_with_output().expect("wait repl");
    (String::from_utf8_lossy(&out.stdout).to_string(), started.elapsed())
}

#[test]
fn scalar_arithmetic_answers_fast() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let (out, took) = repl("1 + 2\n:q\n");
    assert!(out.contains("3"), "missing the answer:\n{out}");
    assert!(
        took < Duration::from_secs(20),
        "a scalar REPL line took {took:?} — the rustc-free fast path is gone"
    );
}

#[test]
fn session_state_and_language_rendering() {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let (out, _) = repl("let name = \"world\"\n\"Hello, \" + name\n[1, 2, 3]\n:q\n");
    assert!(out.contains("Hello, world"), "string answer missing/requoted:\n{out}");
    assert!(!out.contains("\"Hello, world\""), "Debug-quoted string leaked back:\n{out}");
    assert!(out.contains("[1, 2, 3]"), "list rendering missing:\n{out}");
}
