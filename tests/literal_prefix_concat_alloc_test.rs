use std::process::Command;

const PROGRAM: &str = r#"
effect fn main() -> Unit = {
  var total = 0
  var last = ""
  for i in 0..<1000 {
    let k = "k" + int.to_string(i)
    total = total + string.len(k)
    last = k
  }
  let wide = "héllo, " + int.to_string(42) + "!"
  println("${int.to_string(total)} ${last} ${wide}")
}
"#;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

fn write_program() -> (tempfile::TempDir, std::path::PathBuf) {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("literal_prefix.almd");
    std::fs::write(&source, PROGRAM).unwrap();
    (directory, source)
}

#[test]
fn a_literal_left_operand_is_emitted_as_a_bare_str() {
    let (_dir, source) = write_program();
    let out = Command::new(almide()).arg(&source).args(["--target", "rust"]).output().unwrap();
    assert!(out.status.success(), "emit failed: {}", String::from_utf8_lossy(&out.stderr));
    let rust = String::from_utf8_lossy(&out.stdout).to_string();
    assert!(
        rust.contains("AlmideConcat::concat(\"k\", "),
        "the literal left operand should stay a `&str`:\n{}",
        rust.lines().filter(|l| l.contains("AlmideConcat::concat(")).collect::<Vec<_>>().join("\n")
    );
    assert!(!rust.contains("AlmideConcat::concat(AlmideString::from(\"k\")"), "the literal was materialized as a String");
}

#[test]
fn the_prepended_strings_read_what_value_semantics_say() {
    let (_dir, source) = write_program();
    let native = Command::new(almide()).arg("run").arg(&source).output().unwrap();
    let stderr = String::from_utf8_lossy(&native.stderr).to_string();
    assert!(native.status.success(), "native run failed:\n{stderr}");
    assert_eq!(String::from_utf8_lossy(&native.stdout), "3890 k999 héllo, 42!\n");
}
