mod harness;
use harness::run_wasm;

const SRC: &str = r#"fn main() -> Unit = {
  var xs: List[Int] = []
  list.push(xs, 1)
  let ys = xs
  list.push(xs, 2)
  println(int.to_string(list.len(ys)))
  println(int.to_string(list.len(xs)))
}
"#;

#[test]
fn bound_alias_does_not_observe_in_place_push() {
    let ir = almide_spine::s5::lower_to_ir("alias_semantics.almd", SRC).expect("lowers");
    let bytes = almide_wasm::emit_program(&ir).expect("emits");
    let run = run_wasm(&bytes).expect("runs");
    assert_eq!(run.exit, 0);
    let wasm_out = run.stdout;

    let interp = almide_spine::s5::run_file("alias_semantics.almd", SRC).expect("interp runs");
    assert_eq!(interp.exit, 0, "oracle run failed: {}", interp.stderr);
    assert_eq!(
        wasm_out, interp.stdout,
        "alias observed mutation — List bind deep-copy invariant broken"
    );
    assert_eq!(wasm_out, "1\n2\n");
}
