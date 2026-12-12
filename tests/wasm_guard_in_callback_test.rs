//! A `guard` in an inlined callback returns from the callback (#5263). The
//! shapes the certified native render does not lower yet (a guard under a loop
//! or a statement's branch) and the `fs` line walkers stand here; the rest are in
//! `spec/wasm_cross/guard_leaves_the_callback.almd`.
use std::process::Command;

fn both_targets(src: &str, want: &str) {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("t.almd"), src).expect("source");
    std::fs::write(dir.path().join("in.txt"), "a\n#b\nc\n").expect("input");
    for target in ["wasm", "rust"] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["run", "--target", target, "t.almd"])
            .current_dir(dir.path())
            .output()
            .expect("almide run");
        let err = String::from_utf8_lossy(&out.stderr);
        assert_eq!(String::from_utf8_lossy(&out.stdout), want, "{target}: {err}");
        assert!(out.status.success(), "{target}: {err}");
    }
}

#[test]
fn a_guard_under_a_loop_or_a_branch_of_the_callback() {
    both_targets(
        r#"fn first_past(xs: List[Int]) -> Int = {
  let ys = list.map([10, 20], (lim) => {
    for x in xs {
      guard x != 3 else continue
      guard x < lim else x
    }
    0
  })
  list.sum(ys) + 1000
}

effect fn main() -> Unit = {
  println("${first_past([3, 12, 25])}")
  var seen: List[Int] = []
  let counted = list.map([1, 2, 3], (x) => {
    seen = seen + [x]
    for k in [1, 2] {
      guard k * x != 4 else -1
    }
    list.len(seen)
  })
  println("${counted} ${seen}")
  let branch = list.map(["a", "bb", "ccc"], (s) => {
    if string.len(s) > 1 then {
      guard s != "bb" else s + "!"
      println("long ${s}")
    } else ()
    s + "p"
  })
  println("${branch}")
}
"#,
        "1037\n[1, -1, 3] [1, 2, 3]\nlong ccc\n[\"ap\", \"bb!\", \"cccp\"]\n",
    );
}

#[test]
fn a_guard_in_a_line_walkers_callback() {
    both_targets(
        r##"import fs

effect fn main() -> Unit = {
  let n = fs.fold_lines("in.txt", 0, (acc, line) => {
    guard not string.starts_with(line, "#") else acc
    acc + 1
  })!
  println("lines ${n}")
  fs.for_each_line("in.txt", (line) => {
    guard not string.starts_with(line, "#") else ()
    println("line ${line}")
  })!
  println("end")
}
"##,
        "lines 2\nline a\nline c\nend\n",
    );
}
