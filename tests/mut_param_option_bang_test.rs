//! #5305: `!` on a `none` in a fn with a `mut` parameter. The wasm leg ended the
//! program there instead of leaving the fn (or refused it, E082, where the fn
//! or its caller returns an Option). Held on every route: the standard codegen's
//! Rust built directly, `run` on native, and wasm.
//! spec/lang/mut_param_option_bang_test.almd has the plain shapes.
use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

/// The output of the standard codegen's Rust for `source`, built with `flags`.
fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let emitted = almide(dir, &["emit", source]);
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

/// `main` (with `m` beside it) prints `expected` as the standard codegen
/// builds it, as `run` builds it on native, and on wasm.
fn prints_everywhere(main: &str, m: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    std::fs::write(dir.path().join("src/m.almd"), m).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

#[test]
fn the_issues_program() {
    prints_everywhere(
        r#"fn of(mut x: Int, o: Int?) -> Int! = {
  x = x + 1
  let v = o!
  ok(v)
}

effect fn main() -> Unit = {
  var x = 1
  println("${of(x, none) ?? 7} ${x}")
}
"#,
        "",
        r#"7 2
"#,
    );
}

/// A module variable outlives the caller the `none` then leaves too.
#[test]
fn a_propagating_caller_keeps_a_module_variables_write() {
    prints_everywhere(
        r#"fn oi(mut n: Int, o: Int?) -> Int! = {
  n = n + 1
  let v = o!
  n = n + 10
  ok(v)
}

fn oo(mut l: List[Int], o: String?) -> String? = {
  list.push(l, 1)
  let v = o!
  list.push(l, 2)
  some("<${v}>")
}

fn oio(mut n: Int, o: Int?) -> Int? = {
  n = n + 1
  some(o! + 1)
}

var g = 1

var gl: List[Int] = []

fn m1(o: Int?) -> Int! = ok(oi(g, o)! + 5)

fn m2(o: String?) -> String? = some(oo(gl, o)! + "!")

fn m3(o: Int?) -> Int? = {
  let v = oio(g, o)!
  some(v)
}

effect fn main() -> Unit = {
  println("${m1(none) ?? 7} ${g} ${m1(some(2)) ?? 7} ${g}")
  println("${m2(none) ?? "z"} ${gl} ${m2(some("b")) ?? "z"} ${gl}")
  println("${m3(none) ?? 7} ${g} ${m3(some(2)) ?? 7} ${g}")
}
"#,
        "",
        r#"7 2 7 13
z [1] <b>! [1, 1, 2]
7 14 3 15
"#,
    );
}

#[test]
fn a_local_dies_with_the_caller_and_a_mut_parameter_does_not() {
    prints_everywhere(
        r#"fn oi(mut n: Int, o: Int?) -> Int! = {
  n = n + 1
  let v = o!
  n = n + 10
  ok(v)
}

fn oo(mut l: List[Int], o: String?) -> String? = {
  list.push(l, 1)
  let v = o!
  list.push(l, 2)
  some("<${v}>")
}

fn m1(o: Int?) -> Int! = {
  var x = 5
  let a = oi(x, o)!
  ok(a + x)
}

fn m2(o: String?) -> String? = {
  var l: List[Int] = []
  let a = oo(l, o)!
  some("${a}${l}")
}

fn m3(mut l: List[Int], o: String?) -> String? = {
  let a = oo(l, o)!
  list.push(l, 9)
  some(a)
}

fn m4(mut n: Int, o: Int?) -> Int! = {
  let a = oi(n, o)!
  n = 100
  ok(a)
}

effect fn main() -> Unit = {
  println("${m1(none) ?? 7} ${m1(some(2)) ?? 7} ${m2(none) ?? "z"} ${m2(some("b")) ?? "z"}")
  var l: List[Int] = []
  println("${m3(l, none) ?? "z"} ${l} ${m3(l, some("k")) ?? "z"} ${l}")
  var n = 1
  println("${m4(n, none) ?? 7} ${n} ${m4(n, some(3)) ?? 7} ${n}")
}
"#,
        "",
        r#"7 18 z <b>[1, 2]
z [1] <k> [1, 1, 2, 9]
7 2 3 100
"#,
    );
}

