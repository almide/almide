//! #5013 — a `mut`-parameter fn that also answers a scalar hands the scalar
//! back through a module-level register instead of a heap tuple
//! (src/scalar_answer.rs).
//!
//! The first test is the claim itself, as a COUNT (no clock): a thousand
//! more calls allocate nothing more. Every other test is a way the register
//! could be read stale, written by the wrong activation, or left out of a
//! path — each run on the wasm leg and on the interpreter and pinned to the
//! text the released compiler's tuple form printed.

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

const PUT: &str = r#"fn put(mut out: Bytes, at: Int, v: Int) -> Int = {
  bytes.put_u16_le(out, at, v)
  at + 2
}
"#;

fn with_put(rest: &str) -> String {
    format!("{PUT}\n{rest}")
}

/// `calls` calls of a two-byte writer that answers the next position.
fn writer_loop(calls: usize) -> String {
    with_put(&format!(
        r#"fn main() -> Unit = {{
  var out = bytes.zeros(8192)
  var at = 0
  for i in 0..<{calls} {{
    at = put(out, at, i)
  }}
  println("${{at}} ${{bytes.get_u16_le(out, 1998) ?? 0}}")
}}
"#
    ))
}

/// The relation: the two runs differ by a thousand calls and nothing else,
/// so the difference of their counters is the per-call cost with every
/// fixed allocation (the buffer, the printed line) cancelled. The tuple form
/// allocated and freed one block per call.
#[test]
fn a_mut_call_that_answers_a_scalar_allocates_nothing() {
    let _guard = almide_wasm::alloc_count::CountGuard::set();
    let count = |calls: usize, expected: &str| {
        let ir = almide_spine::s5::lower_to_ir("writer_loop.almd", &writer_loop(calls)).expect("lowers");
        let bytes = almide_wasm::emit_program(&ir).expect("emits");
        let out = run_wasm(&bytes).expect("runs");
        assert_eq!((out.exit, out.stdout.as_str()), (0, expected), "{}", out.stderr);
        out.alloc_count.expect("counters")
    };
    let (one, two) = (count(1000, "2000 999\n"), count(2000, "4000 999\n"));
    assert_eq!(two.allocs, one.allocs, "allocations per call must be zero: {one} → {two}");
    assert_eq!(two.frees, one.frees, "frees per call must be zero: {one} → {two}");
}

/// Sites in a `for` body and a `while` body, the answer assigned back into
/// the position the next call reads.
#[test]
fn the_answer_feeds_the_next_call_in_both_loop_forms() {
    check(
        "answer_loops",
        &with_put(
            r#"fn main() -> Unit = {
  var out = bytes.zeros(16)
  var at = 0
  for i in 0..<6 {
    at = put(out, at, 257 * (i + 1))
  }
  var k = 0
  while k < 2 {
    at = put(out, at, 9 + k)
    k = k + 1
  }
  println("${at} ${bytes.to_list(out)}")
}
"#,
        ),
        "16 [1, 1, 2, 2, 3, 3, 4, 4, 5, 5, 6, 6, 9, 0, 10, 0]\n",
    );
}

/// A Float answer and a Bool answer each take their own register; the Bool
/// one is read as a condition straight from the site.
#[test]
fn float_and_bool_answers_ride_their_own_registers() {
    check(
        "answer_kinds",
        r#"fn grow(mut xs: List[Float], k: Float) -> Float = {
  list.push(xs, k * 2.0)
  k * 2.0 + 0.5
}

fn set_if_room(mut b: Bytes, i: Int, v: Int) -> Bool = {
  let fits = i < bytes.len(b)
  if fits then bytes.put_u8(b, i, v) else ()
  fits
}

fn main() -> Unit = {
  var xs: List[Float] = []
  var m = 0.0
  for i in 0..<3 {
    m = m + grow(xs, m + 1.0)
  }
  var b = bytes.zeros(3)
  var hits = 0
  for i in 0..<5 {
    if set_if_room(b, i, 9 - i) then {
      hits = hits + 1
    } else ()
  }
  println("${m} ${xs} ${hits} ${bytes.to_list(b)}")
}
"#,
        "32.5 [2, 7, 22] 3 [9, 8, 7]\n",
    );
}

