mod harness;
use harness::run_wasm;

const BUFFER: u64 = 1 << 20;

fn lower(name: &str, src: &str) -> almide_ir::IrProgram {
    almide_spine::s5::lower_to_ir(&format!("{name}.almd"), src).expect("lowers")
}

fn heap_bytes(name: &str, src: &str) -> u64 {
    let interp = almide_spine::s5::run_file(&format!("{name}.almd"), src).expect("interp runs");
    assert_eq!(interp.exit, 0, "{name}: interpreter {}", interp.stderr);
    let wasm = {
        let _armed = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&lower(name, src)).expect("emits")
    };
    let run = run_wasm(&wasm).expect("runs");
    assert_eq!((run.exit, run.stdout.as_str()), (0, interp.stdout.as_str()), "{name}: {}", run.stderr);
    let c = run.alloc_count.expect("the armed module exports the counters");
    assert_eq!(c.live(), 0, "{name}: {c}");
    c.bytes
}

fn never_copies(name: &str, src: &str, buffers: u64) {
    let bytes = heap_bytes(name, src);
    assert!(bytes < (buffers + 1) * BUFFER, "{name}: {bytes} heap bytes for {buffers} buffers of {BUFFER} bytes: a call copied one");
}

const LEN_BESIDE: &str = r#"fn push(mut m: Buf, at: Int, b: Bytes) -> Int = {
  let s = at - bytes.len(b)
  bytes.copy_from(m, b, s, 0, bytes.len(b))
  s
}

fn prep(mut m: Buf, args: List[Bytes]) -> Int = {
  var at = push(m, bytes.len(m) - 64, bytes.from_string("exe"))
  for a in args {
    at = push(m, at, a)
  }
  at
}

fn main() -> Unit = {
  var m = bytes.buf(1048576)
  var s = 0
  for i in 0..<40 {
    s = s + prep(m, [bytes.from_string("ab")])
  }
  println("${s} ${bytes.try_get_int(m, 1048512 - 5, U8) ?? 0}")
}
"#;

#[test]
fn a_length_read_beside_the_buffer_lends_it_to_the_call() {
    never_copies("len_beside", LEN_BESIDE, 1);
}

#[test]
fn a_length_read_after_the_buffer_sees_it_before_the_call_writes() {
    let src = r#"fn grow(mut m: Buf, before: Int, again: Int) -> Int = {
  bytes.push(m, 7)
  bytes.push(m, 8)
  before * 1000 + again * 10 + bytes.len(m)
}

fn main() -> Unit = {
  var m = bytes.buf(1048576)
  var s = 0
  for i in 0..<20 {
    s = grow(m, bytes.len(m) - 1048576, bytes.len(m) % 7)
  }
  println("${s} ${bytes.len(m)} ${bytes.try_get_int(m, 1048576, U8) ?? 0} ${bytes.try_get_int(m, bytes.len(m) - 1, U8) ?? 0}")
}
"#;
    never_copies("len_after", src, 3);
}

#[test]
fn a_view_of_the_buffer_beside_it_still_holds_its_own_copy() {
    let src = r#"fn swap(mut m: Buf, old: Bytes) -> Int = {
  bytes.put_int(m, 0, 9, U8)
  (bytes.try_get_int(old, 0, U8) ?? 0) * 10 + (bytes.try_get_int(m, 0, U8) ?? 0)
}

fn keep(m: Bytes) -> Bytes = m

fn main() -> Unit = {
  var m = bytes.buf(64)
  let r = swap(m, keep(bytes.to_bytes(m)))
  println("${r} ${bytes.try_get_int(m, 0, U8) ?? 0}")
}
"#;
    heap_bytes("view_beside", src);
}

#[test]
fn a_bang_elsewhere_in_the_callee_never_copies_the_buffer() {
    let src = r#"effect fn shut(k: Int) -> Result[Unit, String] = if k > 1000 then err("x") else ok(())

fn poke(mut m: Buf, at: Int) -> Int = {
  bytes.put_int(m, at, 7, U32Le)
  at
}

effect fn answer(mut m: Buf, nr: Int) -> Int = match nr {
  1 => poke(m, 64),
  57 => {
    shut(nr)!
    0
  },
  _ => 3,
}

effect fn main() -> Unit = {
  var m = bytes.buf(1048576)
  var s = 0
  for i in 0..<40 {
    s = s + answer(m, 1)!
  }
  println("${s} ${bytes.try_get_int(m, 64, U32Le) ?? 0}")
}
"#;
    never_copies("bang_elsewhere", src, 1);
}

#[test]
fn every_frame_is_certified() {
    almide_wasm::witness::start_collecting();
    let emitted = almide_wasm::emit_program(&lower("len_beside_certified", LEN_BESIDE));
    let certs = almide_wasm::witness::take();
    emitted.expect("emits");
    for name in ["push", "prep", "main"] {
        assert!(certs.iter().any(|(n, _)| n == name), "{name} has no certificate");
    }
    for (name, cert) in &certs {
        if ["push", "prep", "main"].contains(&name.as_str()) {
            assert!(!cert.starts_with('!'), "{name} declined: {cert:?}");
        }
        if cert.starts_with('!') {
            continue;
        }
        assert!(almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes()), "{name} refused: {cert:?}");
    }
}
