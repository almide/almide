use std::process::Command;

fn check(src: &str) -> String {
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("a.almd");
    std::fs::write(&file, src).unwrap();
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .current_dir(dir.path())
        .args(["check", file.to_str().unwrap()])
        .output()
        .expect("almide check runs");
    assert!(!out.status.success());
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

#[test]
fn a_renamed_reader_compared_with_an_option_reports_only_its_rename() {
    for (call, form) in [("get_u8(raw, 0)", "U8"), ("get_u32_le(raw, 0)", "U32Le")] {
        let text = check(&format!(
            "effect fn main() -> Unit = {{\n  let raw = bytes.from_list([31, 139, 0, 0])\n  println(int.to_string(if bytes.{call} == some(31) then 1 else 0))\n}}\n"
        ));
        assert_eq!(text.matches("error[").count(), 1, "{text}");
        assert!(text.contains("error[E138]") && text.contains(&format!("with the form `{form}`")), "{text}");
    }
}