/// A `guard` leaves the fn early with its own answer: that exit stores the
/// register too, and the buffer it hands back is the one written so far.
#[test]
fn a_guard_exit_answers_through_the_register() {
    check(
        "answer_guard",
        r#"fn put_checked(mut out: Bytes, at: Int, v: Int) -> Int = {
  guard at + 2 <= bytes.len(out) else 0 - 1
  bytes.put_u16_le(out, at, v)
  at + 2
}

fn main() -> Unit = {
  var out = bytes.zeros(4)
  var at = 0
  var log: List[Int] = []
  for i in 0..<4 {
    let next = put_checked(out, at, 1000 + i)
    list.push(log, next)
    if next >= 0 then {
      at = next
    } else ()
  }
  println("${log} ${bytes.to_list(out)}")
}
"#,
        "[2, 4, -1, -1] [232, 3, 233, 3]\n",
    );
}

/// Recursion: an outer activation reads the inner one's answer before it
/// stores its own, so one register serves the whole chain.
#[test]
fn a_recursive_answer_is_read_before_the_outer_one_is_stored() {
    check(
        "answer_recursion",
        r#"fn fill(mut b: Bytes, i: Int) -> Int =
  if i >= bytes.len(b) then 0
  else {
    bytes.put_u8(b, i, i * 3)
    1 + fill(b, i + 1)
  }

fn main() -> Unit = {
  var b = bytes.zeros(5)
  let n = fill(b, 1)
  println("${n} ${bytes.to_list(b)}")
}
"#,
        "4 [0, 3, 6, 9, 12]\n",
    );
}

/// Two sites in one expression, and a site as another site's argument: each
/// answer is taken out of the register before the next call can store it.
#[test]
fn two_answers_in_one_expression_do_not_overwrite_each_other() {
    check(
        "answer_nested",
        &with_put(
            r#"fn main() -> Unit = {
  var a = bytes.zeros(8)
  var b = bytes.zeros(8)
  let s = put(a, 0, 1) + put(b, 2, 2) * 10
  let n = put(a, put(b, 4, 7), 9)
  println("${s} ${n} ${bytes.to_list(a)} ${bytes.to_list(b)}")
}
"#,
        ),
        "42 8 [1, 0, 0, 0, 0, 0, 9, 0] [0, 0, 2, 0, 7, 0, 0, 0]\n",
    );
}

/// A fn that forwards its `mut` parameter to `put` in tail position: that
/// call is not a destructured site, so `put` keeps the tuple form at every
/// site — the all-or-nothing rule — and the program prints the same.
#[test]
fn a_forwarding_tail_call_keeps_the_tuple_form_whole() {
    check(
        "answer_forward",
        &with_put(
            r#"fn stamp(mut out: Bytes, at: Int) -> Int = put(out, at, 513)

fn main() -> Unit = {
  var out = bytes.zeros(6)
  var at = stamp(out, 0)
  at = put(out, at, 2)
  at = stamp(out, at)
  println("${at} ${bytes.to_list(out)}")
}
"#,
        ),
        "6 [1, 2, 2, 0, 1, 2]\n",
    );
}

/// The buffer still moves into the call and back (the Unit form's site
/// convention): an alias taken before the calls keeps its bytes, and the
/// second call writes the block the first one handed back.
#[test]
fn an_alias_taken_before_the_calls_keeps_its_bytes() {
    check(
        "answer_alias",
        &with_put(
            r#"fn main() -> Unit = {
  var out = bytes.zeros(4)
  let snap = out
  let at = put(out, 0, 258)
  let end = put(out, at, 772)
  println("${at} ${end} ${bytes.to_list(snap)} ${bytes.to_list(out)}")
}
"#,
        ),
        "2 4 [0, 0, 0, 0] [2, 1, 4, 3]\n",
    );
}

/// The write-back's other places: a record field and a tuple slot. Their
/// write-backs are several statements (a holder read, a store, a store
/// back); the register is read after all of them.
#[test]
fn a_field_place_and_a_tuple_slot_place_write_back_before_the_read() {
    check(
        "answer_places",
        &format!(
            "type Holder = {{ buf: Bytes, n: Int }}\n\n{}",
            with_put(
                r#"fn main() -> Unit = {
  var h = Holder { buf: bytes.zeros(4), n: 0 }
  let r = put(h.buf, 0, 772)
  h.n = r
  var t = (bytes.zeros(4), 5)
  let k = put(t.0, 2, 1029)
  println("${h.n} ${bytes.to_list(h.buf)} ${k} ${bytes.to_list(t.0)} ${t.1}")
}
"#
            )
        ),
        "2 [4, 3, 0, 0] 4 [0, 0, 5, 4] 5\n",
    );
}

