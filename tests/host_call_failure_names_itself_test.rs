use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn run(dir: &std::path::Path, source: &str) -> String {
    let file = dir.join("spawn.almd");
    std::fs::write(&file, source).expect("write fixture");
    let out = Command::new(almide())
        .args(["run", file.to_str().unwrap()])
        .output()
        .expect("run almide");
    format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    )
}

#[test]
fn a_failed_spawn_names_the_command() {
    let dir = tempfile::tempdir().expect("tempdir");
    let out = run(
        dir.path(),
        "import process\n\
         effect fn main() -> Unit = {\n\
        \x20 let _ = process.exec(\"ghh-not-a-binary\", [])!\n\
         }\n",
    );
    assert!(
        out.contains("process.exec(\"ghh-not-a-binary\")"),
        "the failure must name the command it could not start:\n{out}"
    );
    assert!(
        out.contains("No such file or directory (os error 2)"),
        "the errno text must survive verbatim:\n{out}"
    );
}

#[test]
fn a_failed_spawn_is_distinguishable_from_a_missing_file() {
    let dir = tempfile::tempdir().expect("tempdir");
    let spawn = run(
        dir.path(),
        "import process\n\
         effect fn main() -> Unit = {\n\
        \x20 let _ = process.exec(\"ghh-not-a-binary\", [])!\n\
         }\n",
    );
    let read = run(
        dir.path(),
        "import fs\n\
         effect fn main() -> Unit = {\n\
        \x20 let _ = fs.read_text(\"/nope/missing.txt\")!\n\
         }\n",
    );
    assert_ne!(
        spawn.trim(),
        read.trim(),
        "two unrelated failures still render identically"
    );
}
