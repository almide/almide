use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    let emitted = Command::new(bin).args(["emit", source]).env("ALMIDE_CERTIFY_OWNERSHIP", "fail").current_dir(dir).output().unwrap();
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

fn prints_on(main: &str, expected: &str, runs: &[&[&str]]) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for flags in runs {
        let args: Vec<&str> = ["run", "src/main.almd"].into_iter().chain(flags.iter().copied()).collect();
        let out = almide(dir.path(), &args);
        assert!(out.status.success(), "{flags:?}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{flags:?}");
    }
}

fn prints_everywhere(main: &str, expected: &str) {
    prints_on(main, expected, &[&["--target", "rust"], &["--target", "wasm"]]);
}

fn prints_natively(main: &str, expected: &str) {
    prints_on(main, expected, &[&["--target", "rust"]]);
}

#[test]
fn record_pattern_with_list_and_option_fields() {
    prints_everywhere(
        r#"type P = { b: List[Int], c: Option[Int] }
fn f(p: P) -> Int = match p { P { b: [], c: some(n) } => n, _ => 0 }
effect fn main() -> Unit = println("${f(P { b: [], c: some(4) })} ${f(P { b: [1], c: some(4) })} ${f(P { b: [], c: none })}")
"#,
        "4 0 0\n",
    );
}

#[test]
fn record_pattern_with_a_list_field_alone() {
    prints_everywhere(
        r#"type P = { b: List[Int], c: Int }
fn f(p: P) -> Int = match p { P { b: [x, ..], c } => x + c, P { b: [], c: _ } => -1 }
effect fn main() -> Unit = println("${f(P { b: [2, 3], c: 5 })} ${f(P { b: [], c: 5 })}")
"#,
        "7 -1\n",
    );
}

#[test]
fn block_callback_captures_an_owned_record_param() {
    prints_on(
        r#"type P = { c: String }
fn f(p: P) -> List[P] = list.map([1], { let k = 1; (n: Int) => p })
effect fn main() -> Unit = println("${list.len(f(P { c: "a" }))}")
"#,
        "1\n",
        &[&["--target", "rust"], &["--target", "wasm", "--allow-incomplete-verification"]],
    );
}

#[test]
fn block_callback_captures_a_block_local() {
    prints_natively(
        r#"fn g(xs: List[Int]) -> List[Int] = list.map(xs, { let k = 1 + list.len(xs); (n: Int) => n + k })
fn h(xs: List[Int]) -> List[Int] = list.filter(xs, { let k = list.len(xs); (n: Int) => n < k })
effect fn main() -> Unit = println("${g([1, 2])} ${h([1, 5])}")
"#,
        "[4, 5] [1]\n",
    );
}

#[test]
fn called_match_and_argument_match_read_one_value() {
    prints_everywhere(
        r#"fn f(r: Result[Int, String]) -> Int = (match r { err("") => ((x: Int) => 0), _ => ((x: Int) => x) })(match r { _ => 1 })
effect fn main() -> Unit = println("${f(err("a"))} ${f(err(""))} ${f(ok(3))}")
"#,
        "1 0 1\n",
    );
}

#[test]
fn called_match_binds_a_payload_the_argument_reads() {
    prints_natively(
        r#"fn k(r: Result[Int, String]) -> Int = (match r { err(e) => ((x: Int) => x + string.len(e)), _ => ((x: Int) => x) })(match r { err(e) => 2, _ => 1 })
effect fn main() -> Unit = println("${k(err("abc"))} ${k(ok(0))}")
"#,
        "5 1\n",
    );
}

#[test]
fn curried_call_value_also_captured_by_next_argument() {
    prints_everywhere(
        r#"fn f(xs: List[String]) -> List[Bool] = ((a: List[String]) => ((b: List[String]) => [true]))(xs)(((c: Option[Bool]) => xs)(some(true)))
effect fn main() -> Unit = println("${list.len(f(["a"]))}")
"#,
        "1\n",
    );
}

