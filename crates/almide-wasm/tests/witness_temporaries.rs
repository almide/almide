const PROGRAM: &str = r#"type Box =
  | Full(String)
  | Empty

fn take(xs: List[Int]) -> Int = 3

fn mk(n: Int) -> List[Int] = {
  let a = [n, n]
  a
}

fn nest_owned() -> Int = take(mk(3))

fn nest_borrowed() -> Int = list.len(mk(3))

fn nest_deep(n: Int) -> Int = take(mk(list.len(mk(n))))

fn cat(s: String) -> String = s + "!" + s

fn wrap(xs: List[Int]) -> Option[List[Int]] = some(xs)

fn wrap_fresh() -> Option[List[Int]] = some(mk(1))

fn boxed(s: String) -> Box = Full(s)

fn listed(s: String) -> List[String] = [s, "x"]

fn short(a: Bool, xs: List[Int]) -> Bool = a and take(xs) > 0

fn eq_fresh(x: Option[Int]) -> Bool = x == some(1)

effect fn main() -> Unit = {
  println("${nest_owned()} ${nest_borrowed()} ${nest_deep(2)} ${cat("a")}")
  println("${list.len(wrap([1]) ?? [])} ${list.len(wrap_fresh() ?? [])} ${list.len(listed("y"))}")
  let b = boxed("z")
  println("${short(true, [1])} ${eq_fresh(some(1))}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("temporaries.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn temporaries_witness_exactly_and_unhooked_shapes_decline() {
    let w = witnesses();
    let expect = [
        ("nest_owned", "im\n"),
        ("nest_borrowed", "id\n"),
        ("nest_deep", "id\nim\n"),
        ("cat", "\nim\nim\n"),
        ("wrap", "am\nim\n"),
        ("wrap_fresh", "im\nim\n"),
        ("boxed", "am\nim\n"),
        ("listed", "am\nim\nim\n"),
    ];
    for (name, cert) in expect {
        let got = w.get(name).unwrap_or_else(|| panic!("{name} must be witnessed; got {:?}", w.get(name)));
        assert_eq!(got, cert, "{name}");
        assert!(accepted(got), "{name}: the portable checker must accept {got:?}");
    }
    let short = w.get("short").map(String::as_str).unwrap_or("<none>");
    assert_eq!(short, "{ibm|id}\n");
    assert!(accepted(short));
    let eq = w.get("eq_fresh").map(String::as_str).unwrap_or("<none>");
    assert_eq!(eq, "\nibd\n");
    assert!(accepted(eq));
}
