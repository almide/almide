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

const MARK: i64 = 770_001_113;

const HEAD: &str = "fn peek(b: Span, p: Int) -> Int = if p > 3 then peek(b, p - 4) else p + (bytes.get(b, p) ?? 0)
fn grow(mut b: Buf, v: Int) -> Unit = bytes.push(b, v)
";

const TAIL: &str = "effect fn main() -> Unit = {\n\
      var b = bytes.buf(40)\n\
      println(\"${scan(b, 40)}\")\n\
    }\n";

fn program(body: &str) -> String {
    format!(
        "{HEAD}fn scan(mut b: Buf, n: Int) -> Int = {{\n  var h = {MARK}\n  var p = -3\n  while p < n {{\n{body}    p = p + 1\n  }}\n  h\n}}\n{TAIL}"
    )
}

#[derive(Debug, PartialEq, Eq, Clone)]
struct InLoops {
    length_reads: usize,
    limit_tests: usize,
    span_tests: usize,
}

fn scan_loops(source: &str) -> InLoops {
    let tmp = tempfile::Builder::new().prefix("almide-room-limit-").tempdir().unwrap();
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
        let mut seen = InLoops { length_reads: 0, limit_tests: 0, span_tests: 0 };
        for (k, op) in ops.iter().enumerate() {
            match op {
                Op::Loop { .. } => open.push(true),
                Op::Block { .. } | Op::If { .. } => open.push(false),
                Op::End => {
                    open.pop();
                }
                _ => {}
            }
            if !open.contains(&true) {
                continue;
            }
            match op {
                Op::I32Load { memarg } if memarg.offset == 4 => seen.length_reads += 1,
                Op::I64LtU => seen.limit_tests += 1,
                Op::I64ShrU if matches!(ops.get(k.wrapping_sub(1)), Some(Op::I64Const { value: 32 })) => seen.span_tests += 1,
                _ => {}
            }
        }
        found.push(seen);
    }
    assert!(!found.is_empty(), "no body holds the mark");
    assert!(found.windows(2).all(|w| w[0] == w[1]), "the bodies that hold the mark differ: {found:?}");
    found.remove(0)
}

const READS: &str = "    h = h + (bytes.try_get_int(b, p, U16Le) ?? -3)\n\
    h = h + (bytes.try_get_int(b, p, U32Be) ?? -3)\n\
    h = h + (bytes.try_get_int(b, p, I64Le) ?? -3)\n\
    h = h + (bytes.get(b, p) ?? -3)\n";

#[test]
fn a_loop_that_only_reads_a_buffer_tests_each_window_against_a_limit() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    assert_eq!(scan_loops(&program(READS)), InLoops { length_reads: 0, limit_tests: 4, span_tests: 0 });
}

#[test]
fn a_buffer_handed_to_a_reading_fn_keeps_its_limits() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let body = format!("{READS}    h = h + peek(b, p)\n");
    assert_eq!(scan_loops(&program(&body)), InLoops { length_reads: 0, limit_tests: 4, span_tests: 0 });
}

#[test]
fn checked_writes_in_a_loop_test_against_a_limit() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let body = "    if p >= 0 and p + 8 <= n then {\n\
          bytes.put_int(b, p, h, U16Le)\n\
          bytes.put_int(b, p, h, U32Be)\n\
          bytes.put_int(b, p, h, I64Le)\n\
        } else ()\n\
        bytes.__set_u32_le(b, p, h)\n";
    assert_eq!(scan_loops(&program(body)), InLoops { length_reads: 0, limit_tests: 4, span_tests: 0 });
}

#[test]
fn a_loop_that_can_resize_the_buffer_reads_its_length_at_each_test() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let reads = "    h = h + (bytes.try_get_int(b, p, U16Le) ?? -3)\n\
    h = h + (bytes.try_get_int(b, p, U32Be) ?? -3)\n\
    h = h + (bytes.try_get_int(b, p, I64Le) ?? -3)\n";
    let resizes = [
        "    bytes.push(b, 1)\n",
        "    grow(b, 1)\n",
        "    b = bytes.thaw(bytes.slice(b, 0, bytes.len(b) - 1))\n",
        "    b = bytes.thaw(bytes.take(b, bytes.len(b) - 1))\n",
        "    h = h + list.len(list.map([p], (k) => bytes.len(b) + k))\n",
    ];
    for resize in resizes {
        let seen = scan_loops(&program(&format!("{reads}{resize}")));
        assert!(seen.span_tests >= 3 && seen.length_reads >= 3, "after {resize}: {seen:?}");
    }
}

