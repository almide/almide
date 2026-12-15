const PROGRAM: &str = r#"fn get(i: Int) -> List[Int]? = if i > 0 then some([i]) else none

fn fresh(i: Int) -> Int = list.len(get(i) ?? [0])

fn closure_or(fs: List[(Int) -> Int], i: Int) -> (Int) -> Int = list.get(fs, i) ?? ((x) => x + i)

fn borrowed(i: Int, d: List[Int]) -> Int = {
  let xs = get(i) ?? d
  list.len(xs)
}

fn heavy(n: Int) -> Int = {
  var acc = 0
  for i in 0..<n {
    acc = acc + i
  }
  acc
}

fn wordy(n: Int) -> Int = {
  let s = int.to_string(n) + "!"
  var acc = 0
  for i in 0..<n {
    acc = acc + string.len(s)
  }
  acc
}

effect fn main() -> Unit = {
  let a = fan.bounded(compute.ms(100)) { heavy(10) } ?? -1
  let b = fan.bounded(compute.ms(100)) { wordy(10) } ?? -1
  let g = closure_or([(x) => x * 2], 1)
  println("${fresh(1)} ${fresh(0)} ${borrowed(1, [4])} ${a} ${b} ${g(3)}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("unwrap_or.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn unwrap_or_joins_and_meter_prims_witness_exactly() {
    let w = witnesses();
    let get = |n: &str| w.get(n).map(String::as_str).unwrap_or("<none>").to_string();
    assert_eq!(get("fresh"), "ibd\n{|im}\n{|am}\nid\n");
    assert!(accepted(&get("fresh")));
    assert_eq!(get("closure_or"), "ibd\nam\nibd\n{|im}\n{|am}\nim\n");
    assert!(accepted(&get("closure_or")));
    assert_eq!(get("borrowed"), "\nibd\nad\n");
    assert!(accepted(&get("borrowed")));
    assert!(!get("wordy").starts_with('!') && accepted(&get("wordy")), "{:?}", get("wordy"));
    for name in ["__almd_bounded_1", "__almd_bounded_2", "main"] {
        let c = get(name);
        assert!(!c.starts_with('!') && accepted(&c), "{name}: {c:?}");
    }
}
