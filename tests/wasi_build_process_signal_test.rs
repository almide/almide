use std::path::{Path, PathBuf};
use std::process::Command;

fn almide_bin() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn available() -> bool {
    let wasip1 = Command::new("rustup")
        .args(["target", "list", "--installed"])
        .output()
        .is_ok_and(|o| String::from_utf8_lossy(&o.stdout).lines().any(|l| l.trim() == "wasm32-wasip1"));
    let wasmtime = Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success());
    if !(wasip1 && wasmtime) && std::env::var_os("ALMIDE_EXPECT_TOOLS").is_some() {
        panic!("ALMIDE_EXPECT_TOOLS is set but the wasm32-wasip1 target ({wasip1}) or wasmtime ({wasmtime}) is missing");
    }
    wasip1 && wasmtime
}

const PROGRAM: &str = r#"import process

effect fn main() -> Unit = {
  match process.kill(2147483647, 0) {
    ok(_) => println("kill ok"),
    err(e) => println("kill err: ${e}"),
  }
  println("done")
}
"#;

fn dir(tag: &str) -> PathBuf {
    let d = std::env::temp_dir().join(format!("almide-4907-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&d);
    std::fs::create_dir_all(&d).unwrap();
    std::fs::write(d.join("p.almd"), PROGRAM).unwrap();
    d
}

fn build(d: &Path, extra: &[&str], out: &str) {
    let o = Command::new(almide_bin())
        .args(["build", "p.almd"])
        .args(extra)
        .args(["-o", out])
        .current_dir(d)
        .output()
        .expect("spawn almide");
    assert!(
        o.status.success(),
        "almide build {extra:?} failed:\n{}",
        String::from_utf8_lossy(&o.stderr)
    );
}

#[test]
fn a_wasi_build_of_a_process_program_compiles_and_kill_fails_cleanly() {
    if !available() {
        return;
    }
    let d = dir("wasi");
    build(&d, &["--target", "wasi"], "p.wasm");
    let o = Command::new("wasmtime").arg(d.join("p.wasm")).current_dir(&d).output().expect("spawn wasmtime");
    let _ = std::fs::remove_dir_all(&d);
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(o.status.success(), "wasi run failed:\n{}", String::from_utf8_lossy(&o.stderr));
    assert!(stdout.starts_with("kill err: process.kill(2147483647, 0): "), "{stdout}");
    assert!(stdout.contains("(errno 52)"), "ENOSYS as WASI numbers it: {stdout}");
    assert!(stdout.ends_with("done\n"), "{stdout}");
}

#[cfg(unix)]
#[test]
fn the_same_program_built_natively_reaches_kill() {
    let d = dir("native");
    build(&d, &[], "p");
    let o = Command::new(d.join("p")).current_dir(&d).output().expect("spawn native");
    let _ = std::fs::remove_dir_all(&d);
    assert!(o.status.success(), "native run failed:\n{}", String::from_utf8_lossy(&o.stderr));
    let stdout = String::from_utf8_lossy(&o.stdout);
    assert!(stdout.starts_with("kill err: process.kill(2147483647, 0): "), "{stdout}");
    assert!(!stdout.contains("errno 52"), "{stdout}");
    assert!(stdout.ends_with("done\n"), "{stdout}");
}
