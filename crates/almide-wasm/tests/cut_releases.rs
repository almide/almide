mod harness;

const HEAD: &str = r#"fn dig(n: Int) -> Int = {
  var i = 0
  while i >= 0 { i = (i + n) % 1000003 }
  i
}
fn late(x: Int) -> Int = if x == 2 then dig(x) else x
fn text(x: Int) -> String = "t${late(x)}"
"#;

const CUT: [&str; 20] = [
    "list.len(list.map([1, 2, 3], (x) => late(x)))",
    "list.len(list.map([1, 2, 3], (x) => text(x)))",
    "list.len(list.map([1, 2, 3], (x) => [text(x), \"b\"]))",
    "list.len(list.map([1, 2, 3], (x) => (x, text(x))))",
    "list.len(list.map([\"a\", \"b\"], (s) => s + text(2)))",
    "list.len(list.filter([\"a\", \"b\"], (s) => string.len(s + \"x\") == late(2)))",
    "list.len(list.flat_map([1, 2, 3], (x) => [text(x), \"b\"]))",
    "list.len(list.filter_map([1, 2, 3], (x) => if x == 9 then none else some(text(x))))",
    "string.len(list.fold([1, 2, 3], \"s\", (acc, x) => acc + text(x)))",
    "list.len(list.fold([1, 2, 3], [\"s\"], (acc, x) => acc + [text(x)]))",
    "list.len(list.sort_by([\"cc\", \"a\", \"b\"], (s) => late(string.len(s))))",
    "if list.any([1, 2, 3], (x) => text(x) == \"t9\") then 1 else 0",
    "string.len(list.find([\"a\", \"b\"], (s) => text(2) == s) ?? \"none\")",
    "string.len(option.map(some(2), (x) => text(x)) ?? \"none\")",
    "map.len(map.map([\"k\": 2, \"j\": 1], (x) => text(x)))",
    "string.len(\"a\" + text(1) + text(2) + \"b\")",
    "list.len([\"a\" + \"b\", text(1), text(2)])",
    "list.len(list.iterate(1, (x) => late(x + 1), 1000000000000))",
    "list.len(list.iterate(\"s\", (s) => s + text(2), 1000000000000))",
    "list.binary_search_with([1, 2, 3, 4], 3, (a, b) => late(2) + a - b) ?? 9",
];

fn answer(body: &str) -> (String, i64) {
    let source = format!("{HEAD}\neffect fn main() -> Unit = {{\n  println(\"${{fan.bounded(compute.us(60)) {{ {body} }} ?? -2}}\")\n}}\n");
    let ir = almide_spine::s5::lower_to_ir("spec/wasm_cross/cut.almd", &source).unwrap_or_else(|e| panic!("{body}: {e:?}"));
    let _armed = almide_wasm::alloc_count::CountGuard::set();
    let bytes = almide_wasm::emit_program(&ir).unwrap_or_else(|e| panic!("{body}: {e:?}"));
    let ran = harness::run_wasm(&bytes).expect("engine");
    (ran.stdout, ran.alloc_count.expect("counters").live())
}

#[test]
fn a_cut_releases_what_every_frame_was_building() {
    let wrong: Vec<String> = CUT.iter().filter_map(|body| {
        let got = answer(body);
        (got != ("-2\n".to_string(), 0)).then(|| format!("{body}: {got:?}"))
    }).collect();
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}
