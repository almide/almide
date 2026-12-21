mod harness;
use harness::run_wasm;

fn counts(src: &str) -> (String, u64, u64, u64) {
    let ir = almide_spine::s5::lower_to_ir("carrier_buffer_reuse.almd", src).expect("front");
    let bytes = {
        let _armed = almide_wasm::alloc_count::CountGuard::set();
        almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe")
    };
    let r = run_wasm(&bytes).expect("run");
    let c = r.alloc_count.expect("the armed module exports the counters");
    (r.stdout, c.bytes, c.allocs, c.frees)
}

const CALLEES: &str = r#"fn poke_r(mut b: Buf, i: Int) -> Int! = {
  guard i >= 0 else err("neg")
  bytes.put_int(b, i, 1, U8)
  ok(i)
}

fn poke_twice(mut b: Buf, i: Int) -> Int! = {
  let n = poke_r(b, i)!
  ok(n)
}

fn poke_unit(mut b: Buf, i: Int) -> Unit! = {
  guard i >= 0 else err("neg")
  bytes.put_int(b, i, 2, U8)
  ok(())
}

type Pair = { bytes: Bytes, n: Int }

fn poke_both(mut b: Buf, mut p: Pair, i: Int) -> Int! = {
  guard i >= 0 else err("neg")
  bytes.put_int(b, i, 3, U8)
  p.n = p.n + 1
  ok(i)
}
"#;

fn program(body: &str, size: u32, calls: u32) -> String {
    format!(
        "{CALLEES}
effect fn main() -> Unit = {{
  var b = bytes.buf({size})
  var p = {{ bytes: bytes.zeros(8), n: 0 }}
  var acc = 0
  for i in 0..<{calls} {{
    {body}
  }}
  println(\"${{acc}} ${{bytes.try_get_int(b, 1, U8) ?? 0}} ${{p.n}}\")
}}
"
    )
}

const SHAPES: &[(&str, &str)] = &[
    ("value", "acc = acc + poke_r(b, i)!"),
    ("nested", "acc = acc + poke_twice(b, i)!"),
    ("unit", "poke_unit(b, i)!"),
    ("in-an-if", "if i % 2 == 0 then { acc = acc + poke_r(b, i)! } else { acc = acc + poke_twice(b, i)! }"),
    ("two-buffers", "acc = acc + poke_both(b, p, i)!"),
];

#[test]
fn a_fallible_mut_param_call_in_a_loop_writes_the_callers_buffer_in_place() {
    let mut copied = Vec::new();
    for (name, body) in SHAPES {
        let (out_small, small, allocs, frees) = counts(&program(body, 65_536, 200));
        let (out_big, big, _, _) = counts(&program(body, 1_048_576, 200));
        assert_eq!(allocs, frees, "{name}: the module leaks");
        assert_eq!(out_small.split(' ').next(), out_big.split(' ').next(), "{name}: the two sizes disagree");
        let growth = big.saturating_sub(small);
        if growth > 4 * (1_048_576 - 65_536) {
            copied.push(format!("{name}: {small} bytes at 64 KiB, {big} at 1 MiB"));
        }
    }
    assert!(
        copied.is_empty(),
        "a call copied the whole buffer (#5028): the bytes requested grew with the buffer times the calls\n{}",
        copied.join("\n")
    );
}
