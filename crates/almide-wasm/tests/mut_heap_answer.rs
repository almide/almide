mod harness;
use harness::run_wasm;

struct Ran {
    stdout: String,
    allocs: u64,
}

fn lower(name: &str, src: &str) -> almide_ir::IrProgram {
    almide_spine::s5::lower_to_ir(&format!("{name}.almd"), src).expect("lowers")
}

fn counted(name: &str, src: &str) -> Ran {
    let _armed = almide_wasm::alloc_count::CountGuard::set();
    let run = run_wasm(&almide_wasm::emit_keeping_mut_calls(&lower(name, src)).expect("emits")).expect("runs");
    assert_eq!(run.exit, 0, "{name}: {}", run.stderr);
    let c = run.alloc_count.expect("the armed module exports the counters");
    assert_eq!(c.live(), 0, "{name}: {c}");
    Ran { stdout: run.stdout, allocs: c.allocs }
}

fn registers(name: &str, src: &str) -> u32 {
    let globals = |src: &str| {
        let bytes = almide_wasm::emit_keeping_mut_calls(&lower(name, src)).expect("emits");
        wasmparser::Parser::new(0)
            .parse_all(&bytes)
            .find_map(|part| match part.expect("the module parses") {
                wasmparser::Payload::GlobalSection(s) => Some(s.count()),
                _ => None,
            })
            .unwrap_or(0)
    };
    globals(src) - globals("fn main() -> Unit = ()\n")
}

fn check(name: &str, src: &str, expected: &str, own: u32, regs: u32) {
    let interp = almide_spine::s5::run_file(&format!("{name}.almd"), src).expect("interp runs");
    assert_eq!((interp.exit, interp.stdout.as_str()), (0, expected), "{name}: interpreter {}", interp.stderr);
    let shipped = run_wasm(&almide_wasm::emit_program(&lower(name, src)).expect("emits")).expect("runs");
    assert_eq!((shipped.exit, shipped.stdout.as_str()), (0, expected), "{name}: as shipped {}", shipped.stderr);
    assert_eq!(counted(name, src).stdout, expected, "{name}: calls kept");
    assert_eq!(registers(name, src) - own, regs, "{name}: answer registers declared");
}

fn free_per_call(name: &str, at: impl Fn(usize) -> String) {
    let (one, two) = (counted(name, &at(100)), counted(name, &at(300)));
    assert_eq!(two.allocs, one.allocs, "{name}: a call allocates");
}

#[test]
fn two_buffers_passed_along_allocate_nothing() {
    free_per_call("two_mut", |calls| {
        format!(
            r#"fn leaf(mut b: Buf, at: Int, v: Int) -> Unit = bytes.put_int(b, at, v, I64Le)

fn mid(mut m: Buf, mut b: Buf, n: Int) -> Unit = leaf(b, int.band(n, 63) * 8, n)

fn outer(mut m: Buf, mut b: Buf, n: Int) -> Unit = {{
  var k = n
  while k > 0 {{
    mid(m, b, k)
    k = k - 1
  }}
}}

fn main() -> Unit = {{
  var b = bytes.buf(1024)
  var m = bytes.buf(4096)
  outer(m, b, {calls})
  println("${{bytes.len(b) + bytes.len(m)}}")
}}
"#
        )
    });
}

#[test]
fn two_buffers_and_a_scalar_allocate_nothing() {
    free_per_call("two_mut_scalar", |calls| {
        format!(
            r#"fn step(mut regs: Buf, mut mem: Buf, pc: Int) -> Int = {{
  bytes.put_int(regs, 0, pc % 200, U8)
  bytes.put_int(mem, pc % 64, (bytes.try_get_int(regs, 0, U8) ?? 0) + 1, U8)
  if pc % 3 == 0 then pc + 2 else pc + 1
}}

fn main() -> Unit = {{
  var regs = bytes.buf(8)
  var mem = bytes.buf(64)
  var sum = 0
  for i in 0..<{calls} {{
    sum = sum + step(regs, mem, i)
  }}
  println("${{sum > 0}}")
}}
"#
        )
    });
}

