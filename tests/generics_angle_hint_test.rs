use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn check_hint(name: &str, src: &str) -> String {
    let dir = tempfile::tempdir().expect("tempdir");
    let file = dir.path().join(name);
    std::fs::write(&file, src).expect("write fixture");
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
fn declaration_head_angle_generics_steer_to_brackets() {
    let text = check_hint("gd.almd", "fn id<T>(x: T) -> T = x\n");
    assert!(
        text.contains("Use [] for generics"),
        "`fn id<T>` must steer to `[]`, got:\n{text}"
    );
}

#[test]
fn type_annotation_angle_generics_steer_to_brackets() {
    let text = check_hint(
        "ga.almd",
        "fn main() -> Unit = {\n  let xs: List<Int> = []\n  println(int.to_string(list.len(xs)))\n}\n",
    );
    assert!(
        text.contains("Use [] for generics"),
        "`List<Int>` in an annotation must steer to `[]`, got:\n{text}"
    );
}