#[test]
fn called_closure_captures_the_value_its_argument_moves() {
    prints_everywhere(
        r#"fn f(xs: List[String]) -> Int = ((c: List[String]) => list.len(xs) + list.len(c))(xs)
effect fn main() -> Unit = println("${f(["a", "b"])}")
"#,
        "4\n",
    );
}

#[test]
fn match_on_a_field_of_a_record_literal() {
    prints_everywhere(
        r#"type P1820T0 = { a: Int, b: Bool }
fn p1820main() -> String = (match (P1820T0 { a: 7, b: true }).a { _ => "" })
effect fn main() -> Unit = println("[${p1820main()}]")
"#,
        "[]\n",
    );
}

#[test]
fn record_literal_heads_if_while_for_and_match() {
    prints_everywhere(
        r#"type P = { a: Int, b: Bool, xs: List[Int] }
fn f() -> String = if (P { a: 7, b: true, xs: [] }).b then "yes" else "no"
fn g() -> Int = {
  var n = 0
  while (P { a: 3, b: true, xs: [] }).a > n {
    n = n + 1
  }
  n
}
fn h() -> Int = {
  var s = 0
  for x in (P { a: 3, b: true, xs: [1, 2, 4] }).xs {
    s = s + x
  }
  s
}
fn k() -> String = match (P { a: 7, b: true, xs: [] }).a + 1 { 8 => "eight", _ => "other" }
effect fn main() -> Unit = println("${f()} ${g()} ${h()} ${k()}")
"#,
        "yes 3 7 eight\n",
    );
}

#[test]
fn closure_in_a_lifted_match_arm_captures_a_nested_list_pattern_binder() {
    prints_everywhere(
        r#"type T = | C(List[Int])
effect fn main() -> Unit = { let fs: List[(String) -> T] = match 1 { _ => (match [[3]] { [[], [b, a, ..], ..r] => [((s: String) => C([b]))], _ => [] }) }; println("${list.len(fs)}") }
"#,
        "0\n",
    );
}

#[test]
fn lifted_match_arm_closures_capture_list_and_as_pattern_binders() {
    prints_everywhere(
        r#"type T = | C(List[Int])
fn show(t: T) -> String = match t { C(xs) => "C${xs}" }
effect fn main() -> Unit = {
  let xss = [[], [5, 6, 7], [8]]
  let fs: List[(String) -> T] = match 1 { _ => (match xss { [[], [b, a, ..], ..r] => [((s: String) => C([b, a, string.len(s) + list.len(r)]))], _ => [] }) }
  let gs: List[(Int) -> Int] = match 1 { _ => (match [[4, 9]] { [h @ [x, ..], ..] => [((n: Int) => n + x + list.len(h))], _ => [] }) }
  for f in fs {
    println(show(f("ab")))
  }
  for g in gs {
    println("${g(10)}")
  }
}
"#,
        "C[5, 6, 3]\n16\n",
    );
}

#[test]
fn returned_closure_captures_a_variant_payload() {
    prints_everywhere(
        r#"type P586T0 = | P586T0C0(Int) | P586T0C1
fn p586f0(x0: P586T0) -> ((Bool, Int)) -> Result[Int, String] = (match x0 { P586T0C0(x1) => ((x2: (Bool, Int)) => ok(x1)), _ => ((x1: (Bool, Int)) => ok(1)) })
fn show(r: Result[Int, String]) -> String = match r { ok(n) => "ok(${n})", err(e) => "err(${e})" }
effect fn main() -> Unit = println("${show(p586f0(P586T0C0(9))((true, 2)))} ${show(p586f0(P586T0C1)((false, 0)))}")
"#,
        "ok(9) ok(1)\n",
    );
}

