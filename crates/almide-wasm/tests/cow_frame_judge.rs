mod harness;
use harness::run_wasm;

fn emit(name: &str, src: &str) -> Vec<u8> {
    let ir = almide_spine::s5::lower_to_ir(&format!("{name}.almd"), src).expect("lowers");
    almide_wasm::emit_program(&ir).expect("emits")
}

fn check(name: &str, src: &str, expected: &str) {
    let run = run_wasm(&emit(name, src)).expect("runs");
    assert_eq!(run.exit, 0, "{name}: wasm exited {}: {}", run.exit, run.stderr);
    let interp = almide_spine::s5::run_file(&format!("{name}.almd"), src).expect("interp runs");
    assert_eq!(interp.exit, 0, "{name}: oracle run failed: {}", interp.stderr);
    assert_eq!(run.stdout, interp.stdout, "{name}: wasm and the interpreter disagree");
    assert_eq!(run.stdout, expected, "{name}: both legs agree on the wrong text");
}

#[test]
fn an_alias_in_the_caller_keeps_its_bytes() {
    check(
        "frame_alias_caller",
        r#"fn header(mut out: Buf, v: Int) -> Unit = {
  bytes.put_int(out, 0, v, U8)
  bytes.put_int(out, 1, v * 257, U16Le)
  out[3] = v + 1
  bytes.copy_within(out, 0, 2, 4)
}

fn fill_all(mut out: Buf, src: Bytes) -> Int = {
  bytes.fill(out, 3)
  bytes.copy_from(out, src, 1, 0, 2)
  bytes.len(out)
}

fn main() -> Unit = {
  var a = bytes.buf(6)
  let b = bytes.copy(a)
  header(a, 5)
  var c = bytes.buf(4)
  let d = bytes.copy(c)
  let n = fill_all(c, bytes.from_list([8, 9]))
  println("${bytes.to_list(b)} ${bytes.to_list(a)} ${bytes.to_list(d)} ${n} ${bytes.to_list(c)}")
}
"#,
        "[0, 0, 0, 0, 0, 0] [5, 5, 5, 6, 5, 5] [0, 0, 0, 0] 4 [3, 8, 9, 3]\n",
    );
}

#[test]
fn a_share_inside_the_frame_is_not_written_through() {
    check(
        "frame_alias_inside",
        r#"fn snap_mid(mut out: Buf, v: Int) -> Bytes = {
  bytes.put_int(out, 0, v, U8)
  let mid = bytes.copy(out)
  bytes.put_int(out, 1, v, U8)
  bytes.freeze(mid)
}

fn pair(mut out: Buf) -> (Bytes, Int) = {
  bytes.put_int(out, 0, 1, U8)
  (bytes.to_bytes(out), {
    bytes.put_int(out, 1, 2, U8)
    5
  })
}

fn main() -> Unit = {
  var a = bytes.buf(2)
  let m = snap_mid(a, 7)
  var b = bytes.buf(2)
  let (first, five) = pair(b)
  println("${bytes.to_list(m)} ${bytes.to_list(a)} ${bytes.to_list(first)} ${five} ${bytes.to_list(b)}")
}
"#,
        "[7, 0] [7, 7] [1, 0] 5 [1, 2]\n",
    );
}

#[test]
fn a_frame_that_answers_its_own_buffer() {
    check(
        "frame_answers_buffer",
        r#"fn both(mut out: Buf) -> Bytes = {
  bytes.put_int(out, 0, 1, U8)
  bytes.put_int(out, 1, 2, U8)
  bytes.to_bytes(out)
}

fn early(mut out: Buf, stop: Bool) -> Bytes = {
  bytes.put_int(out, 0, 4, U8)
  guard not stop else bytes.to_bytes(out)
  bytes.put_int(out, 1, 5, U8)
  bytes.put_int(out, 2, 6, U8)
  bytes.to_bytes(out)
}

fn main() -> Unit = {
  var a = bytes.buf(2)
  let r = both(a)
  bytes.put_int(a, 0, 99, U8)
  var b = bytes.buf(3)
  let s = early(b, true)
  bytes.put_int(b, 2, 77, U8)
  var c = bytes.buf(3)
  let t = early(c, false)
  bytes.put_int(c, 0, 88, U8)
  println("${bytes.to_list(r)} ${bytes.to_list(a)} ${bytes.to_list(s)} ${bytes.to_list(b)} ${bytes.to_list(t)} ${bytes.to_list(c)}")
}
"#,
        "[1, 2] [99, 2] [4, 0, 0] [4, 0, 77] [4, 5, 6] [88, 5, 6]\n",
    );
}

