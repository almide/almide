const SRC: &str = "effect fn work(c: Bool, n: Int) -> Int = {
  var q = 0
  match c {
    true => {
      for i in 0..<2 {
        let k = {
          if n == 0 then continue
          1
        }
        q = q + i + k
      }
    },
    false => (),
  }
  q
}

effect fn main() -> Unit = {
  println(int.to_string(work(true, 3)!))
}
";

#[test]
fn a_refusal_in_a_loop_inside_a_match_arm_is_an_error() {
    let ir = almide_spine::s5::lower_to_ir("refusal_in_nested_loop.almd", SRC).expect("front");
    let err = almide_wasm::emit_program(&ir).expect_err("the shape must be refused");
    assert!(matches!(err, almide_wasm::EmitError::Unsupported(_)), "{err:?}");
}
