//! Value semantics of a BYTE BUFFER under the per-loop-entry copy-on-write
//! judge (#3345 on `Bytes`, src/cow_hoist.rs). A loop that reaches a buffer
//! only through its in-place scalar stores (`b[i] = v`, the typed `put_*`
//! writers) and the reads that borrow it judges it once per loop entry — by
//! a flag, or before the loop when its first iteration certainly stores.
//! Each case below is a way that could let a store land in a block someone
//! else still holds. Every case runs on the wasm leg and on the interpreter
//! and pins the expected text as well, as tests/cow_hoist.rs does for lists.

mod harness;
use harness::run_wasm;

fn check(name: &str, src: &str, expected: &str) {
    let file = format!("{name}.almd");
    let ir = almide_spine::s5::lower_to_ir(&file, src).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let run = run_wasm(&bytes).expect("runs");
    assert_eq!(run.exit, 0, "{name}: wasm exited {}: {}", run.exit, run.stderr);
    let interp = almide_spine::s5::run_file(&file, src).expect("interp runs");
    assert_eq!(interp.exit, 0, "{name}: oracle run failed: {}", interp.stderr);
    assert_eq!(run.stdout, interp.stdout, "{name}: wasm and the interpreter disagree");
    assert_eq!(run.stdout, expected, "{name}: both legs agree on the wrong text");
}

/// A buffer shared BEFORE the loop, written by a typed writer that is the
/// loop's first statement (the pre-judge): the judge before the loop copies,
/// the alias keeps the old bytes, every store goes to the copy.
#[test]
fn an_alias_taken_before_a_writer_loop_keeps_its_bytes() {
    check(
        "bytes_alias_before",
        r#"fn main() -> Unit = {
  var a = bytes.zeros(8)
  let b = a
  var i = 0
  while i < 4 {
    bytes.put_u16_le(a, i * 2, 257 * (i + 1))
    i = i + 1
  }
  println("${bytes.to_list(b)}")
  println("${bytes.to_list(a)}")
}
"#,
        "[0, 0, 0, 0, 0, 0, 0, 0]\n[1, 1, 2, 2, 3, 3, 4, 4]\n",
    );
}

/// The same with the store behind a condition, so it is the FLAG that
/// judges, at the first store that runs — and with an index store and a
/// typed writer sharing that flag.
#[test]
fn a_conditional_store_judges_at_its_first_run() {
    check(
        "bytes_flag",
        r#"fn main() -> Unit = {
  var a = bytes.zeros(6)
  let b = a
  for i in 0..<6 {
    if i % 2 == 1 then {
      bytes.put_u8(a, i, 10 + i)
    } else {
      a[i] = 100 + i
    }
  }
  println("${bytes.to_list(b)}")
  println("${bytes.to_list(a)}")
}
"#,
        "[0, 0, 0, 0, 0, 0]\n[100, 11, 102, 13, 104, 15]\n",
    );
}

/// An alias taken INSIDE the loop, between stores: the scan must refuse the
/// buffer (it is read as a value there), so every store judges again.
#[test]
fn an_alias_taken_inside_the_loop_is_not_written_through() {
    check(
        "bytes_alias_inside",
        r#"fn main() -> Unit = {
  var a = bytes.zeros(3)
  var snaps: List[Bytes] = []
  for i in 0..<3 {
    bytes.put_u8(a, i, 10 + i)
    list.push(snaps, a)
  }
  for s in snaps {
    println("${bytes.to_list(s)}")
  }
}
"#,
        "[10, 0, 0]\n[10, 11, 0]\n[10, 11, 12]\n",
    );
}

