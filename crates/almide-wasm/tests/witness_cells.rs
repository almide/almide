const PROGRAM: &str = r#"fn scalar(n: Int) -> Int = {
  var c = n
  let get = () => c
  c = c + 1
  get()
}

fn latest(steps: List[Int]) -> List[Int] = {
  var t = [0]
  for n in steps {
    let peek = () => list.len(t)
    t = [peek() + n]
  }
  t
}

fn shared(xs: List[Int]) -> Int = {
  var t = xs
  let peek = () => list.len(t)
  t = t + [1]
  peek()
}

fn kept(xs: List[Int]) -> Int = {
  var t = xs
  let peek = () => list.len(t)
  t = t + [1]
  peek() + list.len(xs)
}

fn stored(steps: List[Int]) -> List[List[Int]] = {
  var t = [0]
  var out: List[List[Int]] = []
  for n in steps {
    let peek = () => list.len(t)
    t = [peek() + n]
    out = out + [t]
  }
  out
}

effect fn main() -> Unit = {
  println("${scalar(1)} ${list.len(latest([1, 2]))} ${shared([3])} ${kept([3])} ${list.len(stored([4]))}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("cells.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn cell_frames_witness_exactly_and_a_dropped_cell_release_is_refused() {
    let w = witnesses();
    for name in ["scalar", "latest", "shared", "kept", "stored"] {
        let cert = w.get(name).unwrap_or_else(|| panic!("{name} is witnessed: {w:?}"));
        assert!(!cert.starts_with('!'), "{name} no longer declines bind:cell: {cert:?}");
        assert!(accepted(cert), "{name}: the portable checker must accept {cert:?}");
    }
    assert_eq!(w["scalar"], "iamd\nibd\n");
    assert!(w["kept"].starts_with("ibambd\niamd\n"), "{:?}", w["kept"]);
    assert!(w["shared"].starts_with("ibm\niamd\n"), "{:?}", w["shared"]);

    assert_eq!(w["stored"], "\nim\nid\namam\nibamd\nad\n\nibd\n\nim\n\nid\nim\nim\n");
    assert_eq!(w["latest"], "\nim\niamd\nam\nad\n\nibd\n\nim\n\nid\nim\nim\n");

    for (bad, what) in [("iam\nibd\n", "leaked cell"), ("iamdd\nibd\n", "double-released cell"), ("imd\nibd\n", "env share not taken")] {
        assert!(!accepted(bad), "{what}: the checker must refuse {bad:?}");
    }
}