#[test]
fn a_heap_result_beside_a_buffer_costs_only_itself() {
    let at = |calls: usize| {
        format!(
            r#"fn cut(mut b: Buf, i: Int) -> Bytes = {{
  bytes.put_int(b, 0, i % 200, U8)
  bytes.slice(b, 0, 2)
}}

fn main() -> Unit = {{
  var b = bytes.buf(8)
  var n = 0
  for i in 0..<{calls} {{
    let c = cut(b, i)
    n = n + bytes.len(c)
  }}
  println("${{n}}")
}}
"#
        )
    };
    let (one, two) = (counted("heap_result", &at(100)), counted("heap_result", &at(300)));
    assert_eq!((one.stdout.as_str(), two.stdout.as_str()), ("200\n", "600\n"));
    assert_eq!(two.allocs - one.allocs, 200, "one slice per call, no tuple");
}

#[test]
fn a_tail_call_answers_for_its_caller_in_constant_stack() {
    let src = |n: usize| {
        format!(
            r#"fn down(mut a: Buf, mut b: Buf, n: Int) -> Int =
  if n == 0 then (bytes.try_get_int(a, 0, U8) ?? 0) + bytes.len(b)
  else {{
    bytes.put_int(a, 0, n % 200, U8)
    down(a, b, n - 1)
  }}

fn ping(mut a: Buf, mut b: Buf, n: Int) -> Int =
  if n <= 0 then 100
  else {{
    bytes.put_int(b, 0, n % 200, U8)
    pong(a, b, n - 1)
  }}

fn pong(mut a: Buf, mut b: Buf, n: Int) -> Int =
  if n <= 0 then 200
  else {{
    bytes.put_int(a, 1, n % 200, U8)
    ping(a, b, n - 1)
  }}

fn main() -> Unit = {{
  var a = bytes.buf(2)
  var b = bytes.buf(3)
  let x = down(a, b, {n})
  let y = ping(a, b, {n})
  println("${{x}} ${{y}} ${{bytes.to_list(a)}} ${{bytes.to_list(b)}}")
}}
"#
        )
    };
    check("tail_small", &src(5), "4 200 [1, 2] [1, 0, 0]\n", 0, 2);
    let deep = counted("tail_deep", &src(1_000_000));
    assert_eq!(deep.stdout, "4 100 [1, 1] [2, 0, 0]\n");
    assert_eq!(deep.allocs, counted("tail_small", &src(6)).allocs, "a tail call allocates");
}

#[test]
fn no_holder_sees_another_holders_write() {
    check(
        "aliases",
        r#"fn both(mut a: Buf, mut b: Buf, v: Int) -> Unit = {
  bytes.put_int(a, 0, v, U8)
  bytes.put_int(b, 1, v + 1, U8)
}

fn snapshot(mut a: Buf, mut b: Buf) -> Bytes = {
  both(a, b, 20)
  let snap = bytes.copy(a)
  bytes.put_int(a, 1, 99, U8)
  bytes.freeze(snap)
}

fn itself(mut a: Buf) -> Bytes = bytes.to_bytes(a)

fn main() -> Unit = {
  var m = bytes.buf(2)
  var q = bytes.buf(2)
  let km = bytes.copy(m)
  let kq = bytes.copy(q)
  both(m, q, 5)
  let s = snapshot(m, q)
  bytes.put_int(m, 0, 7, U8)
  println("${bytes.to_list(s)} ${bytes.to_list(m)} ${bytes.to_list(q)} ${bytes.to_list(km)} ${bytes.to_list(kq)}")
  let same = itself(m)
  bytes.put_int(m, 0, 8, U8)
  println("${bytes.to_list(same)} ${bytes.to_list(m)}")
}
"#,
        "[20, 0] [7, 99] [0, 21] [0, 0] [0, 0]\n[7, 99] [8, 99]\n",
        0,
        2,
    );
}