/// A module-level `var` as the buffer: the register is one more global
/// beside it, and neither store disturbs the other.
#[test]
fn a_module_level_buffer_and_the_register_stay_apart() {
    check(
        "answer_global",
        &format!(
            "var store = bytes.zeros(6)\n\n{}",
            with_put(
                r#"fn main() -> Unit = {
  let a = put(store, 0, 3)
  let b = put(store, a, 4)
  println("${a} ${b} ${bytes.to_list(store)}")
}
"#
            )
        ),
        "2 4 [3, 0, 4, 0, 0, 0]\n",
    );
}

/// The host's view does not move. `put` is an export under its own name
/// (every entry-program fn is), and what it hands the host is still the
/// tuple: the host passes that block to `unpack`, a fn of the same module
/// that takes a `(Int, Bytes)` apart, and gets the answer and the written
/// bytes back. Had the export become the worker, `unpack` would be reading a
/// byte buffer as a tuple. `hidden` is `local`, so it has no export and no
/// adapter; `drive_hidden` shows the in-place conversion answers the same.
#[test]
fn the_export_still_hands_the_host_a_tuple() {
    use wasmtime::Val;
    let src = with_put(
        r#"fn fresh(n: Int) -> Bytes = bytes.zeros(n)

fn unpack(p: (Int, Bytes)) -> Int = {
  let (n, b) = p
  n * 65536 + b[2] * 256 + b[3]
}

fn drive(n: Int) -> Int = {
  var out = bytes.zeros(n * 2)
  var at = 0
  for i in 0..<n {
    at = put(out, at, i)
  }
  at
}

local fn hidden(mut out: Bytes, at: Int) -> Int = {
  bytes.put_u8(out, at, 7)
  at + 1
}

fn drive_hidden(n: Int) -> Int = {
  var out = bytes.zeros(n)
  var at = 0
  for i in 0..<n {
    at = hidden(out, at)
  }
  at * 100 + out[n - 1]
}

fn main() -> Unit = ()
"#,
    );
    let ir = almide_spine::s5::lower_to_ir("answer_host.almd", &src).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let engine = wasmtime::Engine::default();
    let module = wasmtime::Module::new(&engine, &bytes).expect("module");
    let mut linker = wasmtime::Linker::new(&engine);
    linker.define_unknown_imports_as_traps(&module).expect("imports");
    let mut store = wasmtime::Store::new(&engine, ());
    let inst = linker.instantiate(&mut store, &module).expect("instantiate");
    assert!(inst.get_func(&mut store, "hidden").is_none(), "a `local` fn is not an export");
    let mut call = |name: &str, args: &[Val]| -> Val {
        let f = inst.get_func(&mut store, name).unwrap_or_else(|| panic!("no export `{name}`"));
        let mut out = [Val::I64(0)];
        f.call(&mut store, args, &mut out).unwrap_or_else(|e| panic!("`{name}` trapped: {e}"));
        out[0].clone()
    };
    assert_eq!(call("drive", &[Val::I64(5)]).unwrap_i64(), 10);
    assert_eq!(call("drive_hidden", &[Val::I64(6)]).unwrap_i64(), 607);
    let block = call("fresh", &[Val::I64(8)]);
    let pair = call("put", &[block, Val::I64(2), Val::I64(772)]);
    assert_eq!(call("unpack", &[pair]).unwrap_i64(), 4 * 65536 + 4 * 256 + 3, "the export's result read as (Int, Bytes)");
}

/// A `local` fn is converted in place (no adapter): its calls allocate
/// nothing either.
#[test]
fn a_local_fn_is_converted_in_place() {
    let _guard = almide_wasm::alloc_count::CountGuard::set();
    let count = |calls: usize| {
        let src = writer_loop(calls).replace("fn put(", "local fn put(");
        let ir = almide_spine::s5::lower_to_ir("local_writer_loop.almd", &src).expect("lowers");
        let bytes = almide_wasm::emit_program(&ir).expect("emits");
        let out = run_wasm(&bytes).expect("runs");
        assert_eq!(out.exit, 0, "{}", out.stderr);
        assert!(out.stdout.ends_with(" 999\n"), "{}", out.stdout);
        out.alloc_count.expect("counters")
    };
    let (one, two) = (count(1000), count(2000));
    assert_eq!(two.allocs, one.allocs, "allocations per call must be zero: {one} → {two}");
}
