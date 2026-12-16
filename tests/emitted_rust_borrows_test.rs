use std::process::Command;

const PROGRAM: &str = r#"
type T = | C(String) | N(String, T)
fn g(h: (Int) -> String, t: T) -> Int = string.len(h(1)) + size(t)
fn size(t: T) -> Int = match t { C(s) => string.len(s), N(s, r) => string.len(s) + size(r) }
fn late(x: Result[Int, String]) -> Int = match x { ok(_) => 1, err(e) => g((k: Int) => e, C(e)) }
fn nested(x: Result[Int, String]) -> Int = match x { ok(_) => 1, err(e) => g((k: Int) => ((z: Int) => "a" + e)(k), N(e, C("b"))) }
fn early(x: Result[Int, String]) -> Int = match x { ok(_) => 1, err(e) => g((k: Int) => "x", C(e)) }
fn replaced(n: Int) -> Int = { var s = [1]; var c = 0; for y in s { s = [n]; c = c + y }; c }
fn emptied(n: Int) -> Int = { var s = ["a", "b"]; var c = 0; for y in s { s = []; c = c + string.len(y) }; c }
fn kept(n: Int) -> Int = { var s = [1, n]; var c = 0; for y in s { c = c + y }; c }
type V = | V0(Int) | V1(Int, Bool)
fn size_of(h: (Bool) -> List[Int]) -> Int = list.len(h(true))
fn copied(v: V) -> Int = match v { V0(n) => n, V1(n, b) => size_of((c: Bool) => [n, n]) }
fn found(xs: List[List[Int]]) -> Option[Int] = match xs { [] => none, [x, ..] => (match 1 { y => map.get([[y]: 3], x) }) }
fn shared() -> String = { var x = "abcd"; ({ let y = list.map([1], (n: Int) => x); ((z: Int) => x) })(1) }
effect fn main() -> Unit = {
  let e: Result[Int, String] = err("ab")
  println("${late(e)} ${nested(e)} ${early(e)} ${replaced(5)} ${emptied(5)} ${kept(5)} ${copied(V1(1, true))} ${found([[1]]) ?? 0} ${string.len(shared())}")
}
"#;

#[test]
fn the_emitted_rust_builds_and_moves_nothing_it_still_lends() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (source, rust, bin) = (dir.path().join("p.almd"), dir.path().join("p.rs"), dir.path().join("p.bin"));
    std::fs::write(&source, PROGRAM).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg(&source).args(["--target", "rust"]).output().expect("run almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let emitted = String::from_utf8_lossy(&out.stdout);
    assert!(emitted.contains("for y in s.into_iter()"), "a loop that keeps its list does not copy it");
    std::fs::write(&rust, emitted.as_bytes()).expect("write");
    let built = Command::new("rustc").args(["--edition", "2021", "-o"]).arg(&bin).arg(&rust).output().expect("run rustc");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&bin).output().expect("run the program");
    assert_eq!(String::from_utf8_lossy(&ran.stdout).trim_end(), "4 6 3 1 2 6 2 3 4");
}
