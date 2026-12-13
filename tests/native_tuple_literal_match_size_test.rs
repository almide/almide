use std::io::Read;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

const GUARD: Duration = Duration::from_secs(150);

fn program(rows: usize) -> String {
    let mut s = String::from("fn next_state(state: String, ev: String) -> String? =\n  match (state, ev) {\n");
    for i in 1..=rows {
        s.push_str(&format!("    (\"s{i}\", \"e{i}\") => some(\"t{i}\"),\n"));
    }
    s.push_str("    (s, \"echo\") => some(s + \"!\"),\n");
    s.push_str("    (s, e) if s == e => some(\"same\"),\n");
    s.push_str("    _ => none,\n  }\n\n");
    s.push_str(&format!(
        "test \"rows\" {{\n  assert_eq(next_state(\"s1\", \"e1\"), some(\"t1\"))\n  assert_eq(next_state(\"s{rows}\", \"e{rows}\"), some(\"t{rows}\"))\n  assert_eq(next_state(\"s1\", \"e2\"), none)\n  assert_eq(next_state(\"q\", \"echo\"), some(\"q!\"))\n  assert_eq(next_state(\"z\", \"z\"), some(\"same\"))\n  assert_eq(next_state(\"z\", \"y\"), none)\n}}\n"
    ));
    s
}

#[test]
fn a_string_tuple_literal_match_renders_natively_in_linear_size() {
    let dir = std::env::temp_dir().join(format!("almide-tuple-literal-match-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("rows_test.almd");
    std::fs::write(&src, program(12)).unwrap();
    let mut child = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["test", "--target", "rust"])
        .arg(&src)
        .env("ALMIDE_VERIFIED_DEBUG", "1")
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn almide");
    let mut out = child.stdout.take().unwrap();
    let mut err = child.stderr.take().unwrap();
    let out = std::thread::spawn(move || {
        let mut t = String::new();
        let _ = out.read_to_string(&mut t);
        t
    });
    let err = std::thread::spawn(move || {
        let mut t = String::new();
        let _ = err.read_to_string(&mut t);
        t
    });
    let start = Instant::now();
    let status = loop {
        if let Some(s) = child.try_wait().expect("wait") {
            break s;
        }
        if start.elapsed() > GUARD {
            let _ = child.kill();
            let _ = child.wait();
            panic!("`almide test --target rust` on a 12-row tuple literal match ran past the {GUARD:?} hang guard");
        }
        std::thread::sleep(Duration::from_millis(50));
    };
    let (out, err) = (out.join().unwrap(), err.join().unwrap());
    assert!(status.success(), "native test lane failed:\n{out}\n{err}");
    assert!(err.contains("native: v1 trust-spine render (test harness)") && !err.contains("walled"), "not the certified render:\n{err}");
    let _ = std::fs::remove_dir_all(&dir);
}
