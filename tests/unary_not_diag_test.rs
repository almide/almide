use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn check(dir: &std::path::Path, source: &str) -> String {
    let file = dir.join("neg.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .arg("check")
        .arg(&file)
        .output()
        .expect("run almide check");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn prefix_bang_in_expression_steers_to_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "effect fn main() -> Unit = {\n  let b = true\n  let nb = !b\n  println(\"x\")\n}\n",
    );
    assert!(
        out.contains("'!' is not valid"),
        "prefix ! must be rejected, got:\n{out}"
    );
    assert!(
        out.contains("Use 'not' for boolean negation"),
        "the rejection must steer to `not`, got:\n{out}"
    );
}

#[test]
fn prefix_bang_in_interpolation_steers_to_not() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = check(
        dir.path(),
        "effect fn main() -> Unit = {\n  let b = true\n  println(\"${!b}\")\n}\n",
    );
    assert!(
        out.contains("'!' is not valid"),
        "prefix ! inside ${{}} must be rejected, got:\n{out}"
    );
    assert!(
        out.contains("Use 'not' for boolean negation"),
        "the interpolation rejection must steer to `not`, got:\n{out}"
    );
}
