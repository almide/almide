use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

const HEAP_TUPLE_CAPTURE: &str = r#"
fn fold_to_tuple(xs: List[Bool], seed: (Bool, String)) -> ((Bool, String), (Bool, String)) = {
  let folded = list.fold(xs, (false, "init"), (acc, b) => seed)
  (folded, seed)
}

fn main() -> Unit = {
  // The capture (`seed`) is used AFTER the closure — both by the second tuple
  // component and by the interpolation below. Before the fix the closure's
  // `move` consumed it and this program failed rustc while `check` passed.
  let (folded, kept) = fold_to_tuple([true, false], (true, "αβγ"))
  println("folded=${folded} kept=${kept}")

  // The all-Copy cell must stay unwrapped and keep compiling: (Int, Int) is
  // Copy in Rust, the move costs nothing, and no clone is needed.
  let pair = (1, 2)
  let doubled = list.map([10, 20], (x) => pair)
  println("n=${int.to_string(list.len(doubled))} pair=${pair}")
}
"#;

#[test]
fn heap_tuple_capture_survives_a_later_use() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("tuple_capture.almd");
    std::fs::write(&src, HEAP_TUPLE_CAPTURE).expect("write fixture");
    let out = Command::new(almide())
        .args(["run", src.to_str().unwrap()])
        .output()
        .expect("run almide");
    assert!(
        out.status.success(),
        "native run failed (the E0382 acceptance gap is back?):\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(
        stdout.contains(r#"folded=(true, "αβγ") kept=(true, "αβγ")"#),
        "wrong folded/kept output:\n{stdout}"
    );
    assert!(
        stdout.contains("n=2 pair=(1, 2)"),
        "wrong all-copy-tuple output:\n{stdout}"
    );
}
