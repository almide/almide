//! @contract: C-059

use std::process::Command;

fn almide_bin() -> String {
    env!("CARGO_BIN_EXE_almide").to_string()
}

fn wide_program(n: usize) -> String {
    let mut s = String::from("effect fn main() -> Unit = {\n  var total: Int = 0\n");
    for k in 0..n {
        let rep = (k % 7) + 1;
        s.push_str(&format!("  let s{k} = string.repeat(\"ab\", {rep})\n"));
        s.push_str(&format!("  total = total + string.len(s{k})\n"));
    }
    s.push_str("  println(int.to_string(total))\n}\n");
    s
}

#[test]
fn wide_function_body_compiles_in_small_stack() {
    const STACK_BYTES: usize = 2 * 1024 * 1024;
    let dir = std::env::temp_dir().join("almide_compiler_stack_test");
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("wide.almd");
    let out = dir.join("wide.wasm");
    std::fs::write(&src, wide_program(1000)).unwrap();

    let result = Command::new(almide_bin())
        .args(["build", src.to_str().unwrap(), "--target", "wasm", "-o", out.to_str().unwrap()])
        .env("ALMIDE_COMPILER_STACK", STACK_BYTES.to_string())
        .output()
        .expect("failed to spawn almide build");

    assert!(
        result.status.success(),
        "compiling a 1000-statement body on a {} MiB driver stack failed — the \
         Perceus chain walk likely regressed to per-statement recursion.\nstderr:\n{}",
        STACK_BYTES / (1024 * 1024),
        String::from_utf8_lossy(&result.stderr),
    );
    assert!(out.exists(), "wasm output was not produced");
}