/// A closure that calls such a fn, and one whose own `!` must not leave the fn around it.
#[test]
fn a_closure_is_its_own_exit() {
    prints_everywhere(
        r#"fn oi(mut n: Int, o: Int?) -> Int! = {
  n = n + 1
  let v = o!
  n = n + 10
  ok(v)
}

fn ol(mut l: List[Int], o: String?) -> Int! = {
  list.push(l, 1)
  let k = string.len(o!) + 1
  list.push(l, k)
  ok(k)
}

fn il(mut l: List[Int], os: List[Int?]) -> Int? = {
  list.push(l, 1)
  let f = (o: Int?) => {
    let v = o!
    v + 1
  }
  let a = f(some(1)) ?? 0
  list.push(l, a)
  let b = f(none) ?? 5
  list.push(l, b)
  some(b)
}

effect fn part0() -> Unit = {
  var x = 1
  var l: List[Int] = []
  let f: effect () -> Int = () => oi(x, none)! + 1
  let h: effect (String?) -> Int = (s) => ol(l, s)!
  println("${f() ?? 7} ${x} ${h(none) ?? 8} ${l} ${h(some("ab")) ?? 8} ${l}")
}

effect fn part1() -> Unit = {
  var l: List[Int] = []
  println("${il(l, []) ?? 7} ${l}")
}

effect fn main() -> Unit = {
  part0()!
  part1()!
}
"#,
        "",
        r#"7 2 8 [1] 3 [1, 1, 3]
5 [1, 2, 5]
"#,
    );
}

/// In a tail, a branch, a loop and a guard's condition.
#[test]
fn every_position_of_the_bang() {
    prints_everywhere(
        r#"fn ol(mut l: List[Int], o: String?) -> Int! = {
  list.push(l, 1)
  let k = string.len(o!) + 1
  list.push(l, k)
  ok(k)
}

fn oo(mut l: List[Int], o: String?) -> String? = {
  list.push(l, 1)
  let v = o!
  list.push(l, 2)
  some("<${v}>")
}

fn t1(mut l: List[Int], o: String?) -> String? = oo(l, o)

fn t2(mut l: List[Int], o: String?) -> Int! = ol(l, o)

fn t3(mut l: List[Int], o: Int?) -> Int? = {
  list.push(l, 3)
  if list.len(l) > 5 then none
  else some(o!)
}

fn t4(mut l: List[Int], o: Int?) -> Int? = {
  list.push(l, 3)
  match list.len(l) {
    1 => some(o!),
    _ => o,
  }
}

fn lp(mut l: List[Int], os: List[Int?]) -> Int? = {
  for o in os {
    list.push(l, 0)
    let v = o!
    list.push(l, v)
  }
  some(list.len(l))
}

fn lr(mut n: Int, os: List[Int?]) -> Int! = {
  for o in os {
    n = n + o!
  }
  ok(n)
}

fn gd(mut n: Int, o: Int?) -> Int? = {
  n = n + 1
  guard n < 4 else none
  guard o! > 2 else some(0)
  n = n + 10
  o
}

fn gr(mut n: Int, o: Int?) -> Int! = {
  n = n + 1
  guard o! > 2 else err("small")
  ok(n)
}

effect fn part0() -> Unit = {
  var l: List[Int] = []
  println("${t1(l, none) ?? "z"} ${l} ${t2(l, none) ?? 8} ${l} ${t3(l, none) ?? 7} ${l} ${t4(l, some(3)) ?? 7} ${l}")
  var e: List[Int] = []
  println("${t4(e, none) ?? 7} ${e}")
}

effect fn part1() -> Unit = {
  var l: List[Int] = []
  println("${lp(l, [some(1), none, some(2)]) ?? 7} ${l} ${lp(l, [some(5)]) ?? 7} ${l}")
  var n = 1
  println("${lr(n, [some(1), none, some(2)]) ?? 7} ${n} ${lr(n, [some(5)]) ?? 7} ${n}")
}

effect fn part2() -> Unit = {
  var n = 1
  println("${gd(n, none) ?? 7} ${n} ${gd(n, some(1)) ?? 7} ${n} ${gd(n, some(9)) ?? 7} ${n}")
  var m = 1
  println("${gr(m, none) ?? 7} ${m} ${gr(m, some(1)) ?? 7} ${m} ${gr(m, some(5)) ?? 7} ${m}")
}

effect fn main() -> Unit = {
  part0()!
  part1()!
  part2()!
}
"#,
        "",
        r#"z [1] 8 [1, 1] 7 [1, 1, 3] 3 [1, 1, 3, 3]
7 [3]
7 [0, 1, 0] 5 [0, 1, 0, 0, 5]
7 2 7 7
7 2 0 3 7 4
7 2 7 3 4 4
"#,
    );
}

