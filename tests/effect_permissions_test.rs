//! Before: `random` was never `Rand`, `io` was nothing, `path` / `url` were
//! `IO` / `Net`, and a plain-fn `@extern` counted as pure — so a project that
//! denied `Rand` used randomness freely, and a foreign call reached the host
//! with no category at all.
use std::path::Path;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn list(names: &[&str]) -> String {
    names.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(", ")
}

fn project(dir: &Path, allow: &[&str], native: Option<&[&str]>, main: &str) {
    let native = native.map(|n| format!("native = [{}]\n", list(n))).unwrap_or_default();
    let toml = format!("[package]\nname = \"perm\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{}]\n{native}", list(allow));
    std::fs::write(dir.join("almide.toml"), toml).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.almd"), main).unwrap();
}

/// `almide check` from the project root: `(passed, stderr+stdout)`.
fn check(allow: &[&str], main: &str, extra: &[&str]) -> (bool, String) {
    check_native(allow, None, main, extra)
}

fn check_native(allow: &[&str], native: Option<&[&str]>, main: &str, extra: &[&str]) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    project(dir.path(), allow, native, main);
    let out = Command::new(almide())
        .current_dir(dir.path())
        .arg("check")
        .arg("src/main.almd")
        .args(extra)
        .output()
        .expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

const RANDOM: &str = "import random\n\neffect fn main() -> Unit = {\n  let n = random.int(1, 6)!\n  println(\"${n}\")\n}\n";
const STDIN: &str = "import io\n\neffect fn main() -> Unit = println((io.read_line() ?? \"\"))\n";
const PATH_URL: &str = "import path\nimport url\n\nfn main() -> Unit = {\n  println(path.join(\"a\", \"b\"))\n  println(url.encode_component(\"a b\"))\n}\n";
const EXTERN: &str = "@extern(rust, \"host\", \"push\")\nfn push(x: Int) -> Unit\n\nfn main() -> Unit = push(1)\n";
const CALENDAR: &str = "fn main() -> Unit = println(datetime.to_iso(0))\n";

#[test]
fn random_is_rand() {
    let (ok, text) = check(&["IO"], RANDOM, &[]);
    assert!(!ok && text.contains("Rand is not in [permissions].allow"), "{text}");
    let (ok, text) = check(&["Rand", "IO.stdout"], RANDOM, &[]);
    assert!(ok, "{text}");
}

#[test]
fn the_io_module_is_io() {
    let (ok, text) = check(&["Net"], STDIN, &[]);
    assert!(!ok && text.contains("IO.stdin is not in [permissions].allow"), "{text}");
    let (ok, text) = check(&["IO.stdout"], STDIN, &[]);
    assert!(!ok && text.contains("IO.stdin is not in [permissions].allow"), "{text}");
    let (ok, text) = check(&["IO.stdin", "IO.stdout"], STDIN, &[]);
    assert!(ok, "{text}");
}

#[test]
fn path_and_url_are_pure() {
    let (ok, text) = check(&["IO.stdout"], PATH_URL, &[]);
    assert!(ok, "{text}");
}

#[test]
fn datetime_calendar_math_is_not_the_clock() {
    let (ok, text) = check(&["IO.stdout"], CALENDAR, &[]);
    assert!(ok, "{text}");
}

const EVERY: [&str; 10] = ["FS", "Net", "IO", "Env", "Proc", "Time", "Rand", "Fan", "Abort", "KV"];

#[test]
fn an_extern_fn_is_native_code_and_no_list_of_kinds_grants_it() {
    let (ok, text) = check(&EVERY, EXTERN, &[]);
    assert!(!ok && text.contains("the native code of this package is not in [permissions].native"), "{text}");
    assert!(text.contains("path: main") && text.contains("@extern push"), "{text}");
    assert!(text.contains("native = [\".\"]"), "{text}");
    let (ok, text) = check_native(&[], Some(&["."]), EXTERN, &[]);
    assert!(ok, "{text}");
    let (ok, text) = check_native(&[], Some(&[]), EXTERN, &[]);
    assert!(!ok && text.contains("is not in [permissions].native"), "{text}");
}

#[test]
fn naming_native_code_does_not_widen_what_the_almide_code_may_do() {
    let main = "@extern(rust, \"host\", \"push\")\nfn push(x: Int) -> Unit\n\nfn main() -> Unit = {\n  push(1)\n  println(\"x\")\n}\n";
    let (ok, text) = check_native(&[], Some(&["."]), main, &[]);
    assert!(!ok && text.contains("IO.stdout is not in [permissions].allow"), "{text}");
    let (ok, text) = check_native(&["IO.stdout"], Some(&["."]), main, &[]);
    assert!(ok, "{text}");
}

#[test]
fn check_effects_reports_the_extern_and_its_caller() {
    let (_, text) = check_native(&[], Some(&["."]), EXTERN, &["--effects"]);
    assert!(text.contains("push  → {} + the native code of this package"), "{text}");
    assert!(text.contains("main  → {} + the native code of this package"), "{text}");
}
