use std::process::{Command, Output};

const PROGRAM: &str = r#"
type P = { n: Int, tags: List[String] }
type Board = { rows: List[List[Int]], ps: List[P], m: Map[String, Int] }

var world = [[0, 0], [0, 0]]

fn bump(mut g: List[List[Int]], i: Int) -> Unit = { g[i][0] = g[i][0] + 10 }

fn fill[A](mut g: List[List[A]], v: A) -> Unit = { g[0][1] = v }

fn noisy(mut log: List[String], name: String, n: Int) -> Int = {
  list.push(log, name)
  n
}

effect fn main() -> Unit = {
  var g = [[1, 2], [3, 4]]
  let before = g
  g[1][0] = 5
  println("${g} ${before}")
  var ps = [P { n: 1, tags: ["a"] }, P { n: 2, tags: [] }]
  let first = ps[0]
  ps[0].n = 9
  ps[0].tags[0] = "z"
  println("${ps[0]} ${first.n} ${first.tags}")
  var b = Board { rows: g, ps: ps, m: ["k": 1] }
  b.rows[0][1] = 7
  b.ps[1].tags = ["q"]
  println("${b.rows} ${g} ${b.ps[1].tags} ${ps[1].tags}")
  var deep = [[[0, 0]], [[0, 0]]]
  deep[1][0][1] = 3
  println("${deep}")
  var bs = [b]
  bs[0].m["new"] = 4
  println("${bs[0].m} ${b.m}")
  bump(g, 1)
  fill(g, 6)
  println("${g}")
  var i = 0
  g[i][{ i = i + 1; i }] = i
  println("${g} ${i}")
  var log: List[String] = []
  g[noisy(log, "row", 1)][noisy(log, "col", 0)] = noisy(log, "value", 8)
  println("${g} ${log}")
  g[0][0] = g[0][1] + g[1][0]
  g[1] = g[0]
  g[1][1] = 0
  println("${g}")
  let put = (n: Int) => { g[0][0] = n }
  put(42)
  println("${g[0][0]}")
  world[1][1] = 2
  println("${world}")
  var board = list.map(0..<3, (_) => list.map(0..<3, (_) => 0))
  for r in 0..<3 {
    for c in 0..<3 { if r == c then board[r][c] = 1 else board[r][c] = r * c }
  }
  println("${board}")
}
"#;

const EXPECTED: &str = r#"[[1, 2], [5, 4]] [[1, 2], [3, 4]]
P { n: 9, tags: ["z"] } 1 ["a"]
[[1, 7], [5, 4]] [[1, 2], [5, 4]] ["q"] []
[[[0, 0]], [[0, 3]]]
["k": 1, "new": 4] ["k": 1]
[[1, 6], [15, 4]]
[[1, 1], [15, 4]] 1
[[1, 1], [8, 4]] ["row", "col", "value"]
[[9, 1], [9, 0]]
42
[[0, 0], [0, 2]]
[[1, 0, 0], [0, 1, 2], [0, 2, 1]]
"#;

fn run(source: &str, target: &str) -> Output {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("place.almd");
    std::fs::write(&file, source).expect("write");
    Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "--target", target]).arg(&file).output().expect("run almide")
}

#[test]
fn an_assignment_goes_through_an_index_on_both_targets() {
    for target in ["rust", "wasm"] {
        let out = run(PROGRAM, target);
        assert!(out.status.success(), "{target}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{target}");
    }
}

#[test]
fn an_index_past_the_end_stops_the_program_before_the_write() {
    for place in ["g[2][0]", "g[0][2]", "g[-1][0]"] {
        let source = format!("effect fn main() -> Unit = {{\n  var g = [[1, 2], [3, 4]]\n  {place} = 9\n  println(\"${{g}}\")\n}}\n");
        for target in ["rust", "wasm"] {
            let out = run(&source, target);
            assert_eq!(out.status.code(), Some(1), "{place} on {target}");
            assert!(out.stdout.is_empty(), "{place} on {target}");
            assert!(String::from_utf8_lossy(&out.stderr).contains("index out of bounds"), "{place} on {target}");
        }
    }
}

#[test]
fn a_let_is_not_written_through_an_index() {
    let out = run("effect fn main() -> Unit = {\n  let g = [[1]]\n  g[0][0] = 2\n  println(\"${g}\")\n}\n", "rust");
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("error[E009]"), "{}", String::from_utf8_lossy(&out.stderr));
}
