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
fn alone() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var y = 0
  if on then {
    y = 1
  } else {
    y = 2
  }
  5
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "5 5\n",
    );
}

#[test]
fn beside_a_variable_that_is_read() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var x = "a"
  var y = 0
  if on then {
    x = "zz"
    y = 1
  } else {
    y = 2
  }
  string.len(x)
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "2 1\n",
    );
}

#[test]
fn in_a_loop() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var x = 0
  var y = 0
  for i in 0..<3 {
    if on then {
      y = i
    } else {
      y = 2
    }
    x = x + i
  }
  x
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "3 3\n",
    );
}

#[test]
fn in_the_arms_of_a_match() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var y = 0.5
  match on {
    true => {
      y = 1.5
    }
    false => {
      y = 2.5
    }
  }
  5
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "5 5\n",
    );
}