#[test]
fn stores_behind_a_branch_or_in_a_loop_land_in_the_callers_copy() {
    check(
        "frame_uncertain_stores",
        r#"fn mark(mut out: Buf, n: Int) -> Unit = {
  var i = 0
  while i < n {
    if i % 2 == 0 then bytes.put_int(out, i, i + 1, U8) else ()
    if i % 3 == 0 then { out[i] = 9 } else ()
    i = i + 1
  }
}

fn maybe(mut out: Buf, go: Bool) -> Int = {
  if go then {
    bytes.put_int(out, 0, 513, U16Le)
    bytes.put_int(out, 2, 7, U8)
  } else ()
  bytes.len(out)
}

fn main() -> Unit = {
  var a = bytes.buf(6)
  let b = bytes.copy(a)
  mark(a, 6)
  var c = bytes.buf(3)
  let d = bytes.copy(c)
  let n = maybe(c, false)
  let e = bytes.copy(c)
  let m = maybe(c, true)
  println("${bytes.to_list(b)} ${bytes.to_list(a)} ${bytes.to_list(d)} ${n} ${bytes.to_list(e)} ${m} ${bytes.to_list(c)}")
}
"#,
        "[0, 0, 0, 0, 0, 0] [9, 0, 3, 9, 5, 0] [0, 0, 0] 3 [0, 0, 0] 3 [1, 2, 7]\n",
    );
}

#[test]
fn a_share_inside_a_loop_of_the_frame_is_not_written_through() {
    check(
        "frame_uncertain_share",
        r#"fn snaps(mut out: Buf, n: Int) -> List[Bytes] = {
  var kept: List[Bytes] = []
  var i = 0
  while i < n {
    bytes.put_int(out, i, i + 1, U8)
    kept = kept + [bytes.to_bytes(out)]
    i = i + 1
  }
  kept
}

fn main() -> Unit = {
  var a = bytes.buf(3)
  let shots = snaps(a, 3)
  println("${list.map(shots, (x) => bytes.to_list(x))} ${bytes.to_list(a)}")
}
"#,
        "[[1, 0, 0], [1, 2, 0], [1, 2, 3]] [1, 2, 3]\n",
    );
}

#[test]
fn a_store_in_a_loop_of_the_frame_brings_no_judge() {
    let writer = |stores: usize| {
        let body: String = (0..stores).map(|k| format!("    if i % {} == 0 then {{ out[i] = v + {k} }} else ()\n", k + 2)).collect();
        format!(
            r#"fn write(mut out: Buf, v: Int) -> Int = {{
  var i = 0
  while i < 8 {{
{body}    i = i + 1
  }}
  v
}}

fn main() -> Unit = {{
  var a = bytes.buf(8)
  let n = write(a, 3)
  println("${{n}} ${{bytes.to_list(a)}}")
}}
"#
        )
    };
    // A Buf has no second name (E132), so no store is behind a share: a
    // store in the loop brings no shared-block test.
    let count = |stores| shared_tests(&emit("frame_judge_loop_count", &writer(stores)));
    assert_eq!((count(4) - count(3), count(5) - count(4)), (0, 0), "a store in the loop brings a shared-block test");
    check("frame_judge_loop_count", &writer(3), "3 [5, 0, 3, 4, 5, 0, 4, 0]\n");
}

/// The shared-block tests in the module: a load of a block's count compared
/// against 1 (`emit_is_shared`), the test a judge stands behind.
fn shared_tests(bytes: &[u8]) -> usize {
    use wasmparser::Operator as Op;
    let mut n = 0;
    for part in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = part.expect("the module parses") {
            let ops: Vec<Op<'_>> =
                body.get_operators_reader().expect("the body reads").into_iter().map(|op| op.expect("an operator")).collect();
            n += ops.windows(3).filter(|w| matches!(w, [Op::I32Load { .. }, Op::I32Const { value: 1 }, Op::I32GtU])).count();
        }
    }
    n
}

#[test]
fn one_more_store_adds_no_judge() {
    let writer = |stores: usize| {
        let body: String = (0..stores).map(|k| format!("  out[{k}] = v + {k}\n")).collect();
        format!(
            r#"fn write(mut out: Buf, v: Int) -> Int = {{
{body}  v
}}

fn main() -> Unit = {{
  var a = bytes.buf(8)
  let n = write(a, 3)
  println("${{n}} ${{bytes.to_list(a)}}")
}}
"#
        )
    };
    // A Buf has no second name (E132), so no store is behind a share: a
    // store in a straight-line writer brings no shared-block test.
    let count = |stores| shared_tests(&emit("frame_judge_count", &writer(stores)));
    assert_eq!((count(4) - count(3), count(5) - count(4)), (0, 0), "a store in a straight-line writer brings a shared-block test");
    check("frame_judge_count", &writer(4), "3 [3, 4, 5, 6, 0, 0, 0, 0]\n");
}

/// The count above sees a shared-block test where one is emitted: a list,
/// which can have a second name, still has one at its writes.
#[test]
fn the_shared_block_count_sees_a_list_write() {
    let src = r#"fn main() -> Unit = {
  var xs = [0, 0, 0, 0]
  let ys = xs
  xs[0] = 1
  xs[1] = 2
  println("${xs} ${ys}")
}
"#;
    assert!(shared_tests(&emit("frame_judge_list", src)) > 0, "no shared-block test found at a list write");
    check("frame_judge_list", src, "[1, 2, 0, 0] [0, 0, 0, 0]\n");
}
