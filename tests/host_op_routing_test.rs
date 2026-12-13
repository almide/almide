use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn fs_program(tag: &str) -> String {
    format!(
        r#"import fs
effect fn main() -> Unit = {{
  let dir = fs.temp_dir()
  let p = "${{dir}}/almide_1921_routing_probe_{tag}_{pid}.txt"
  fs.write_text(p, "hello")!
  let t = fs.read_text(p)!
  println("read=${{t}} exists=${{fs.exists(p)}}")
}}
"#,
        pid = std::process::id()
    )
}

fn run_debug(args: &[&str]) -> (bool, String, String) {
    let out = Command::new(almide())
        .args(args)
        .env("ALMIDE_VERIFIED_DEBUG", "1")
        .output()
        .expect("run almide");
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

#[test]
fn fs_program_runs_on_the_structural_leg() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("fs_probe.almd");
    std::fs::write(&src, fs_program("run")).expect("write repro");
    let (ok, stdout, stderr) = run_debug(&["run", src.to_str().unwrap(), "--target", "wasm"]);
    assert!(ok, "run must succeed; stderr:\n{stderr}");
    assert!(
        stderr.contains("structural leg emitted the module"),
        "the fs program must run on the structural leg (#1921); stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("incumbent renderer"),
        "the run path must not reroute an fs program by import name; stderr:\n{stderr}"
    );
    assert_eq!(stdout.trim(), "read=hello exists=true");
}

#[test]
fn fs_program_builds_on_the_structural_leg() {
    let dir = tempfile::tempdir().expect("tempdir");
    let src = dir.path().join("fs_probe.almd");
    let wasm = dir.path().join("fs_probe.wasm");
    std::fs::write(&src, fs_program("build")).expect("write repro");
    let (ok, _, stderr) = run_debug(&[
        "build",
        src.to_str().unwrap(),
        "--target",
        "wasm",
        "-o",
        wasm.to_str().unwrap(),
    ]);
    assert!(ok, "build must succeed; stderr:\n{stderr}");
    assert!(
        stderr.contains("structural leg emitted the module"),
        "the fs program must build on the structural leg (#2742); stderr:\n{stderr}"
    );
    assert!(
        !stderr.contains("has no stock-WASI service") && !stderr.contains("incumbent renderer"),
        "no fs op may reroute the build to the incumbent (#2742); stderr:\n{stderr}"
    );
    let Ok(out) = Command::new("wasmtime")
        .args(["run", "--dir=/", "-S", "inherit-env=y", wasm.to_str().unwrap()])
        .output()
    else {
        return;
    };
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "read=hello exists=true");
}
