use std::process::Command;

const SOURCE: &str = r#"import env

fn work(s: Int, i: Int) -> Int = list.range(0, 2000) |> list.fold(s + i, (a, j) => (a * 31 + j) % 1000003)

effect fn inner(s: Int) -> Result[Int, String] = {
  let xs = fan { list.map(list.range(0, 10), (i) => work(s, i)) }
  if s == 7 then err("seven") else ok(list.fold(xs, 0, (a, x) => (a + x) % 1000003))
}

effect fn outer(s: Int) -> Result[Int, String] = {
  let a = inner(s)!
  ok(a + 1)
}

effect fn sleepy(s: Int) -> Result[Int, String] = {
  env.sleep_ms(1)
  inner(s)
}

effect fn via_sleepy(s: Int) -> Result[Int, String] = sleepy(s)

effect fn main() -> Unit = {
  let a = fan.map(list.range(0, 6), (q) => inner(q))!
  let b = fan.map(list.range(0, 6), (q) => outer(q))!
  let c = fan.map(list.range(0, 3), (q) => sleepy(q))!
  let d = fan.map(list.range(0, 3), (q) => via_sleepy(q))!
  println("${a} ${b} ${c} ${d}")
  let e: Result[List[Int], String] = fan.map(list.range(5, 9), (q) => inner(q))
  println("${e}")
}
"#;

fn almide(args: &[&str], file: &std::path::Path, env: Option<(&str, &str)>) -> String {
    let mut c = Command::new(env!("CARGO_BIN_EXE_almide"));
    match args.split_first() {
        Some((&"run", rest)) => c.arg("run").arg(file).args(rest),
        _ => c.arg(file).args(args),
    };
    if let Some((k, v)) = env {
        c.env(k, v);
    }
    let out = c.output().expect("almide");
    assert!(out.status.success(), "{args:?}: {}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn an_effect_callback_that_only_fans_out_uses_the_pool_and_one_that_sleeps_overlaps_its_waits() {
    let dir = tempfile::tempdir().expect("scratch");
    let file = dir.path().join("fan_nested.almd");
    std::fs::write(&file, SOURCE).expect("source");
    let rust = almide(&["--target", "rust"], &file, None);
    let main = rust.split("fn __almide_main").nth(1).expect("main is emitted");
    assert_eq!(main.matches("almide_rt_fan_map_par(").count(), 3, "a, b and e route parallel:\n{main}");
    assert_eq!(main.matches("almide_rt_fan_map_wait(").count(), 2, "c and d overlap their waits:\n{main}");
    assert_eq!(main.matches("almide_rt_fan_map(").count(), 0, "nothing stays sequential:\n{main}");
    let parallel = almide(&["run"], &file, None);
    let forced = almide(&["run"], &file, Some(("ALMIDE_FAN_COST_OFF", "1")));
    let sequential = almide(&["run"], &file, Some(("ALMIDE_FAN_SEQUENTIAL", "1")));
    let wasm = almide(&["run", "--target", "wasm"], &file, None);
    assert_eq!(parallel, sequential, "parallel vs sequential");
    assert_eq!(forced, sequential, "forced parallel vs sequential");
    assert_eq!(parallel, wasm, "native vs wasm");
}
