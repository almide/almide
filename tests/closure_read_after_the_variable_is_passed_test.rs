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
fn in_the_last_line_of_main() {
    prints_everywhere(
        r#"fn size(v: String) -> Int = string.len(v)

effect fn main() -> Unit = {
  var x = "a"
  let see = () => string.len(x)
  x = "bbb"
  println("${size(x)} ${see()}")
}
"#,
        "3 3\n",
    );
}

#[test]
fn in_arithmetic() {
    prints_everywhere(
        r#"fn size(v: String) -> Int = string.len(v)

fn run() -> Int = {
  var x = "a"
  let see = () => string.len(x)
  x = "bbb"
  size(x) * 10 + see()
}

effect fn main() -> Unit = println("${run()}")
"#,
        "33\n",
    );
}

#[test]
fn in_an_if_arm() {
    prints_everywhere(
        r#"fn size(v: String) -> Int = string.len(v)

fn run(on: Bool) -> Int = {
  var x = "a"
  let see = () => string.len(x)
  x = "bbb"
  if on then size(x) * 10 + see() else size(x) + see()
}

effect fn main() -> Unit = println("${run(true)} ${run(false)}")
"#,
        "33 6\n",
    );
}

#[test]
fn list() {
    prints_everywhere(
        r#"fn size(v: List[Int]) -> Int = list.len(v)

fn run() -> Int = {
  var x = [1]
  let see = () => list.len(x)
  x = [1, 2, 3]
  size(x) * 10 + see()
}

effect fn main() -> Unit = println("${run()}")
"#,
        "33\n",
    );
}

#[test]
fn set() {
    prints_everywhere(
        r#"fn size(v: Set[Int]) -> Int = set.len(v)

fn run() -> Int = {
  var x = set.from_list([1])
  let see = () => set.len(x)
  x = set.from_list([1, 2])
  size(x) * 10 + see()
}

effect fn main() -> Unit = println("${run()}")
"#,
        "22\n",
    );
}

#[test]
fn record_field() {
    prints_everywhere(
        r#"type Rec = { l: List[Int] }

fn size(v: List[Int]) -> Int = list.len(v)

fn run() -> Int = {
  var r = Rec { l: [1] }
  let see = () => list.len(r.l)
  r = Rec { l: [1, 2, 3] }
  size(r.l) * 10 + see()
}

effect fn main() -> Unit = println("${run()}")
"#,
        "33\n",
    );
}
