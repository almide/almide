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

const LENT: &str = r#"
type P = { a: Int, b: Int }
type R = { a: String }
type T[A] = | N | L(A) | C(A, T[A])
type U[A] = | W(T[A])
fn captured() -> List[Bool] = {
  var x: Option[P] = list.get([P { a: 0, b: 1 }], 1)
  list.map([3], (y: Int) => match x { some(P { a: _, b: z }) => z > 0, _ => true })
}
fn shared() -> Int = {
  var x: Result[List[R], String] = ok([R { a: "" }])
  let n = (match x { _ => 2 })
  x = ((y: Int) => x)(1)
  n
}
fn unboxed(v: T[T[Int]]) -> (Int, U[Int]) = match v { L(C(x, y)) => (x, W(y)), _ => (7, W(N)) }
fn folded[A](v: T[A], z: A) -> A = match v { C(x, rest) => list.fold([1, 2], folded(rest, z), (a, y) => if y == 1 then a else x), _ => z }
fn mapped[A](v: T[A], z: A) -> List[A] = match v { C(x, rest) => list.map([1, 2], (y) => x), _ => [z] }
fn kept[A](v: T[A], z: A, b: Bool) -> A = match v { C(x, _) => list.fold([1], z, (if b then (a: A, y: Int) => x else (a: A, y: Int) => a)), _ => z }
fn low(n: Int) -> Result[Int, String] = if n > 2 then err("big") else ok(n)
fn started(xs: List[Int]) -> (Int) -> Result[Int, String] = list.fold(xs, (x: Int) => low(x)! + 1, (g: (Int) -> Result[Int, String], x: Int) => g)
fn looked(v: List[T[Int]]) -> Int = match v { [C(_, y)] => (match y { C(0, N) => 1, C(_, C(_, _)) => 3, _ => 2 }), _ => 0 }
fn reread(v: T[T[Int]]) -> Int = match v { C(C(_, y), _) => (match y { C(0, N) => 1, _ => if y == N then 5 else 2 }), _ => 0 }
effect fn main() -> Unit = {
  let one = match unboxed(L(C(1, N))) { (n, W(N)) => n, _ => 0 }
  println("${captured()} ${shared()} ${one} ${folded(C((1, 2), N), (3, 4))} ${mapped(C((1, 2), N), (3, 4))} ${kept(C((1, 2), N), (3, 4), true)}")
  println("${looked([C(1, C(0, N))])} ${looked([C(1, C(0, C(1, N)))])} ${reread(C(C(1, C(0, N)), N))} ${reread(C(C(1, N), N))} ${started([1])(2) ?? 0}")
}
"#;

fn emitted(program: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("p.almd");
    std::fs::write(&source, program).expect("write");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg(&source).args(["--target", "rust"]).output().expect("run almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

fn printed(rust: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let (source, bin) = (dir.path().join("p.rs"), dir.path().join("p.bin"));
    std::fs::write(&source, rust).expect("write");
    let built = Command::new("rustc").args(["--edition", "2021", "-o"]).arg(&bin).arg(&source).output().expect("run rustc");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    String::from_utf8_lossy(&Command::new(&bin).output().expect("run the program").stdout).trim_end().to_string()
}

#[test]
fn the_emitted_rust_builds_and_moves_nothing_it_still_lends() {
    let rust = emitted(PROGRAM);
    assert!(rust.contains("for y in s.into_iter()"), "a loop that keeps its list does not copy it");
    assert_eq!(printed(&rust), "4 6 3 1 2 6 2 3 4");
}

#[test]
fn a_match_reads_through_the_wrapper_its_subject_sits_in() {
    assert_eq!(printed(&emitted(LENT)), "[true] 2 1 (1, 2) [(1, 2), (1, 2)] (1, 2)\n1 3 1 5 3");
}
