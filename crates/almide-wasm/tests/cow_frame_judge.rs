//! #5013 — the FRAME pre-judge (src/cow_hoist.rs): a fn that writes its
//! `mut` parameter in a straight line judges copy-on-write once at entry,
//! not at every store.
//!
//! Each case is a way one judge for the whole frame could let a store land
//! in a block someone else holds. All run on the wasm leg and on the
//! interpreter and pin the text; the sites here are outside any loop, so the
//! fn keeps its call and its frame. The last test is the claim as a count.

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

/// The caller shared the buffer before the call: the alias keeps the old
/// bytes, and every store of the frame — a typed writer, a wide one, an
/// index store, the window stores — lands in the caller's own copy.
#[test]
fn an_alias_in_the_caller_keeps_its_bytes() {
    check(
        "frame_alias_caller",
        r#"fn header(mut out: Bytes, v: Int) -> Unit = {
  bytes.put_u8(out, 0, v)
  bytes.put_u16_le(out, 1, v * 257)
  out[3] = v + 1
  bytes.copy_within(out, 0, 2, 4)
}

fn fill_all(mut out: Bytes, src: Bytes) -> Int = {
  bytes.fill(out, 3)
  bytes.copy_from(out, src, 1, 0, 2)
  bytes.len(out)
}

fn main() -> Unit = {
  var a = bytes.zeros(6)
  let b = a
  header(a, 5)
  var c = bytes.zeros(4)
  let d = c
  let n = fill_all(c, bytes.from_list([8, 9]))
  println("${bytes.to_list(b)} ${bytes.to_list(a)} ${bytes.to_list(d)} ${n} ${bytes.to_list(c)}")
}
"#,
        "[0, 0, 0, 0, 0, 0] [5, 5, 5, 6, 5, 5] [0, 0, 0, 0] 4 [3, 8, 9, 3]\n",
    );
}

/// The frame itself shares the buffer between two stores — a `let`, and a
/// tuple half evaluated before a later half that stores. The scan must
/// refuse the parameter, so the store after the share judges and copies.
#[test]
fn a_share_inside_the_frame_is_not_written_through() {
    check(
        "frame_alias_inside",
        r#"fn snap_mid(mut out: Bytes, v: Int) -> Bytes = {
  bytes.put_u8(out, 0, v)
  let mid = out
  bytes.put_u8(out, 1, v)
  mid
}

fn pair(mut out: Bytes) -> (Bytes, Int) = {
  bytes.put_u8(out, 0, 1)
  (out, {
    bytes.put_u8(out, 1, 2)
    5
  })
}

fn main() -> Unit = {
  var a = bytes.zeros(2)
  let m = snap_mid(a, 7)
  var b = bytes.zeros(2)
  let (first, five) = pair(b)
  println("${bytes.to_list(m)} ${bytes.to_list(a)} ${bytes.to_list(first)} ${five} ${bytes.to_list(b)}")
}
"#,
        "[7, 0] [7, 7] [1, 0] 5 [1, 2]\n",
    );
}

/// The buffer is the fn's own result: the caller holds it twice afterwards,
/// and the caller's next store must not show through the result.
#[test]
fn a_frame_that_answers_its_own_buffer() {
    check(
        "frame_answers_buffer",
        r#"fn both(mut out: Bytes) -> Bytes = {
  bytes.put_u8(out, 0, 1)
  bytes.put_u8(out, 1, 2)
  out
}

fn early(mut out: Bytes, stop: Bool) -> Bytes = {
  bytes.put_u8(out, 0, 4)
  guard not stop else out
  bytes.put_u8(out, 1, 5)
  bytes.put_u8(out, 2, 6)
  out
}

fn main() -> Unit = {
  var a = bytes.zeros(2)
  let r = both(a)
  bytes.put_u8(a, 0, 99)
  var b = bytes.zeros(3)
  let s = early(b, true)
  bytes.put_u8(b, 2, 77)
  var c = bytes.zeros(3)
  let t = early(c, false)
  bytes.put_u8(c, 0, 88)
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
        r#"fn mark(mut out: Bytes, n: Int) -> Unit = {
  var i = 0
  while i < n {
    if i % 2 == 0 then bytes.put_u8(out, i, i + 1) else ()
    if i % 3 == 0 then { out[i] = 9 } else ()
    i = i + 1
  }
}

fn maybe(mut out: Bytes, go: Bool) -> Int = {
  if go then {
    bytes.put_u16_le(out, 0, 513)
    bytes.put_u8(out, 2, 7)
  } else ()
  bytes.len(out)
}

fn main() -> Unit = {
  var a = bytes.zeros(6)
  let b = a
  mark(a, 6)
  var c = bytes.zeros(3)
  let d = c
  let n = maybe(c, false)
  let e = c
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
        r#"fn snaps(mut out: Bytes, n: Int) -> List[Bytes] = {
  var kept: List[Bytes] = []
  var i = 0
  while i < n {
    bytes.put_u8(out, i, i + 1)
    kept = kept + [out]
    i = i + 1
  }
  kept
}

fn main() -> Unit = {
  var a = bytes.zeros(3)
  let shots = snaps(a, 3)
  println("${list.map(shots, (x) => bytes.to_list(x))} ${bytes.to_list(a)}")
}
"#,
        "[[1, 0, 0], [1, 2, 0], [1, 2, 3]] [1, 2, 3]\n",
    );
}

