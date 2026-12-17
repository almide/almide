mod harness;
use harness::run_wasm;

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

fn calls(name: &str, f: &str, calls: usize) -> u64 {
    let src = format!(
        "{f}\nfn main() -> Unit = {{\n  var m = bytes.zeros({SIZE})\n  var acc = 0\n  for i in 0..<{calls} {{\n    acc = acc + f(m, i)\n  }}\n  println(\"${{acc}} ${{bytes.get_int(m, 8, I64Le) ?? -1}}\")\n}}\n"
    );
    run(name, &src).1
}

fn copies_nothing(name: &str, f: &str) {
    let spent = calls(name, f, 40);
    assert!(spent < 2 * SIZE, "{name}: 40 calls allocated {spent} bytes over a {SIZE}-byte buffer");
}

#[test]
fn a_closure_that_writes_the_buffer_copies_nothing() {
    copies_nothing(
        "cm_writes",
        r#"fn f(mut b: Buf, i: Int) -> Int = {
  let w = (v: Int) => {
    bytes.put_int(b, 8, v, I64Le)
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
        r#"fn f(mut b: Buf, i: Int) -> Int = {
  let rd = (at: Int) => bytes.get_int(b, at, I64Le) ?? 0
  let x = rd(8)
  bytes.put_int(b, 8, x + i, I64Le)
  rd(8)
}
"#,
    );
}

#[test]
fn two_closures_and_a_callee_share_one_buffer_in_place() {
    copies_nothing(
        "cm_both",
        r#"fn leaf(mut b: Buf, at: Int, v: Int) -> Unit = bytes.put_int(b, at, v, I64Le)

fn f(mut b: Buf, i: Int) -> Int = {
  let rd = (at: Int) => bytes.get_int(b, at, I64Le) ?? 0
  let w = (at: Int, v: Int) => leaf(b, at, v)
  w(8, rd(8) + i)
  leaf(b, 16, rd(8))
  rd(16)
}
"#,
    );
}

#[test]
fn an_alias_never_sees_a_write_through_the_closure() {
    let src = r#"fn poke(mut b: Buf) -> Int = {
  let w = (k: Int) => bytes.put_int(b, 0, k, U8)
  w(5)
  bytes.put_int(b, 1, 6, U8)
  0
}

fn inside(mut b: Buf) -> List[Bytes] = {
  let before = bytes.copy(b)
  let w = (k: Int) => bytes.put_int(b, 0, k, U8)
  w(10)
  let mid = bytes.copy(b)
  w(20)
  bytes.put_int(b, 1, 30, U8)
  [bytes.freeze(before), bytes.freeze(mid)]
}

fn handed(mut b: Buf) -> List[Bytes] = {
  let g = () => bytes.copy(b)
  let one = g()
  bytes.put_int(b, 0, 42, U8)
  let two = g()
  bytes.put_int(b, 0, 43, U8)
  [bytes.freeze(one), bytes.freeze(two)]
}

fn main() -> Unit = {
  var m = bytes.buf(2)
  let k0 = bytes.copy(m)
  let r = poke(m)
  println("${r} ${bytes.to_list(m)} ${bytes.to_list(k0)}")
  let k1 = bytes.copy(m)
  let i = inside(m)
  println("${list.map(i, (x) => bytes.to_list(x))} ${bytes.to_list(m)} ${bytes.to_list(k1)}")
  let k2 = bytes.copy(m)
  let h = handed(m)
  println("${list.map(h, (x) => bytes.to_list(x))} ${bytes.to_list(m)} ${bytes.to_list(k2)}")
}
"#;
    let want = "0 [5, 6] [0, 0]\n[[5, 6], [10, 6]] [20, 30] [5, 6]\n[[20, 30], [42, 30]] [43, 30] [20, 30]\n";
    assert_eq!(run("cm_alias", src).0, want);
}

#[test]
fn an_escaping_closure_keeps_the_value_it_saw() {
    let src = r#"fn maker(mut b: Buf) -> (Int) -> Int = {
  bytes.put_int(b, 0, 1, U8)
  (k: Int) => bytes.get_int(b, k, U8) ?? -1
}

fn main() -> Unit = {
  var m = bytes.buf(2)
  let g = maker(m)
  bytes.put_int(m, 0, 9, U8)
  println("${g(0)} ${bytes.to_list(m)}")
}
"#;
    assert_eq!(run("cm_escape", src).0, "1 [9, 0]\n");
}

#[test]
fn every_exit_writes_back_and_releases_the_cell() {
    let src = r#"fn rec(mut b: Buf, n: Int) -> Int = {
  let w = (k: Int) => bytes.put_int(b, k, k + 1, U8)
  w(n)
  if n <= 0 then bytes.len(b)
  else {
    let r = rec(b, n - 1)
    bytes.put_int(b, 3, r, U8)
    r + 1
  }
}

fn early(mut b: Buf, n: Int) -> Int = {
  let rd = (k: Int) => bytes.get_int(b, k, U8) ?? 0
  bytes.put_int(b, 0, n, U8)
  guard rd(0) > 3 else -1
  bytes.put_int(b, 1, rd(0), U8)
  rd(1)
}

effect fn fails(mut b: Buf, text: String) -> Int = {
  let w = (k: Int) => bytes.put_int(b, 2, k, U8)
  w(77)
  let v = int.parse(text)!
  w(v)
  v
}

fn twice(mut a: Buf, mut b: Buf) -> Int = {
  let w = (i: Int) => bytes.put_int(a, i, 1, U8)
  w(0)
  bytes.put_int(b, 1, 5, U8)
  w(2)
  bytes.len(a)
}

effect fn main() -> Unit = {
  var m = bytes.buf(4)
  println("${rec(m, 2)} ${bytes.to_list(m)}")
  println("${early(m, 2)} ${bytes.to_list(m)}")
  println("${early(m, 9)} ${bytes.to_list(m)}")
  println("${fails(m, "x") ?? -9} ${bytes.to_list(m)}")
  println("${fails(m, "8") ?? -9} ${bytes.to_list(m)}")
  var t = bytes.buf(3)
  var u = bytes.buf(3)
  println("${twice(t, u)} ${bytes.to_list(t)} ${bytes.to_list(u)}")
}
"#;
    let want = "6 [1, 2, 3, 5]\n-1 [2, 2, 3, 5]\n9 [9, 9, 3, 5]\n-9 [9, 9, 77, 5]\n8 [9, 9, 8, 5]\n3 [1, 0, 1] [0, 5, 0]\n";
    assert_eq!(run("cm_exits", src).0, want);
}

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
