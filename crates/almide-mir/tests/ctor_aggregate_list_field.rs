fn render(src: &str) -> Result<String, String> {
    let src = src.to_string();
    std::thread::Builder::new()
        .stack_size(256 << 20)
        .spawn(move || almide_mir::pipeline::try_render_rust_source(&src).map_err(|e| format!("{e:?}")))
        .expect("spawn")
        .join()
        .expect("join")
}

fn program(variant: &str, show_arm: &str, build: &str) -> String {
    format!(
        "type Arm = {{ ctor: String, body: Raw }}\n\n\
         type Raw =\n  | RName(String)\n  | {variant}\n\n\
         fn show(r: Raw) -> String =\n  match r {{\n    RName(s) => s,\n    {show_arm},\n  }}\n\n\
         fn mk(n: Int) -> Raw = if n > 0 then {build} else RName(\"none\")\n\n\
         effect fn main() -> Unit = {{\n  println(show(mk(1)))\n  println(show(mk(0)))\n}}\n"
    )
}

#[test]
fn a_list_of_tuples_or_records_is_a_constructor_field() {
    let pairs = program(
        "RRecord(String, List[(String, Raw)])",
        "RRecord(s, fs) => s + int.to_string(list.len(fs))",
        "RRecord(\"p\", [(\"a\", RName(\"x\"))])",
    );
    let records = program(
        "RMatch(Raw, List[Arm])",
        "RMatch(x, arms) => show(x) + int.to_string(list.len(arms))",
        "RMatch(RName(\"m\"), [{ ctor: \"c\", body: RName(\"z\") }])",
    );
    for (name, src) in [("pairs", pairs), ("records", records)] {
        let code = render(&src).unwrap_or_else(|e| panic!("{name} refused: {e}"));
        assert!(code.contains("fn almd_mk("), "{name}: no mk in:\n{code}");
    }
}

#[test]
fn a_map_of_heap_values_or_a_nested_list_is_a_constructor_field() {
    let map = program(
        "RMap(Map[String, Raw])",
        "RMap(m) => int.to_string(map.len(m))",
        "RMap([\"a\": RName(\"x\")])",
    );
    let nested = program(
        "RNest(List[List[String]])",
        "RNest(xs) => int.to_string(list.len(xs))",
        "RNest([[\"a\"], [\"b\"]])",
    );
    for (name, src) in [("map", map), ("nested list", nested)] {
        let code = render(&src).unwrap_or_else(|e| panic!("{name} refused: {e}"));
        assert!(code.contains("fn almd_mk("), "{name}: no mk in:\n{code}");
    }
}

#[test]
fn a_map_of_scalar_values_is_a_constructor_field() {
    let src = program(
        "RVals(Map[String, Float])",
        "RVals(m) => int.to_string(map.len(m))",
        "RVals([\"a\": 1.5])",
    );
    let code = render(&src).unwrap_or_else(|e| panic!("map of scalars refused: {e}"));
    assert!(code.contains("fn almd_mk("), "no mk in:\n{code}");
}
