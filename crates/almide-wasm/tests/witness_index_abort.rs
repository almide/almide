const PROGRAM: &str = r#"fn elem_at(xs: List[String], i: Int) -> String = xs[i]

fn tagged_at(xs: List[String], i: Int) -> String = {
  let t = xs[0] + "!"
  t + xs[i]
}

fn half(n: Int) -> Result[Int, String] = if n % 2 == 0 then ok(n / 2) else err("odd")

effect fn main() -> Unit = {
  let keep = "k${elem_at(["a", "b"], 1)}"
  let h = half(4)!
  println("${keep} ${h} ${tagged_at(["p", "q"], 1)}")
}
"#;

fn witnesses() -> std::collections::BTreeMap<String, String> {
    let ir = almide_spine::s5::lower_to_ir("index_abort.almd", PROGRAM).expect("front");
    almide_wasm::witness::start_collecting();
    let _ = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    almide_wasm::witness::take().into_iter().collect()
}

fn accepted(cert: &str) -> bool {
    almide_verify::check(almide_verify::Property::Ownership, cert.as_bytes())
}

#[test]
fn index_views_and_main_aborts_witness_exactly() {
    let w = witnesses();
    let get = |n: &str| w.get(n).map(String::as_str).unwrap_or("<none>").to_string();
    for name in ["elem_at", "tagged_at", "main"] {
        let c = get(name);
        assert!(!c.starts_with('!') && accepted(&c), "{name}: {c:?}");
    }
    assert_eq!(get("elem_at"), "\n{|am}\n");
    assert!(get("tagged_at").contains("{|im}\n{|im}\n"), "{:?}", get("tagged_at"));
    assert!(get("main").starts_with("im\nim\nid\n"), "{:?}", get("main"));
    assert!(!get("main").contains("{i|"), "{:?}", get("main"));
}