#[test]
fn buffers_that_cross_or_meet_keep_their_own_credit() {
    check(
        "crossing",
        r#"fn swap(mut a: Buf, mut b: Buf) -> Unit = {
  let t = bytes.copy(a)
  a = bytes.copy(b)
  b = t
}

fn meet(mut a: Buf, mut b: Buf) -> Unit = {
  b = bytes.copy(a)
  bytes.put_int(a, 0, 200, U8)
}

fn both(mut a: Buf, mut b: Buf, v: Int) -> Unit = {
  bytes.put_int(a, 0, v, U8)
  bytes.put_int(b, 1, v + 1, U8)
}

fn turn(mut a: Buf, mut b: Buf, n: Int) -> Int =
  if n <= 0 then n
  else {
    bytes.put_int(a, 1, bytes.len(b) * 10 + n, U8)
    let r = turn(b, a, n - 1)
    r + 1
  }

fn main() -> Unit = {
  var m = bytes.thaw(bytes.from_list([1, 2]))
  var q = bytes.thaw(bytes.from_list([3, 4, 5]))
  swap(m, q)
  println("${bytes.to_list(m)} ${bytes.to_list(q)}")
  println("${turn(m, q, 3)} ${bytes.to_list(m)} ${bytes.to_list(q)}")
  meet(m, q)
  println("${bytes.to_list(m)} ${bytes.to_list(q)}")
  var z = bytes.buf(2)
  let kz = bytes.copy(z)
  var w = bytes.thaw(bytes.to_bytes(z))
  both(z, w, 7)
  swap(z, w)
  println("${bytes.to_list(z)} ${bytes.to_list(w)} ${bytes.to_list(kz)}")
}
"#,
        "[3, 4, 5] [1, 2]\n3 [3, 21, 5] [1, 32]\n[200, 21, 5] [3, 21, 5]\n[0, 8] [7, 0] [0, 0]\n",
        0,
        2,
    );
}

#[test]
fn guards_and_nested_sites_read_their_own_answer() {
    check(
        "guards",
        r#"fn step(mut a: Buf, mut b: Buf, n: Int) -> String = {
  bytes.put_int(a, 0, n, U8)
  guard n > 3 else "small"
  bytes.put_int(b, 0, n, U8)
  for i in 0..<9 {
    guard i < n else "stop ${i}"
    bytes.put_int(a, 1, i, U8)
  }
  "big " + int.to_string(n)
}

fn add(mut a: Buf, mut b: Buf, n: Int) -> Int = {
  bytes.put_int(a, 1, n, U8)
  n + string.len(step(b, a, n))
}

fn main() -> Unit = {
  var m = bytes.buf(2)
  var q = bytes.buf(2)
  println("${step(m, q, 1)}|${step(q, m, 5)}|${step(m, q, 9)}")
  println("${bytes.to_list(m)} ${bytes.to_list(q)}")
  println("${add(m, q, add(q, m, 1)) + add(q, m, 2) * 100} ${bytes.to_list(m)} ${bytes.to_list(q)}")
}
"#,
        "small|stop 5|big 9\n[9, 8] [9, 4]\n712 [2, 6] [6, 2]\n",
        0,
        3,
    );
}

#[test]
fn every_kind_of_half_rides_its_own_register() {
    check(
        "kinds",
        r#"fn grow(mut xs: List[Int], mut s: String, mut m: Map[String, Int], mut n: Int, k: Int) -> Float = {
  list.push(xs, k)
  string.push(s, "x")
  m["k${k}"] = k
  n = n + k
  float.from(k) + 0.5
}

fn names(mut xs: List[String], mut on: Bool) -> List[String] = {
  let before = xs
  list.push(xs, "n${list.len(xs)}")
  on = not on
  before
}

fn main() -> Unit = {
  var xs = [1]
  var s = "s"
  var m: Map[String, Int] = map.new()
  var n = 0
  let (x0, s0, m0) = (xs, s, m)
  var acc = 0.0
  for i in 0..<3 {
    acc = acc + grow(xs, s, m, n, i)
  }
  println("${acc} ${xs} ${s} ${m} ${n} ${x0} ${s0} ${map.len(m0)}")
  var ns = ["a"]
  var on = true
  let one = names(ns, on)
  let two = names(ns, on)
  println("${ns} ${on} ${one} ${two}")
}
"#,
        "4.5 [1, 0, 1, 2] sxxx [\"k0\": 0, \"k1\": 1, \"k2\": 2] 3 [1] s 0\n[\"a\", \"n1\", \"n2\"] true [\"a\"] [\"a\", \"n1\"]\n",
        0,
        4,
    );
}

