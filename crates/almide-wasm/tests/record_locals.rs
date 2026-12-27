mod harness;
use harness::run_wasm;

const TYPES: &str = "type V2 = { x: Float, y: Float }\ntype Hit = { at: V2, depth: Float, found: Bool }\n";

fn run(src: &str) -> (String, i64) {
    let src = format!("{TYPES}{src}");
    let ir = almide_spine::s5::lower_to_ir("probe.almd", &src).expect("front");
    let plain = run_wasm(&almide_wasm::emit_program(&ir).expect("emit")).expect("run");
    let _guard = almide_wasm::alloc_count::CountGuard::set();
    let counted = run_wasm(&almide_wasm::emit_program(&ir).expect("emit")).expect("run");
    assert_eq!(plain.stdout, counted.stdout, "the counter changes no output");
    let c = counted.alloc_count.expect("counters");
    assert_eq!(c.allocs, c.frees, "every block is released");
    (counted.stdout, c.allocs as i64)
}

fn loop_of(helpers: &str, turns: usize, body: &str) -> String {
    format!(
        "{helpers}fn main() -> Unit = {{\n  let c: V2 = {{ x: 0.5, y: 0.25 }}\n  var sum = 0.0\n  for i in 0..<{turns} {{\n{body}\n  }}\n  println(float.to_string(sum))\n}}\n"
    )
}

fn costs_nothing_per_turn(helpers: &str, body: &str, ten: &str) {
    let (out, few) = run(&loop_of(helpers, 10, body));
    let (_, many) = run(&loop_of(helpers, 1000, body));
    assert_eq!(out, ten);
    assert_eq!(few, many, "the allocation count must not follow the turn count");
}

#[test]
fn a_record_read_only_by_field_is_not_allocated() {
    costs_nothing_per_turn(
        "",
        "    let p: V2 = { x: float.from(i), y: 1.0 }\n    let d: V2 = { x: p.x - c.x, y: p.y - c.y }\n    sum = sum + (d.x * d.x + d.y * d.y)",
        "248.125\n",
    );
}

#[test]
fn small_record_helpers_are_not_a_reason_to_allocate() {
    costs_nothing_per_turn(
        "fn sub(a: V2, b: V2) -> V2 = { x: a.x - b.x, y: a.y - b.y }\nfn dot(a: V2, b: V2) -> Float = a.x * b.x + a.y * b.y\n",
        "    let p: V2 = { x: float.from(i), y: 1.0 }\n    let d = sub(p, c)\n    sum = sum + dot(d, d)",
        "248.125\n",
    );
}

#[test]
fn a_record_inside_a_record_is_kept_in_locals_too() {
    costs_nothing_per_turn(
        "",
        "    let h: Hit = { at: { x: float.from(i), y: 2.0 }, depth: 0.5, found: i > 3 }\n    sum = sum + (if h.found then h.at.x * h.at.y else h.depth)",
        "80.0\n",
    );
}

#[test]
fn a_record_that_leaves_keeps_its_value() {
    let (out, _) = run(r#"fn make(k: Float) -> V2 = {
  let p: V2 = { x: k, y: k + 1.0 }
  p
}

fn main() -> Unit = {
  let p: V2 = { x: 1.0, y: 2.0 }
  let q = p
  let xs = [p, make(3.0)]
  let f = (k: Float) => p.x + k
  let same: V2 = { x: 1.0, y: 2.0 }
  var moved = p
  moved.x = 9.0
  println("${p.x} ${q.y} ${list.len(xs)} ${f(5.0)} ${p == same} ${moved.x} ${make(7.0).y}")
  println("${p}")
}
"#);
    assert_eq!(out, "1 2 2 6 true 9 8\nV2 { x: 1, y: 2 }\n");
}

#[test]
fn fields_are_evaluated_once_and_in_the_written_order() {
    let (out, _) = run(r#"fn say(k: Float) -> Float = {
  println("${k}")
  k
}

fn main() -> Unit = {
  let p: V2 = { y: say(1.0), x: say(2.0) }
  println("${p.x + p.x} ${p.y}")
}
"#);
    assert_eq!(out, "1\n2\n4 1\n");
}

#[test]
fn a_field_read_sees_the_value_at_construction() {
    let (out, _) = run(r#"fn main() -> Unit = {
  var k = 1.0
  let p: V2 = { x: k, y: k * 2.0 }
  k = 50.0
  println("${p.x} ${p.y} ${k}")
}
"#);
    assert_eq!(out, "1 2 50\n");
}

const NEAR: &str = "fn far(a: V2, b: V2, k: Int) -> Float = {\n  var t = 0.0\n  for i in 0..<k { t = t + a.x * b.y - a.y * b.x + float.from(i) }\n  t\n}\n";

#[test]
fn a_record_argument_read_by_field_is_not_allocated() {
    costs_nothing_per_turn(NEAR, "    let p: V2 = { x: float.from(i), y: 1.0 }\n    sum = sum + far(p, c, 2)", "22.5\n");
}

#[test]
fn a_record_argument_built_in_the_call_is_not_allocated() {
    costs_nothing_per_turn(NEAR, "    sum = sum + far({ x: float.from(i), y: 1.0 }, c, 2)", "22.5\n");
}

#[test]
fn a_record_that_leaves_on_one_branch_is_built_only_there() {
    let body = "    let p: V2 = { x: float.from(i), y: 1.0 }\n    if p.x == 3.0 then { kept = p } else ()\n    sum = sum + p.y";
    let program = |n: usize| loop_of("", n, body).replace("  var sum", "  var kept: V2 = c\n  var sum").replace("(sum))\n}", "(sum + kept.x))\n}");
    let (out, few) = run(&program(10));
    let (_, many) = run(&program(1000));
    assert_eq!(out, "13.0\n");
    assert_eq!(few, many);
}

