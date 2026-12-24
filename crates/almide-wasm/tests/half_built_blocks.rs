mod harness;
use harness::run_wasm;

fn leaves_nothing_live(ret: &str, body: &str) {
    let src = format!(
        r#"type R = {{ a: String, b: String }}

type T = | A | S(String)

fn joined(a: String, b: String) -> String = a + b

fn guarded(s: String) -> String! = {{
  guard s == "zz" else err("no")
  ok(s)
}}

fn make(r: R, s: String) -> {ret}! = ok({body})

effect fn main() -> Unit = {{
  for i in 0..<3 {{
    let s = int.to_string(i)
    match make(R {{ a: "q" + s, b: "z" + s }}, s) {{
      ok(_) => println("built"),
      err(e) => println(e),
    }}
  }}
}}
"#
    );
    let ir = almide_spine::s5::lower_to_ir("probe.almd", &src).unwrap_or_else(|e| panic!("front: {e:?}\n{src}"));
    let _armed = almide_wasm::alloc_count::CountGuard::set();
    let bytes = almide_wasm::emit_program(&ir).expect("emit");
    let r = run_wasm(&bytes).expect("run");
    assert_eq!((r.exit, r.stdout.as_str()), (0, "no\nno\nno\n"), "{body}: {}", r.stderr);
    let count = r.alloc_count.expect("the armed module exports the counters");
    assert_eq!(count.live(), 0, "{body}: {count}");
}

const GUARD: &str = "{\n  guard s == \"zz\" else err(\"no\")\n  \"b\" + s\n}";

#[test]
fn a_guard_in_a_list_element_leaves_no_half_built_list() {
    leaves_nothing_live("List[String]", &format!("[\"a\" + s, {GUARD}]"));
}

#[test]
fn a_guard_in_a_map_value_leaves_no_half_built_map() {
    leaves_nothing_live("Map[String, String]", &format!("[\"a\" + s: {GUARD}]"));
}

#[test]
fn a_guard_in_a_spread_leaves_no_half_built_record() {
    leaves_nothing_live("R", &format!("{{ ...r, a: {GUARD} }}"));
}

#[test]
fn a_guard_in_a_call_argument_leaves_no_half_built_variant() {
    leaves_nothing_live("T", &format!("S(joined(\"a\" + s, {GUARD}))"));
}

#[test]
fn a_failing_bang_in_the_same_places_leaves_nothing_either() {
    leaves_nothing_live("List[String]", "[\"a\" + s, guarded(s)!]");
    leaves_nothing_live("Map[String, String]", "[\"a\" + s: guarded(s)!]");
    leaves_nothing_live("R", "{ ...r, a: guarded(s)! }");
}