#[test]
fn an_inner_loop_uses_the_limit_its_outer_loop_read() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let body = "    for k in 0..<3 {\n\
          h = h + (bytes.try_get_int(b, p + k, U32Le) ?? -3)\n\
        }\n\
        h = h + (bytes.try_get_int(b, p, U32Le) ?? -3)\n";
    let seen = scan_loops(&program(body));
    assert!(seen.length_reads == 0 && seen.limit_tests >= 2 && seen.span_tests == 0, "{seen:?}");
    let inner_grows = "    for k in 0..<3 {\n\
          h = h + (bytes.try_get_int(b, p + k, U32Le) ?? -3)\n\
          bytes.push(b, k)\n\
        }\n\
        h = h + (bytes.try_get_int(b, p, U32Le) ?? -3)\n";
    let seen = scan_loops(&program(inner_grows));
    assert!(seen.span_tests >= 2 && seen.length_reads >= 2, "{seen:?}");
}

#[test]
fn a_literal_length_copy_in_a_loop_tests_both_windows_against_limits() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let copy = "    bytes.copy_within(b, p, p + 16, p + 3)\n";
    let plain = scan_loops(&program(copy));
    let grown = scan_loops(&program(&format!("{copy}    grow(b, 1)\n")));
    assert_eq!(plain.limit_tests, grown.limit_tests + 2, "{plain:?} {grown:?}");
    assert_eq!(plain.length_reads + 2, grown.length_reads, "{plain:?} {grown:?}");
}

fn ops_in_loops(source: &str) -> Vec<String> {
    let tmp = tempfile::Builder::new().prefix("almide-room-limit-").tempdir().unwrap();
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
    for payload in wasmparser::Parser::new(0).parse_all(&bytes) {
        let wasmparser::Payload::CodeSectionEntry(body) = payload.expect("valid module") else { continue };
        let ops: Vec<Op<'_>> = body.get_operators_reader().expect("operators").into_iter().map(|op| op.expect("operator")).collect();
        if !ops.iter().any(|op| matches!(op, Op::I64Const { value } if *value == MARK)) {
            continue;
        }
        let mut open: Vec<bool> = Vec::new();
        let mut seen = Vec::new();
        for op in &ops {
            match op {
                Op::Loop { .. } => open.push(true),
                Op::Block { .. } | Op::If { .. } => open.push(false),
                Op::End => {
                    open.pop();
                }
                _ => {}
            }
            if open.contains(&true) {
                seen.push(format!("{op:?}"));
            }
        }
        return seen;
    }
    panic!("no body holds the mark");
}

#[test]
fn each_limit_test_of_a_literal_length_copy_feeds_a_branch_of_its_own() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let ops = ops_in_loops(&program("    bytes.copy_within(b, p, p + 16, p + 3)\n"));
    let branched = ops.windows(3).filter(|w| w[0].starts_with("I64LtU") && w[1].starts_with("I32Eqz") && w[2].starts_with("BrIf")).count();
    assert_eq!(branched, 2, "{ops:?}");
}

#[test]
fn a_store_whose_value_reads_the_window_it_writes_tests_that_window_once() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let same = scan_loops(&program("    bytes.put_int(b, p, (bytes.try_get_int(b, p, U32Le) ?? 0) + 1, U32Le)\n"));
    let wider = scan_loops(&program("    bytes.put_int(b, p, (bytes.try_get_int(b, p, I64Le) ?? 0) + 1, U32Le)\n"));
    let elsewhere = scan_loops(&program("    let q = p + 1\n    bytes.put_int(b, p, (bytes.try_get_int(b, q, U32Le) ?? 0) + 1, U32Le)\n"));
    assert_eq!(same.limit_tests, 1, "{same:?}");
    assert_eq!(wider.limit_tests, 2, "{wider:?}");
    assert_eq!(elsewhere.limit_tests, 2, "{elsewhere:?}");
}

fn floored(floor: i64, before: &str, body: &str) -> String {
    format!(
        "{HEAD}fn scan(mut b: Buf, n: Int) -> Int = {{\n  guard bytes.len(b) >= {floor} else -1\n{before}  var h = {MARK}\n  var p = 0\n  while p < n {{\n{body}    p = p + 1\n  }}\n  h\n}}\n{TAIL}"
    )
}

const MASKED: &str = "    h = h + (bytes.try_get_int(b, int.band(p, 28), U32Le) ?? -3)\n\
    h = h + (bytes.try_get_int(b, int.bshl(int.band(p, 3), 3), I64Le) ?? -3)\n\
    bytes.put_int(b, int.band(p, 30), h, U16Le)\n";

const MASKED_READ: &str = "    h = h + (bytes.try_get_int(b, int.band(p, 28), U32Le) ?? -3)\n";

#[test]
fn a_masked_access_under_a_length_floor_asks_no_room_question() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let none = InLoops { length_reads: 0, limit_tests: 0, span_tests: 0 };
    assert_eq!(scan_loops(&floored(32, "", MASKED)), none);
    assert_eq!(scan_loops(&floored(40, "", MASKED)), none);
}

#[test]
fn a_floor_one_byte_short_keeps_every_test() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    assert_eq!(scan_loops(&floored(31, "", MASKED)), InLoops { length_reads: 0, limit_tests: 3, span_tests: 0 });
}