/// The inner loop re-enters after the outer loop shared the buffer again:
/// its judge must run on EVERY entry, or the second entry's first store
/// would write through the snapshot.
#[test]
fn a_nested_loop_re_judges_on_every_entry() {
    check(
        "bytes_nested_reentry",
        r#"fn main() -> Unit = {
  var a = bytes.zeros(4)
  var snaps: List[Bytes] = []
  for r in 0..<3 {
    var i = 0
    while i < 4 {
      bytes.put_u8(a, i, r * 10 + i)
      i = i + 1
    }
    list.push(snaps, a)
  }
  for s in snaps {
    println("${bytes.to_list(s)}")
  }
}
"#,
        "[0, 1, 2, 3]\n[10, 11, 12, 13]\n[20, 21, 22, 23]\n",
    );
}

/// The buffer handed to a fn control does not come back from, on a path the
/// run does not take: the loop stays hoisted (nothing stores after that
/// call), and the alias taken before it still keeps its bytes.
#[test]
fn a_never_returning_call_on_a_cold_path_keeps_the_hoist_sound() {
    check(
        "bytes_cold_abort",
        r#"fn refuse(b: Bytes, at: Int) -> Unit = panic("no room at ${at} of ${bytes.len(b)}")

fn main() -> Unit = {
  var a = bytes.zeros(5)
  let b = a
  for i in 0..<5 {
    if i >= 5 then refuse(a, i) else bytes.put_u8(a, i, i + 1)
  }
  println("${bytes.to_list(b)}")
  println("${bytes.to_list(a)}")
}
"#,
        "[0, 0, 0, 0, 0]\n[1, 2, 3, 4, 5]\n",
    );
}

/// Reads through the borrowing accessors between the stores (a length, a
/// checked read with a fallback, an index read) do not un-hoist the loop
/// and see the stores made so far.
#[test]
fn borrowing_reads_between_stores_see_the_stores() {
    check(
        "bytes_reads_between",
        r#"fn main() -> Unit = {
  var a = bytes.zeros(8)
  let b = a
  var acc = 0
  for i in 0..<4 {
    bytes.put_u16_le(a, i * 2, 1000 + i)
    acc = acc + (bytes.get_u16_le(a, i * 2) ?? 0) + a[i * 2] + bytes.len(a)
  }
  println("${acc}")
  println("${bytes.to_list(b)}")
}
"#,
        // (1000 + i) + its low byte (232 + i) + the length 8, for i in 0..4
        "4972\n[0, 0, 0, 0, 0, 0, 0, 0]\n",
    );
}

/// The WINDOW stores (#5013: `copy_from` into its destination,
/// `copy_within`, `fill`) are stores of the loop too: an alias taken before
/// a loop of them keeps its bytes, and each lands in the loop's own copy.
#[test]
fn window_stores_in_a_loop_leave_an_alias_its_bytes() {
    check(
        "bytes_window_alias",
        r#"fn main() -> Unit = {
  var a = bytes.from_list([1, 2, 3, 4, 5, 6, 7, 8])
  let b = a
  let src = bytes.from_list([9, 9])
  for i in 0..<3 {
    bytes.copy_from(a, src, i * 2, 0, 2)
    bytes.copy_within(a, 0, 1, 7)
  }
  var c = bytes.zeros(3)
  let d = c
  for i in 0..<2 {
    bytes.fill(c, i + 1)
  }
  println("${bytes.to_list(b)} ${bytes.to_list(a)}")
  println("${bytes.to_list(d)} ${bytes.to_list(c)}")
}
"#,
        "[1, 2, 3, 4, 5, 6, 7, 8] [9, 9, 9, 9, 9, 9, 7, 9]\n[0, 0, 0] [2, 2, 2]\n",
    );
}

/// A window copy whose SOURCE is the destination itself: the source is only
/// borrowed, so the loop stays hoisted, and each copy reads the bytes the
/// one before it wrote.
#[test]
fn a_window_copy_from_the_buffer_itself_in_a_loop() {
    check(
        "bytes_window_self",
        r#"fn main() -> Unit = {
  var a = bytes.from_list([1, 2, 3, 4])
  let b = a
  for i in 0..<3 {
    bytes.copy_from(a, a, i + 1, i, 1)
  }
  println("${bytes.to_list(b)} ${bytes.to_list(a)}")
}
"#,
        "[1, 2, 3, 4] [1, 1, 1, 1]\n",
    );
}

