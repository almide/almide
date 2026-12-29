use std::process::Command;

const PROGRAM: &str = r#"import env
fn work(n: Int) -> Int = {
  var t = 0
  for i in 0..<n { t = t + i }
  t
}
fn deep(n: Int) -> Int = if n <= 0 then 0 else 1 + deep(n - 1)
fn pairs(n: Int) -> Int = list.len(list.flat_map(list.range(0, n), (x) => [x, x]))
fn worked(n: Int) -> List[Int] = list.flat_map(list.range(0, n), (x) => [work(x), deep(x), x])
fn blocked(n: Int) -> List[Int] = list.flat_map(list.range(0, n), (x) => {
  let y = work(x)
  [y, y + 1]
})
fn words(n: Int) -> List[String] = list.flat_map(list.range(0, n), (x) => ["a${x}", "b" + "${work(x)}"])
fn empties(n: Int) -> List[Int] = list.flat_map(list.range(0, n), (x) => [])
fn mixed(n: Int) -> List[Int] = list.flat_map(list.range(0, n), (x) => if x > 1 then [x] else [])
fn piped(n: Int) -> List[Int] = list.range(0, n) |> list.filter((x) => x > 0) |> list.flat_map((x) => [work(x), x]) |> list.map((x) => x + 1)
fn all(n: Int) -> String = "${pairs(n)} ${worked(n)} ${blocked(n)} ${words(n)} ${empties(n)} ${mixed(n)} ${piped(n)}"
effect fn slow(n: Int) -> Result[String, String] = {
  let xs = list.flat_map(list.range(0, n), (x) => [work(x), x])
  env.sleep_ms(1)
  ok("${xs} " + all(n))
}
fn endless(n: Int) -> List[Int] = list.flat_map(list.range(0, n), (x) => [deep(500), work(100000), x])
effect fn main() -> Unit = {
  println(fan.bounded(compute.ms(50)) { all(3) } ?? "none")
  println(fan.min(compute.ms(50)) { all(3), all(3) } ?? "none")
  println(fan.timeout(duration.s(20)) { slow(3) } ?? "none")
  println(fan.min(duration.s(20)) { slow(3), slow(3) } ?? "none")
  println("${fan.bounded(compute.us(50)) { list.len(endless(100000)) } ?? -1}")
  println("${fan.timeout(duration.ms(50)) { list.len(endless(10000000)) } ?? -1}")
}
"#;

const EXPECTED: &str = r#"6 [0, 0, 0, 0, 1, 1, 1, 2, 2] [0, 1, 0, 1, 1, 2] ["a0", "b0", "a1", "b0", "a2", "b1"] [] [2] [1, 2, 2, 3]
6 [0, 0, 0, 0, 1, 1, 1, 2, 2] [0, 1, 0, 1, 1, 2] ["a0", "b0", "a1", "b0", "a2", "b1"] [] [2] [1, 2, 2, 3]
[0, 0, 0, 1, 1, 2] 6 [0, 0, 0, 0, 1, 1, 1, 2, 2] [0, 1, 0, 1, 1, 2] ["a0", "b0", "a1", "b0", "a2", "b1"] [] [2] [1, 2, 2, 3]
[0, 0, 0, 1, 1, 2] 6 [0, 0, 0, 0, 1, 1, 1, 2, 2] [0, 1, 0, 1, 1, 2] ["a0", "b0", "a1", "b0", "a2", "b1"] [] [2] [1, 2, 2, 3]
-1
-1
"#;

#[test]
fn a_flat_map_that_answers_a_list_literal_builds_and_is_cut_inside_every_fan_region() {
    let dir = tempfile::tempdir().expect("scratch");
    std::fs::write(dir.path().join("main.almd"), PROGRAM).expect("source");
    for (args, meter) in [(&["run", "main.almd"][..], "0"), (&["run", "main.almd"], "1"), (&["run", "--target", "wasm", "main.almd"], "0")] {
        let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(args).env("ALMIDE_FORCE_METER_CODEGEN", meter).current_dir(dir.path()).output().expect("almide");
        assert_eq!(String::from_utf8_lossy(&out.stdout), EXPECTED, "{args:?} {meter}\n{}", String::from_utf8_lossy(&out.stderr));
    }
}
