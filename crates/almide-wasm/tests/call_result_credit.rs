mod harness;
use harness::run_wasm;

fn program(n: u32, body: &str) -> String {
    format!(
        r#"fn mk(n: Int) -> List[Int] = {{
  let a = [n, n, n]
  a
}}

fn mk2(n: Int) -> List[Int] = [n, n, n]

fn via(n: Int) -> List[Int] = mk(n)

fn take(xs: List[Int]) -> Int = 3

fn bind_then_tail(n: Int) -> Int = {{
  let x = mk(n)
  take(x)
}}

fn grow(n: Int) -> String = {{
  let s = "x" + "y"
  s
}}

fn pair(n: Int) -> (Int, Int) = (n, n + 1)

fn words(n: Int) -> List[String] = ["a", "b"]

fn maybe(n: Int) -> Int? = if n >= 0 then some(n) else none

fn scratch_tail(n: Int) -> String = float.to_string(float.from(n) + 0.5)

effect fn main() -> Unit = {{
  var total = 0
  for i in 0..<{n} {{
{body}
  }}
  println("${{total}}")
}}
"#
    )
}

fn heap_of(src: &str) -> (u64, String) {
    let ir = almide_spine::s5::lower_to_ir("credit.almd", src).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    let out = run_wasm(&bytes).expect("run");
    assert_eq!(out.exit, 0, "{}", out.stderr);
    (out.heap_end.expect("__heap"), out.stdout.trim().to_string())
}

fn flat(name: &str, body: &str, expect_1000: &str, expect_8000: &str) {
    flat_in(program, name, body, expect_1000, expect_8000);
}

fn flat_in(program: fn(u32, &str) -> String, name: &str, body: &str, expect_1000: &str, expect_8000: &str) {
    let (h1, o1) = heap_of(&program(1000, body));
    let (h8, o8) = heap_of(&program(8000, body));
    assert_eq!(o1, expect_1000, "{name}: output at N=1000");
    assert_eq!(o8, expect_8000, "{name}: output at N=8000");
    assert_eq!(h1, h8, "{name}: the high-water mark must not grow with N (N=1000 {h1} B, N=8000 {h8} B — {} B per call leaked)", (h8 - h1) / 7000);
}

#[test]
fn a_list_of_strings_releases_its_elements() {
    flat(
        "let xs = [str(i), str(i + 1)]",
        "    let xs = [int.to_string(i), int.to_string(i + 1)]\n    total = total + list.len(xs)",
        "2000",
        "16000",
    );
}

#[test]
fn a_copied_spine_holds_its_own_element_credits() {
    flat(
        "let ys = list.slice(xs, 0, 2) + list.reverse(xs)",
        "    let xs = [int.to_string(i), \"b\", \"c\"]\n    let ys = list.slice(xs, 0, 2) + list.reverse(xs)\n    let zs = xs |> list.filter((s) => string.len(s) > 0)\n    total = total + list.len(ys) + list.len(zs)",
        "8000",
        "64000",
    );
}

#[test]
fn a_shape_block_releases_its_handle_payload() {
    flat(
        "let o = some(str); let r: Result[List[Int], String] = ok([i]); let t = (str, [i])",
        "    let o = some(int.to_string(i))\n    let r: Result[List[Int], String] = ok([i])\n    let t = (int.to_string(i), [i, i])\n    let (a, b) = t\n    total = total + string.len(o ?? \"\") + list.len(r ?? []) + string.len(a) + list.len(b)",
        "8780",
        "85780",
    );
}

#[test]
fn a_map_releases_its_entries() {
    flat(
        "let m = map.from_list([(str, [str])]); m[k] = v; let m2 = m",
        "    var m = map.from_list([(int.to_string(i % 7), [int.to_string(i % 7)]), (\"b\", [\"y\"])])\n    m[\"c\" + int.to_string(i % 7)] = [\"z\"]\n    m[\"b\"] = [int.to_string(i % 7)]\n    let m2 = m\n    let m3 = map.set(m2, \"b\", [\"q\"])\n    let m4 = map.remove(m3, \"c\" + int.to_string(i % 7))\n    total = total + map.len(m) + map.len(m2) + map.len(m3) + map.len(m4)",
        "11000",
        "88000",
    );
}