// A Buf cannot sit in a record field (E134) or be captured by a closure
// (E132): the places are variables.
#[test]
fn every_place_takes_the_buffers_back() {
    check(
        "places",
        r#"var shared = bytes.buf(2)

fn step(mut regs: Buf, mut mem: Buf, pc: Int) -> Int = {
  bytes.put_int(regs, 0, (bytes.try_get_int(regs, 0, U8) ?? 0) + 1, U8)
  bytes.put_int(mem, pc, bytes.try_get_int(regs, 0, U8) ?? 0, U8)
  pc + 1
}

effect fn main() -> Unit = {
  var regs = bytes.buf(1)
  var mem = bytes.buf(3)
  let mem0 = bytes.copy(mem)
  var pc = 0
  for _ in 0..<3 {
    pc = step(regs, mem, pc)
  }
  println("${pc} ${bytes.to_list(regs)} ${bytes.to_list(mem)} ${bytes.to_list(mem0)}")
  let k = bytes.copy(shared)
  var a = bytes.buf(2)
  let r = step(shared, a, 1)
  println("${r} ${bytes.to_list(shared)} ${bytes.to_list(a)} ${bytes.to_list(k)}")
  let r0 = step(a, shared, 0)
  let r1 = step(a, shared, 1)
  println("${r0} ${r1} ${bytes.to_list(a)} ${bytes.to_list(shared)}")
}
"#,
        "3 [3] [1, 2, 3] [0, 0, 0]\n2 [1, 0] [0, 1] [0, 0]\n1 2 [2, 1] [1, 2]\n",
        1,
        2,
    );
}

#[test]
fn a_trap_inside_the_callee_stops_where_it_stands() {
    let src = r#"fn both(mut a: Buf, mut b: Buf, at: Int) -> Int = {
  bytes.put_int(a, 0, 1, U8)
  bytes.put_int(b, at, 2, U8)
  at
}

fn main() -> Unit = {
  var a = bytes.buf(1)
  var b = bytes.buf(1)
  println("${both(a, b, 0)} ${bytes.to_list(b)}")
  println("${both(a, b, 1)}")
}
"#;
    let interp = almide_spine::s5::run_file("trap.almd", src).expect("interp runs");
    let wasm = run_wasm(&almide_wasm::emit_keeping_mut_calls(&lower("trap", src)).expect("emits")).expect("runs");
    assert_eq!((wasm.exit, wasm.stdout.as_str()), (interp.exit, "0 [2]\n"), "{}", wasm.stderr);
    assert_eq!(interp.stdout, wasm.stdout);
    assert!(wasm.stderr.contains("out of range for length 1"), "{}", wasm.stderr);
}

#[test]
fn an_answer_with_no_register_keeps_the_tuple() {
    check(
        "kept",
        r#"fn maybe(mut a: Buf, k: Int) -> Int? = {
  bytes.put_int(a, 0, k, U8)
  if k > 1 then some(k) else none
}

effect fn risky(mut a: Buf, mut b: Buf, text: String) -> Int = {
  bytes.put_int(a, 0, 11, U8)
  let v = int.parse(text)!
  bytes.put_int(b, 0, v, U8)
  v
}

effect fn main() -> Unit = {
  var a = bytes.buf(1)
  var b = bytes.buf(1)
  println("${maybe(a, 1) ?? -1} ${maybe(a, 2) ?? -1} ${bytes.to_list(a)}")
  println("${risky(a, b, "x") ?? -1} ${risky(b, a, "5") ?? -1} ${bytes.to_list(a)} ${bytes.to_list(b)}")
}
"#,
        "-1 2 [2]\n-1 5 [5] [11]\n",
        0,
        0,
    );
}

#[test]
fn a_fn_left_in_the_tuple_form_keeps_its_tail_callee_there() {
    let idle = "fn idle(mut a: Buf, mut b: Buf, v: Int) -> Int = if v > 5 then both(a, b, v) else 0\n\n";
    let rest = r#"fn both(mut a: Buf, mut b: Buf, v: Int) -> Int = {
  bytes.put_int(a, 0, v, U8)
  bytes.put_int(b, 0, v + 1, U8)
  v
}

fn main() -> Unit = {
  var a = bytes.buf(1)
  var b = bytes.buf(1)
  println("${both(a, b, 2)} ${bytes.to_list(a)} ${bytes.to_list(b)}")
}
"#;
    check("tied", &format!("{idle}{rest}"), "2 [2] [3]\n", 0, 0);
    check("untied", rest, "2 [2] [3]\n", 0, 2);
}

