const PROGRAM: &str = r#"effect fn raise(x: Int) -> Int = if x == 0 then err("zero") else ok(x)

effect fn keep(s: String, x: Int) -> String = if x == 0 then err("zero") else ok(s)

type Op = { run: (Int) -> Int }

fn apply_op(o: Op, x: Int) -> Int = o.run(x)

effect fn counter() -> Int = {
  var n = 0
  let bump = (k: Int) => {
    n = n + k
    n
  }
  bump(2) + bump(3)
}

effect fn raised_all(xs: List[Int]) -> List[Int] = list.map(xs, (n) => raise(n)!)!

effect fn main() -> Unit = {
  println("${raise(2)!} ${keep("s", 1)!} ${apply_op(Op { run: (n) => n + 1 }, 4)} ${counter()!}")
  println("${list.len(raised_all([1])!)}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("effect_raise.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn raised_errs_field_callees_and_scalar_cells_witness_exactly() {
    let w = witnesses();
    let get = |n: &str| w.get(n).map(String::as_str).unwrap_or("<none>").to_string();
    assert_eq!(get("raise"), "{|im}\n{|im}\n{|im}\n");
    assert!(accepted(&get("raise")));
    assert!(!get("keep").starts_with('!') && get("keep").contains('s'), "{:?}", get("keep"));
    assert!(accepted(&get("keep")), "{:?}", get("keep"));
    assert!(accepted(&get("apply_op")) && !get("apply_op").contains(|c| "iadm".contains(c)), "{:?}", get("apply_op"));
    let cell_lambda = w.iter().find(|(k, c)| k.starts_with("<lambda#") && !c.starts_with('!'));
    assert!(cell_lambda.is_some(), "a scalar-cell lambda must certify: {w:?}");
    assert!(get("raised_all").starts_with("ibd\n"), "{:?}", get("raised_all"));
    assert!(accepted(&get("raised_all")), "{:?}", get("raised_all"));
}
