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

fn package(main: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    dir
}

fn prints_when_run(main: &str, expected: &str) {
    let dir = package(main);
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

fn prints_everywhere(main: &str, expected: &str) {
    let dir = package(main);
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    prints_when_run(main, expected);
}

#[test]
fn a_literal_32_bits_round() {
    prints_everywhere(
        r#"fn m(n: Float32) -> Int = match n {
  0.1 => 1,
  0.3 => 3,
  0.7 | 0.9 => 7,
  _ => 0,
}

effect fn main() -> Unit = {
  let a: Float32 = 0.1
  let b: Float32 = -0.2
  let c: Float32 = 0.3
  let d: Float32 = 0.7
  println("${m(a)} ${m(b)} ${m(c)} ${m(d)} ${a == 0.1}")
}
"#,
        "1 0 3 7 true\n",
    );
}

#[test]
fn a_negative_literal() {
    prints_everywhere(
        r#"fn m(n: Float32) -> Int = match n {
  -0.1 => 1,
  -0.2 => 2,
  0.2 => 3,
  _ => 0,
}

effect fn main() -> Unit = {
  let a: Float32 = 0.1
  let b: Float32 = -0.2
  let c: Float32 = 0.3
  let d: Float32 = 0.7
  println("${m(a)} ${m(b)} ${m(0.0 - a)}")
}
"#,
        "0 2 1\n",
    );
}

#[test]
fn in_a_tuple_an_option_and_a_result() {
    prints_everywhere(
        r#"fn t(n: (Float32, Int)) -> Int = match n {
  (0.1, k) => k,
  _ => 0,
}

fn o(n: Float32?) -> Int = match n {
  some(0.1) => 1,
  some(_) => 2,
  none => 0,
}

fn e(n: Result[Float32, Float32]) -> Int = match n {
  ok(0.1) => 1,
  err(0.1) => 2,
  _ => 0,
}

effect fn main() -> Unit = {
  let a: Float32 = 0.1
  let b: Float32 = -0.2
  let c: Float32 = 0.3
  let d: Float32 = 0.7
  println("${t((a, 5))} ${t((c, 5))} ${o(some(a))} ${o(some(c))} ${o(none)} ${e(ok(a))} ${e(err(a))} ${e(ok(c))}")
}
"#,
        "5 0 1 2 0 1 2 0\n",
    );
}

#[test]
fn in_a_variant_a_list_and_a_record() {
    prints_everywhere(
        r#"type V = | A(Float32) | B { x: Float32 } | C(List[Float32])

type R = { x: Float32, k: Int }

fn v(n: V) -> Int = match n {
  A(0.1) => 1,
  A(-0.2) => 2,
  B { x: 0.3 } => 3,
  C([0.1, 0.7]) => 4,
  C([0.1, ..]) => 5,
  _ => 0,
}

fn r(n: R) -> Int = match n {
  R { x: 0.1, k } => k,
  _ => 0,
}

fn field(r: R) -> Int = match r.x {
  0.1 => r.k,
  _ => 0,
}

effect fn main() -> Unit = {
  let a: Float32 = 0.1
  let b: Float32 = -0.2
  let c: Float32 = 0.3
  let d: Float32 = 0.7
  println("${v(A(a))} ${v(A(b))} ${v(A(c))} ${v(B { x: c })} ${v(C([a, d]))} ${v(C([a, d, d]))} ${v(C([d]))}")
  println("${r(R { x: a, k: 6 })} ${r(R { x: c, k: 6 })} ${field(R { x: a, k: 8 })}")
}
"#,
        "1 2 0 3 4 5 0\n6 0 8\n",
    );
}

#[test]
fn beside_a_guard() {
    prints_everywhere(
        r#"fn m(n: Float32, on: Bool) -> Int = match n {
  0.1 if on => 1,
  0.1 => 2,
  x if x > 0.2 => 3,
  _ => 4,
}

effect fn main() -> Unit = {
  let a: Float32 = 0.1
  let b: Float32 = -0.2
  let c: Float32 = 0.3
  let d: Float32 = 0.7
  println("${m(a, true)} ${m(a, false)} ${m(c, true)} ${m(b, true)}")
}
"#,
        "1 2 3 4\n",
    );
}

#[test]
fn reached_through_a_generic_or_an_alias() {
    prints_everywhere(
        r#"type B[T] = { v: T, n: Int }

type W[T] = | Full(T) | Empty

type F = Float32

fn id[T](x: T) -> T = x

fn each[T](o: T?, k: (T) -> Int) -> Int = match o {
  some(x) => k(x),
  none => -1,
}

fn b(n: B[Float32]) -> Int = match n {
  B { v: 0.1, n } => n,
  _ => 0,
}

fn w(n: W[Float32]) -> Int = match n {
  Full(0.1) => 1,
  Full(_) => 2,
  Empty => 0,
}

fn al(n: F) -> Bool = match n {
  0.1 => true,
  _ => false,
}

fn i(n: Float32) -> Int = match id(n) {
  0.1 => 1,
  _ => 0,
}

fn l(n: Float32) -> Int = each(some(n), (x) => match x {
  0.1 => 7,
  _ => 8,
})

effect fn main() -> Unit = {
  let a: Float32 = 0.1
  let b: Float32 = -0.2
  let c: Float32 = 0.3
  let d: Float32 = 0.7
  println("${b(B { v: a, n: 6 })} ${w(Full(a))} ${w(Full(c))} ${al(a)} ${i(a)} ${l(a)} ${l(c)}")
}
"#,
        "6 1 2 true 1 7 8\n",
    );
}

#[test]
fn zero_and_nan() {
    prints_when_run(
        r#"fn m(n: Float32) -> Int = match n {
  0.0 => 1,
  0.1 => 2,
  x if x == x => 3,
  _ => 4,
}

fn z(n: Float32) -> Int = match n {
  -0.0 => 1,
  _ => 0,
}

effect fn main() -> Unit = {
  let a: Float32 = 0.1
  let b: Float32 = -0.2
  let c: Float32 = 0.3
  let d: Float32 = 0.7
  let zero: Float32 = 0.0
  let minus: Float32 = -0.0
  let nan = zero / zero
  println("${m(zero)} ${m(minus)} ${m(nan)} ${m(c)} ${z(zero)} ${z(minus)} ${z(nan)}")
}
"#,
        "1 1 4 3 1 1 0\n",
    );
}

#[test]
fn the_ends_of_the_32_bit_range() {
    prints_when_run(
        r#"fn m(n: Float32) -> Int = match n {
  340282350000000000000000000000000000000.0 => 1,
  0.00000000000000000000000000000000000000000000000001 => 2,
  16777217.0 => 3,
  _ => 0,
}

effect fn main() -> Unit = {
  let max: Float32 = 340282350000000000000000000000000000000.0
  let zero: Float32 = 0.0
  let next: Float32 = 16777216.0
  println("${m(max)} ${m(zero)} ${m(next)}")
  println("${max == 340282350000000000000000000000000000000.0} ${zero == 0.00000000000000000000000000000000000000000000000001} ${next == 16777217.0}")
}
"#,
        "1 2 3\ntrue true true\n",
    );
}

#[test]
fn a_64_bit_float_keeps_its_digits() {
    prints_everywhere(
        r#"fn m(n: Float) -> Int = match n {
  0.1 => 1,
  0.10000000149011612 => 2,
  _ => 0,
}

effect fn main() -> Unit = {
  println("${m(0.1)} ${m(0.10000000149011612)} ${m(0.2)}")
}
"#,
        "1 2 0\n",
    );
}