/// A buffer a loop only copies FROM is never judged: shared or not, the loop
/// allocates nothing for it. Measured as the loop that never stores is,
/// below.
#[test]
fn a_buffer_a_loop_only_copies_from_is_not_copied() {
    let src = |alias: &str, other: &str| {
        format!(
            r#"fn main() -> Unit = {{
  let a = bytes.zeros(600000)
  {alias}
  var d = bytes.zeros(8)
  for i in 0..<1000 {{
    bytes.copy_from(d, a, 0, i, 8)
  }}
  println("${{bytes.len(d) + bytes.len({other})}}")
}}
"#
        )
    };
    let heap = |src: String| {
        let ir = almide_spine::s5::lower_to_ir("bytes_source_only.almd", &src).expect("lowers");
        let bytes = almide_wasm::emit_program(&ir).expect("emits");
        let run = run_wasm(&bytes).expect("runs");
        assert_eq!((run.exit, run.stdout.as_str()), (0, "600008\n"), "{}", run.stderr);
        run.heap_end.expect("the module exports __heap")
    };
    let (shared, alone) = (heap(src("let b = a", "b")), heap(src("", "a")));
    assert!(
        shared < alone + 300_000,
        "the loop copied the buffer it only read from: heap {shared} against {alone} without the alias"
    );
}

/// A loop that never stores does not copy a shared buffer: the flag form
/// judges at a store, and this loop's store is behind a condition that
/// never holds. The same program without the alias is the measure: one
/// 600 KB buffer is above the free-list ceiling, so a copy shows in the
/// watermark and is never reused.
#[test]
fn a_loop_that_never_stores_does_not_copy() {
    let src = |alias: &str, other: &str| {
        format!(
            r#"fn main() -> Unit = {{
  var a = bytes.zeros(600000)
  {alias}
  var acc = 0
  for i in 0..<1000 {{
    if i < 0 then bytes.put_u8(a, 0, 1) else ()
    acc = acc + a[i] + bytes.len({other})
  }}
  println("${{acc}}")
}}
"#
        )
    };
    let heap = |src: String| {
        let ir = almide_spine::s5::lower_to_ir("bytes_no_store.almd", &src).expect("lowers");
        let bytes = almide_wasm::emit_program(&ir).expect("emits");
        let run = run_wasm(&bytes).expect("runs");
        assert_eq!((run.exit, run.stdout.as_str()), (0, "600000000\n"), "{}", run.stderr);
        run.heap_end.expect("the module exports __heap")
    };
    let (shared, alone) = (heap(src("let b = a", "b")), heap(src("", "a")));
    assert!(
        shared < alone + 300_000,
        "the loop copied the shared buffer it never wrote: heap {shared} against {alone} without the alias"
    );
}

#[test]
fn a_byte_read_with_a_fallback_between_stores_sees_the_stores() {
    check(
        "bytes_get_or_between",
        r#"fn main() -> Unit = {
  var a = bytes.zeros(8)
  let b = a
  var acc = 0
  var i = 0
  while i < 4 {
    bytes.put_u8(a, i, 10 + i)
    acc = acc + (bytes.get(a, i) ?? 0) + (bytes.get(a, i + 100) ?? 7)
    i = i + 1
  }
  println("${acc}")
  println("${bytes.to_list(b)}")
  println("${bytes.to_list(a)}")
}
"#,
        "74\n[0, 0, 0, 0, 0, 0, 0, 0]\n[10, 11, 12, 13, 0, 0, 0, 0]\n",
    );
}