#[test]
fn a_field_written_by_the_call_keeps_the_write() {
    let (out, _) = run(r#"type Bag = { items: List[Float], n: Int }

fn put(mut xs: List[Float], p: V2, k: Int) -> Unit = {
  for i in 0..<k { list.push(xs, p.x + p.y + float.from(i)) }
}

fn main() -> Unit = {
  var b: Bag = { items: [], n: 0 }
  put(b.items, { x: 1.0, y: 2.0 }, 2)
  println("${b.items}")
}
"#);
    assert_eq!(out, "[3, 4]\n");
}

#[test]
fn a_changed_copy_of_a_split_record_is_one_block() {
    let program = |n: usize| {
        let body = "    let p: V2 = { x: float.from(i), y: 1.0 }\n    if p.x < 5.0 then { kept = { ...p, y: p.y + p.x } } else ()\n    sum = sum + p.y";
        loop_of("", n, body).replace("  var sum", "  var kept: V2 = c\n  var sum").replace("(sum))\n}", "(sum + kept.x + kept.y))\n}")
    };
    let (out, few) = run(&program(10));
    let (_, none) = run(&program(0));
    assert_eq!(out, "19.0\n");
    assert_eq!(few - none, 5, "five turns build one record each");
}

#[test]
fn helpers_that_read_a_buffer_or_pass_fields_on_do_not_allocate() {
    let helpers = "fn at(s: Span, i: Int) -> Float = bytes.get_float(s, i * 8, F64Le)\n\n\
fn point(s: Span, i: Int) -> V2 = { x: at(s, i), y: at(s, i + 1) }\n\n\
fn low(a: Float, b: Float) -> Float = if a < b then a else b\n\n\
fn near(c: V2, r: Float, a: V2, b: V2) -> Bool = low(a.x, b.x) <= c.x + r and low(a.y, b.y) <= c.y + r\n\n\
fn scan(t: Span, c: V2, turns: Int) -> Float = {\n  var sum = 0.0\n  for i in 0..<turns {\n    let a = point(t, i % 2)\n    let b = point(t, i % 3)\n    \
if near(c, 1.0, a, b) then { sum = sum + a.x + b.y } else ()\n  }\n  sum\n}\n\n";
    let program = |turns: usize| {
        format!("{helpers}fn main() -> Unit = {{\n  var t: Buf = bytes.buf(64)\n  for i in 0..<8 {{ bytes.put_float(t, i * 8, float.from(i), F64Le) }}\n  println(float.to_string(scan(t, {{ x: 0.5, y: 0.25 }}, {turns})))\n}}\n")
    };
    let (_, few) = run(&program(10));
    let (_, many) = run(&program(1000));
    assert_eq!(few, many, "the allocation count must not follow the turn count");
}

#[test]
fn an_inlined_read_past_the_end_still_stops_in_a_loop() {
    let src = r#"fn at(s: Span, i: Int) -> Float = bytes.get_float(s, i * 8, F64Le)

fn point(s: Span, i: Int) -> V2 = { x: at(s, i), y: at(s, i + 1) }

fn scan(t: Span, from: Int, to: Int) -> Float = {
  var sum = 0.0
  for i in from..<to { sum = sum + point(t, i).y }
  sum
}

fn main() -> Unit = {
  let t: Buf = bytes.buf(32)
  println(float.to_string(scan(t, FROM, TO)))
}
"#;
    let outcome = |from: &str, to: &str| {
        let src = format!("{TYPES}{}", src.replace("FROM", from).replace("TO", to));
        let ir = almide_spine::s5::lower_to_ir("probe.almd", &src).expect("front");
        let r = run_wasm(&almide_wasm::emit_program(&ir).expect("emit")).expect("run");
        (r.exit, r.stdout)
    };
    assert_eq!(outcome("0", "3"), (0, "0.0\n".to_string()));
    for (from, to) in [("0", "4"), ("-1", "2"), ("1152921504606846975", "1152921504606846976")] {
        let (exit, out) = outcome(from, to);
        assert_eq!((exit, out.as_str()), (1, ""), "{from}..<{to} reads outside the 32 bytes");
    }
}

const SPHERE: &str = "fn hit(c: V2, k: Float) -> Hit = {\n  let far = c.x > k\n  if far then { at: { x: c.x / k, y: c.y }, depth: c.x - k, found: true } else { at: c, depth: 0.0, found: false }\n}\n\n\
fn best(c: V2, k: Float) -> Hit = if k > 4.0 then hit(c, k) else hit(c, k + 1.0)\n";

#[test]
fn a_call_read_for_one_field_builds_no_record() {
    costs_nothing_per_turn(SPHERE, "    sum = sum + hit({ x: 5.0, y: 1.0 }, float.from(i)).depth", "15.0\n");
    costs_nothing_per_turn(SPHERE, "    sum = sum + best({ x: 5.0, y: 1.0 }, float.from(i)).depth", "10.0\n");
}

#[test]
fn a_field_that_can_stop_is_still_computed() {
    let src = format!(
        "{TYPES}type Two = {{ a: Int, b: Int }}\n\nfn two(n: Int) -> Two = {{ a: 7, b: 10 / n }}\n\nfn main() -> Unit = println(\"${{two(N).a}}\")\n"
    );
    let outcome = |n: &str| {
        let ir = almide_spine::s5::lower_to_ir("probe.almd", &src.replace('N', n)).expect("front");
        let r = run_wasm(&almide_wasm::emit_program(&ir).expect("emit")).expect("run");
        (r.exit, r.stdout)
    };
    assert_eq!(outcome("5"), (0, "7\n".to_string()));
    assert_eq!(outcome("0"), (1, String::new()));
}
