use std::path::Path;
use std::process::Command;

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

#[test]
fn same_skeleton_nonascii_test_names_build_and_pass_native() {
    let dir = std::env::temp_dir().join(format!("almd_1721_pin_{}", std::process::id()));
    std::fs::create_dir_all(dir.join("tests")).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("almide.toml"), "[package]\nname = \"pin1721\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.join("src/mod.almd"), "fn ident(n: Int) -> Int = n\n").unwrap();
    std::fs::write(
        dir.join("tests/x_test.almd"),
        "// wasm:skip\ntest \"a: 値を取る旗に値が無ければ断る\" {\n  assert_eq(1, 1)\n}\n\ntest \"a: 旗の値は位置引数に混ざらない\" {\n  assert_eq(1, 1)\n}\n",
    )
    .unwrap();
    let out = Command::new(almide_bin())
        .args(["test", "tests/x_test.almd"])
        .current_dir(&dir)
        .output()
        .expect("failed to spawn almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    std::fs::remove_dir_all(&dir).ok();
    assert!(!text.contains("E0428"), "the mangled names collided again:\n{text}");
    assert!(
        out.status.success() && text.contains("0 failed"),
        "colliding-skeleton test names must build and pass on the native leg:\n{text}"
    );
}
