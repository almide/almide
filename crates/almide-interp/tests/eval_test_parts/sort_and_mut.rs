#[test]
fn sort_by_int_key_is_stable() {
    let src = r#"
fn main() -> Unit = {
  let xs = [(3, "a"), (1, "b"), (3, "c"), (1, "d"), (2, "e")]
  let sorted = list.sort_by(xs, (p) => p.0)
  println("${sorted}")
}"#;
    expect_out(src, r#"[(1, "b"), (1, "d"), (2, "e"), (3, "a"), (3, "c")]
"#);
}

#[test]
fn results_order_ok_before_err_then_by_payload() {
    let src = r#"
fn main() -> Unit = {
  let a: Result[Bool, String] = ok(true)
  let b: Result[Bool, String] = ok(false)
  let e: Result[Bool, String] = err("x")
  let f: Result[Bool, String] = err("a")
  println("sort_by = ${list.sort_by([0, 1, 2, 3], (i) => if i == 0 then a else if i == 1 then e else if i == 2 then b else f)}")
  println("sort = ${list.sort([a, e, b, f])}")
  var h = heap.from_list([a, b, a, e])
  println("pop = ${heap.pop(h)} ${heap.pop(h)}")
  let r: List[Result[Int, Int]] = [err(3), ok(5), err(1), ok(2)]
  println("ri = ${list.sort(r)}")
}"#;
    expect_out(src, "sort_by = [2, 0, 3, 1]\nsort = [ok(false), ok(true), err(\"a\"), err(\"x\")]\npop = some(ok(false)) some(ok(true))\nri = [ok(2), ok(5), err(1), err(3)]\n");
}

#[test]
fn sort_by_negative_int_key() {
    let src = r#"
fn main() -> Unit = {
  let ns = [3, -1, 0, -5, 2]
  println("${list.sort_by(ns, (n) => n)}")
}"#;
    expect_out(src, "[-5, -1, 0, 2, 3]\n");
}

#[test]
fn sort_by_string_key() {
    let src = r#"
fn main() -> Unit = {
  let ws = ["banana", "apple", "cherry", "apple"]
  let sorted = list.sort_by(ws, (w) => w)
  println("${sorted}")
}"#;
    expect_out(src, r#"["apple", "apple", "banana", "cherry"]
"#);
}

#[test]
fn sort_by_derived_string_len_key() {
    let src = r#"
fn main() -> Unit = {
  let xs = ["bb", "a", "ccc", "dd"]
  let sorted = list.sort_by(xs, (s) => string.len(s))
  println("${sorted}")
}"#;
    expect_out(src, r#"["a", "bb", "dd", "ccc"]
"#);
}

#[test]
fn sort_by_float_derived_key_is_stable() {
    let src = r#"
fn main() -> Unit = {
  let pts = [(2, 3.5), (1, 9.9), (2, 1.1), (1, 0.0)]
  let sorted = list.sort_by(pts, (p) => p.0)
  println("${sorted}")
}"#;
    expect_out(src, "[(1, 9.9), (1, 0), (2, 3.5), (2, 1.1)]\n");
}

#[test]
fn sort_by_empty_list() {
    let src = r#"
fn main() -> Unit = {
  let xs: List[Int] = []
  println("${list.sort_by(xs, (n) => n)}")
}"#;
    expect_out(src, "[]\n");
}

#[test]
fn sort_orders_a_record_by_field_declaration_order() {
    let src = r#"
type Inner: Ord = { n: Int, s: String }
fn main() -> Unit = {
  let xs = [Inner { n: 2, s: "x" }, Inner { n: 1, s: "y" }, Inner { n: 1, s: "a" }]
  println("${list.sort(xs)}")
}"#;
    expect_out(
        src,
        "[Inner { n: 1, s: \"a\" }, Inner { n: 1, s: \"y\" }, Inner { n: 2, s: \"x\" }]\n",
    );
}

#[test]
fn sort_orders_a_record_written_in_permuted_field_order_identically() {
    let src = r#"
type Inner: Ord = { n: Int, s: String }
fn main() -> Unit = {
  let xs = [Inner { s: "a", n: 2 }, Inner { s: "z", n: 1 }]
  println("${list.sort(xs)}")
}"#;
    expect_out(src, "[Inner { n: 1, s: \"z\" }, Inner { n: 2, s: \"a\" }]\n");
}

#[test]
fn sort_orders_a_variant_by_case_order_then_payload() {
    let src = r#"
type Shape: Ord = | Dot | Line{ len: Int } | Box{ w: Int, h: Int }
fn main() -> Unit = {
  let xs = [Box { w: 1, h: 9 }, Line { len: 5 }, Dot, Box { w: 1, h: 2 }]
  println("${list.sort(xs)}")
}"#;
    expect_out(
        src,
        "[Dot, Line { len: 5 }, Box { w: 1, h: 2 }, Box { w: 1, h: 9 }]\n",
    );
}

#[test]
fn min_and_max_walk_the_same_nominal_order() {
    let src = r#"
type Level: Ord = | Low | Mid | High
fn main() -> Unit = {
  println("${list.min([High, Low, Mid])}")
  println("${list.max([High, Low, Mid])}")
}"#;
    expect_out(src, "some(Low)\nsome(High)\n");
}

#[test]
fn sort_by_takes_a_record_key() {
    let src = r#"
type K: Ord = { n: Int, s: String }
fn main() -> Unit = {
  let xs = [("x", 2), ("y", 1), ("z", 2)]
  println("${list.sort_by(xs, ((w, c)) => K { n: 0 - c, s: w })}")
}"#;
    expect_out(src, "[(\"x\", 2), (\"z\", 2), (\"y\", 1)]\n");
}

#[test]
fn fan_block_yields_tuple_destructurable() {
    let src = r#"
effect fn double(x: Int) -> Int = x * 2
effect fn main() -> Unit = {
  let r = fan {
    double(1)
    double(2)
    double(3)
  }
  let (a, b, c) = r
  println("${a} ${b} ${c}")
  println("${r}")
}"#;
    expect_out(src, "2 4 6\n(2, 4, 6)\n");
}

#[test]
fn fan_block_single_expr_is_bare_value() {
    let src = r#"
effect fn double(x: Int) -> Int = x * 2
effect fn main() -> Unit = {
  let r = fan {
    double(5)
  }
  println("${r}")
}"#;
    expect_out(src, "10\n");
}

#[test]
fn deep_recursion_hits_depth_guard_cleanly() {
    let src = r#"
fn sum_to(n: Int) -> Int =
  if n <= 0 then 0 else n + sum_to(n - 1)
fn main() -> Unit = {
  println("before")
  println("${sum_to(5000)}")
}"#;
    let ir = lower(src);
    let out = Interpreter::new(&ir).run_main();
    assert_eq!(
        out.status,
        RunStatus::StackExhausted,
        "deep recursion must trip the depth guard cleanly, not overflow; got {:?}",
        out.status
    );
    assert_eq!(out.stdout, "before\n");
    assert_eq!(out.stderr, "Error: stack overflow\n");
    assert_eq!(out.exit_code(), 1);
}

#[test]
fn moderate_recursion_completes_under_depth_guard() {
    let src = r#"
fn sum_to(n: Int) -> Int =
  if n <= 0 then 0 else n + sum_to(n - 1)
fn main() -> Unit = {
  println("${sum_to(3000)}")
}"#;
    expect_out(src, "4501500\n");
}

#[test]
fn map_eq_order_independent() {
    expect_out(
        &main_print(r#"  println("${["a": 1, "b": 2] == ["b": 2, "a": 1]}")"#),
        "true\n",
    );
}

#[test]
fn nan_compare_is_false_not_abort() {
    expect_out(
        &main_print("  let nan = 0.0 / 0.0\n  println(\"${nan < 1.0} ${nan >= 1.0}\")"),
        "false false\n",
    );
}

#[test]
fn huge_range_for_in_is_fuel_bounded_not_oom() {
    let src = "fn main() -> Unit = {\n  var s = 0\n  for i in 0..<2000000000 {\n    s = s + 1\n  }\n  println(\"${s}\")\n}";
    let ir = lower(src);
    let out = almide_interp::Interpreter::new(&ir).with_fuel(10_000).run_main();
    assert!(
        matches!(out.status, almide_interp::RunStatus::FuelExhausted),
        "huge range must FuelExhaust, got {:?}",
        out.status
    );
}

#[test]
fn a_set_stop_ends_an_endless_run_as_unsupported() {
    let src = "fn main() -> Unit = {\n  var s = 0\n  while true {\n    s = s + 1\n  }\n  println(\"${s}\")\n}";
    let ir = lower(src);
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let setter = std::sync::Arc::clone(&stop);
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(100));
        setter.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let out = almide_interp::Interpreter::new(&ir).with_fuel(u64::MAX).with_stop(stop).run_main();
    assert!(
        matches!(&out.status, almide_interp::RunStatus::Unsupported(r) if r.contains("stopped")),
        "a stopped run must end as Unsupported, got {:?}",
        out.status
    );
}

#[test]
fn mut_param_list_push_reaches_the_caller() {
    let src = r#"
fn push9(mut v: List[Int], x: Int) -> Int = {
  list.push(v, x)
  list.len(v) - 1
}

fn main() -> Unit = {
  var v = [1, 2]
  push9(v, 7)
  let i = push9(v, 8)
  let t = 100 + push9(v, 9)
  println("${v} ${i} ${t}")
}
"#;
    expect_out(src, "[1, 2, 7, 8, 9] 3 104\n");
}

#[test]
fn mut_param_copy_out_is_cow_for_aliases() {
    let src = r#"
fn grow(mut v: List[Int]) -> Unit = list.push(v, 9)

fn main() -> Unit = {
  var v = [1]
  let snap = v
  grow(v)
  println("${v} ${snap}")
}
"#;
    expect_out(src, "[1, 9] [1]\n");
}

#[test]
fn mut_param_record_field_argument_writes_back() {
    let src = r#"
type Box = { items: List[Int] }

fn add(mut v: List[Int], x: Int) -> Unit = list.push(v, x)

fn main() -> Unit = {
  var b = Box { items: [1] }
  add(b.items, 5)
  add(b.items, 6)
  println("${b.items}")
}
"#;
    expect_out(src, "[1, 5, 6]\n");
}

#[test]
fn mut_param_chains_through_a_nested_callee() {
    let src = r#"
fn inner(mut v: List[Int]) -> Unit = list.push(v, 2)
fn outer(mut v: List[Int]) -> Unit = {
  list.push(v, 1)
  inner(v)
}

fn main() -> Unit = {
  var v: List[Int] = []
  outer(v)
  println("${v}")
}
"#;
    expect_out(src, "[1, 2]\n");
}

#[test]
fn mut_param_map_insert_reaches_the_caller() {
    let src = r#"
fn put(mut m: Map[Int, Int], k: Int, v: Int) -> Unit = { m[k] = v }

fn main() -> Unit = {
  var counts: Map[Int, Int] = [:]
  put(counts, 1, 100)
  put(counts, 1, 111)
  put(counts, 2, 200)
  println("${map.len(counts)}")
  println("${counts}")
}
"#;
    expect_out(src, "2\n[1: 111, 2: 200]\n");
}
