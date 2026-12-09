//! `almide fmt stdlib/fs.almd` used to add `import fs` to the fs module's own
//! source: the file calls its own functions as `fs.is_dir(..)`, which the
//! auto-import read as a use of the stdlib module. A compiler built from that
//! source then loaded fs, followed fs's `import fs` to load fs again, and so
//! on until the stack overflowed (`almide query interface fs`).
//!
//! A stdlib source never imports its own module, and a project file named
//! after a stdlib module still gets the import it needs.

use std::path::Path;
use std::process::Command;

fn almide_fmt(dir: &Path, file: &str) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["fmt", file])
        .current_dir(dir)
        .output()
        .expect("run almide fmt")
}

fn imports(text: &str) -> Vec<&str> {
    text.lines().filter(|l| l.starts_with("import ")).collect()
}

#[test]
fn fmt_of_a_stdlib_source_does_not_import_its_own_module() {
    let dir = tempfile::tempdir().unwrap();
    let stdlib = dir.path().join("stdlib");
    std::fs::create_dir_all(&stdlib).unwrap();
    let source = std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("stdlib/fs.almd")).unwrap();
    assert!(source.contains("fs.is_dir("), "the fixture no longer calls its own module by name");
    std::fs::write(stdlib.join("fs.almd"), &source).unwrap();
    let out = almide_fmt(dir.path(), "stdlib/fs.almd");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!stderr.contains("Added `import fs`"), "{stderr}");
    let after = std::fs::read_to_string(stdlib.join("fs.almd")).unwrap();
    assert!(!imports(&after).contains(&"import fs"), "fmt added `import fs` to fs's own source");
}

#[test]
fn a_project_file_named_after_a_stdlib_module_still_gets_its_import() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).unwrap();
    std::fs::write(src.join("fs.almd"), "effect fn here() -> Bool = fs.is_dir(\".\")\n").unwrap();
    let out = almide_fmt(dir.path(), "src/fs.almd");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    let after = std::fs::read_to_string(src.join("fs.almd")).unwrap();
    assert_eq!(imports(&after), vec!["import fs"], "{after}");
}