fn judges_behind_a_flag(src: &str) -> usize {
    use wasmparser::Operator as Op;
    let ir = almide_spine::s5::lower_to_ir("bytes_get_or_count.almd", src).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let mut n = 0;
    for part in wasmparser::Parser::new(0).parse_all(&bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = part.expect("the module parses") {
            let ops: Vec<Op<'_>> =
                body.get_operators_reader().expect("the body reads").into_iter().map(|op| op.expect("an operator")).collect();
            n += ops
                .windows(5)
                .filter(|w| matches!(w, [Op::LocalGet { .. }, Op::I32Eqz, Op::If { .. }, Op::LocalGet { .. }, Op::Call { .. }]))
                .count();
        }
    }
    n
}

#[test]
fn a_byte_read_with_a_fallback_keeps_the_loop_at_one_judge() {
    let writer = |stores: usize, read: &str| {
        let body: String = (0..stores).map(|k| format!("    bytes.put_u8(a, int.band(i + {k}, 7), i)\n")).collect();
        format!(
            r#"fn main() -> Unit = {{
  var a = bytes.zeros(8)
  var keep = bytes.new()
  var acc = 0
  var i = 0
  while i < 4 {{
    if acc < 0 then break
{body}    acc = acc + {read}
    i = i + 1
  }}
  println("${{acc}} ${{bytes.to_list(a)}} ${{bytes.len(keep)}}")
}}
"#
        )
    };
    let step = |read: &str| {
        let count = |stores| judges_behind_a_flag(&writer(stores, read));
        (count(3) - count(2), count(4) - count(3))
    };
    assert_eq!(step("a[i]"), (1, 1), "a store beside an index read");
    assert_eq!(step("(bytes.get(a, i) ?? 0)"), (1, 1), "a store beside a read with a fallback");
    assert_eq!(step("{\n      keep = a\n      bytes.len(keep)\n    }"), (0, 0), "a store behind a share");
}

#[test]
fn a_writer_called_with_plain_variables_judges_before_the_loop() {
    check(
        "bytes_alias_before_plain",
        r#"fn main() -> Unit = {
  var a = bytes.zeros(8)
  let b = a
  var p = 0
  var v = 513
  while p < 8 {
    bytes.put_u16_le(a, p, v)
    p = p + 2
    v = v + 514
  }
  println("${bytes.to_list(b)}")
  println("${bytes.to_list(a)}")
}
"#,
        "[0, 0, 0, 0, 0, 0, 0, 0]\n[1, 2, 3, 4, 5, 6, 7, 8]\n",
    );
}

#[test]
fn a_loop_that_certainly_stores_through_a_writer_has_no_judge_at_its_stores() {
    let writer = |stores: usize, first: &str, at: &str| {
        let body: String = (0..stores).map(|k| format!("    bytes.put_u8(a, {}, v)\n", at.replace("K", &k.to_string()))).collect();
        format!(
            r#"fn main() -> Unit = {{
  var a = bytes.zeros(8)
  var p = 0
  var v = 1
  while p < 4 {{
{first}{body}    p = p + 1
    v = v + 1
  }}
  println("${{bytes.to_list(a)}}")
}}
"#
        )
    };
    let step = |first: &str, at: &str| {
        let count = |stores| judges_behind_a_flag(&writer(stores, first, at));
        (count(2) - count(1), count(3) - count(2))
    };
    assert_eq!(step("", "p"), (0, 0), "a certain store with plain variables");
    assert_eq!(step("", "int.band(p + K, 7)"), (0, 0), "a certain store with computed arguments");
    assert_eq!(step("    if v > 99 then break\n", "p"), (1, 1), "a store behind an exit");
}

#[test]
fn a_run_of_stores_into_a_module_level_buffer_leaves_an_alias_its_bytes() {
    check(
        "bytes_global_run_alias",
        r#"var buf = bytes.zeros(8)

fn main() -> Unit = {
  let keep = buf
  bytes.put_u8(buf, 0, 1)
  bytes.put_u16_le(buf, 1, 770)
  bytes.put_u8(buf, 3, 4)
  println("${bytes.to_list(keep)}")
  println("${bytes.to_list(buf)}")
}
"#,
        "[0, 0, 0, 0, 0, 0, 0, 0]\n[1, 2, 3, 4, 0, 0, 0, 0]\n",
    );
}

