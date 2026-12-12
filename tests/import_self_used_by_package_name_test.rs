//! `import self` brings the package into scope under the package's own name, so
//! `pkgx.hello()` is its use. E060 looked for a use of `self`, and its fix
//! deleted an import the program needs (#5256).
use std::process::Command;

fn check(main: &str) -> String {
    let dir = tempfile::tempdir().expect("scratch");
    let src = dir.path().join("src");
    std::fs::create_dir_all(&src).expect("mkdir");
    std::fs::write(dir.path().join("almide.toml"), "[package]\nname = \"pkgx\"\nversion = \"0.1.0\"\n").expect("toml");
    std::fs::write(src.join("mod.almd"), "type Box = { n: Int }\n\nfn hello() -> String = \"hi\"\n").expect("mod");
    std::fs::write(src.join("main.almd"), main).expect("main");
    let out = Command::new(env!("CARGO_BIN_EXE_almide")).args(["check", "src/main.almd"]).current_dir(dir.path()).output().expect("almide check");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    assert!(out.status.success(), "{text}");
    text
}

#[test]
fn a_call_through_the_package_name_uses_import_self() {
    let text = check("import self\n\neffect fn main() -> Unit = println(pkgx.hello())\n");
    assert!(!text.contains("E060"), "{text}");
}

#[test]
fn a_type_through_the_package_name_uses_import_self() {
    let text = check("import self\n\nfn size(b: pkgx.Box) -> Int = b.n\n\neffect fn main() -> Unit = println(\"x\")\n");
    assert!(!text.contains("E060"), "{text}");
}

#[test]
fn an_unused_import_self_is_still_reported() {
    let text = check("import self\n\neffect fn main() -> Unit = println(\"x\")\n");
    assert!(text.contains("unused import 'self'"), "{text}");
}
