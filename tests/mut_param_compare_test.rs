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
fn with_an_owned_value() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

type V = | A | B(Int)

fn o(mut n: Int?) -> Bool = n == none

fn l(mut n: List[Int]) -> Bool = n == [1]

fn s(mut n: String) -> Bool = n == "a"

fn r(mut n: R) -> Bool = n != R { k: 1, s: "q" }

fn v(mut n: V) -> Bool = B(1) == n

fn p(mut n: Int?, m: Int?) -> Bool = m == n

effect fn main() -> Unit = {
  var a: Int? = some(2)
  var b = [1]
  var c = "a"
  var d = R { k: 1, s: "q" }
  var e = B(1)
  println("${o(a)} ${l(b)} ${s(c)} ${r(d)} ${v(e)} ${p(a, some(2))}")
}
"#,
        r#"false true true false true true
"#,
    );
}

#[test]
fn with_another_parameter() {
    prints_everywhere(
        r#"type R = { k: Int, s: String }

fn both(mut n: List[Int], mut m: List[Int]) -> Bool = n == m

fn a(mut n: List[Int], m: List[Int]) -> Bool = n == m

fn b(mut n: List[Int], m: List[Int]) -> Bool = m != n

fn c(mut n: String, m: String) -> Bool = n == m

fn d(mut n: Map[String, Int], m: Map[String, Int]) -> Bool = n == m

fn e(mut n: R, m: R) -> Bool = m == n

fn g(mut n: Int, m: Int) -> Bool = m == n

fn h(mut n: Bytes, m: Bytes) -> Bool = m == n

fn i(mut n: Set[Int], m: Set[Int]) -> Bool = m == n

fn k(mut n: (Int, String), m: (Int, String)) -> Bool = n == m

effect fn main() -> Unit = {
  var x = [1]
  var x2 = [1]
  var s = "a"
  var m = ["a": 1]
  var r = R { k: 1, s: "q" }
  var z = 1
  var y = bytes.new()
  var t = set.from_list([1])
  var u = (1, "a")
  println("${both(x, x2)} ${a(x, [1])} ${b(x, [2])} ${c(s, "b")} ${d(m, ["a": 1])}")
  println("${e(r, R { k: 1, s: "q" })} ${g(z, 2)} ${h(y, bytes.new())} ${i(t, set.from_list([1]))} ${k(u, (1, "b"))}")
}
"#,
        r#"true true true false true
true false true true false
"#,
    );
}

#[test]
fn after_a_write_and_with_a_local() {
    prints_everywhere(
        r#"fn j(mut n: List[String], m: List[String]) -> Bool = {
  list.push(n, "q")
  n == m
}

fn l(mut n: List[Int]) -> Bool = {
  let o = list.map(n, (x) => x)
  n == o and n == n
}

effect fn main() -> Unit = {
  var w = ["p"]
  var x = [1]
  println("${j(w, ["p", "q"])} ${l(x)} ${w}")
}
"#,
        r#"true true ["p", "q"]
"#,
    );
}
