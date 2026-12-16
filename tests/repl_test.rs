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

fn answers(session: &str, expected: &str) {
    if Command::new(almide_bin()).arg("--version").output().is_err() {
        return;
    }
    let (out, _) = repl(session);
    assert_eq!(out, expected, "session:\n{session}");
}

#[test]
fn a_pasted_program_runs_as_its_file_does() {
    answers(
        "// FizzBuzz\nfn main() -> Unit =\n  for i in 1...5 {\n    if i % 5 == 0 then println(\"Buzz\")\n    else if i % 3 == 0 then println(\"Fizz\")\n    else println(int.to_string(i))\n  }\n1 + 1\n:q\n",
        "1\n2\nFizz\n4\nBuzz\n2\n",
    );
}

#[test]
fn an_open_input_is_read_to_its_end() {
    answers(
        "type Shape =\n  | Circle(Int)\n  | Dot\n\nfn area(s: Shape) -> Int = match s {\n  Circle(r) => r * r,\n\n  Dot => 0,\n}\narea(Circle(3))\nlet t = \"\"\"\na\nb\n\"\"\"\nstring.len(t)\n[1, 2]\n  |> list.map((x) => x * 2)\n1 +\n2\n:q\n",
        "9\n3\n[2, 4]\n3\n",
    );
}

#[test]
fn a_unit_expression_runs_without_an_answer() {
    answers("println(\"hi\")\nif 1 > 2 then println(\"yes\")\nelse println(\"no\")\n:q\n", "hi\nno\n");
}

#[test]
fn a_command_drops_an_input_left_open() {
    answers("fn f() -> Int = {\n:clear\n1 + 2\n:q\n", "Session cleared.\n3\n");
}
