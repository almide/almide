use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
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
fn after_a_mut_call() {
    refused(
        r#"fn later(mut f: () -> Int) -> Unit = {
  f = () => 70
}

effect fn main() -> Unit = {
  var x = () => 1
  let see = () => x()
  later(x)
  println("${x()} ${see()}")
}
"#,
    );
}

#[test]
fn through_a_nested_mut_call() {
    refused(
        r#"fn later(mut f: () -> Int) -> Unit = {
  f = () => 70
}

fn outer(mut f: () -> Int) -> Unit = later(f)

effect fn main() -> Unit = {
  var x = () => 1
  let see = () => x()
  outer(x)
  println("${x()} ${see()}")
}
"#,
    );
}

#[test]
fn called_before_and_after() {
    refused(
        r#"fn later(mut f: () -> Int) -> Unit = {
  f = () => 70
}

effect fn main() -> Unit = {
  var x = () => 1
  let see = () => x()
  println("${see()}")
  later(x)
  println("${see()}")
  later(x)
  println("${see()}")
}
"#,
    );
}

#[test]
fn that_kept_its_own_value() {
    refused(
        r#"fn later(mut f: () -> Int) -> Unit = {
  f = () => 70
}

effect fn main() -> Unit = {
  let word = "abc"
  var x = () => string.len(word)
  let see = () => x()
  println("${see()}")
  later(x)
  println("${see()}")
}
"#,
    );
}