#[test]
fn a_call_that_shares_the_module_level_buffer_inside_a_run_is_not_written_through() {
    check(
        "bytes_global_run_shared_by_call",
        r#"var buf = bytes.zeros(4)
var snap = bytes.zeros(0)

fn peek() -> Int = {
  snap = buf
  7
}

fn save() -> Unit = {
  snap = buf
}

fn main() -> Unit = {
  bytes.put_u8(buf, 0, 1)
  bytes.put_u8(buf, 1, peek())
  bytes.put_u8(buf, 2, 3)
  println("${bytes.to_list(snap)}")
  save()
  bytes.put_u8(buf, 3, 4)
  bytes.put_u8(buf, 0, 9)
  println("${bytes.to_list(snap)}")
  println("${bytes.to_list(buf)}")
}
"#,
        "[1, 0, 0, 0]\n[1, 7, 3, 0]\n[9, 7, 3, 4]\n",
    );
}

#[test]
fn a_run_of_stores_into_a_module_level_buffer_in_a_loop_re_judges_each_turn() {
    check(
        "bytes_global_run_loop",
        r#"var buf = bytes.zeros(4)

fn main() -> Unit = {
  var kept: List[Bytes] = []
  var i = 0
  while i < 3 {
    bytes.put_u8(buf, 0, i)
    bytes.put_u8(buf, 1, i + 10)
    kept = kept + [buf]
    i = i + 1
  }
  for k in kept {
    println("${bytes.to_list(k)}")
  }
}
"#,
        "[0, 10, 0, 0]\n[1, 11, 0, 0]\n[2, 12, 0, 0]\n",
    );
}

fn module_level_judges(src: &str) -> usize {
    use wasmparser::Operator as Op;
    let ir = almide_spine::s5::lower_to_ir("bytes_global_run_count.almd", src).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let mut n = 0;
    for part in wasmparser::Parser::new(0).parse_all(&bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = part.expect("the module parses") {
            let ops: Vec<Op<'_>> =
                body.get_operators_reader().expect("the body reads").into_iter().map(|op| op.expect("an operator")).collect();
            n += ops
                .windows(5)
                .filter(|w| matches!(w, [Op::GlobalGet { .. }, Op::Call { .. }, Op::LocalSet { .. }, Op::LocalGet { .. }, Op::GlobalSet { .. }]))
                .count();
        }
    }
    n
}

#[test]
fn a_run_of_stores_into_a_module_level_buffer_judges_once() {
    let writer = |stores: usize, between: &str| {
        let body: String = (0..stores).map(|k| format!("  bytes.put_u8(buf, {k}, x + {k})\n{between}")).collect();
        format!(
            r#"var buf = bytes.zeros(8)
var snap = bytes.zeros(0)

fn save() -> Unit = {{
  snap = buf
}}

fn fill(x: Int) -> Unit = {{
{body}}}

fn main() -> Unit = {{
  fill(1)
  save()
  println("${{bytes.to_list(buf)}} ${{bytes.len(snap)}}")
}}
"#
        )
    };
    let step = |between: &str| {
        let count = |stores| module_level_judges(&writer(stores, between));
        (count(2) - count(1), count(4) - count(2))
    };
    assert_eq!(step(""), (0, 0), "consecutive stores");
    assert_eq!(step("  save()\n"), (1, 2), "a call that reaches the buffer between the stores");
    assert_eq!(step("  snap = buf\n"), (1, 2), "the buffer shared between the stores");
}