#[test]
fn a_set_releases_its_members() {
    flat(
        "let s = set.from_list([str, \"b\"]); set.insert / union / to_list",
        "    let s = set.from_list([int.to_string(i % 7), \"b\"])\n    let t = set.insert(s, \"c\" + int.to_string(i % 7))\n    let u = set.union(t, set.from_list([\"d\", int.to_string(i % 7)]))\n    total = total + set.len(s) + set.len(t) + set.len(u) + list.len(set.to_list(u))",
        "13000",
        "104000",
    );
}

#[test]
fn a_list_of_options_of_strings_releases_every_level() {
    flat(
        "let xs: List[String?] = [some(str), none]",
        "    let xs: List[String?] = [some(int.to_string(i)), none, some(\"k\")]\n    let ys = list.filter(xs, (o) => option.is_some(o))\n    total = total + list.len(xs) + list.len(ys)",
        "5000",
        "40000",
    );
}

#[test]
fn a_bound_call_result_is_released() {
    flat("let x = mk(i)", "    let x = mk(i)\n    total = total + list.len(x)", "3000", "24000");
}

#[test]
fn a_certainly_fresh_tail_result_is_released() {
    flat("let x = mk2(i)", "    let x = mk2(i)\n    total = total + list.len(x)", "3000", "24000");
}

#[test]
fn a_call_in_tail_position_hands_over_one_credit() {
    flat("let x = via(i)", "    let x = via(i)\n    total = total + list.len(x)", "3000", "24000");
}

#[test]
fn an_assigned_call_result_is_released() {
    flat(
        "x = mk(i)",
        "    var x = mk(i)\n    x = mk(i + 1)\n    total = total + list.len(x)",
        "3000",
        "24000",
    );
}

#[test]
fn a_fresh_string_result_is_released() {
    flat("let s = grow(i)", "    let s = grow(i)\n    total = total + string.len(s)", "2000", "16000");
}


#[test]
fn a_return_call_releases_the_owned_locals_before_the_jump() {
    flat("let x = mk(i); take(x)", "    total = total + bind_then_tail(i)", "3000", "24000");
}

#[test]
fn a_call_result_argument_moves_into_the_callee() {
    flat("take(mk(i))", "    total = total + take(mk(i))", "3000", "24000");
    flat(
        "string.len(int.to_string(i))",
        "    total = total + string.len(int.to_string(i))",
        "2890",
        "30890",
    );
}

#[test]
fn a_born_here_value_read_by_a_consumer_is_released() {
    flat("for x in list.range(0, 3)", "    for x in list.range(0, 3) { total = total + x }", "3000", "24000");
    flat(
        "match string.slice(..)",
        "    total = total + (match string.slice(\"abcdef\", 1, 3) { \"bc\" => 1, _ => 0 })",
        "1000",
        "8000",
    );
    flat("list.range(0, 4)[2]", "    total = total + list.range(0, 4)[2]", "2000", "16000");
    flat(
        "\"<${int.to_string(i)}>\"",
        "    total = total + string.len(\"<${int.to_string(i)}>\")",
        "4890",
        "46890",
    );
    flat("mk(i) + [4] + [5, 6]", "    let t = mk(i) + [4] + [5, 6]\n    total = total + list.len(t)", "6000", "48000");
    flat(
        "\"a\" + int.to_string(i % 10) + \"b\"",
        "    let t = \"a\" + int.to_string(i % 10) + \"b\"\n    total = total + string.len(t)",
        "3000",
        "24000",
    );
}

