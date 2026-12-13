//! #5292: a `mut` parameter a closure captures is written in place.
//!
//! Such a parameter lives in a C-319 cell (cells.rs `rebind_cell_params`):
//! the closures hold the cell, the cell holds the block. The entry bind that
//! builds the cell used to SHARE the block with the dead parameter, so the
//! first write after it — by the closure or by the fn — copied the whole
//! buffer on every call. It now moves the parameter's credit (rebind_move.rs).
//!
//! Counted in bytes allocated, never in time. The second half is the other
//! side of the rule: whoever really holds the block — the caller's alias, an
//! alias taken inside, a value a closure handed out — still makes the write
//! copy, so no holder ever sees another's write.

mod harness;
use harness::run_wasm;

/// `(stdout, bytes allocated)` on the wasm leg, the stdout checked against
/// the interpreter's and every block released.
fn run(name: &str, src: &str) -> (String, u64) {
    let file = format!("{name}.almd");
    let ir = almide_spine::s5::lower_to_ir(&file, src).expect("front");
    let _armed = almide_wasm::alloc_count::CountGuard::set();
    let r = run_wasm(&almide_wasm::emit_program(&ir).expect("emits")).expect("runs");
    assert_eq!(r.exit, 0, "{name}: {}", r.stderr);
    let i = almide_spine::s5::run_file(&file, src).expect("interp runs");
    assert_eq!(r.stdout, i.stdout, "{name}: wasm and the interpreter disagree");
    let c = r.alloc_count.expect("the armed module exports the counters");
    assert_eq!(c.live(), 0, "{name}: every block is released by exit");
    (r.stdout, c.bytes)
}

const SIZE: u64 = 1 << 20;

/// `calls` calls of `fn f(mut b: Bytes, i: Int) -> Int` on one 1 MiB buffer.
fn calls(name: &str, f: &str, calls: usize) -> u64 {
    let src = format!(
        "{f}\nfn main() -> Unit = {{\n  var m = bytes.zeros({SIZE})\n  var acc = 0\n  for i in 0..<{calls} {{\n    acc = acc + f(m, i)\n  }}\n  println(\"${{acc}} ${{bytes.get_i64_le(m, 8) ?? -1}}\")\n}}\n"
    );
    run(name, &src).1
}

/// 40 calls allocate the buffer once, not once per call.
fn copies_nothing(name: &str, f: &str) {
    let spent = calls(name, f, 40);
    assert!(spent < 2 * SIZE, "{name}: 40 calls allocated {spent} bytes over a {SIZE}-byte buffer");
}

#[test]
fn a_closure_that_writes_the_buffer_copies_nothing() {
    copies_nothing(
        "cm_writes",
        r#"fn f(mut b: Bytes, i: Int) -> Int = {
  let w = (v: Int) => {
    bytes.put_i64_le(b, 8, v)
    0
  }
  w(i)
}
"#,
    );
}

#[test]
fn a_closure_that_only_reads_the_buffer_leaves_the_fns_write_in_place() {
    copies_nothing(
        "cm_reads",
        r#"fn f(mut b: Bytes, i: Int) -> Int = {
  let rd = (at: Int) => bytes.get_i64_le(b, at) ?? 0
  let x = rd(8)
  bytes.put_i64_le(b, 8, x + i)
  rd(8)
}
"#,
    );
}

#[test]
fn two_closures_and_a_callee_share_one_buffer_in_place() {
    copies_nothing(
        "cm_both",
        r#"fn leaf(mut b: Bytes, at: Int, v: Int) -> Unit = bytes.put_i64_le(b, at, v)

fn f(mut b: Bytes, i: Int) -> Int = {
  let rd = (at: Int) => bytes.get_i64_le(b, at) ?? 0
  let w = (at: Int, v: Int) => leaf(b, at, v)
  w(8, rd(8) + i)
  leaf(b, 16, rd(8))
  rd(16)
}
"#,
    );
}

/// The caller's alias, an alias taken in the fn before and between writes,
/// and the buffer a closure hands out each keep the value they were taken at.
#[test]
fn an_alias_never_sees_a_write_through_the_closure() {
    let src = r#"fn poke(mut b: Bytes) -> Int = {
  let w = (k: Int) => bytes.put_u8(b, 0, k)
  w(5)
  bytes.put_u8(b, 1, 6)
  0
}

fn inside(mut b: Bytes) -> List[Bytes] = {
  let before = b
  let w = (k: Int) => bytes.put_u8(b, 0, k)
  w(10)
  let mid = b
  w(20)
  bytes.put_u8(b, 1, 30)
  [before, mid]
}

fn handed(mut b: Bytes) -> List[Bytes] = {
  let g = () => b
  let one = g()
  bytes.put_u8(b, 0, 42)
  let two = g()
  bytes.put_u8(b, 0, 43)
  [one, two]
}

