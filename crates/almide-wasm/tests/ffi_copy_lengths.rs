mod harness;
use harness::run_wasm;

const SRC: &str = r#"import ffi

fn pattern(n: Int) -> Bytes = {
  var b = bytes.buf(n)
  var i = 0
  while i < n {
    bytes.put_int(b, i, (i * 37 + 11) % 251, U8)
    i = i + 1
  }
  bytes.freeze(b)
}

effect fn main() -> Unit = {
  let src = pattern(96)
  let view = ffi.region(src)
  var reads = 0
  var wrong_reads = 0
  for off in 0..<12 {
    for n in 0..<72 {
      let got = ffi.read(view, off, n)!
      reads = reads + 1
      if got != bytes.slice(src, off, off + n) then {
        wrong_reads = wrong_reads + 1
      }
    }
  }
  println("reads ${reads} wrong ${wrong_reads}")
  var writes = 0
  var wrong_writes = 0
  for off in 0..<12 {
    for n in 0..<72 {
      let target = ffi.alloc(96)!
      ffi.write(target, off, bytes.slice(src, 3, 3 + n))!
      let back = ffi.read(target, 0, 96)!
      var want = bytes.buf(96)
      bytes.copy_from(want, src, off, 3, n)
      writes = writes + 1
      if back != bytes.to_bytes(want) then {
        wrong_writes = wrong_writes + 1
      }
    }
  }
  println("writes ${writes} wrong ${wrong_writes}")
  let whole = ffi.to_bytes(ffi.slice(view, 5, 77)!)!
  println("slice ${bytes.len(whole)} ${whole == bytes.slice(src, 5, 82)}")
}
"#;

#[test]
fn a_region_copy_of_every_short_length_at_every_small_offset_moves_exactly_its_bytes() {
    let file = "ffi_copy_lengths.almd";
    let ir = almide_spine::s5::lower_to_ir(file, SRC).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let run = run_wasm(&bytes).expect("runs");
    assert_eq!(run.exit, 0, "wasm exited {}: {}", run.exit, run.stderr);
    assert_eq!(run.stdout, "reads 864 wrong 0\nwrites 864 wrong 0\nslice 77 true\n");
}