fn err_exit_heap(n: u32, fail: bool) -> (u64, String) {
    let cmp = if fail { ">=" } else { "<" };
    let ncmp = if fail { "<" } else { ">=" };
    let src = format!(
        r#"effect fn boom(n: Int) -> Int = if n {cmp} 0 then err("no") else ok(1)

effect fn work(xs: List[Int], n: Int) -> Int = {{
  let y = [n, n, n]
  let v = boom(n)!
  v + list.len(xs) + list.len(y)
}}

effect fn raise(xs: List[Int], n: Int) -> Int = {{
  let y = [n, n]
  if n {cmp} 0 then err("raised") else ok(list.len(xs) + list.len(y))
}}

effect fn guarded(xs: List[Int], n: Int) -> Int = {{
  let y = [n, n]
  guard n {ncmp} 0 else err("guarded")
  ok(list.len(xs) + list.len(y))
}}

effect fn main() -> Unit = {{
  var total = 0
  for i in 0..<{n} {{
    total = total + (match work([i, i], i) {{ ok(v) => v, err(_) => 1 }})
    total = total + (match raise([i], i) {{ ok(v) => v, err(_) => 1 }})
    total = total + (match guarded([i], i) {{ ok(v) => v, err(_) => 1 }})
  }}
  println("${{total}}")
}}
"#
    );
    let ir = almide_spine::s5::lower_to_ir("errexit.almd", &src).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    let out = run_wasm(&bytes).expect("run");
    assert_eq!(out.exit, 0, "{}", out.stderr);
    (out.heap_end.expect("__heap"), out.stdout.trim().to_string())
}

#[test]
fn an_error_exit_releases_the_frame_like_the_ok_exit() {
    let (ok1, o1) = err_exit_heap(1000, false);
    let (ok8, o8) = err_exit_heap(8000, false);
    let (er1, e1) = err_exit_heap(1000, true);
    let (er8, e8) = err_exit_heap(8000, true);
    assert_eq!((o1.as_str(), o8.as_str()), ("12000", "96000"));
    assert_eq!((e1.as_str(), e8.as_str()), ("3000", "24000"));
    let ok_growth = (ok8 - ok1) / 7000;
    let err_growth = (er8 - er1) / 7000;
    assert!(
        err_growth <= ok_growth,
        "the err exit leaks what the ok exit releases: {err_growth} B per call on the err path vs {ok_growth} B on the ok path"
    );
}

#[test]
fn an_effect_call_releases_its_heap_argument_credit() {
    fn mut_param(n: u32, body: &str) -> String {
        format!(
            r#"effect fn poke(mut b: Buf, v: Int) -> Unit = bytes.put_int(b, 0, v, U8)

effect fn width(b: Bytes) -> Int = ok(bytes.len(b))

effect fn main() -> Unit = {{
  var total = 0
  var held = bytes.zeros(64)
  var i = 0
  while i < {n} {{
{body}
    i = i + 1
  }}
  println("${{total}}")
}}
"#
        )
    }
    flat_in(
        mut_param,
        "poke(fresh buffer)!",
        "    var b = bytes.zeros(64)\n    poke(b, 7)!\n    total = total + (bytes.get(b, 0) ?? 0)",
        "7000",
        "56000",
    );
    flat_in(
        mut_param,
        "poke(held buffer)!",
        "    poke(held, 7)!\n    total = total + (bytes.get(held, 0) ?? 0)",
        "7000",
        "56000",
    );
    flat_in(
        mut_param,
        "width(fresh buffer)!",
        "    let t = bytes.zeros(64)\n    total = total + width(t)!",
        "64000",
        "512000",
    );
}