#[test]
fn every_way_to_share_a_module_level_buffer_between_two_stores_is_seen() {
    let program = |defs: &str, pre: &str, operand: &str| {
        format!(
            r#"var buf = bytes.zeros(4)
var snap = bytes.zeros(0)

fn peek() -> Int = {{
  snap = buf
  2
}}

fn inner() -> Int = {{
  snap = buf
  1
}}

fn outer() -> Int = inner() + 1
{defs}
fn main() -> Unit = {{
{pre}  bytes.put_u8(buf, 0, 1)
  bytes.put_u8(buf, 1, {operand})
  bytes.put_u8(buf, 2, 3)
  bytes.put_u8(buf, 3, 4)
  println("${{bytes.to_list(snap)}} ${{bytes.to_list(buf)}}")
}}
"#
        )
    };
    let cases: [(&str, &str, &str, &str); 7] = [
        ("direct", "", "", "peek()"),
        ("through_another_fn", "", "", "outer()"),
        ("through_a_fn_value", "", "  let f = peek\n", "f()"),
        ("inside_an_interpolation", "", "", "string.len(\"${peek()}\") + 1"),
        ("inside_a_branch", "", "", "if bytes.len(buf) > 0 then peek() else 0"),
        ("inside_a_callback", "", "", "list.len([1, 2] |> list.map((x) => x + peek()))"),
        ("inside_a_block", "", "", "{\n    snap = buf\n    2\n  }"),
    ];
    for (name, defs, pre, operand) in cases {
        check(&format!("bytes_global_run_{name}"), &program(defs, pre, operand), "[1, 0, 0, 0] [1, 2, 3, 4]\n");
    }
}

#[test]
fn a_block_that_ends_in_a_store_does_not_leave_its_run_open() {
    check(
        "bytes_global_run_block_tail",
        r#"var buf = bytes.zeros(4)
var snap = bytes.zeros(0)

fn main() -> Unit = {
  snap = buf
  if bytes.len(buf) > 9 then {
    bytes.put_u8(buf, 0, 1)
    bytes.put_u8(buf, 1, 2)
  } else {
    bytes.put_u8(buf, 2, 3)
  }
  println("${bytes.to_list(snap)} ${bytes.to_list(buf)}")
  snap = buf
  let n = if bytes.len(buf) > 9 then {
    bytes.put_u8(buf, 0, 1)
    bytes.put_u8(buf, 1, 2)
    1
  } else {
    bytes.put_u8(buf, 3, 4)
    2
  }
  println("${n} ${bytes.to_list(snap)} ${bytes.to_list(buf)}")
  snap = buf
  bytes.copy_from(buf, buf, 0, 2, 1)
  bytes.put_u8(buf, 1, 9)
  println("${bytes.to_list(snap)} ${bytes.to_list(buf)}")
}
"#,
        "[0, 0, 0, 0] [0, 0, 3, 0]\n2 [0, 0, 3, 0] [0, 0, 3, 4]\n[0, 0, 3, 4] [3, 9, 3, 4]\n",
    );
}

#[test]
fn an_arm_that_ends_in_a_store_does_not_leave_its_run_open() {
    check(
        "bytes_global_run_arm_tail",
        r#"var buf = bytes.zeros(4)
var snap = bytes.zeros(0)

fn step(k: Int) -> Unit = match k {
  0 => {
    bytes.put_u8(buf, 0, 1)
    bytes.put_u8(buf, 1, 2)
  },
  _ => bytes.put_u8(buf, 2, 3),
}

fn pick(k: Int) -> Int = {
  let u = if k == 0 then {
    bytes.put_u8(buf, 0, 5)
    bytes.put_u8(buf, 1, 6)
  } else bytes.put_u8(buf, 3, 7)
  k
}

fn main() -> Unit = {
  snap = buf
  step(1)
  println("${bytes.to_list(snap)} ${bytes.to_list(buf)}")
  snap = buf
  let k = pick(1)
  println("${k} ${bytes.to_list(snap)} ${bytes.to_list(buf)}")
}
"#,
        "[0, 0, 0, 0] [0, 0, 3, 0]\n1 [0, 0, 3, 0] [0, 0, 3, 7]\n",
    );
}
