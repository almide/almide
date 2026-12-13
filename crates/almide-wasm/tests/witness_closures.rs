const PROGRAM: &str = r#"fn adder(xs: List[Int]) -> (List[Int]) -> Int = (ys) => list.len(ys) + list.len(xs)

fn apply(f: (List[Int]) -> Int, xs: List[Int]) -> Int = f(xs)

fn fresh_call(xs: List[Int]) -> Int = adder(xs)([3])

fn bump(xs: List[Int]) -> List[Int] = list.map(xs, (x) => x + 1)

fn big(xs: List[Int]) -> Int = list.len(list.take_while(xs, (x) => x > 1))

fn pairer(n: Int) -> (Int) -> List[Int] = (k) => {
  let t = [k, n]
  t
}

effect fn main() -> Unit = {
  let plus = adder([1, 2])
  let pair = pairer(5)
  println("${plus([3])} ${list.len(bump([1]))} ${list.len(pair(4))} ${big([2])}")
  println("${apply(plus, [1])} ${fresh_call([2])}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("closures.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn closure_frames_and_env_captures_witness_exactly() {
    let w = witnesses();
    assert_eq!(w.get("adder").map(String::as_str), Some("am\nim\n"));
    assert_eq!(w.get("pairer").map(String::as_str), Some("im\n"));
    assert_eq!(w.get("apply").map(String::as_str), Some("\nam\n"));
    assert_eq!(w.get("fresh_call").map(String::as_str), Some("\nim\nid\n"));
    assert_eq!(w.get("bump").map(String::as_str), Some("ibd\nim\n"));
    assert_eq!(w.get("big").map(String::as_str), Some("ibd\nid\n"));
    assert!(accepted(&w["big"]));
    let lambdas: Vec<(&String, &String)> = w.iter().filter(|(k, _)| k.starts_with("<lambda#")).collect();
    assert!(!lambdas.is_empty(), "the lambda bodies are witnessed: {w:?}");
    for (name, cert) in lambdas {
        assert!(!cert.starts_with("!poison"), "{name}: {cert:?}");
        if !cert.starts_with('!') {
            assert!(accepted(cert), "{name}: the portable checker must accept {cert:?}");
        }
    }
    assert!(w.values().any(|c| c == "ibd\n\n"), "{w:?}");
}