#[test]
fn operands_and_buffers_of_every_kind() {
    prints_everywhere(
        r#"type R = { a: String, k: Int }

fn r1(mut s: String, o: R?) -> R? = {
  s = s + "x"
  let v = o!
  s = s + v.a
  some(v)
}

fn r2(mut b: Bytes, o: List[String]?) -> Int? = {
  bytes.push(b, 1)
  some(list.len(o!))
}

fn r3(mut m: Map[String, Int], o: (Int, String)?) -> String? = {
  m["a"] = 1
  let (i, s) = o!
  m[s] = i
  some(s)
}

fn r4(mut f: Float, o: Unit?) -> Float? = {
  f = f + 1.5
  o!
  some(f)
}

fn r5(mut x: Bool, o: (Int?)?) -> Int? = {
  x = not x
  o!
}

effect fn main() -> Unit = {
  var s = ""
  println("${r1(s, none) == none} ${s} ${r1(s, some(R { a: "q", k: 1 })) != none} ${s}")
  var b = bytes.new()
  println("${r2(b, none) ?? 7} ${bytes.len(b)} ${r2(b, some(["a", "b"])) ?? 7} ${bytes.len(b)}")
  var m: Map[String, Int] = [:]
  println("${r3(m, none) ?? "z"} ${m} ${r3(m, some((4, "k"))) ?? "z"} ${m}")
  var f = 1.0
  println("${r4(f, none) ?? 0.5} ${f} ${r4(f, some(())) ?? 0.5} ${f}")
  var x = true
  println("${r5(x, none) ?? 7} ${x} ${r5(x, some(some(3))) ?? 7} ${x}")
}
"#,
        "",
        r#"true x true xxq
7 1 2 2
z ["a": 1] k ["a": 1, "k": 4]
0.5 2.5 4 4
7 false 3 true
"#,
    );
}

#[test]
fn a_generic_fn_recursion_and_two_in_one_expression() {
    prints_everywhere(
        r#"fn oio(mut n: Int, o: Int?) -> Int? = {
  n = n + 1
  some(o! + 1)
}

fn pk[T](mut l: List[T], o: T?) -> T? = {
  let v = o!
  list.push(l, v)
  some(v)
}

fn rc(mut l: List[Int], k: Int) -> Int? = {
  list.push(l, k)
  if k == 0 then none
  else {
    let v = rc(l, k - 1)!
    list.push(l, 99)
    some(v)
  }
}

fn ch(mut n: Int, m: Map[String, Int]) -> Int? = {
  n = n + 1
  let a = map.get(m, "a")!
  n = n + a
  let b = map.get(m, "b")!
  some(a + b)
}

fn nest(mut n: Int, o: Int?) -> Int? = {
  let a = oio(n, o)! + oio(n, some(1))!
  some(a)
}

effect fn part0() -> Unit = {
  var l: List[Int] = []
  var s: List[String] = []
  println("${pk(l, none) ?? 7} ${pk(l, some(3)) ?? 7} ${l} ${pk(s, none) ?? "z"} ${pk(s, some("w")) ?? "z"} ${s}")
}

effect fn part1() -> Unit = {
  var l: List[Int] = []
  println("${rc(l, 3) ?? 7} ${l}")
}

effect fn part2() -> Unit = {
  var n = 1
  println("${ch(n, ["a": 5]) ?? 7} ${n} ${ch(n, ["a": 5, "b": 6]) ?? 7} ${n} ${nest(n, none) ?? 7} ${n} ${nest(
    n,
    some(1),
  ) ?? 7} ${n}")
}

effect fn main() -> Unit = {
  part0()!
  part1()!
  part2()!
}
"#,
        "",
        r#"7 3 [3] z w ["w"]
7 [3, 2, 1, 0]
7 7 11 13 7 14 4 16
"#,
    );
}

/// A guard handing a Result variable back, and the same variable's `!`.
#[test]
fn a_guard_hands_a_result_back() {
    prints_everywhere(
        r#"fn handed(mut n: Int, r: Result[Int, String]) -> Int! = {
  n = n + 1
  guard n < 5 else r
  let v = r!
  n = n + 1
  ok(v)
}

effect fn main() -> Unit = {
  var n = 1
  let bad: Result[Int, String] = err("x")
  println("${handed(n, bad) ?? 7} ${n}")
  n = 9
  println("${handed(n, bad) ?? 7} ${n} ${handed(n, ok(3)) ?? 7} ${n}")
}
"#,
        "",
        r#"7 2
7 10 3 11
"#,
    );
}

