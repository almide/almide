use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime")
        .arg("--version")
        .output()
        .is_ok_and(|o| o.status.success())
}

const PROGRAM: &str = r#"import io

effect fn main() -> Unit = {
  let a = (io.read_line() ?? "")
  let b = io.read_line() ?? "NONE"
  let c = (io.read_line() ?? "")
  let rest = io.read_all()
  println("[${a}] [${b}] [${c}] [${rest}] ${int.to_string(string.len(a))} ${int.to_string(string.len(rest))}")
}
"#;

enum Input<'a> {
    Bytes(&'a [u8]),
    Dir,
}

fn run(cmd: &mut Command, input: &Input<'_>) -> (i32, String, String) {
    cmd.stdout(Stdio::piped()).stderr(Stdio::piped());
    let out = match input {
        Input::Bytes(b) => {
            let mut child = cmd.stdin(Stdio::piped()).spawn().expect("spawn");
            child
                .stdin
                .take()
                .expect("stdin")
                .write_all(b)
                .expect("write stdin");
            child.wait_with_output().expect("wait")
        }
        Input::Dir => {
            let dir = std::fs::File::open(std::env::temp_dir()).expect("open a directory as stdin");
            cmd.stdin(Stdio::from(dir)).output().expect("run")
        }
    };
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8(out.stdout).expect("stdout must be valid UTF-8 on every leg"),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

fn legs(dir: &Path, input: &Input<'_>) -> Vec<(&'static str, i32, String, String)> {
    let file = dir.join("main.almd");
    let mut v = Vec::new();
    let (c, o, e) = run(
        Command::new(almide())
            .arg("run")
            .arg(&file)
            .current_dir(dir),
        input,
    );
    v.push(("native", c, o, e));
    let (c, o, e) = run(
        Command::new(almide())
            .args(["run"])
            .arg(&file)
            .args(["--target", "wasm"])
            .current_dir(dir),
        input,
    );
    v.push(("embedded", c, o, e));
    if wasmtime_available() {
        let wasm = dir.join("main.wasm");
        let b = Command::new(almide())
            .arg("build")
            .arg(&file)
            .args(["--target", "wasm", "-o"])
            .arg(&wasm)
            .current_dir(dir)
            .output()
            .expect("build");
        assert!(
            b.status.success(),
            "stock build failed: {}",
            String::from_utf8_lossy(&b.stderr)
        );
        let (c, o, e) = run(Command::new("wasmtime").arg(&wasm).current_dir(dir), input);
        v.push(("stock", c, o, e));
    } else {
        eprintln!("SKIP stock leg: wasmtime not on PATH");
    }
    v
}

const CASES: &[(&[u8], &str)] = &[
    (b"abc\xffdef", "[abc\u{FFFD}def] [NONE] [] [] 7 0\n"),
    (b"ab\xffc\nsecond", "[ab\u{FFFD}c] [second] [] [] 4 0\n"),
    (
        b"ab\xe3\x81\ncd\xf0\x9f\x98\r\n\xed\xa0\x80x\xc0\xaf\n\xe3\x81",
        "[ab\u{FFFD}] [cd\u{FFFD}] [\u{FFFD}\u{FFFD}\u{FFFD}x\u{FFFD}\u{FFFD}] [\u{FFFD}] 3 1\n",
    ),
    (
        b"x\r\r\n\xff\n\n\x80\x80\xf4\x90\x80\x80",
        "[x] [\u{FFFD}] [] [\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}\u{FFFD}] 1 6\n",
    ),
    (
        "é\n日本\n😀\nrest".as_bytes(),
        "[é] [日本] [😀] [rest] 1 4\n",
    ),
];

#[test]
fn invalid_utf8_stdin_decodes_lossily_on_every_leg() {
    let dir = tempfile::Builder::new()
        .prefix("t4142")
        .tempdir()
        .expect("tempdir");
    std::fs::write(dir.path().join("main.almd"), PROGRAM).expect("write");
    for (input, want) in CASES {
        for (leg, code, out, err) in legs(dir.path(), &Input::Bytes(input)) {
            assert_eq!(code, 0, "{leg}: exit for stdin {input:?}\n{err}");
            assert_eq!(&out, want, "{leg}: stdout for stdin {input:?}");
        }
    }
}

#[test]
fn a_read_error_ends_stdin_on_every_leg() {
    let dir = tempfile::Builder::new()
        .prefix("t4142d")
        .tempdir()
        .expect("tempdir");
    std::fs::write(dir.path().join("main.almd"), PROGRAM).expect("write");
    for (leg, code, out, err) in legs(dir.path(), &Input::Dir) {
        assert_eq!(code, 0, "{leg}: exit with a directory as stdin\n{err}");
        assert_eq!(
            out, "[] [NONE] [] [] 0 0\n",
            "{leg}: stdout with a directory as stdin"
        );
    }
}
