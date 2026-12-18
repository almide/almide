//! The cost rows of the three reads (#5509 §7), held on the wasm a program
//! builds to: a `get_int` asks one room question and makes no Option; reads
//! of a span cut once ask none of their own.

use std::path::Path;
use std::process::Command;

use wasmparser::Operator as Op;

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

fn tool_available() -> bool {
    Command::new(almide_bin()).arg("--version").output().is_ok()
}

const MARK: i64 = 770_001_337;

#[derive(Debug, PartialEq, Eq)]
struct Seen {
    /// `i32.load offset=4`: a block's length, read for a room question.
    length_reads: usize,
    /// Loads of the bytes themselves, 8 bytes or fewer.
    loads: usize,
}

/// The function of `source` that holds MARK, counted.
fn seen(source: &str) -> Seen {
    let tmp = tempfile::Builder::new().prefix("almide-three-reads-").tempdir().unwrap();
    let src = tmp.path().join("main.almd");
    let out = tmp.path().join("out.wasm");
    std::fs::write(&src, source).unwrap();
    let built = Command::new(almide_bin())
        .current_dir(tmp.path())
        .args(["build", "main.almd", "--target", "wasm", "-o"])
        .arg(&out)
        .output()
        .expect("failed to spawn almide");
    assert!(built.status.success(), "wasm build failed:\n{}\n{source}", String::from_utf8_lossy(&built.stderr));
    let bytes = std::fs::read(&out).unwrap();
    let mut found = Vec::new();
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        let wasmparser::Payload::CodeSectionEntry(body) = payload.expect("valid module") else { continue };
        let ops: Vec<Op<'_>> = body.get_operators_reader().expect("operators").into_iter().map(|op| op.expect("operator")).collect();
        if !ops.iter().any(|op| matches!(op, Op::I64Const { value } if *value == MARK)) {
            continue;
        }
        let mut s = Seen { length_reads: 0, loads: 0 };
        for op in &ops {
            match op {
                Op::I32Load { memarg } if memarg.offset == 4 => s.length_reads += 1,
                Op::I64Load { .. } | Op::I64Load32U { .. } | Op::I64Load32S { .. } | Op::I64Load16U { .. } | Op::I64Load16S { .. } => s.loads += 1,
                _ => {}
            }
        }
        found.push(s);
    }
    assert_eq!(found.len(), 1, "one body holds the mark: {found:?}\n{source}");
    found.remove(0)
}

fn program(params: &str, body: &str) -> String {
    format!(
        "fn probe({params}) -> Int = {{\n  var h = {MARK}\n{body}  h\n}}\n\neffect fn main() -> Unit = {{\n  var b = bytes.buf(64)\n  bytes.put_int(b, 4, 9, U32Le)\n  println(\"${{probe(b, 4)}}\")\n}}\n"
    )
}

#[test]
fn a_get_int_asks_one_room_question_per_read() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let body = "  h = h + bytes.get_int(b, p, U32Le)\n  h = h + bytes.get_int(b, p + 4, U32Le)\n  h = h + bytes.get_int(b, p + 8, I64Le)\n";
    let s = seen(&program("b: Span, p: Int", body));
    assert_eq!(s, Seen { length_reads: 3, loads: 3 }, "three reads, each with its question and its load");
}

#[test]
fn reads_of_a_span_ask_no_question_of_their_own() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let body = "  let s = bytes.span(b, p, 16)\n  h = h + bytes.get_int(s, 0, U32Le)\n  h = h + bytes.get_int(s, 4, U32Le)\n  h = h + bytes.get_int(s, 8, I64Le)\n";
    let s = seen(&program("b: Span, p: Int", body));
    assert_eq!(s, Seen { length_reads: 0, loads: 3 }, "the cut is checked once, in bytes.__cut; the three reads load and ask nothing");
}

#[test]
fn a_span_cut_from_a_buf_is_read_the_same_way() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let body = "  let s = bytes.span(b, p, 8)\n  h = h + bytes.get_int(s, 0, U16Le) + bytes.get_int(s, 2, I16Le) + bytes.get_int(s, 4, U32Le)\n";
    let s = seen(&program("mut b: Buf, p: Int", body));
    assert_eq!(s, Seen { length_reads: 0, loads: 3 });
}
