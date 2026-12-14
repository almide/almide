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

fn prints_everywhere(main: &str, expected: &str) {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pk\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n").unwrap();
    std::fs::write(dir.path().join("src/main.almd"), main).unwrap();
    let out = standard(dir.path(), "src/main.almd", &[]);
    assert!(out.status.success(), "standard codegen: {}", text(&out));
    assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "standard codegen");
    for target in ["rust", "wasm"] {
        let out = almide(dir.path(), &["run", "src/main.almd", "--target", target]);
        assert!(out.status.success(), "{target}: {}", text(&out));
        assert_eq!(String::from_utf8_lossy(&out.stdout), expected, "{target}");
    }
}

#[test]
fn option_in_option() {
    prints_everywhere(
        r#"fn g() -> Option[Option[Int]] = some(some(1))
fn m() -> Option[Int] = g()!

effect fn main() -> Unit = println(match m() { some(x) => "some ${x}", none => "none" })
"#,
        "some 1\n",
    );
}

#[test]
fn result_in_result() {
    prints_everywhere(
        r#"fn r(k: Int) -> Result[Result[String, String], String] = if k == 0 then err("outer") else if k == 1 then ok(err("inner")) else ok(ok("v"))
fn n0() -> Result[String, String] = r(0)!
fn n1() -> Result[String, String] = r(1)!
fn n2() -> Result[String, String] = r(2)!
fn show(o: Result[String, String]) -> String = match o { ok(x) => "ok(${x})", err(e) => "err(${e})" }

effect fn main() -> Unit = println("${show(n0())} ${show(n1())} ${show(n2())}")
"#,
        "err(outer) err(inner) ok(v)\n",
    );
}

#[test]
fn in_a_branch() {
    prints_everywhere(
        r#"fn g(k: Int) -> Option[Option[Int]] = if k == 0 then none else if k == 1 then some(none) else some(some(k))
fn m(k: Int) -> Option[Int] = if k > 5 then some(0) else g(k)!
fn show(o: Option[Int]) -> String = match o { some(x) => "some(${x})", none => "none" }

effect fn main() -> Unit = println("${show(m(0))} ${show(m(1))} ${show(m(2))} ${show(m(7))}")
"#,
        "none none some(2) some(0)\n",
    );
}