#[test]
fn the_export_still_hands_the_host_a_tuple() {
    use wasmtime::Val;
    let src = r#"fn fresh(n: Int) -> Bytes = bytes.zeros(n)

fn both(mut a: Buf, mut b: Buf, v: Int) -> Unit = {
  bytes.put_int(a, 0, v, U8)
  bytes.put_int(b, 1, v + 1, U8)
}

fn cut(mut b: Buf, n: Int) -> Bytes = {
  bytes.put_int(b, 0, n, U8)
  bytes.slice(b, 0, 1)
}

fn unpack(p: (Bytes, Bytes)) -> Int = {
  let (a, b) = p
  bytes.len(a) * 1000000 + bytes.len(b) * 100000 + a[0] * 100 + b[bytes.len(b) - 1]
}

fn drive(n: Int) -> Int = {
  var a = bytes.buf(2)
  var b = bytes.buf(2)
  both(a, b, n)
  let c = cut(b, n)
  a[0] * 100 + b[1] + c[0]
}

fn main() -> Unit = ()
"#;
    for bytes in [almide_wasm::emit_program(&lower("host", src)), almide_wasm::emit_keeping_mut_calls(&lower("host", src))] {
        let engine = wasmtime::Engine::default();
        let module = wasmtime::Module::new(&engine, bytes.expect("emits")).expect("module");
        let mut linker = wasmtime::Linker::new(&engine);
        linker.define_unknown_imports_as_traps(&module).expect("imports");
        let mut store = wasmtime::Store::new(&engine, ());
        let inst = linker.instantiate(&mut store, &module).expect("instantiate");
        let mut call = |name: &str, args: &[Val]| -> Val {
            let f = inst.get_func(&mut store, name).unwrap_or_else(|| panic!("no export `{name}`"));
            let mut out = [Val::I64(0)];
            f.call(&mut store, args, &mut out).unwrap_or_else(|e| panic!("`{name}` trapped: {e}"));
            out[0]
        };
        assert_eq!(call("drive", &[Val::I64(5)]).unwrap_i64(), 511);
        let (a, b) = (call("fresh", &[Val::I64(1)]), call("fresh", &[Val::I64(2)]));
        let pair = call("both", &[a, b, Val::I64(7)]);
        assert_eq!(call("unpack", &[pair]).unwrap_i64(), 1_200_708, "both's result read as (Bytes, Bytes)");
        let b = call("fresh", &[Val::I64(3)]);
        let pair = call("cut", &[b, Val::I64(9)]);
        assert_eq!(call("unpack", &[pair]).unwrap_i64(), 1_300_900, "cut's result read as (Bytes, Bytes)");
    }
}

#[test]
fn every_frame_is_certified() {
    let src = r#"fn both(mut a: Buf, mut b: Buf, v: Int) -> Unit = {
  bytes.put_int(a, 0, v, U8)
  bytes.put_int(b, 1, v + 1, U8)
}

fn down(mut a: Buf, mut b: Buf, n: Int) -> Int =
  if n == 0 then bytes.len(a)
  else {
    both(b, a, n)
    down(a, b, n - 1)
  }

fn cut(mut b: Buf, n: Int) -> Bytes = {
  guard n > 0 else bytes.zeros(1)
  bytes.slice(b, 0, n)
}

fn main() -> Unit = {
  var a = bytes.buf(2)
  var b = bytes.buf(2)
  let n = down(a, b, 3)
  let c = cut(a, n)
  println("${bytes.len(c)} ${bytes.len(cut(b, 0))}")
}
"#;
    almide_wasm::witness::start_collecting();
    let emitted = almide_wasm::emit_keeping_mut_calls(&lower("certified", src));
    let certs = almide_wasm::witness::take();
    emitted.expect("emits");
    for name in ["__mp_answer_both", "__mp_answer_down", "__mp_answer_cut", "both", "down", "cut", "main"] {
        assert!(certs.iter().any(|(n, _)| n == name), "{name} has no certificate");
    }
    for (name, cert) in &certs {
        assert!(!cert.starts_with('!'), "{name} declined: {cert:?}");
        assert!(almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes()), "{name} refused: {cert:?}");
    }
}
