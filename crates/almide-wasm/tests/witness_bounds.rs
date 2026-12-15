const PROGRAM: &str = r#"fn main() -> Unit = {
  var perm = [3, 1, 2, 0]
  var lo = 0
  var hi = 3
  while lo < hi {
    let a = perm[lo]
    let b = perm[hi]
    perm[lo] = b
    perm[hi] = a
    lo = lo + 1
    hi = hi - 1
  }
  println("${perm[0]} ${perm[3]}")
}
"#;

fn bounds() -> Vec<(usize, String)> {
    let ir = almide_spine::s5::lower_to_ir("flip.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    let w = almide_wasm::witness::take_bounds();
    let _ = almide_wasm::witness::take();
    w
}

fn accepts(w: &str) -> bool {
    almide_verify::check(almide_verify::Property::Bounds, w.as_bytes())
}

#[test]
fn the_flip_elides_two_checks_and_the_checker_re_derives_them() {
    let all = bounds();
    let (_, w) = all.last().expect("a bounds witness for the shipped pass");
    assert_eq!(w, "c0 a0 c1 a1 w0 w1 s0 s1;c0 a0 c1 a1");
    assert!(accepts(w), "the portable checker must accept {w:?}");
    for (drop, name) in [("c0 ", "the lo check"), ("c1 ", "the hi check")] {
        let forged = w.replacen(drop, "", 1);
        assert!(!accepts(&forged), "without {name}, {forged:?} must be rejected");
    }
    assert!(!accepts("c0 a0 c1 a1 s0 w0 w1 s1;c0 a0 c1 a1"));
    assert!(!accepts(&w.replacen(";c0 ", ";", 1)));
}
