mod harness;
use harness::run_wasm;

const SRC: &str = r#"effect fn f(n: Int) -> Unit = if n > 0 then ok(()) else err("no")

effect fn tail(n: Int) -> Unit = {
  f(n) ?? ()
}

effect fn arm(o: Option[Int]) -> Unit = {
  match o {
    none => (),
    some(l) => {
      println("arm ${l}")
      f(l) ?? ()
    },
  }
}

effect fn guarded(o: Option[Int]) -> Unit = {
  match o {
    none => (),
    some(l) => {
      guard l > 3 else ()
      println("guarded ${l}")
      f(l - 5) ?? ()
    },
  }
}

effect fn main() -> Unit = {
  tail(1)!
  tail(0)!
  arm(some(2))!
  arm(some(-2))!
  arm(none)!
  guarded(some(9))!
  guarded(some(4))!
  guarded(some(1))!
  guarded(none)!
  println("done")
}
"#;

#[test]
fn a_unit_unwrap_or_statement_is_dropped_in_every_position() {
    let ir = almide_spine::s5::lower_to_ir("unit_statement_discard.almd", SRC).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg emits it");
    wasmparser::validate(&bytes).expect("a statement-position Unit value leaves nothing on the stack");
    let run = run_wasm(&bytes).expect("runs");
    assert_eq!(run.exit, 0, "stderr: {}", run.stderr);
    let expected = "arm 2\narm -2\nguarded 9\nguarded 4\ndone\n";
    assert_eq!(run.stdout, expected);
    let interp = almide_spine::s5::run_file("unit_statement_discard.almd", SRC).expect("interp runs");
    assert_eq!(interp.exit, 0, "interp stderr: {}", interp.stderr);
    assert_eq!(run.stdout, interp.stdout, "wasm diverged from the interp oracle");
}
