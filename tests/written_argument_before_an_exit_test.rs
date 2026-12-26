use std::path::Path;
use std::process::Command;
use std::time::{Duration, Instant};

#[path = "support/verifier.rs"]
mod support_verifier;
use support_verifier::path_with_verifier;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn answer(dir: &Path, file: &str, args: &[&str]) -> String {
    let out = Command::new(almide()).args(args).arg(file).current_dir(dir).output().expect("run almide");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn judged(dir: &Path, file: &str) -> String {
    let out = Command::new(almide()).args(["verify", "--mir", file]).env("PATH", path_with_verifier(None)).current_dir(dir).output().expect("run almide");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn on_wasm(dir: &Path, file: &str) -> String {
    let out = Command::new(almide()).args(["run", file, "--target", "wasm"]).current_dir(dir).output().expect("run almide");
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

const ERR_ARM: &str = r#"type St = { log: List[Int], text: String }

fn h(k: Int) -> Int! = if k > 90 then err("big ${k}") else ok(k * 10)

fn put(mut k: Int, mut xs: List[Int], v: Int) -> Unit = {
  k = k + 1
  list.push(xs, v)
}

fn note(mut st: St, v: Int) -> Unit = list.push(st.log, v)

fn go(from: Int) -> String! = {
  var xs: List[Int] = []
  var gs: List[List[Int]] = [[], []]
  var st = St { log: [], text: "" }
  var k = 0
  var i = from
  while i < from + 3 {
    list.push(xs, match h(i) {
      ok(v) => v,
      err(e) => err(e),
    })
    list.push(gs[1], match h(i + 1) {
      ok(v) => v,
      err(e) => err(e),
    })
    put(k, xs, match h(i + 2) {
      ok(v) => v,
      err(e) => err(e),
    })
    if i != from + 1 then note(st, match h(i) {
      ok(v) => v,
      err(e) => err(e),
    })
    string.push(st.text, "${match h(i) {
      ok(v) => v,
      err(e) => err(e),
    }};")
    i = i + 1
  }
  ok("${xs} ${gs} ${st.log} ${st.text} ${k}")
}

fn main() -> Unit = {
  for from in [0, 90] {
    match go(from) {
      ok(s) => println(s),
      err(e) => println("err ${e}"),
    }
  }
}
"#;

#[test]
fn an_err_arm_after_a_written_argument_keeps_the_write_on_both_targets() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), ERR_ARM).unwrap();
    let want = "[0, 20, 10, 30, 20, 40] [[], [10, 20, 30]] [0, 20] 0;10;20; 3\nerr big 91\n";
    assert_eq!(answer(dir.path(), "main.almd", &["run"]), want);
    assert_eq!(on_wasm(dir.path(), "main.almd"), want);
}

const CERTIFIED: &str = r#"type V =
  | Num(Float)
  | Str(String)

type St = { held: Float, left: Int, log: List[String], tables: List[Map[String, V]] }

fn hold(mut st: St, k: Int) -> Unit = {
  st.held = float.from(k)
}

fn add_table(mut st: St) -> Int = {
  let id = list.len(st.tables)
  list.push(st.tables, [:])
  id
}

effect fn refill(mut st: St) -> Bool = {
  if st.left == 0 then false
  else {
    st.left = st.left - 1
    list.push(st.log, "${st.left}")
    true
  }
}

effect fn read_all(mut st: St) -> Unit = {
  while refill(st)! {
    ()
  }
}

fn known(k: Int) -> Int! = if k > 90 then err("big") else ok(k)

fn kept(n: Int) -> List[Int]! = {
  var xs: List[Int] = []
  for i in 0..<n {
    if i != 1 then list.push(xs, known(i)!)
  }
  ok(xs)
}

effect fn main() -> Unit = {
  var st = St { held: 0.0, left: 3, log: [], tables: [] }
  hold(st, 7)
  let a = add_table(st)
  let b = add_table(st)
  st.tables[b]["k"] = Str("v")
  read_all(st)!
  println("${st.held} ${a} ${b} ${map.len(st.tables[a])} ${map.len(st.tables[b])} ${st.log} ${kept(4)!}")
}
"#;

#[test]
fn state_kept_in_one_record_is_certified_and_right() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), CERTIFIED).unwrap();
    let want = "7 0 1 0 1 [\"2\", \"1\", \"0\"] [0, 2, 3]\n";
    assert_eq!(answer(dir.path(), "main.almd", &["run"]), want);
    assert_eq!(on_wasm(dir.path(), "main.almd"), want);
    let verdict = judged(dir.path(), "main.almd");
    assert!(verdict.contains("-> CERTIFIED"), "{verdict}");
}

#[test]
fn a_bool_call_ending_a_branch_of_a_passed_on_effect_fn_is_certified() {
    let dir = tempfile::tempdir().unwrap();
    let at = |p: &str| dir.path().join(p);
    std::fs::create_dir(at("src")).unwrap();
    std::fs::write(at("almide.toml"), "[package]\nname = \"arms\"\nversion = \"0.0.1\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(
        at("src/st.almd"),
        "type St = { got: String, n: Int }\n\nfn para(mut s: St) -> Bool = {\n  s.got = \"p\"\n  true\n}\n\nfn upto(mut s: St, k: Int) -> Bool = {\n  s.got = \"u${k}\"\n  false\n}\n\nfn next(mut s: St) -> Int! = {\n  s.n = s.n + 1\n  ok(s.n)\n}\n\neffect fn longer(mut s: St, id: Int) -> Bool = {\n  let k = next(s)!\n  if id > 4 then para(s) else upto(s, k)\n}\n\neffect fn rec(mut s: St, id: Int) -> Bool = longer(s, id)!\n",
    )
    .unwrap();
    std::fs::write(
        at("src/main.almd"),
        "import self.st\n\neffect fn main() -> Unit = {\n  var s = st.St { got: \"\", n: 0 }\n  println(\"${st.rec(s, 4)!} ${s.got}\")\n  println(\"${st.rec(s, 5)!} ${s.got}\")\n}\n",
    )
    .unwrap();
    assert_eq!(answer(dir.path(), "src/main.almd", &["run"]), "false u1\ntrue p\n");
    let verdict = judged(dir.path(), "src/main.almd");
    assert!(verdict.contains("-> CERTIFIED"), "{verdict}");
}

const GROWS: &str = r#"type St = { out: String, log: List[String], n: Int }

fn say(mut st: St, s: String) -> Unit = {
  string.push(st.out, s)
  list.push(st.log, s)
  st.n = st.n + string.byte_len(st.out)
}

fn main() -> Unit = {
  var st = St { out: "", log: [], n: 0 }
  for i in 0..<100000 {
    say(st, "0123456789")
  }
  println("${string.byte_len(st.out)} ${list.len(st.log)} ${st.n}")
}
"#;

#[test]
fn a_field_that_grows_by_a_piece_does_not_copy_what_it_holds() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), GROWS).unwrap();
    let bin = dir.path().join("grows");
    let built = Command::new(almide()).args(["build", "--release", "main.almd", "-o"]).arg(&bin).current_dir(dir.path()).output().unwrap();
    assert!(built.status.success(), "{}", String::from_utf8_lossy(&built.stderr));
    let start = Instant::now();
    let out = Command::new(&bin).output().unwrap();
    let took = start.elapsed();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "1000000 100000 50000500000\n");
    assert!(took < Duration::from_secs(3), "100,000 pieces took {took:?}: the field is copied for each");
}
