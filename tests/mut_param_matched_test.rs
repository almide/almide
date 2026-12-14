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

fn prints_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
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
fn a_variant_payload() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

type V = | A | B(Int) | S(String) | L(List[Int]) | P(Int, String) | Q(R)

fn num(mut n: V) -> Int = match n {
  B(k) => k,
  P(k, _) => k + 1,
  L(l) => list.len(l),
  S(s) => string.len(s),
  Q(r) => r.k,
  A => 0,
}

fn str(mut n: V) -> String = match n {
  S(s) => s,
  P(_, s) => s + "!",
  Q(r) => r.s,
  _ => "-",
}

fn lst(mut n: V) -> List[Int] = match n {
  L(l) => l,
  B(k) => [k, k],
  _ => [],
}

fn rec(mut n: V) -> R = match n {
  Q(r) => r,
  _ => R { k: 0, s: "z" },
}

effect fn main() -> Unit = {
  var a = B(5)
  var b = S("hey")
  var c = L([1, 2])
  var d = P(3, "p")
  var e = Q(R { k: 8, s: "r" })
  println("${num(a)} ${num(b)} ${num(c)} ${num(d)} ${num(e)} ${str(a)} ${str(b)} ${str(d)} ${str(e)}")
  println("${lst(a)} ${lst(c)} ${rec(e).s} ${rec(a).s} ${num(a)}")
}
"#,
        r#"5 3 2 4 8 - hey p! r
[5, 5] [1, 2] r z 5
"#,
    );
}

#[test]
fn an_arm_that_writes_the_parameter() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

type V = | A | B(Int) | S(String) | L(List[Int]) | P(Int, String) | Q(R)

fn num(mut n: V) -> Int = match n {
  B(k) => k,
  P(k, _) => k + 1,
  L(l) => list.len(l),
  S(s) => string.len(s),
  Q(r) => r.k,
  A => 0,
}

fn str(mut n: V) -> String = match n {
  S(s) => s,
  P(_, s) => s + "!",
  Q(r) => r.s,
  _ => "-",
}

fn write(mut n: V) -> Int = match n {
  B(k) => {
    n = B(k + 1)
    k
  },
  S(s) => {
    n = S(s + "x")
    string.len(s)
  },
  _ => {
    n = B(9)
    0
  },
}

effect fn main() -> Unit = {
  var a = B(5)
  var b = S("hey")
  var c = L([1, 2])
  println("${write(a)} ${num(a)} ${write(b)} ${str(b)} ${write(c)} ${num(c)}")
}
"#,
        r#"5 6 3 heyx 0 9
"#,
    );
}

#[test]
fn an_option_or_a_result() {
    prints_everywhere(
        r#"fn opt(mut n: Int?) -> Int = match n {
  some(v) => v,
  none => 0,
}

fn opts(mut n: String?) -> String = match n {
  some(v) => v,
  none => "none",
}

fn optw(mut n: String?) -> String = match n {
  some(v) => {
    n = none
    v
  },
  none => {
    n = some("new")
    "none"
  },
}

fn res(mut n: Result[String, String]) -> String = match n {
  ok(v) => v,
  err(e) => e,
}

fn lt(mut n: Int?) -> Int = match n {
  some(1) => 100,
  some(k) => k,
  none => 0,
}

fn ls(mut n: String?) -> String = match n {
  some("a") => "A",
  some(k) => k,
  none => "",
}

fn gen[X](mut o: Option[X], d: X) -> X = match o {
  some(x) => x,
  none => d,
}

effect fn main() -> Unit = {
  var o: Int? = some(4)
  var os: String? = some("os")
  var r: Result[String, String] = err("bad")
  println("${opt(o)} ${opts(os)} ${optw(os)} ${optw(os)} ${os} ${res(r)} ${lt(o)} ${ls(os)} ${gen(o, 0)}")
}
"#,
        r#"4 os os none some("new") bad 4 new 4
"#,
    );
}

#[test]
fn a_list_a_record_a_tuple_or_a_scalar() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

fn lp(mut n: List[Int]) -> Int = match n {
  [a, ..] => a,
  [] => 0,
}

fn lps(mut n: List[String]) -> String = match n {
  [a, b] => a + b,
  [a] => a,
  _ => "",
}

fn rp(mut n: R) -> String = match n {
  R { k: 1, s } => s,
  R { k, s } => "${k}" + s,
}

