use std::path::Path;
use std::process::{Command, Output};

const PACKAGE: &str = "[package]\nname = \"x\"\nversion = \"0.1.0\"\n";

fn project(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("almide.toml"), manifest).unwrap();
    std::fs::write(dir.path().join("app.almd"), "fn main() -> Unit = ()\n").unwrap();
    dir
}

fn check(dir: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["check", "app.almd"])
        .current_dir(dir)
        .output()
        .expect("run almide check")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).into_owned()
}

#[cfg(unix)]
#[test]
fn a_lock_or_manifest_linked_to_dev_zero_is_refused_not_read() {
    let dir = project(PACKAGE);
    std::os::unix::fs::symlink("/dev/zero", dir.path().join("almide.lock")).unwrap();
    let o = check(dir.path());
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(stderr(&o).contains("almide.lock is not a regular file"), "{}", stderr(&o));

    let dir = project(PACKAGE);
    std::fs::remove_file(dir.path().join("almide.toml")).unwrap();
    std::os::unix::fs::symlink("/dev/zero", dir.path().join("almide.toml")).unwrap();
    let o = check(dir.path());
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(stderr(&o).contains("almide.toml is not a regular file"), "{}", stderr(&o));
}

#[test]
fn a_lock_over_the_cap_is_refused_and_a_symlinked_manifest_is_read() {
    let dir = project(PACKAGE);
    let line = "# padding padding padding padding padding padding padding padding\n";
    let lock = line.repeat((1 << 20) / line.len() + 1);
    std::fs::write(dir.path().join("almide.lock"), lock).unwrap();
    let o = check(dir.path());
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(stderr(&o).contains("larger than 1048576 bytes"), "{}", stderr(&o));

    #[cfg(unix)]
    {
        let dir = project(PACKAGE);
        let real = dir.path().join("real.toml");
        std::fs::rename(dir.path().join("almide.toml"), &real).unwrap();
        std::os::unix::fs::symlink(&real, dir.path().join("almide.toml")).unwrap();
        let o = check(dir.path());
        assert!(o.status.success(), "a symlink to a regular manifest must still be read: {}", stderr(&o));
    }
}

#[test]
fn unknown_table_refusals_scale_linearly() {
    let run = |n: usize| {
        let tables: String = (0..n).map(|i| format!("[t{i}]\nk=1\n")).collect();
        let dir = project(&format!("{PACKAGE}{tables}"));
        let start = std::time::Instant::now();
        let o = check(dir.path());
        assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
        let last = format!("unknown table `t{}` in almide.toml is refused", n - 1);
        assert!(stderr(&o).contains(&last), "the last unknown table is not named: {}", stderr(&o).lines().last().unwrap_or(""));
        start.elapsed().as_secs_f64()
    };
    let _ = run(1_000);
    let small = run(20_000);
    let large = run(80_000);
    assert!(large < small * 6.0 + 0.3, "4x the tables took {large:.2}s against {small:.2}s");
}

#[test]
fn a_manifest_key_with_a_terminal_escape_is_refused_and_quoted_escaped() {
    let dir = project(&format!("{PACKAGE}\"\\u001b]0;pwn\\u0007\\u001b[2Kfake\" = 1\n"));
    let o = check(dir.path());
    let e = stderr(&o);
    assert_eq!(o.status.code(), Some(1), "{}", e);
    assert!(!o.stderr.contains(&0x1b) && !o.stdout.contains(&0x1b), "a raw ESC reached the terminal: {e:?}");
    assert!(e.contains("\\u{1b}]0;pwn\\u{7}"), "{}", e);
}

#[test]
fn a_package_or_dependency_string_with_a_control_character_is_refused() {
    for manifest in [
        "[package]\nname = \"x\\u001b[2K\"\nversion = \"0.1.0\"\n".to_string(),
        format!("{PACKAGE}[dependencies]\ndep = {{ path = \"../d\\u0007\" }}\n"),
    ] {
        let dir = project(&manifest);
        let o = check(dir.path());
        assert_eq!(o.status.code(), Some(1), "{manifest}: {}", stderr(&o));
        assert!(stderr(&o).contains("holds a control or bidi character"), "{}", stderr(&o));
        assert!(!o.stderr.contains(&0x1b) && !o.stderr.contains(&0x07), "{:?}", stderr(&o));
    }
    let dir = project(&format!("{PACKAGE}description = \"two\\nlines\"\n"));
    let o = check(dir.path());
    assert!(o.status.success(), "{}", stderr(&o));
}

#[test]
fn a_lock_string_with_a_control_character_is_refused() {
    let dir = project(PACKAGE);
    std::fs::write(
        dir.path().join("almide.lock"),
        "dep = { git = \"https://example.invalid/d\", ref = \"v1\", commit = \"\\u001b[2Kabc\" }\n",
    )
    .unwrap();
    let o = check(dir.path());
    assert_eq!(o.status.code(), Some(1), "{}", stderr(&o));
    assert!(!o.stderr.contains(&0x1b), "{:?}", stderr(&o));
}
