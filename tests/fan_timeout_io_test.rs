use std::process::Command;

const WAITS: &str = r#"import env
effect fn slow(n: Int) -> Result[Int, String] = {
  env.sleep_ms(if n > 2 then 5000 else 1)
  ok(n)
}
effect fn all() -> Result[Int, String] = {
  let xs = fan.map([1, 2, 3, 4], (n) => slow(n))!
  println("all are back")
  ok(list.len(xs))
}
effect fn two() -> Result[Int, String] = {
  let (a, b) = fan { slow(3)!, slow(1)! }
  println("both are back")
  ok(a + b)
}
effect fn spin() -> Int = {
  var i = 0
  while i >= 0 { i = (i + 1) % 1000003 }
  println("spun")
  i
}
effect fn bounded_in() -> Result[Int, String] = {
  let v = fan.bounded(compute.h(1)) { dig(1) } ?? 8
  println("bounded gave ${v}")
  ok(v)
}
fn dig(n: Int) -> Int = {
  var i = 0
  while i >= 0 { i = (i + n) % 1000003 }
  i
}
effect fn main() -> Unit = {
  println("${fan.timeout(duration.ms(200)) { all() } ?? -1}")
  println("${fan.timeout(duration.ms(200)) { two() } ?? -2}")
  println("${fan.timeout(duration.ms(200)) { spin()! } ?? -3}")
  println("${fan.timeout(duration.ms(200)) { bounded_in() } ?? -4}")
  println("${fan.timeout(duration.s(20)) { all() } ?? -5}")
  println("${fan.bounded(compute.ms(1)) { dig(1) } ?? -6}")
}
"#;

fn run(source: &str, args: &[&str], env: &[(&str, &str)]) -> String {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), source).expect("source");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).arg("run").args(args).arg("main.almd").current_dir(dir.path())
        .envs(env.iter().copied()).output().expect("almide");
    assert!(out.status.success(), "{args:?} {env:?}\n{}\n{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_deadline_ends_every_kind_of_body_that_waits() {
    let expected = "-1\n-2\n-3\n-4\nall are back\n4\n-6\n";
    assert_eq!(run(WAITS, &[], &[("ALMIDE_FORCE_METER_CODEGEN", "1")]), expected, "native");
    assert_eq!(run(WAITS, &["--target", "wasm"], &[]), expected, "wasm");
}