fn tp(mut n: (Int, String)) -> String = match n {
  (1, s) => s,
  (k, s) => "${k}${s}",
}

fn ip(mut n: Int) -> Int = match n {
  1 => 10,
  k => k,
}

fn bo(mut n: Bool) -> Int = match n {
  true => 1,
  false => 0,
}

effect fn main() -> Unit = {
  var l = [7, 8]
  var ls = ["x", "y"]
  var r = R { k: 1, s: "one" }
  var r2 = R { k: 2, s: "two" }
  var t = (1, "t")
  var i = 3
  var b = true
  println("${lp(l)} ${lps(ls)} ${rp(r)} ${rp(r2)} ${tp(t)} ${ip(i)} ${bo(b)}")
}
"#,
        r#"7 xy one 2two t 3 1
"#,
    );
}

#[test]
fn a_string_literal() {
    prints_everywhere(
        r#"fn s1(mut n: String) -> Int = match n {
  "a" => 1,
  o => {
    n = "q"
    string.len(o)
  },
}

fn s2(mut n: String) -> Int = match n {
  "a" => {
    n = "b"
    1
  },
  _ => 0,
}

fn s3(mut n: String) -> String = match n {
  "x" | "y" => "xy",
  o => o + n,
}

fn sp(mut n: String) -> String = match n {
  "a" => "A",
  o => o,
}

effect fn main() -> Unit = {
  var s = "a"
  println("${s1(s)} ${s2(s)} ${s} ${s1(s)} ${s} ${s3(s)} ${sp(s)}")
}
"#,
        r#"1 1 b 1 q qq q
"#,
    );
}

#[test]
fn a_recursive_variant() {
    prints_everywhere(
        r#"type T = | Leaf(Int) | Node(T, T)

fn sum(t: T) -> Int = match t {
  Leaf(v) => v,
  Node(l, r) => sum(l) + sum(r),
}

fn tree(mut n: T) -> Int = match n {
  Leaf(v) => v,
  Node(Leaf(a), Leaf(b)) => a + b,
  Node(l, r) => sum(l) + sum(r),
}

fn tl(mut n: T) -> T = match n {
  Node(l, _) => l,
  Leaf(v) => Leaf(v),
}

effect fn main() -> Unit = {
  var t = Node(Leaf(1), Leaf(2))
  var u = Node(Node(Leaf(1), Leaf(2)), Leaf(4))
  println("${tree(t)} ${tree(u)} ${sum(tl(u))}")
}
"#,
        r#"3 7 3
"#,
    );
}

#[test]
fn a_tree_rebuilt_in_place() {
    prints_everywhere(
        r#"type T = | Leaf | Node(T, Int, T)

fn ins(mut t: T, x: Int) -> Unit = match t {
  Leaf => {
    t = Node(Leaf, x, Leaf)
  },
  Node(l, v, r) => {
    if x < v then {
      var m = l
      ins(m, x)
      t = Node(m, v, r)
    } else {
      var m = r
      ins(m, x)
      t = Node(l, v, m)
    }
  },
}

fn show(t: T) -> String = match t {
  Leaf => ".",
  Node(l, v, r) => "(" + show(l) + "${v}" + show(r) + ")",
}

fn depth(mut t: T) -> Int = match t {
  Leaf => 0,
  Node(l, _, r) => 1 + int.max(dep(l), dep(r)),
}

fn dep(t: T) -> Int = match t {
  Leaf => 0,
  Node(l, _, r) => 1 + int.max(dep(l), dep(r)),
}

effect fn main() -> Unit = {
  var t: T = Leaf
  ins(t, 5)
  ins(t, 2)
  ins(t, 8)
  println("${show(t)} ${depth(t)}")
}
"#,
        r#"((.2.)5(.8.)) 2
"#,
    );
}

#[test]
fn a_payload_a_guard_a_closure_or_a_loop_reads() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

type V = | A | B(Int) | S(String) | L(List[Int]) | F(() -> Int) | K { a: Int, b: String }

fn gd(mut n: V) -> String = match n {
  S(s) if string.len(s) > 2 => s,
  S(s) => s + s,
  K { a, b } if a == 1 and b == "z" => b,
  _ => "none",
}

fn cp(mut n: V) -> () -> String = match n {
  S(s) => () => s + "!",
  K { a, b } => () => "${a}" + b,
  _ => () => "-",
}