#[test]
fn a_store_in_a_loop_of_the_frame_brings_no_judge() {
    let writer = |stores: usize, share: &str| {
        let body: String = (0..stores).map(|k| format!("    if i % {} == 0 then {{ out[i] = v + {k} }} else ()\n", k + 2)).collect();
        format!(
            r#"fn write(mut out: Bytes, v: Int) -> Int = {{
{share}  var i = 0
  while i < 8 {{
{body}    i = i + 1
  }}
  v
}}

fn main() -> Unit = {{
  var a = bytes.zeros(8)
  let n = write(a, 3)
  println("${{n}} ${{bytes.to_list(a)}}")
}}
"#
        )
    };
    let step = |share: &str| {
        let count = |stores| calls(&emit("frame_judge_loop_count", &writer(stores, share)));
        (count(4) - count(3), count(5) - count(4))
    };
    let (plain, shared) = (step(""), step("  let keep = out\n  let _ = bytes.len(keep)\n"));
    assert_eq!(plain.0, plain.1);
    assert_eq!(shared.0, shared.1);
    assert!(plain.0 < shared.0, "{} call(s) a store in the loop, {} behind a share", plain.0, shared.0);
    check("frame_judge_loop_count", &writer(3, ""), "3 [5, 0, 3, 4, 5, 0, 4, 0]\n");
}

/// The `call` instructions of a whole module.
fn calls(bytes: &[u8]) -> usize {
    let mut n = 0;
    for part in wasmparser::Parser::new(0).parse_all(bytes) {
        if let wasmparser::Payload::CodeSectionEntry(body) = part.expect("the module parses") {
            let mut r = body.get_operators_reader().expect("the body reads");
            while !r.eof() {
                n += usize::from(matches!(r.read().expect("an operator"), wasmparser::Operator::Call { .. }));
            }
        }
    }
    n
}

/// The claim, as a COUNT: one more store in a straight-line writer adds no
/// judge. A writer of `stores` index stores, with or without a share of the
/// buffer taken first (which turns the pre-judge off); the calls one more
/// store adds are counted in each. Straight-line, the store adds fewer
/// calls than it does behind the share — there it brings its own judge.
#[test]
fn one_more_store_adds_no_judge() {
    let writer = |stores: usize, share: &str| {
        let body: String = (0..stores).map(|k| format!("  out[{k}] = v + {k}\n")).collect();
        format!(
            r#"fn write(mut out: Bytes, v: Int) -> Int = {{
{share}{body}  v
}}

fn main() -> Unit = {{
  var a = bytes.zeros(8)
  let n = write(a, 3)
  println("${{n}} ${{bytes.to_list(a)}}")
}}
"#
        )
    };
    let step = |share: &str| {
        let count = |stores| calls(&emit("frame_judge_count", &writer(stores, share)));
        (count(4) - count(3), count(5) - count(4))
    };
    let (straight, shared) = (step(""), step("  let keep = out\n  let _ = bytes.len(keep)\n"));
    assert_eq!(straight.0, straight.1, "a store's own calls are the same at every position");
    assert_eq!(shared.0, shared.1, "a store's own calls are the same at every position");
    assert!(
        straight.0 < shared.0,
        "a store in a straight-line writer still brings a judge: {} call(s) a store, {} behind a share",
        straight.0,
        shared.0
    );
    check("frame_judge_count", &writer(4, ""), "3 [3, 4, 5, 6, 0, 0, 0, 0]\n");
}
