use std::process::Command;

const PROGRAM: &str = r#"
type P = { n: Int, s: String }

fn mid(xs: List[Int]) -> List[Int] = xs[1..<3]

fn sub[A](xs: List[A], a: Int, b: Int) -> List[A] = xs[a..<b]

fn pick(b: Bool, xs: List[String]) -> List[String] = if b then xs[0...1] else xs[2..<9]

effect fn main() -> Unit = {
  let xs = [1, 2, 3, 4]
  let ws = ["a", "b", "c"]
  let ps = [P { n: 1, s: "x" }, P { n: 2, s: "y" }]
  let buf = bytes.from_list([1, 2, 3, 4])
  let bound = xs[1..<3]
  let words = ws[1...2]
  println("${bound} ${words} ${xs[0..<2]} ${ws[0..<1]}")
  println("${list.len(xs[1..<3])} ${list.len(ws[1..<9])} ${mid(xs)} ${sub(ws, 1, 3)}")
  println("${pick(true, ws)} ${pick(false, ws)} ${ps[1..<2] |> list.map((p) => p.s)}")
  let head = xs[1..<3][0]
  let pair = (xs[0..<1], ws[2..<3])
  println("${xs[3..<1]} ${xs[-5..<2]} ${head} ${pair}")
  println("${bytes.to_list(buf[1..<3])} ${bytes.len(buf[2...3])}")
  let word = "héllo"
  println("${word[0..<3]} ${word[1...2]} ${string.len(word[2..<99])} [${word[3..<1]}]")
  let list = 7
  println("${xs[2..<4]} ${list}")
}
"#;

const EXPECTED: &str = r#"[2, 3] ["b", "c"] [1, 2] ["a"]
2 2 [2, 3] ["b", "c"]
["a", "b"] ["c"] ["y"]
[] [1, 2] 2 ([1], ["c"])
[2, 3] 2
hél él 3 []
[3, 4] 7
"#;

#[test]
fn a_bracket_slice_runs_in_every_position_on_both_targets() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("slice.almd");
    std::fs::write(&file, PROGRAM).expect("write");
    for target in ["rust", "wasm"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["run", "--target", target]).arg(&file).output().expect("run almide");
        assert!(out.status.success(), "{target}: {}", String::from_utf8_lossy(&out.stderr));
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{target}");
    }
}
