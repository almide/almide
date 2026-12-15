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
fn a_whole_a_fraction_and_the_extremes() {
    prints_everywhere(
        r#"fn whole(n: Float) -> Int = match n {
  1.0 => 1,
  0.0 => 10,
  2.5 => 2,
  100000000000000000000000.0 => 3,
  0.0000000001 => 4,
  _ => 0,
}

effect fn main() -> Unit = {
  println("${whole(1.0)} ${whole(0.0)} ${whole(-0.0)} ${whole(2.5)} ${whole(100000000000000000000000.0)} ${whole(0.0000000001)} ${whole(7.0)}")
}
"#,
        "1 10 10 2 3 4 0\n",
    );
}

#[test]
fn a_negative() {
    prints_everywhere(
        r#"fn neg(n: Float) -> Int = match n {
  -1.0 => 1,
  -2.5 => 2,
  _ => 0,
}

effect fn main() -> Unit = {
  println("${neg(-1.0)} ${neg(-2.5)} ${neg(1.0)}")
}
"#,
        "1 2 0\n",
    );
}

#[test]
fn a_float32() {
    prints_everywhere(
        r#"fn small(n: Float32) -> Int = match n {
  1.0 => 1,
  -3.0 => 3,
  0.5 => 5,
  _ => 0,
}

fn tenth(n: Float32) -> Bool = match n {
  0.1 => true,
  _ => false,
}

effect fn main() -> Unit = {
  let one: Float32 = 1.0
  let three: Float32 = -3.0
  let half: Float32 = 0.5
  let t: Float32 = 0.1
  println("${small(one)} ${small(three)} ${small(half)} ${tenth(t)} ${tenth(one)}")
}
"#,
        "1 3 5 true false\n",
    );
}

#[test]
fn in_a_tuple_a_variant_and_a_record() {
    prints_everywhere(
        r#"type V = | A | P(Float) | Q { x: Float, n: Int }

type R = { x: Float, s: String }

fn tup(t: (Float, Int)) -> Int = match t {
  (1.0, n) => n,
  (-2.0, 7) => 70,
  _ => 0,
}

fn vr(v: V) -> Int = match v {
  P(1.0) => 1,
  P(-4.0) => 4,
  P(_) => 9,
  Q { x: 3.0, n } => n,
  Q { x, n } => n + 100,
  A => 0,
}

fn rec(r: R) -> Int = match r {
  R { x: 1.0, s } => string.len(s),
  _ => 0,
}

effect fn main() -> Unit = {
  println("${tup((1.0, 5))} ${tup((-2.0, 7))} ${tup((3.0, 1))}")
  println("${vr(P(1.0))} ${vr(P(-4.0))} ${vr(P(5.0))} ${vr(Q { x: 3.0, n: 6 })} ${vr(Q { x: 1.0, n: 6 })} ${vr(A)}")
  println("${rec(R { x: 1.0, s: "abc" })} ${rec(R { x: 2.0, s: "abc" })}")
}
"#,
        "5 70 0\n1 4 9 6 106 0\n3 0\n",
    );
}

#[test]
fn in_an_option_a_result_and_a_list() {
    prints_everywhere(
        r#"fn opt(o: Float?) -> Int = match o {
  some(1.0) => 1,
  some(-1.0) => 2,
  some(_) => 3,
  none => 0,
}

fn res(o: Result[Float, Float]) -> Int = match o {
  ok(2.0) => 2,
  err(2.0) => 20,
  _ => 0,
}

fn lst(l: List[Float]) -> Int = match l {
  [] => 0,
  [1.0] => 1,
  [2.0, -3.0] => 23,
  [x, ..] => 9,
}

fn deep(o: ((Float, Float?), Int)?) -> Int = match o {
  some(((1.0, some(-2.0)), n)) => n,
  some(((_, none), n)) => 0 - n,
  _ => 0,
}

effect fn main() -> Unit = {
  println("${opt(some(1.0))} ${opt(some(-1.0))} ${opt(some(9.0))} ${opt(none)} ${res(ok(2.0))} ${res(err(2.0))} ${res(ok(1.0))}")
  println("${lst([])} ${lst([1.0])} ${lst([2.0, -3.0])} ${lst([4.0])}")
  println("${deep(some(((1.0, some(-2.0)), 8)))} ${deep(some(((1.0, none), 8)))} ${deep(none)}")
}
"#,
        "1 2 3 0 2 20 0\n0 1 23 9\n8 -8 0\n",
    );
}

#[test]
fn beside_a_guard_a_write_and_a_mut_parameter() {
    prints_everywhere(
        r#"fn guarded(n: Float, b: Bool) -> Int = match n {
  1.0 if b => 1,
  1.0 => 2,
  x => if x > 1.0 then 3 else 4,
}

fn mt(mut n: Float) -> Int = match n {
  1.0 => {
    n = 2.0
    1
  },
  o => {
    n = 1.0
    if o == 2.0 then 2 else 3
  },
}

fn f(a: Float) -> Float = {
  var n = a
  match n {
    1.0 => 1.0,
    o => {
      n = 70.0
      o
    },
  }
}

effect fn main() -> Unit = {
  var m = 1.0
  println("${guarded(1.0, true)} ${guarded(1.0, false)} ${guarded(5.0, true)} ${f(5.5)}")
  println("${mt(m)} ${m} ${mt(m)} ${m}")
}
"#,
        "1 2 3 5.5\n1 2 2 1\n",
    );
}
