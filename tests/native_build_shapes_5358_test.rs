use std::path::Path;
use std::process::{Command, Output};

fn almide(dir: &Path, args: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    Command::new(bin).args(args).current_dir(dir).output().unwrap()
}

fn text(out: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr))
}

fn standard(dir: &Path, source: &str, flags: &[&str]) -> Output {
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| format!("{}/target/release/almide", env!("CARGO_MANIFEST_DIR")));
    let emitted = Command::new(bin).args(["emit", source]).env("ALMIDE_CERTIFY_OWNERSHIP", "fail").current_dir(dir).output().unwrap();
    assert!(emitted.status.success(), "{}", text(&emitted));
    let out = tempfile::tempdir().unwrap();
    let (rs, exe) = (out.path().join("main.rs"), out.path().join("main"));
    std::fs::write(&rs, &emitted.stdout).unwrap();
    let built = Command::new("rustc").arg("--edition=2021").args(flags).arg(&rs).arg("-o").arg(&exe).output().unwrap();
    assert!(built.status.success(), "{}", text(&built));
    Command::new(&exe).output().unwrap()
}

fn prints_on(main: &str, expected: &str, runs: &[&[&str]]) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for flags in runs {
        let args: Vec<&str> = ["run", "src/main.almd"].into_iter().chain(flags.iter().copied()).collect();
        let out = almide(dir.path(), &args);
        assert!(out.status.success(), "{flags:?}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{flags:?}");
    }
}

fn prints_everywhere(main: &str, expected: &str) {
    prints_on(main, expected, &[&["--target", "rust"], &["--target", "wasm"]]);
}

fn prints_natively(main: &str, expected: &str) {
    prints_on(main, expected, &[&["--target", "rust"]]);
}

#[test]
fn record_pattern_with_list_and_option_fields() {
    prints_everywhere(
        r#"type P = { b: List[Int], c: Option[Int] }
fn f(p: P) -> Int = match p { P { b: [], c: some(n) } => n, _ => 0 }
effect fn main() -> Unit = println("${f(P { b: [], c: some(4) })} ${f(P { b: [1], c: some(4) })} ${f(P { b: [], c: none })}")
"#,
        "4 0 0\n",
    );
}

#[test]
fn record_pattern_with_a_list_field_alone() {
    prints_everywhere(
        r#"type P = { b: List[Int], c: Int }
fn f(p: P) -> Int = match p { P { b: [x, ..], c } => x + c, P { b: [], c: _ } => -1 }
effect fn main() -> Unit = println("${f(P { b: [2, 3], c: 5 })} ${f(P { b: [], c: 5 })}")
"#,
        "7 -1\n",
    );
}
