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

fn tool_available() -> bool {
    Command::new(almide_bin()).arg("--version").output().is_ok()
}

fn assert_wall_marker_line(stderr: &str) {
    let marker_lines: Vec<&str> = stderr
        .lines()
        .map(str::trim)
        .filter(|l| l.starts_with(almide::WASM_WALL_MARKER))
        .collect();
    assert!(
        marker_lines.len() == 1,
        "expected exactly one `{}` marker line, got {}:\n{stderr}",
        almide::WASM_WALL_MARKER,
        marker_lines.len()
    );
    let reason = &marker_lines[0][almide::WASM_WALL_MARKER.len()..];
    assert!(!reason.trim().is_empty(), "empty wall reason in marker line:\n{stderr}");
}

const WALLED_SHAPE: &str = r#"fn later(n: Int) -> Int = todo("later")

effect fn main() -> Unit = {
  let n = 1
  if n > 5 then println("${later(n)}") else ()
  println("${n}")
}
"#;

#[test]
fn a_wasm_wall_is_e082_with_the_marker_line() {
    if !tool_available() {
        eprintln!("skipping: almide binary not available");
        return;
    }
    let dir = std::env::temp_dir().join(format!("almide-wall-marker-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let src = dir.join("wall.almd");
    std::fs::write(&src, WALLED_SHAPE).unwrap();
    let output = Command::new(almide_bin())
        .args(["build", src.to_str().unwrap(), "--target", "wasm", "-o", dir.join("wall.wasm").to_str().unwrap()])
        .output()
        .expect("failed to spawn almide");
    let stderr = String::from_utf8_lossy(&output.stderr);
    let wrote = dir.join("wall.wasm").exists();
    std::fs::remove_dir_all(&dir).ok();
    assert!(!output.status.success(), "a walled build must fail, got success.\nstderr: {stderr}");
    assert!(!wrote, "a walled build must leave no artifact behind");
    assert!(stderr.contains("error[E082]"), "the wall is E082:\n{stderr}");
    assert!(!stderr.contains("incumbent") && !stderr.contains("both wasm legs"), "{stderr}");
    assert_wall_marker_line(&stderr);
}
