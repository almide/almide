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
fn string_element() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var b = { l: ["a", "b"] }
  let old = b.l[1]
  b.l[1] = "q"
  println("${old} ${b.l}")
}
"#,
        "b [\"a\", \"q\"]\n",
    );
}

#[test]
fn record_element() {
    prints_everywhere(
        r#"type P = { name: String, n: Int }
effect fn main() -> Unit = {
  var b = { ps: [{ name: "x", n: 1 }, { name: "y", n: 2 }] }
  let old = b.ps[0]
  b.ps[0] = { name: "z", n: 3 }
  println("${old.name} ${old.n} ${b.ps[0].name}")
}
"#,
        "x 1 z\n",
    );
}

#[test]
fn read_used_after_the_write() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var b = { l: ["a", "b", "c"] }
  let old = b.l[2]
  b.l[2] = "q"
  let n = string.len(old)
  println("${n} ${old}${b.l[2]}")
}
"#,
        "1 cq\n",
    );
}

#[test]
fn nested_list_element() {
    prints_everywhere(
        r#"effect fn main() -> Unit = {
  var b = { tag: "t", l: [["a"], ["b", "c"]] }
  let old = b.l[1]
  b.l[1] = ["q"]
  b.l[0] = ["r"]
  println("${old} ${b.l} ${b.tag}")
}
"#,
        "[\"b\", \"c\"] [[\"r\"], [\"q\"]] t\n",
    );
}
