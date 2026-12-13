use std::fs;
use std::path::Path;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn interface_json(dir: &Path, source: &str) -> String {
    let path = dir.join("m.almd");
    fs::write(&path, source).expect("write module source");
    let out = Command::new(almide())
        .args(["query", "interface", path.to_str().unwrap(), "--json"])
        .output()
        .expect("run almide query interface --json");
    assert!(
        out.status.success(),
        "query interface --json failed:\n{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).expect("interface JSON is utf8")
}

const VERSION_A: &str = r#"fn double(x: Int) -> Int = x * 2

fn describe(n: Int) -> String = "value: ${double(n)}"

effect fn shout(s: String) -> Int = {
  println(s)
  1
}
"#;

const VERSION_B: &str = r#"fn double(x: Int) -> Int = x + x + 0

fn describe(n: Int) -> String = match n {
  0 => "value: 0",
  _ => "value: ${n + n}",
}

effect fn shout(s: String) -> Int = {
  let t = s + "!"
  println(t)
  2 - 1
}
"#;

const VERSION_C: &str = r#"fn double(x: Int) -> String = "${x * 2}"

fn describe(n: Int) -> String = "value: ${double(n)}"

effect fn shout(s: String) -> Int = {
  println(s)
  1
}
"#;

#[test]
fn body_edit_leaves_interface_byte_identical() {
    let da = tempfile::tempdir().expect("tempdir");
    let db = tempfile::tempdir().expect("tempdir");
    let a = interface_json(da.path(), VERSION_A);
    let b = interface_json(db.path(), VERSION_B);
    assert_eq!(
        a, b,
        "signature-preserving body edit changed the module interface — \
         a body detail leaked into what other modules typecheck against \
         (L1-class bug: file it, do not adjust this test)"
    );
}

#[test]
fn signature_edit_changes_interface() {
    let da = tempfile::tempdir().expect("tempdir");
    let dc = tempfile::tempdir().expect("tempdir");
    let a = interface_json(da.path(), VERSION_A);
    let c = interface_json(dc.path(), VERSION_C);
    assert_ne!(
        a, c,
        "return-type change did not move the interface — the equality \
         assertion above would be vacuous"
    );
}
