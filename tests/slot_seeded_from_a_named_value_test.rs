use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SOURCE: &str = r#"let ZERO = 0
let ONE = 1
let HALF = 0.5
let NO = false
let ALSO = ZERO

fn hits(xs: List[Int]) -> Int = {
  var s = ZERO
  var n = 0
  for x in xs {
    if s == ZERO then { n = n + 1 } else ()
    s = x
  }
  n
}

fn halves(xs: List[Float]) -> Int = {
  var s = HALF
  var n = 0
  for x in xs {
    if s == HALF then { n = n + 1 } else ()
    s = x
  }
  n
}

fn noes(xs: List[Bool]) -> Int = {
  var s = NO
  var n = 0
  for x in xs {
    if s == NO then { n = n + 1 } else ()
    s = x
  }
  n
}

fn counter() -> String = {
  var i = ALSO
  while i < 5 { i = i + 1 }
  "${i} ${ALSO} ${ZERO}"
}

fn pair(xs: List[Int]) -> String = {
  let (a, b) = list.fold(xs, (ZERO, ZERO), (acc, x) => { let (p, q) = acc; (p + x, q + 1) })
  "${a} ${b} ${ZERO}"
}

fn pair_of_locals(xs: List[Int], z: Int) -> String = {
  let (a, b) = list.fold(xs, (z, z), (acc, x) => { let (p, q) = acc; (p + x, q + ONE) })
  "${a} ${b} ${z} ${ONE}"
}

fn last_over_one(xs: List[Int], z: Int) -> String = {
  let (n, o) = list.fold(xs, (z, none), (acc, x) => { let (p, q) = acc; if x > 1 then (p + 1, some(x)) else (p, q) })
  "${n} ${o ?? -1} ${z}"
}

effect fn main() -> Unit = {
  println("${hits([1, 0, 2])} ${halves([1.0, 0.5, 2.0])} ${noes([true, false, true])}")
  println(counter())
  println(pair([1, 2, 3]))
  println(pair_of_locals([1, 2, 3], 5))
  println(last_over_one([1, 2, 3], 5))
}
"#;

#[test]
fn a_slot_seeded_from_a_constant_or_a_local_leaves_that_value_alone_on_both_targets() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), SOURCE).unwrap();
    for target in [&["run", "main.almd"][..], &["run", "main.almd", "--target", "wasm"][..]] {
        let out = Command::new(almide()).args(target).current_dir(dir.path()).output().expect("run almide");
        let got = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(got, "2 2 2\n5 0 0\n6 3 0\n11 8 5 1\n7 3 5\n", "{target:?}");
    }
}
