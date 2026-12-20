use std::process::Command;

const EMITTED: &str = r#"
type T[A] = | C0 | C2(A, T[A])

fn keyed(n: Int) -> Int = list.fold(map.keys([C0: ""]), n, (a: Int, b: T[Bool]) => a + 1)

fn kept(x2: T[Int], x0: Int) -> T[Int] = match x2 {
  C2(x4, x3) => C2(1, kept(x3, { let g: (Int) -> Int = (y: Int) => x4; x0 })),
  _ => C0,
}

fn depth(t: T[Int]) -> Int = match t {
  C2(_, r) => 1 + depth(r),
  _ => 0,
}

fn listed(n: Int) -> Int = list.fold([C0], n, (a: Int, b: T[String]) => a + 2)

fn same[A: Eq](xs: List[Int], x3: A, x1: A, k: (Int) -> Int) -> Int = match xs {
  [] => 0,
  [_, ..rest] => 1 + same(rest, x1, if x3 == x1 then x3 else x3, k),
}

fn passed() -> Result[Int, String] = {
  let n = same([1, 2], [], ["a"], (n: Int) => { let q = (ok(n))!; n })!
  ok(n)
}

effect fn main() -> Unit = println("${keyed(1)} ${listed(1)} ${passed() ?? 9} ${depth(kept(C2(5, C2(6, C0)), 3))}")
"#;

const SETS_OF_FUNCTIONS: &str = r#"
fn held[A](x: A, k: (Int) -> Int) -> Int = {
  var m = { let t: Map[Int, Set[A]] = [:]; t }
  let l = { let t: List[Set[A]] = []; t }
  k(list.len(l) + map.len(m))
}

fn run() -> Result[Int, String] = {
  let h = held((a: Bool) => a, (n: Int) => { let q = (ok(n))!; n + 4 })!
  ok(h)
}

effect fn main() -> Unit = println("${held((a: Int) => a, (n: Int) => n + 1)} ${run() ?? 0}")
"#;

fn almide() -> Command {
    Command::new(env!("CARGO_BIN_EXE_almide"))
}

fn written(program: &str) -> (tempfile::TempDir, std::path::PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let source = dir.path().join("p.almd");
    std::fs::write(&source, program).expect("write");
    (dir, source)
}

#[test]
fn the_emitted_rust_pins_a_unit_constructor_and_compares_a_list_with_a_lent_one() {
    let (dir, source) = written(EMITTED);
    let out = almide().arg(&source).args(["--target", "rust"]).output().expect("run almide");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let (rust, bin) = (dir.path().join("p.rs"), dir.path().join("p.bin"));
    std::fs::write(&rust, &out.stdout).expect("write");
    let built = Command::new("rustc").args(["--edition", "2021", "-o"]).arg(&bin).arg(&rust).output().expect("run rustc");
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let ran = Command::new(&bin).output().expect("run the program");
    assert_eq!(String::from_utf8_lossy(&ran.stdout), "2 3 2 2\n");
}

#[test]
fn a_set_of_a_type_parameter_given_a_function_runs_on_wasm() {
    let (_dir, source) = written(SETS_OF_FUNCTIONS);
    let wasm = almide()
        .arg("run")
        .arg(&source)
        .args(["--target", "wasm", "--allow-incomplete-verification"])
        .output()
        .expect("wasm run");
    assert!(wasm.status.success(), "{}", String::from_utf8_lossy(&wasm.stderr));
    assert_eq!(String::from_utf8_lossy(&wasm.stdout), "1 4\n");
}