#[test]
fn a_linked_tail_call_releases_the_frame() {
    fn heap(n: u32) -> (u64, String) {
        let src = format!(
            r#"fn wrap(s: String) -> String = string.to_upper(s)

effect fn main() -> Unit = {{
  var total = 0
  for i in 0..<{n} {{
    // Bound, not inline: a fresh temporary handed to a native op is a
    // leak class of its own (#2004) and would mask this row; `to_upper`
    // rather than `trim` because string_trim leaks inside its own body
    // (#2005, 96 B per call) — the wrapper is what this row measures.
    let s = " x" + "y"
    let t = wrap(s)
    total = total + string.len(t)
  }}
  println("${{total}}")
}}
"#
        );
        let ir = almide_spine::s5::lower_to_ir("linked_tail.almd", &src).expect("front");
        let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
        let out = run_wasm(&bytes).expect("run");
        assert_eq!(out.exit, 0, "{}", out.stderr);
        (out.heap_end.expect("__heap"), out.stdout.trim().to_string())
    }
    let (h1, o1) = heap(1000);
    let (h8, o8) = heap(8000);
    assert_eq!(o1, "3000");
    assert_eq!(o8, "24000");
    assert_eq!(h1, h8, "linked tail call: the high-water mark must not grow with N (N=1000 {h1} B, N=8000 {h8} B — {} B per call leaked)", (h8 - h1) / 7000);
}

fn append_heap(n: u32) -> (u64, String) {
    let src = format!(
        r#"effect fn main() -> Unit = {{
  var b = bytes.buf(0)
  for i in 0..<{n} {{
    bytes.append_int(b, i, U16Le)
  }}
  println("${{bytes.len(b)}}")
}}
"#
    );
    let ir = almide_spine::s5::lower_to_ir("append.almd", &src).expect("front");
    let bytes = almide_wasm::emit_program(&ir).expect("the structural leg lowers the probe");
    let out = run_wasm(&bytes).expect("run");
    assert_eq!(out.exit, 0, "{}", out.stderr);
    (out.heap_end.expect("__heap"), out.stdout.trim().to_string())
}

#[test]
fn a_registry_tail_call_releases_its_owned_param() {
    let (h1, o1) = append_heap(1000);
    let (h2, o2) = append_heap(2000);
    assert_eq!(o1, "2000");
    assert_eq!(o2, "4000");
    assert!(
        (h2 as f64) < 2.5 * (h1 as f64),
        "bytes.append_* loop is not linear: N=1000 {h1} B, N=2000 {h2} B"
    );
}

#[test]
fn a_printed_call_result_is_released() {
    flat(
        "eprintln(int.to_string(i))",
        "    eprintln(int.to_string(i))\n    total = total + 1",
        "1000",
        "8000",
    );
}

#[test]
fn a_prim_body_with_owned_locals_releases_them_after_its_tail_call() {
    flat(
        "let s = scratch_tail(i)",
        "    let s = scratch_tail(i)\n    total = total + string.len(s)",
        "4890",
        "46890",
    );
}

#[test]
fn a_flat_tuple_result_is_released() {
    flat(
        "let p = pair(i)",
        "    let p = pair(i)\n    let (a, b) = p\n    total = total + b - a",
        "1000",
        "8000",
    );
}

#[test]
fn a_flat_option_result_is_released() {
    flat(
        "let o = maybe(i)",
        "    let o = maybe(i)\n    total = total + (o ?? 0) - i + 1",
        "1000",
        "8000",
    );
}

#[test]
fn a_list_of_strings_spine_is_released() {
    flat(
        "let w = words(i)",
        "    let w = words(i)\n    total = total + list.len(w)",
        "2000",
        "16000",
    );
}

const TREES: &str = r#"type Tree = Leaf | Node(Tree, Tree)

type Slot[T] = Empty | Full(T)

fn make(d: Int) -> Tree = if d == 0 then Leaf else Node(make(d - 1), make(d - 1))

fn spine(d: Int) -> Tree = match d {
  0 => Leaf,
  _ => Node(spine(d - 1), Leaf),
}

fn leafy(d: Int) -> Tree = Node(Leaf, Leaf)

fn graft(base: Tree, d: Int) -> Tree = if d == 0 then base else Node(graft(base, d - 1), Leaf)

