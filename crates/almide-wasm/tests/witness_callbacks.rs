const PROGRAM: &str = r#"import fan

effect fn up(s: String) -> Result[String, String] = if s == "" then err("empty") else ok(s + "!")

effect fn fan_bang(xs: List[String]) -> List[String] = fan.map(xs, (s) => up(s))!

fn bang(xs: List[String]) -> List[String] = list.map(xs, (s) => s + "!")

fn same(xs: List[String]) -> List[String] = list.map(xs, (s) => s)

fn kept(xs: List[String]) -> List[String] = list.filter(xs, (s) => string.len(s) > 1)

fn total(xs: List[String]) -> Int = list.fold(xs, 0, (acc, s) => acc + string.len(s))

fn joined(xs: List[String]) -> String = list.fold(xs, "", (acc, s) => acc + s)

fn fused(xs: List[String]) -> Int = list.fold(list.map(xs, (s) => string.len(s)), 0, (a, n) => a + n)

fn first(xs: List[String]) -> String? = list.find(xs, (s) => string.len(s) > 1)

fn any_long(xs: List[String]) -> Bool = list.any(xs, (s) => string.len(s) > 1)

fn every(xs: List[String]) -> Bool = list.all(xs, (s) => string.len(s) > 1)

fn many(xs: List[String]) -> Int = list.count(xs, (s) => string.len(s) > 1)

effect fn main() -> Unit = {
  let xs = ["a", "bc"]
  println("${bang(xs)} ${same(xs)} ${kept(xs)} ${total(xs)} ${joined(xs)} ${fused(xs)} ${first(xs) ?? ""}")
  println("${any_long(xs)} ${every(xs)} ${many(xs)}")
  println("${fan_bang(xs)!}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("callbacks.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn inlined_callbacks_witness_per_element_and_other_shapes_decline() {
    let w = witnesses();
    for name in ["bang", "same", "kept", "total", "joined", "first", "any_long", "every", "many", "fan_bang"] {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed"));
        assert!(!got.starts_with('!'), "{name}: {got:?}");
        assert!(accepted(got), "{name}: the portable checker must accept {got:?}");
    }
    assert!(w["bang"].ends_with("im\nim\n"), "{:?}", w["bang"]);
    assert!(w["same"].contains("am\n"), "{:?}", w["same"]);
    assert_eq!(w["joined"], "ibd\nim\n\nim\n\n\nim\nim\n");
    assert!(w["first"].contains("{|am}\n"), "{:?}", w["first"]);
    assert!(w["fan_bang"].contains("{id|im}\n{|im}\n") || w["fan_bang"].contains("{id|im}\n\n{|im}\n"), "{:?}", w["fan_bang"]);
    assert_eq!(w["fused"], "ibd\n\n");
    assert!(accepted(&w["fused"]));
}
