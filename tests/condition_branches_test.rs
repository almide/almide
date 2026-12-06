use std::path::Path;
use std::process::Command;

use wasmparser::{BlockType, Operator as Op, ValType};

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

const MARK: i64 = 770_002_227;

const TAIL: &str = "effect fn main() -> Unit = {\n\
      println(\"${scan(40, 7)}\")\n\
    }\n";

fn program(body: &str) -> String {
    format!("fn scan(n: Int, q: Int) -> Int = {{\n  var h = {MARK}\n  var p = 0\n{body}  h\n}}\n{TAIL}")
}

#[derive(Debug, PartialEq, Eq)]
struct Shape {
    value_ifs: usize,
    unit_ifs: usize,
    loop_exits: usize,
}

fn shape(source: &str) -> Shape {
    let tmp = tempfile::Builder::new().prefix("almide-condition-branches-").tempdir().unwrap();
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
        let mut open: Vec<bool> = Vec::new();
        let mut seen = Shape { value_ifs: 0, unit_ifs: 0, loop_exits: 0 };
        for op in &ops {
            match op {
                Op::Loop { .. } => open.push(true),
                Op::Block { .. } => open.push(false),
                Op::If { blockty } => {
                    match blockty {
                        BlockType::Type(ValType::I32) => seen.value_ifs += 1,
                        BlockType::Empty => seen.unit_ifs += 1,
                        _ => {}
                    }
                    open.push(false);
                }
                Op::End => {
                    open.pop();
                }
                Op::BrIf { relative_depth: 1 } if open.last() == Some(&true) => seen.loop_exits += 1,
                _ => {}
            }
        }
        found.push(seen);
    }
    assert!(!found.is_empty(), "no body holds the mark:\n{source}");
    assert!(found.windows(2).all(|w| w[0] == w[1]), "the bodies that hold the mark differ: {found:?}");
    found.remove(0)
}

const STEP: &str = "    h = h + p\n    p = p + 1\n";

#[test]
fn a_while_head_tests_each_conjunct_on_its_own() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let one = shape(&program(&format!("  while p < n {{\n{STEP}  }}\n")));
    assert_eq!(one, Shape { value_ifs: 0, unit_ifs: 0, loop_exits: 1 });
    let three = shape(&program(&format!("  while p < n and h != 5 and p * 3 != q {{\n{STEP}  }}\n")));
    assert_eq!(three, Shape { value_ifs: 0, unit_ifs: 0, loop_exits: 3 });
    let grouped = shape(&program(&format!("  while p < n and (h != 5 and p * 3 != q) {{\n{STEP}  }}\n")));
    assert_eq!(grouped, three);
}

#[test]
fn an_if_without_an_else_nests_one_if_per_conjunct() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let one = shape(&program("  while p < n {\n    if p != 3 then { h = h + p } else ()\n    p = p + 1\n  }\n"));
    assert_eq!(one, Shape { value_ifs: 0, unit_ifs: 1, loop_exits: 1 });
    let three = shape(&program(
        "  while p < n {\n    if p != 3 and h != 5 and p * 3 != q then { h = h + p } else ()\n    p = p + 1\n  }\n",
    ));
    assert_eq!(three, Shape { value_ifs: 0, unit_ifs: 3, loop_exits: 1 });
}

#[test]
fn a_guard_that_returns_a_literal_leaves_once_per_conjunct() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let walk = format!("  while p < n {{\n{STEP}  }}\n");
    let one = shape(&program(&format!("  guard n > 0 else -1\n{walk}")));
    assert_eq!(one, Shape { value_ifs: 0, unit_ifs: 1, loop_exits: 1 });
    let three = shape(&program(&format!("  guard n > 0 and q > 0 and n != q else -1\n{walk}")));
    assert_eq!(three, Shape { value_ifs: 0, unit_ifs: 3, loop_exits: 1 });
    let computed = shape(&program(&format!("  guard n > 0 and q > 0 and n != q else h + n\n{walk}")));
    assert_eq!(computed, Shape { value_ifs: 2, unit_ifs: 1, loop_exits: 1 });
}

#[test]
fn the_other_positions_keep_the_value_form() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let either = shape(&program(&format!("  while p < n or h < 3 {{\n{STEP}  }}\n")));
    assert_eq!(either, Shape { value_ifs: 1, unit_ifs: 0, loop_exits: 1 });
    let inside = shape(&program(&format!("  while p < n and (h != 5 or p * 3 != q) {{\n{STEP}  }}\n")));
    assert_eq!(inside, Shape { value_ifs: 1, unit_ifs: 0, loop_exits: 2 });
    let with_else = shape(&program(
        "  while p < n {\n    if p != 3 and h != 5 then { h = h + p } else { h = h - 1 }\n    p = p + 1\n  }\n",
    ));
    assert_eq!(with_else, Shape { value_ifs: 1, unit_ifs: 1, loop_exits: 1 });
    let bound = shape(&program(
        "  while p < n {\n    let both = p != 3 and h != 5\n    if both then { h = h + p } else ()\n    p = p + 1\n  }\n",
    ));
    assert_eq!(bound, Shape { value_ifs: 1, unit_ifs: 1, loop_exits: 1 });
}