fn slot(d: Int) -> Slot[Tree] = if d == 0 then Empty else Full(make(d))

fn size(t: Tree) -> Int = match t {
  Leaf => 1,
  Node(l, r) => size(l) + size(r) + 1,
}
"#;

fn tree_program(n: u32, body: &str) -> String {
    format!("{TREES}\neffect fn main() -> Unit = {{\n  var total = 0\n  for i in 0..<{n} {{\n{body}\n  }}\n  println(\"${{total}}\")\n}}\n")
}

#[test]
fn a_constructor_tail_hands_back_one_credit() {
    flat_in(tree_program, "leafy(i)", "    let t = leafy(i)\n    total = total + size(t)", "3000", "24000");
}

#[test]
fn an_if_over_constructors_hands_back_one_credit() {
    flat_in(
        tree_program,
        "make(3), read twice",
        "    let t = make(3)\n    total = total + size(t) + size(t)",
        "30000",
        "240000",
    );
}

#[test]
fn a_match_over_constructors_hands_back_one_credit() {
    flat_in(tree_program, "spine(4)", "    let t = spine(4)\n    total = total + size(t)", "9000", "72000");
}

#[test]
fn an_if_mixing_a_borrowed_param_and_a_fresh_arm_hands_back_one_credit() {
    flat_in(
        tree_program,
        "graft(keep, 3)",
        "    let keep = make(2)\n    let t = graft(keep, 3)\n    total = total + size(t) + size(keep)",
        "20000",
        "160000",
    );
}

#[test]
fn a_nested_build_hands_back_one_credit() {
    flat_in(
        tree_program,
        "Node(Node(Leaf, make(2)), spine(1))",
        "    let t = Node(Node(Leaf, make(2)), spine(1))\n    total = total + size(t) + size(Node(make(1), Leaf))",
        "18000",
        "144000",
    );
}

#[test]
fn a_generic_constructor_hands_back_one_credit() {
    flat_in(
        tree_program,
        "slot(i % 3)",
        "    let s = slot(i % 3)\n    total = total + match s {\n      Empty => 0,\n      Full(t) => size(t),\n    }",
        "3330",
        "26663",
    );
}

#[test]
fn a_value_keys_list_holds_its_own_key_credits() {
    let src = r#"import json

fn count(b: Value) -> Int = {
  let ks = list.map(value.as_object(b) ?? [], (kv) => kv.0)
  list.len(ks)
}

fn main() -> Unit = {
  let b = json.parse("{\"beta\":20,\"alpha\":10,\"gamma\":30}") ?? value.null()
  let n = count(b) + count(b) + count(b)
  let junk = list.map([1, 2, 3, 4, 5, 6], (x) => "zzzzzzzzzzzzzzzzzzz" + int.to_string(x))
  println("${n} ${json.stringify(b)} ${value.get_int(b, "alpha") ?? -1}")
  println(list.join(junk, ","))
}
"#;
    let (_, out) = heap_of(src);
    assert_eq!(
        out,
        "9 {\"beta\":20,\"alpha\":10,\"gamma\":30} 10\nzzzzzzzzzzzzzzzzzzz1,zzzzzzzzzzzzzzzzzzz2,zzzzzzzzzzzzzzzzzzz3,zzzzzzzzzzzzzzzzzzz4,zzzzzzzzzzzzzzzzzzz5,zzzzzzzzzzzzzzzzzzz6"
    );
}

fn growth_in(program: fn(u32, &str) -> String, name: &str, body: &str, expect_1000: &str, expect_8000: &str) -> u64 {
    let (h1, o1) = heap_of(&program(1000, body));
    let (h8, o8) = heap_of(&program(8000, body));
    assert_eq!(o1, expect_1000, "{name}: output at N=1000");
    assert_eq!(o8, expect_8000, "{name}: output at N=8000");
    (h8 - h1) / 7000
}

include!("call_result_credit_parts/tuples_and_carriers.rs");
