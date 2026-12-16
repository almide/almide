use std::process::Command;

const PROGRAM: &str = r#"type R = { xs: List[Int], s: String }

fn f() -> List[Int] = [2, 3]

fn words() -> List[String] = ["a", "b"]

fn rs() -> List[R] = [R { xs: [4, 5], s: "q" }]

fn nested() -> List[List[Int]] = [[1, 2], [3]]

fn next(n: Int) -> Int = n + 1

fn pair(n: Int) -> List[Int]! = if n > 0 then ok([n, 9]) else err("none")

effect fn main() -> Unit = {
  let x = f()[0]
  println("${x} ${f()[1]} ${next(f()[0])} ${f()[0] + f()[1]}")
  println("${words()[1]} ${rs()[0].s} ${rs()[0].xs[1]} ${nested()[0][1]} ${(f() + [8])[2]}")
  println(if f()[0] == 2 then "two" else "other")
  let name = match f()[1] {
    3 => "three",
    _ => "other",
  }
  println("${name} ${pair(7)![0]}")
  var i = 0
  while f()[i] < 3 {
    i = i + 1
  }
  println("${i} ${list.map([0, 1], (k) => f()[k])}")
  let grid = [["a", "b"], ["c"]]
  let deep = [[[R { xs: [6], s: "in" }]]]
  let joined = grid[0][1] + grid[1][0]
  println("${joined} ${grid[0][0]} ${string.len(grid[0][1])} ${deep[0][0][0].s} ${deep[0][0][0].xs[0]}")
  let cube = [[[1, 2], [3]], [[4]]]
  let corner = cube[0][0][1]
  println("${corner}")
  println(if grid[1][0] == "c" then grid[0][0] else "no")
}
"#;

const EXPECTED: &str = "2 3 3 5\nb q 5 2 8\ntwo\nthree 7\n1 [2, 3]\nbc a 1 in 6\n2\na\n";

#[test]
fn an_index_on_a_call_result_is_certified_on_native() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("source.almd");
    std::fs::write(&file, PROGRAM).expect("write");
    let (_, certificates) = almide_mir::pipeline::try_render_rust_source_certified(PROGRAM).expect("the certified render");
    assert!(!certificates.is_empty());
    for target in ["rust", "wasm"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "--target", target]).arg(&file).output().expect("run");
        assert!(out.status.success(), "{target}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{target}");
    }
}

#[test]
fn an_index_past_the_end_of_a_call_result_stops_the_program() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("past.almd");
    std::fs::write(&file, "fn f() -> List[Int] = [2, 3]\n\neffect fn main() -> Unit = {\n  let x = f()[2]\n  println(\"${x}\")\n}\n").expect("write");
    for target in ["rust", "wasm"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "--target", target]).arg(&file).output().expect("run");
        assert_eq!(out.status.code(), Some(1), "{target}");
        assert!(String::from_utf8_lossy(&out.stderr).contains("index out of bounds"), "{target}");
    }
}
