mod harness;
use harness::run_wasm;

fn run(name: &str, src: &str) -> (i32, String, i32, String) {
    let file = format!("{name}.almd");
    let ir = almide_spine::s5::lower_to_ir(&file, src).expect("lowers");
    let wasm = run_wasm(&almide_wasm::emit_program(&ir).expect("emits")).expect("runs");
    let interp = almide_spine::s5::run_file(&file, src).expect("interp runs");
    (wasm.exit, wasm.stdout, interp.exit, interp.stdout)
}

#[test]
fn every_position_outside_the_buffer_reads_as_outside() {
    let (exit, out, oracle_exit, oracle_out) = run(
        "one_byte_room",
        r#"fn main() -> Unit = {
  var b = bytes.from_list([10, 20, 30])
  let empty = bytes.new()
  let low = 0 - 9223372036854775807 - 1
  let spots = [low, 0 - 4294967296, 0 - 1, 0, 2, 3, 4294967296, 4294967298, 9223372036854775807]
  for p in spots {
    let got = bytes.get(b, p) ?? (0 - 1)
    let named = bytes.try_get_int(b, p, U8) ?? (0 - 1)
    let void = bytes.get(empty, p) ?? (0 - 1)
    b = bytes.set(b, p, 7)
    println("${p}: ${got} ${named} ${void} ${bytes.to_list(b)}")
  }
}
"#,
    );
    assert_eq!((exit, oracle_exit), (0, 0));
    assert_eq!(out, oracle_out, "wasm and the interpreter disagree");
    assert_eq!(
        out,
        "-9223372036854775808: -1 -1 -1 [10, 20, 30]\n\
         -4294967296: -1 -1 -1 [10, 20, 30]\n\
         -1: -1 -1 -1 [10, 20, 30]\n\
         0: 10 10 -1 [7, 20, 30]\n\
         2: 30 30 -1 [7, 20, 7]\n\
         3: -1 -1 -1 [7, 20, 7]\n\
         4294967296: -1 -1 -1 [7, 20, 7]\n\
         4294967298: -1 -1 -1 [7, 20, 7]\n\
         9223372036854775807: -1 -1 -1 [7, 20, 7]\n"
    );
}

#[test]
fn the_aborting_ops_abort_at_every_position_outside() {
    let program = |op: &str, p: &str| {
        format!(
            r#"fn main() -> Unit = {{
  var b = bytes.thaw(bytes.from_list([10, 20, 30]))
  let p = {p}
  {op}
  println("${{bytes.to_list(b)}}")
}}
"#
        )
    };
    let ops = [("read", "let x = b[p]\n  println(\"${x}\")"), ("store", "b[p] = 9"), ("writer", "bytes.put_int(b, p, 9, U8)")];
    for (what, op) in ops {
        for p in ["0 - 1", "3", "4294967297", "0 - 4294967295", "9223372036854775807"] {
            let (exit, out, oracle_exit, oracle_out) = run("one_byte_abort", &program(op, p));
            assert_ne!(exit, 0, "{what} at {p} went through: {out}");
            assert_eq!((exit, out.as_str()), (oracle_exit, oracle_out.as_str()), "{what} at {p}: wasm and the interpreter disagree");
        }
        let (exit, out, _, oracle_out) = run("one_byte_abort", &program(op, "1"));
        assert_eq!(exit, 0, "{what} at 1 is inside");
        assert_eq!(out, oracle_out, "{what} at 1: wasm and the interpreter disagree");
    }
}

#[test]
fn a_hoisted_length_never_goes_stale() {
    let (exit, out, oracle_exit, oracle_out) = run(
        "one_byte_hoist_push",
        r#"fn main() -> Unit = {
  var b = bytes.thaw(bytes.from_list([1, 2, 3]))
  var acc = 0
  var i = 0
  while i < 5 {
    if i >= bytes.len(b) then bytes.push(b, 10 * i) else ()
    acc = acc + b[i]
    i = i + 1
  }
  var c = bytes.thaw(bytes.from_list([5, 6, 7]))
  for k in 0..<3 {
    c[k] = c[2 - k] + 1
  }
  println("${acc} ${bytes.to_list(b)} ${bytes.to_list(c)}")
}
"#,
    );
    assert_eq!((exit, oracle_exit), (0, 0));
    assert_eq!(out, oracle_out, "wasm and the interpreter disagree");
    assert_eq!(out, "76 [1, 2, 3, 30, 40] [8, 7, 9]\n");
    let (exit, out, oracle_exit, oracle_out) = run(
        "one_byte_hoist_abort",
        r#"fn main() -> Unit = {
  let b = bytes.from_list([1, 2, 3])
  var acc = 0
  for i in 0..<4 {
    acc = acc + b[i]
    println("${acc}")
  }
}
"#,
    );
    assert_ne!(exit, 0, "the read past the end went through: {out}");
    assert_eq!((exit, out.as_str()), (oracle_exit, oracle_out.as_str()), "wasm and the interpreter disagree");
    assert_eq!(out, "1\n3\n6\n");
}