#[test]
fn an_index_its_range_does_not_place_keeps_the_test() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let reads = [
        "    h = h + (bytes.try_get_int(b, p, U32Le) ?? -3)\n",
        "    h = h + (bytes.try_get_int(b, int.band(p, 60), U32Le) ?? -3)\n",
        "    h = h + (bytes.try_get_int(b, int.band(p, 28) - 1, U32Le) ?? -3)\n",
        "    h = h + (bytes.try_get_int(b, int.bshl(int.band(p, 28), 61), U32Le) ?? -3)\n",
        "    h = h + (bytes.try_get_int(b, int.bshr_logical(p, 0), U32Le) ?? -3)\n",
        "    h = h + (bytes.try_get_int(b, int.band(p, -4), U32Le) ?? -3)\n",
    ];
    for read in reads {
        let seen = scan_loops(&floored(40, "", read));
        assert_eq!(seen.limit_tests, 1, "{read}: {seen:?}");
    }
}

#[test]
fn a_statement_that_may_resize_the_buffer_ends_the_floor() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    for before in ["  bytes.clear(b)\n", "  grow(b, 1)\n", "  b = bytes.thaw(bytes.slice(b, 0, 8))\n", "  let _ = bytes.pop(b)\n"] {
        let seen = scan_loops(&floored(40, before, MASKED_READ));
        assert_eq!(seen.limit_tests, 1, "after {before}: {seen:?}");
    }
    for inside in ["    bytes.push(b, 1)\n", "    grow(b, 1)\n", "    let _ = bytes.pop(b)\n"] {
        let seen = scan_loops(&floored(40, "", &format!("{MASKED_READ}{inside}")));
        assert!(seen.span_tests >= 1 && seen.length_reads >= 1, "with {inside} in the loop: {seen:?}");
    }
}

#[test]
fn a_floor_made_in_an_inner_block_ends_with_the_block() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let source = format!(
        "{HEAD}fn scan(mut b: Buf, n: Int) -> Int = {{\n  if n > 3 then {{\n    guard bytes.len(b) >= 40 else -1\n  }} else ()\n  var h = {MARK}\n  var p = 0\n  while p < n {{\n{MASKED_READ}    p = p + 1\n  }}\n  h\n}}\n{TAIL}"
    );
    let seen = scan_loops(&source);
    assert_eq!(seen.limit_tests, 1, "{seen:?}");
}

#[test]
fn a_guard_that_leaves_with_the_buffer_keeps_its_floor() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let none = InLoops { length_reads: 0, limit_tests: 0, span_tests: 0 };
    assert_eq!(scan_loops(&floored(32, "  guard n >= 0 else -2\n", MASKED)), none);
    let inside = format!("{MASKED_READ}    guard h != 5 else -2\n");
    assert_eq!(scan_loops(&floored(32, "", &inside)), none);
    let reassigned = format!("{MASKED_READ}    guard h != 5 else {{\n      b = bytes.buf(2)\n      -2\n    }}\n");
    let seen = scan_loops(&floored(32, "", &reassigned));
    assert!(seen.limit_tests + seen.length_reads >= 1, "{seen:?}");
}

#[test]
fn a_read_of_known_width_places_the_index_it_feeds() {
    if !tool_available() {
        eprintln!("skip: almide binary unavailable");
        return;
    }
    let none = InLoops { length_reads: 0, limit_tests: 0, span_tests: 0 };
    let chained = |first: &str| format!("    let k = {first}\n    h = h + (bytes.get(b, k) ?? -3)\n");
    let byte = chained("bytes.get(b, int.band(p, 31)) ?? 0");
    assert_eq!(scan_loops(&floored(256, "", &byte)), none);
    assert_eq!(scan_loops(&floored(255, "", &byte)).limit_tests, 1);
    let wide = chained("bytes.try_get_int(b, int.band(p, 30), U16Le) ?? 0");
    assert_eq!(scan_loops(&floored(65536, "", &wide)), none);
    assert_eq!(scan_loops(&floored(65535, "", &wide)).limit_tests, 1);
    let signed = chained("bytes.try_get_int(b, int.band(p, 30), I16Le) ?? 0");
    assert_eq!(scan_loops(&floored(65536, "", &signed)).limit_tests, 1);
    let fallback = chained("bytes.get(b, int.band(p, 31)) ?? 300");
    assert_eq!(scan_loops(&floored(300, "", &fallback)).limit_tests, 1);
    assert_eq!(scan_loops(&floored(301, "", &fallback)), none);
    let shifted = "    h = h + (bytes.get(b, 2048 + int.bshr(h, 53)) ?? -3)\n";
    assert_eq!(scan_loops(&floored(3072, "", shifted)), none);
    assert_eq!(scan_loops(&floored(3071, "", shifted)).limit_tests, 1);
}