#[test]
fn returned_closures_capture_scalar_binders_of_a_borrowed_subject() {
    prints_everywhere(
        r#"type T = | C0(Int) | C1
type R = { n: Float, ok: Bool, s: String }
fn f(x: T) -> (Int) -> Int = match x { C0(n) => (y: Int) => n + y, _ => (y: Int) => y }
fn g(r: R) -> (Float) -> String = match r { R { n, ok, .. } => (y: Float) => if ok then float.to_string(n + y) else "no" }
fn nested(x: T) -> (Int) -> (Int) -> Int = match x { C0(n) => (a: Int) => (b: Int) => n * a + b, _ => (a: Int) => (b: Int) => 0 }
effect fn main() -> Unit = {
  let r = R { n: 1.5, ok: true, s: "s" }
  println("${f(C0(3))(1)} ${f(C1)(5)} ${g(r)(1.0)} ${g(R { n: 0.0, ok: false, s: "no" })(1.0)} ${nested(C0(2))(3)(4)}")
}
"#,
        "4 5 2.5 no 10\n",
    );
}

#[test]
fn unwrap_or_beside_a_call_of_an_opened_result_holding_a_function() {
    prints_on(
        r#"fn p434main() -> Result[String, String] = ((("a", { let t: Result[Result[String, String], String] = err("b"); t })).1 ?? (({ let t: Result[(Option[String]) -> Result[String, String], String] = err(""); t })!)({ let t: Option[String] = none; t }))
fn p434show() -> String = (match p434main() { ok(v0) => "ok(" + v0 + ")", err(v0) => "err(" + v0 + ")" })
effect fn main() -> Unit = println(p434show())
"#,
        "err()\n",
        &[&["--target", "rust"], &["--target", "wasm", "--allow-incomplete-verification"]],
    );
}

#[test]
fn let_annotations_with_a_function_inside_a_container() {
    prints_natively(
        r#"fn a() -> Int = {
  let t: Result[(Int) -> Int, String] = err("e")
  match t { ok(f) => f(1), err(_) => 0 }
}
fn d() -> Int = {
  let t: Result[Int, (Int) -> Int] = ok(3)
  match t { ok(n) => n, err(_) => 0 }
}
fn g() -> Int = {
  let k = 5
  let t: (Int, (Int) -> Int) = (1, (x: Int) => x + k)
  let o: Option[(Int) -> Int] = none
  let m: Map[String, (Int) -> Int] = ["a": (x: Int) => x + 100]
  t.1(1) + (match o { some(f) => f(1), none => 0 }) + (match map.get(m, "a") { some(f) => f(1), none => 0 })
}
effect fn main() -> Unit = println("${a()} ${d()} ${g()}")
"#,
        "0 3 107\n",
    );
}

#[test]
fn computed_callee_binds_a_local_under_a_match_or_unwrap_or() {
    prints_everywhere(
        r#"fn m() -> Int = (match 1 { _ => { let t = 3; (x: Int) => x + t } })(1)
fn n() -> Int = ({ let t: Option[(Int) -> Int] = some((x: Int) => x * 2); t } ?? ((x: Int) => 0))(5)
effect fn main() -> Unit = println("${m()} ${n()}")
"#,
        "4 10\n",
    );
}

#[test]
fn filter_callback_reads_scalar_binders_of_a_borrowed_subject() {
    prints_everywhere(
        r#"type S = | All | Grep(String) | Lines(Int, Int) | Around(String, Int)
fn pick(s: S) -> List[Int] = {
  let all = [1, 2, 3, 4, 5, 6]
  let render = (ps: List[Int]) => list.map(ps, (p) => p * 10)
  match s {
    All => all,
    Grep(_) => all,
    Lines(lo, hi) => render(list.filter(all, (p) => p >= lo and p <= hi)),
    Around(_, c) => list.filter(all, (p) => list.any([3], (h) => p >= h - c and p <= h + c)),
  }
}
effect fn main() -> Unit = println("${pick(Lines(2, 4))} ${pick(Around("x", 1))} ${list.len(pick(All))}")
"#,
        "[20, 30, 40] [2, 3, 4] 6\n",
    );
}
