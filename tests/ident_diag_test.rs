use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

#[test]
fn unresolved_identifier_is_e003_naming_the_ident() {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join("ident.almd");
    std::fs::write(
        &file,
        "effect fn main() -> Unit = {\n  println(int.to_string(missing_var))\n}\n",
    )
    .expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(text.contains("E003"), "unresolved ident must be E003, got:\n{text}");
    assert!(
        text.contains("missing_var"),
        "E003 must NAME the unresolved identifier, got:\n{text}"
    );
}
