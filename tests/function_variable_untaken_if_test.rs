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

#[test]
fn then_arm() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var x = () => 1
  if on then {
    x = () => 70
  } else ()
  x()
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "70 1\n",
    );
}

#[test]
fn else_arm() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var x = () => 1
  if on then () else {
    x = () => 70
  }
  x()
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "1 70\n",
    );
}

#[test]
fn both_arms() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var x = () => 1
  if on then {
    x = () => 70
  } else {
    x = () => 80
  }
  x()
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "70 80\n",
    );
}

#[test]
fn with_an_argument() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var f = (n: Int) => n
  if on then {
    f = (n) => n * 70
  } else ()
  f(2)
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "140 2\n",
    );
}
