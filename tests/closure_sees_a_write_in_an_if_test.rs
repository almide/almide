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
fn string() {
    prints_everywhere(
        r#"effect fn t(on: Bool) -> String = {
  var x: String = "a"
  let see = () => x == "z"
  if on then {
    x = "z"
  } else ()
  "${x == "z"} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn list() {
    prints_everywhere(
        r#"effect fn t(on: Bool) -> String = {
  var x: List[Int] = [1]
  let see = () => x == [9]
  if on then {
    x = [9]
  } else ()
  "${x == [9]} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn record() {
    prints_everywhere(
        r#"type Rec = { a: Int }

effect fn t(on: Bool) -> String = {
  var x: Rec = Rec { a: 1 }
  let see = () => x == Rec { a: 9 }
  if on then {
    x = Rec { a: 9 }
  } else ()
  "${x == Rec { a: 9 }} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn variant() {
    prints_everywhere(
        r#"type Vrt = | N | P(Int)

effect fn t(on: Bool) -> String = {
  var x: Vrt = N
  let see = () => x == P(9)
  if on then {
    x = P(9)
  } else ()
  "${x == P(9)} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn option() {
    prints_everywhere(
        r#"effect fn t(on: Bool) -> String = {
  var x: Int? = some(1)
  let see = () => x == none
  if on then {
    x = none
  } else ()
  "${x == none} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn map() {
    prints_everywhere(
        r#"effect fn t(on: Bool) -> String = {
  var x: Map[String, Int] = ["a": 1]
  let see = () => x == ["z": 9]
  if on then {
    x = ["z": 9]
  } else ()
  "${x == ["z": 9]} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn tuple() {
    prints_everywhere(
        r#"effect fn t(on: Bool) -> String = {
  var x: (Int, String) = (1, "a")
  let see = () => x == (9, "z")
  if on then {
    x = (9, "z")
  } else ()
  "${x == (9, "z")} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn scalar() {
    prints_everywhere(
        r#"effect fn t(on: Bool) -> String = {
  var x: Int = 1
  let see = () => x == 9
  if on then {
    x = 9
  } else ()
  "${x == 9} ${see()}"
}

effect fn main() -> Unit = {
  println(t(true)!)
  println(t(false)!)
}
"#,
        "true true\nfalse false\n",
    );
}

#[test]
fn function() {
    refused(
        r#"fn t(on: Bool) -> Int = {
  var x = () => 1
  let see = () => x()
  if on then {
    x = () => 70
  } else ()
  see()
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
    );
}

#[test]
fn else_arm() {
    prints_everywhere(
        r#"fn t(on: Bool) -> Int = {
  var x = "a"
  let see = () => string.len(x)
  if on then () else {
    x = "abc"
  }
  see()
}

effect fn main() -> Unit = println("${t(true)} ${t(false)}")
"#,
        "1 3\n",
    );
}
