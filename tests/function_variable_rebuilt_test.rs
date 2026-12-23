use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    let emitted = Command::new(bin).args(["emit", source]).env("ALMIDE_CERTIFY_OWNERSHIP", "fail").current_dir(dir).output().unwrap();
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

fn prints_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

fn refused(main: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("main.almd"), main).unwrap();
    for args in [&["check", "main.almd"][..], &["run", "main.almd"], &["run", "main.almd", "--target", "wasm"]] {
        let out = almide(dir.path(), args);
        assert!(!out.status.success(), "{args:?}: {}", text(&out));
        assert!(text(&out).contains("E141"), "{args:?}: {}", text(&out));
    }
}

#[test]
fn over_itself_in_a_for() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var f: (Int) -> Int = (x) => x
  for i in 0..<2 {
    let g = f
    f = (x) => g(x) + 1
  }
  println("${f(0)}")
}
"#,
        "2\n",
    );
}

#[test]
fn in_a_while_that_calls_it() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var f = (x: Int) => x
  var i = 0
  while i < 3 {
    println("${f(i)}")
    let k = i
    f = (x) => x + k * 10
    i = i + 1
  }
  println("${f(0)}")
}
"#,
        "0\n1\n12\n20\n",
    );
}

#[test]
fn in_a_branch_of_a_loop() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var f = () => 1
  for i in 0..<3 {
    if i == 1 then {
      f = () => 50
    } else ()
    println("${f()}")
  }
}
"#,
        "1\n50\n50\n",
    );
}

#[test]
fn in_a_straight_line() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var f = () => 1
  f = () => 50
  println("${f()}")
}
"#,
        "50\n",
    );
}

#[test]
fn in_a_branch() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var f = () => 1
  if f() == 1 then {
    f = () => 50
  } else ()
  println("${f()}")
}
"#,
        "50\n",
    );
}

#[test]
fn between_two_list_callbacks() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var f = (x: Int) => x
  let a = list.map([1, 2], f)
  f = (x) => x * 3
  let b = list.map([1, 2], f)
  println("${a} ${b}")
}
"#,
        "[1, 2] [3, 6]\n",
    );
}

#[test]
fn after_a_copy() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var f = () => 1
  let g = f
  f = () => 50
  println("${g()} ${f()}")
}
"#,
        "1 50\n",
    );
}

#[test]
fn under_a_closure() {
    refused(
        r#"effect fn main() -> Unit = {
  var f = () => 1
  let h = () => f()
  f = () => 50
  println("${h()} ${f()}")
}
"#,
    );
}