fn main() -> Unit = {
  var m = bytes.zeros(2)
  let k0 = m
  let r = poke(m)
  println("${r} ${bytes.to_list(m)} ${bytes.to_list(k0)}")
  let k1 = m
  let i = inside(m)
  println("${list.map(i, (x) => bytes.to_list(x))} ${bytes.to_list(m)} ${bytes.to_list(k1)}")
  let k2 = m
  let h = handed(m)
  println("${list.map(h, (x) => bytes.to_list(x))} ${bytes.to_list(m)} ${bytes.to_list(k2)}")
}
"#;
    let want = "0 [5, 6] [0, 0]\n[[5, 6], [10, 6]] [20, 30] [5, 6]\n[[20, 30], [42, 30]] [43, 30] [20, 30]\n";
    assert_eq!(run("cm_alias", src).0, want);
}

/// A closure that outlives the call holds the cell and, through it, the
/// block: the caller's next write copies, and the closure keeps its value.
#[test]
fn an_escaping_closure_keeps_the_value_it_saw() {
    let src = r#"fn maker(mut b: Bytes) -> (Int) -> Int = {
  bytes.put_u8(b, 0, 1)
  (k: Int) => bytes.get_u8(b, k) ?? -1
}

fn main() -> Unit = {
  var m = bytes.zeros(2)
  let g = maker(m)
  bytes.put_u8(m, 0, 9)
  println("${g(0)} ${bytes.to_list(m)}")
}
"#;
    assert_eq!(run("cm_escape", src).0, "1 [9, 0]\n");
}

/// Recursion under a live closure, an early `guard` exit, an err that leaves
/// by `!`, and the same buffer passed twice.
#[test]
fn every_exit_writes_back_and_releases_the_cell() {
    let src = r#"fn rec(mut b: Bytes, n: Int) -> Int = {
  let w = (k: Int) => bytes.put_u8(b, k, k + 1)
  w(n)
  if n <= 0 then bytes.len(b)
  else {
    let r = rec(b, n - 1)
    bytes.put_u8(b, 3, r)
    r + 1
  }
}

fn early(mut b: Bytes, n: Int) -> Int = {
  let rd = (k: Int) => bytes.get_u8(b, k) ?? 0
  bytes.put_u8(b, 0, n)
  guard rd(0) > 3 else -1
  bytes.put_u8(b, 1, rd(0))
  rd(1)
}

effect fn fails(mut b: Bytes, text: String) -> Int = {
  let w = (k: Int) => bytes.put_u8(b, 2, k)
  w(77)
  let v = int.parse(text)!
  w(v)
  v
}

fn twice(mut a: Bytes, mut b: Bytes) -> Int = {
  let w = (i: Int) => bytes.put_u8(a, i, 1)
  w(0)
  bytes.put_u8(b, 1, 5)
  w(2)
  bytes.len(a)
}

effect fn main() -> Unit = {
  var m = bytes.zeros(4)
  println("${rec(m, 2)} ${bytes.to_list(m)}")
  println("${early(m, 2)} ${bytes.to_list(m)}")
  println("${early(m, 9)} ${bytes.to_list(m)}")
  println("${fails(m, "x") ?? -9} ${bytes.to_list(m)}")
  println("${fails(m, "8") ?? -9} ${bytes.to_list(m)}")
  var t = bytes.zeros(3)
  println("${twice(t, t)} ${bytes.to_list(t)}")
}
"#;
    let want = "6 [1, 2, 3, 5]\n-1 [2, 2, 3, 5]\n9 [9, 9, 3, 5]\n-9 [9, 9, 77, 5]\n8 [9, 9, 8, 5]\n3 [0, 5, 0]\n";
    assert_eq!(run("cm_exits", src).0, want);
}

/// Not a byte-buffer rule: a list and a text a closure appends to.
#[test]
fn a_captured_list_or_string_parameter_grows_like_any_other() {
    let src = r#"fn grow(mut xs: List[Int], n: Int) -> Int = {
  let add = (v: Int) => list.push(xs, v)
  for i in 0..<n {
    add(i)
    list.push(xs, i * 10)
  }
  list.len(xs)
}

fn text(mut s: String) -> Int = {
  let add = (v: String) => string.push(s, v)
  add("a")
  string.push(s, "b")
  string.len(s)
}

fn main() -> Unit = {
  var xs = [7]
  let ys = xs
  var s = "z"
  let t = s
  println("${grow(xs, 2)} ${xs} ${ys} ${text(s)} ${s} ${t}")
}
"#;
    assert_eq!(run("cm_heap", src).0, "5 [7, 0, 0, 1, 10] [7] 3 zab z\n");
}