/// `guard c else <Result>`: an `ok(..)`, a variable, a branch, a typed error, and a call that writes the same buffer.
#[test]
fn a_guard_exit_that_is_a_whole_result() {
    prints_everywhere(
        r#"fn q0(mut l: List[Int], s: String, r: Result[String, String]) -> String! = {
  list.push(l, 1)
  guard s != "a" else if list.len(l) > 1 then err("long") else ok("short")
  guard s != "b" else match r {
    ok(v) => ok(v + "!"),
    err(e) => err(e + "?"),
  }
  ok(r!)
}

type Bad = | No(Int) | Z

fn q1(mut n: Int, r: Result[Int, Bad]) -> Result[Int, Bad] = {
  n = n + 1
  guard n < 5 else ok(50)
  guard n != 3 else r
  let v = r!
  ok(v + n)
}

fn q2(mut n: Int, mut l: List[Int], r: Result[Int, String]) -> Int! = {
  n = n + 1
  guard n < 5 else ok(r!)
  list.push(l, n)
  guard n < 4 else {
    list.push(l, 70)
    r
  }
  ok(n)
}

effect fn q3(mut n: Int, r: Result[Unit, String]) -> Unit = {
  n = n + 1
  guard n < 5 else r!
  n = n + 1
}

fn u(mut n: Int, r: Result[Unit, String]) -> Result[Unit, String] = {
  n = n + 1
  guard n < 5 else ok(())
  r!
  ok(())
}

effect fn q4(mut n: Int) -> Int! = {
  n = n + 1
  guard n < 5 else ok(50)
  ok(n)
}

effect fn part0() -> Unit = {
  var l: List[Int] = []
  let e: Result[String, String] = err("x")
  for (s, r) in [
    ("a", e),
    ("a", e),
    ("b", e),
    ("b", ok("v")),
    ("c", e),
    ("c", ok("w"))
  ] {
    match q0(l, s, r) {
      ok(v) => println("ok ${v} ${l}"),
      err(m) => println("err ${m} ${l}"),
    }
  }
}

effect fn part1() -> Unit = {
  let e: Result[Int, Bad] = err(No(4))
  var n = 1
  for r in [e, e, ok(1), e] {
    match q1(n, r) {
      ok(v) => println("ok ${v} ${n}"),
      err(No(k)) => println("no ${k} ${n}"),
      err(Z) => println("z"),
    }
  }
}

effect fn part2() -> Unit = {
  let e: Result[Int, String] = err("x")
  var n = 3
  var l: List[Int] = []
  println("${q2(n, l, e) ?? 7} ${n} ${l} ${q2(n, l, e) ?? 7} ${n} ${l} ${q2(n, l, ok(3)) ?? 7} ${n}")
}

effect fn part3() -> Unit = {
  let e: Result[Unit, String] = err("x")
  var n = 1
  q3(n, e)!
  println("${n}")
  n = 9
  match q3(n, e) {
    ok(_) => println("ok ${n}"),
    err(m) => println("${m} ${n}"),
  }
  match u(n, e) {
    ok(_) => println("ok ${n}"),
    err(m) => println("${m} ${n}"),
  }
  n = 1
  match u(n, e) {
    ok(_) => println("ok ${n}"),
    err(m) => println("${m} ${n}"),
  }
}

effect fn part4() -> Unit = {
  var n = 1
  println("${q4(n)!} ${n} ${q4(n) ?? 7}")
  n = 9
  println("${q4(n)!} ${n} ${q4(n) ?? 7} ${n}")
}

effect fn main() -> Unit = {
  part0()!
  part1()!
  part2()!
  part3()!
  part4()!
}
"#,
        "",
        r#"ok short [1]
err long [1, 1]
err x? [1, 1, 1]
ok v! [1, 1, 1, 1]
err x [1, 1, 1, 1, 1]
ok w [1, 1, 1, 1, 1, 1]
no 4 2
no 4 3
ok 5 4
ok 50 5
7 4 [4, 70] 7 5 [4, 70] 3 6
3
x 10
ok 11
x 2
2 2 3
50 10 50 11
"#,
    );
}

#[test]
fn a_callee_in_another_module() {
    prints_everywhere(
        r#"import self.m

fn mid(o: Int?) -> Int? = m.mid3(o)

effect fn main() -> Unit = {
  var n = 1
  var l: List[Int] = []
  println("${m.oi(n, none) ?? 7} ${n} ${m.oo(l, none) ?? "z"} ${l} ${mid(none) ?? 8} ${m.g2} ${mid(some(1)) ?? 8} ${m.g2}")
}
"#,
        r#"fn oi(mut n: Int, o: Int?) -> Int! = {
  n = n + 1
  let v = o!
  n = n + 10
  ok(v)
}

fn oo(mut l: List[Int], o: String?) -> String? = {
  list.push(l, 1)
  let v = o!
  list.push(l, 2)
  some("<${v}>")
}

fn oio(mut n: Int, o: Int?) -> Int? = {
  n = n + 1
  some(o! + 1)
}

var g2 = 1

fn mid3(o: Int?) -> Int? = some(oio(g2, o)! + 1)
"#,
        r#"7 2 z [1] 8 2 3 3
"#,
    );
}
