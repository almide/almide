//! `[permissions].allow` sees the categories the stdlib actually touches
//! (#3246) and treats an `@extern` call as every category (#3245).
//!
//! Before: `random` was never `Rand`, `io` was nothing, `path` / `url` were
//! `IO` / `Net`, and a plain-fn `@extern` counted as pure — so a project that
//! denied `Rand` used randomness freely, and a foreign call reached the host
//! with no category at all.
//!
//! Since #4155 the names are ADR-0026 D2's leaves and parents: `println` is
//! `IO.stdout`, `io.read_line` `IO.stdin`, and ⊤ is all fifteen leaves (`KV`,
//! the store of ADR-0040, is the fifteenth).
use std::path::Path;
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn project(dir: &Path, allow: &[&str], main: &str) {
    let allow = allow.iter().map(|a| format!("\"{a}\"")).collect::<Vec<_>>().join(", ");
    let toml = format!("[package]\nname = \"perm\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [{allow}]\n");
    std::fs::write(dir.join("almide.toml"), toml).unwrap();
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(dir.join("src/main.almd"), main).unwrap();
}

/// `almide check` from the project root: `(passed, stderr+stdout)`.
fn check(allow: &[&str], main: &str, extra: &[&str]) -> (bool, String) {
    let dir = tempfile::tempdir().unwrap();
    project(dir.path(), allow, main);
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
    let (ok, text) = check(&["IO"], STDIN, &[]);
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

/// ⊤ is every leaf: granting all but one is still a violation, and the
/// missing one is named.
#[test]
fn a_plain_fn_extern_is_every_category() {
    for missing in ["Abort", "Proc", "KV"] {
        let granted: Vec<&str> = EVERY.iter().copied().filter(|c| *c != missing).collect();
        let (ok, text) = check(&granted, EXTERN, &[]);
        assert!(!ok && text.contains(&format!("{missing} is not in [permissions].allow")), "{text}");
    }
    // Every leaf granted: the only remark is the warning that `Proc` comes
    // with no command list.
    let (ok, text) = check(&EVERY, EXTERN, &[]);
    assert!(ok && text.contains("warning: [permissions].allow grants `Proc`"), "{text}");
}

#[test]
fn check_effects_reports_the_extern_and_its_caller() {
    let (_, text) = check(&EVERY, EXTERN, &["--effects"]);
    let top = "{FS.read, FS.write, Net.fetch, Net.listen, IO.stdin, IO.stdout, IO.stderr, Env.read, Env.write, Proc, Time, Rand, Fan, Abort, KV}";
    assert!(text.contains(&format!("push  → {top}")), "{text}");
    assert!(text.contains(&format!("main  → {top}")), "{text}");
}
