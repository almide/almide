#[cfg(target_os = "linux")]
#[test]
fn current_exe_repairs_a_path_that_is_not_utf8() {
    use std::os::unix::ffi::OsStrExt;
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("exe.almd");
    std::fs::write(&src, "import process\n\neffect fn main() -> Unit = {\n  println(process.current_exe()!)\n}\n").unwrap();
    let built = dir.path().join("exe");
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_almide"))
        .arg("build")
        .arg(&src)
        .arg("-o")
        .arg(&built)
        .output()
        .expect("run almide");
    assert!(out.status.success(), "build failed: {}", String::from_utf8_lossy(&out.stderr));
    let odd = dir.path().join(std::ffi::OsStr::from_bytes(&[b'd', 0xff, b'x']));
    std::fs::create_dir(&odd).unwrap();
    let moved = odd.join("exe");
    std::fs::copy(&built, &moved).unwrap();
    let ran = std::process::Command::new(&moved).output().expect("run the copy");
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stderr));
    let text = String::from_utf8(ran.stdout).expect("current_exe printed valid UTF-8");
    assert!(text.trim_end().ends_with("/d\u{fffd}x/exe"), "{text}");
}