fn lp(mut n: V) -> Int = {
  var t = 0
  for i in 0..<3 {
    match n {
      B(k) => {
        n = B(k * 2)
        t = t + k
      },
      _ => {
        n = B(i + 1)
      },
    }
  }
  t
}

fn pu(mut n: V) -> List[Int] = match n {
  L(l) => {
    var c = l
    list.push(c, 9)
    n = L(c)
    l
  },
  _ => [],
}

fn len2(n: V) -> Int = match n {
  L(l) => list.len(l),
  _ => 0,
}

fn rd(mut n: V) -> Bool = match n {
  L(l) => list.len(l) == len2(n),
  _ => false,
}

fn fnp(mut n: V) -> Int = match n {
  F(f) => f() + ap(f),
  _ => 0,
}

fn ap(f: () -> Int) -> Int = f()

fn tu(mut n: V, mut m: Int?) -> Int = match (n, m) {
  (B(k), some(j)) => k + j,
  (B(k), none) => k,
  _ => 0,
}

effect fn main() -> Unit = {
  var v = A
  println("${lp(v)} ${gd(v)}")
  var w = S("hey")
  var k = K { a: 1, b: "z" }
  println("${cp(w)()} ${cp(k)()} ${gd(w)} ${gd(k)}")
  var f = F(() => 6)
  var l = L([1])
  var b = B(3)
  var m: Int? = some(2)
  println("${fnp(f)} ${pu(l)} ${pu(l)} ${rd(l)} ${tu(b, m)}")
}
"#,
        r#"3 none
hey! 1z hey z
12 [1] [1, 9] true 5
"#,
    );
}

#[test]
fn a_destructuring_let() {
    prints_everywhere(
        r#"type R = { k: Int, s: String, v: V }

type V = | A | B(Int) | S(String) | L(List[Int]) | F(() -> Int) | K { a: Int, b: String }

fn ds(mut r: R) -> String = {
  let { s, v } = r
  r.s = "new"
  match v {
    S(x) => x + s,
    _ => s,
  }
}
effect fn ig(mut n: V) -> Int = {
  match n {
    S(s) => println(s),
    _ => println("other"),
  }
  match n {
    S(s) => string.len(s),
    _ => 0,
  }
}

fn fl(mut r: R) -> Int = match r.v {
  B(k) => {
    r.k = k + 1
    k
  },
  L(l) => list.len(l),
  _ => r.k,
}

fn fs(mut r: R) -> String = match r.s {
  "a" => "lit",
  o => o,
}

fn dtp(mut n: (Int, String)) -> Int = {
  let (k, s) = n
  k + string.len(s)
}

effect fn main() -> Unit = {
  var r = R { k: 1, s: "a", v: B(4) }
  println("${fl(r)} ${r.k} ${fs(r)} ${ds(r)} ${r.s} ${fs(r)}")
  var t = (1, "t")
  println("${dtp(t)}")
}
"#,
        r#"4 5 lit a new new
2
"#,
    );
}

#[test]
fn a_map_walked_by_a_for() {
    prints_everywhere(
        r#"fn mp(mut m: Map[String, Int]) -> Int = {
  var t = 0
  for (k, v) in m {
    t = t + v + string.len(k)
  }
  t
}

fn pr(mut ps: List[(String, Int)]) -> String = {
  var t = ""
  for (k, v) in ps {
    t = t + k + "${v}"
  }
  t
}

fn fe(mut xs: List[String]) -> String = {
  var t = ""
  for x in xs {
    t = t + x
  }
  t
}

effect fn main() -> Unit = {
  var m = ["a": 1]
  var p = [("a", 1)]
  var x = ["p", "q"]
  println("${mp(m)} ${pr(p)} ${fe(x)} ${mp(m)}")
}
"#,
        r#"2 a1 pq 2
"#,
    );
}

#[test]
fn a_destructured_field_moved_on() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

fn dst(mut n: R) -> String = {
  let { k, s } = n
  s + "${k}"
}

fn dstw(mut n: R) -> Int = {
  let { k, s } = n
  n = R { k: k + 1, s: s + "q" }
  k
}

effect fn main() -> Unit = {
  var r = R { k: 1, s: "one" }
  println("${dst(r)} ${dstw(r)} ${r.k} ${r.s}")
}
"#,
        r#"one1 1 2 oneq
"#,
    );
}
