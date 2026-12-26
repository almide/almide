use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

const SOURCE: &str = r#"fn h(k: Int) -> Int! = if k > 90 then err("big ${k}") else ok(k)

fn add(mut xs: List[Int], v: Int) -> Unit = list.push(xs, v)

fn go(from: Int) -> String! = {
  var xs: List[Int] = []
  var ys: List[Int] = []
  var zs: List[Int] = []
  var ws: List[Int] = []
  var text = ""
  for i in from..<(from + 4) {
    if i > from then list.push(xs, h(i)!)
    if i == from then list.push(ys, i) else add(ys, h(i)! * 10)
    if i > from then {
      list.push(zs, h(i)!)
    }
    match i {
      1 => list.push(ws, 100),
      _ => list.push(ws, h(i)!),
    }
    if i != from + 2 then string.push(text, int.to_string(h(i)!))
  }
  ok("${xs} ${ys} ${zs} ${ws} ${text}")
}

fn main() -> Unit = {
  for from in [0, 89] {
    match go(from) {
      ok(s) => println(s),
      err(e) => println("err ${e}"),
    }
  }
}
"#;

#[test]
fn a_write_before_a_propagation_reaches_the_callers_place_on_both_targets() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), SOURCE).unwrap();
    for target in [&["run", "main.almd"][..], &["run", "main.almd", "--target", "wasm"][..]] {
        let out = Command::new(almide()).args(target).current_dir(dir.path()).output().expect("run almide");
        let got = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
        assert_eq!(got, "[1, 2, 3] [0, 10, 20, 30] [1, 2, 3] [0, 100, 2, 3] 013\nerr big 91\n", "{target:?}");
    }
}
