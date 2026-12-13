//! `almide-native.lock` (ADR-0046 D3, D4): the crates a build's
//! `[native-deps]` resolve to are locked at the package root, as
//! `almide.lock` locks its git dependencies. The first build writes the lock;
//! a target table is locked on every host; under `--locked` a missing lock
//! and a lock that `[native-deps]` no longer resolve to are refused, and
//! nothing is written.
//!
//! The crates are local path crates, so no test touches the network: Cargo
//! locks a path crate by name and version, and a crate added to
//! `[native-deps]` is a new lock entry like a registry crate.

use std::path::{Path, PathBuf};
use std::process::Command;

const LOCK: &str = "almide-native.lock";

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

fn cargo_available() -> bool {
    Command::new("cargo").arg("--version").output().is_ok()
}

/// A cfg the host does not satisfy: the crate under it is never compiled here.
const NON_HOST_CFG: &str = r#"cfg(any(target_os = "android", target_os = "ios"))"#;

/// Each probe crate's build script: it leaves `built-<version>` in the
/// crate's directory, so a test can see whether a version's build-time code ran.
const PROBE_BUILD_RS: &str = "fn main() {\n    let dir = std::env::var(\"CARGO_MANIFEST_DIR\").unwrap();\n    \
                              let version = std::env::var(\"CARGO_PKG_VERSION\").unwrap();\n    \
                              std::fs::write(format!(\"{dir}/built-{version}\"), \"\").unwrap();\n}\n";

/// Whether the build script of probe crate `name` at `version` has run.
fn probe_built(app: &Path, name: &str, version: &str) -> bool {
    app.parent().expect("root").join(format!("probe_{name}")).join(format!("built-{version}")).exists()
}

/// A scratch root holding the probe crates `a`, `b` and `t`, and an `app`
/// package whose `almide.toml` tail is `native`.
fn package(tag: &str, native: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-native-lock-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    for probe in ["a", "b", "t"] {
        let dir = root.join(format!("probe_{probe}"));
        std::fs::create_dir_all(dir.join("src")).expect("mkdir probe");
        std::fs::write(
            dir.join("Cargo.toml"),
            format!("[package]\nname = \"almide_lock_probe_{probe}\"\nversion = \"0.1.0\"\nedition = \"2021\"\n\n[workspace]\n"),
        )
        .expect("write probe manifest");
        std::fs::write(dir.join("src/lib.rs"), "pub fn probe() {}\n").expect("write probe lib");
        std::fs::write(dir.join("build.rs"), PROBE_BUILD_RS).expect("write probe build.rs");
    }
    let app = root.join("app");
    std::fs::create_dir_all(app.join("src")).expect("mkdir app");
    std::fs::write(app.join("src/main.almd"), "effect fn main() -> Unit = println(\"hi\")\n").expect("write main");
    set_native(&app, native);
    app
}

/// `{ path = "<root>/probe_<name>" }` for the probe crate `name`.
fn probe(app: &Path, name: &str) -> String {
    let dir = app.parent().expect("root").join(format!("probe_{name}"));
    format!("{{ path = \"{}\" }}", dir.to_str().expect("utf-8 path").replace('\\', "/"))
}

fn set_native(app: &Path, native: &str) {
    std::fs::write(
        app.join("almide.toml"),
        format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n\n{native}"),
    )
    .expect("write almide.toml");
}

fn build(app: &Path, extra: &[&str]) -> (bool, String) {
    let out = Command::new(almide())
        .args(["build", "src/main.almd", "-o", "out/app"])
        .args(extra)
        .current_dir(app)
        .env_remove("CARGO_TARGET_DIR")
        .env_remove("CARGO_BUILD_TARGET")
        .output()
        .expect("spawn almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn lock(app: &Path) -> Option<String> {
    std::fs::read_to_string(app.join(LOCK)).ok()
}

fn cleanup(app: &Path) {
    let _ = std::fs::remove_dir_all(app.parent().expect("root"));
}

/// The first build writes the lock, in Cargo's format, holding the declared
/// crate; a second build leaves it byte for byte; `--locked` then builds.
#[test]
fn a_first_build_writes_the_lock() {
    if !cargo_available() {
        eprintln!("skip: cargo unavailable");
        return;
    }
    let app = package("first", "");
    set_native(&app, &format!("[native-deps]\nalmide_lock_probe_a = {}\n", probe(&app, "a")));
    assert!(lock(&app).is_none());
    let (ok, text) = build(&app, &[]);
    assert!(ok, "the build failed:\n{text}");
    let first = lock(&app).unwrap_or_else(|| panic!("the first build wrote no {LOCK}:\n{text}"));
    assert!(first.contains("name = \"almide_lock_probe_a\"") && first.contains("[[package]]"), "{first}");
    let (ok, text) = build(&app, &[]);
    assert!(ok, "the second build failed:\n{text}");
    assert_eq!(lock(&app).as_deref(), Some(first.as_str()), "an unchanged [native-deps] rewrote {LOCK}");
    let (ok, text) = build(&app, &["--locked"]);
    assert!(ok, "--locked refused a lock that matches [native-deps]:\n{text}");
    cleanup(&app);
}

/// A crate under a target table is locked on a host the table does not
/// match, where it is never compiled: the lock is the same on every host.
#[test]
fn a_target_table_is_locked() {
    if !cargo_available() {
        eprintln!("skip: cargo unavailable");
        return;
    }
    let app = package("target", "");
    set_native(&app, &format!("[target.'{NON_HOST_CFG}'.native-deps]\nalmide_lock_probe_t = {}\n", probe(&app, "t")));
    let (ok, text) = build(&app, &[]);
    assert!(ok, "the build failed:\n{text}");
    let written = lock(&app).unwrap_or_else(|| panic!("a target table wrote no {LOCK}:\n{text}"));
    assert!(written.contains("name = \"almide_lock_probe_t\""), "the target table's crate is not locked:\n{written}");
    cleanup(&app);
}

/// `[native-deps]` changed after the lock was written: `--locked` refuses,
/// names the crate that would come, and leaves the lock as it was. Without
/// `--locked` the lock is updated.
#[test]
fn a_drifted_lock_is_refused_under_locked() {
    if !cargo_available() {
        eprintln!("skip: cargo unavailable");
        return;
    }
    let app = package("drift", "");
    let a = format!("almide_lock_probe_a = {}\n", probe(&app, "a"));
    set_native(&app, &format!("[native-deps]\n{a}"));
    let (ok, text) = build(&app, &[]);
    assert!(ok, "the build failed:\n{text}");
    let before = lock(&app).expect("the first build wrote the lock");

    set_native(&app, &format!("[native-deps]\n{a}almide_lock_probe_b = {}\n", probe(&app, "b")));
    let (ok, text) = build(&app, &["--locked"]);
    assert!(!ok, "--locked built against a lock that [native-deps] no longer resolve to:\n{text}");
    assert!(text.contains(&format!("{LOCK} does not match")) && text.contains("+almide_lock_probe_b 0.1.0"), "{text}");
    assert_eq!(lock(&app).as_deref(), Some(before.as_str()), "--locked wrote {LOCK}");

    let (ok, text) = build(&app, &[]);
    assert!(ok, "the build failed:\n{text}");
    let after = lock(&app).expect("the lock");
    assert!(after.contains("name = \"almide_lock_probe_b\""), "the lock was not updated:\n{after}");
    cleanup(&app);
}

/// `--locked` with no lock is refused before anything is resolved, and writes none.
#[test]
fn a_missing_lock_is_refused_under_locked() {
    if !cargo_available() {
        eprintln!("skip: cargo unavailable");
        return;
    }
    let app = package("missing", "");
    set_native(&app, &format!("[native-deps]\nalmide_lock_probe_a = {}\n", probe(&app, "a")));
    let (ok, text) = build(&app, &["--locked"]);
    assert!(!ok && text.contains(&format!("there is no {LOCK}")), "{text}");
    assert!(lock(&app).is_none(), "--locked wrote {LOCK}");
    cleanup(&app);
}

/// Give the probe crate `name` another version, behind the lock's back.
fn set_probe_version(app: &Path, name: &str, version: &str) {
    std::fs::write(
        app.parent().expect("root").join(format!("probe_{name}")).join("Cargo.toml"),
        format!("[package]\nname = \"almide_lock_probe_{name}\"\nversion = \"{version}\"\nedition = \"2021\"\n\n[workspace]\n"),
    )
    .expect("write probe manifest");
}

/// A new program text, so the build is not a hit in the native build cache
/// (a path crate's own files are not part of its key).
fn set_main(app: &Path, text: &str) {
    std::fs::write(app.join("src/main.almd"), format!("effect fn main() -> Unit = println(\"{text}\")\n")).expect("write main");
}

/// The lock is seeded into the generated crate, and cargo has to change it:
/// the locked path crate's version moved, and `[native-deps]` did not, so
/// the lock's settled resolution is not re-run. The build fails naming the
/// crate before anything is compiled — the moved crate's build script never
/// runs — with and without `--locked`, and writes nothing; the next build
/// re-resolves (refused as drift under `--locked`, written without it).
#[test]
fn a_seeded_lock_cargo_had_to_change_fails_the_build() {
    if !cargo_available() {
        eprintln!("skip: cargo unavailable");
        return;
    }
    let app = package("seeded", "");
    set_native(&app, &format!("[native-deps]\nalmide_lock_probe_a = {}\n", probe(&app, "a")));
    let (ok, text) = build(&app, &[]);
    assert!(ok, "the build failed:\n{text}");
    assert!(probe_built(&app, "a", "0.1.0"), "the probe's build script leaves no marker, so the checks below see nothing");
    let first = lock(&app).expect("the first build wrote the lock");
    assert!(first.contains("version = \"0.1.0\""), "{first}");

    set_probe_version(&app, "a", "0.2.0");
    set_main(&app, "two");
    let (ok, text) = build(&app, &["--locked"]);
    assert!(!ok, "--locked built a crate other than the locked one:\n{text}");
    assert!(
        text.contains(&format!("would not compile the crates {LOCK} locks")) && text.contains("`almide_lock_probe_a 0.1.0` (resolved to 0.2.0)"),
        "{text}"
    );
    assert!(!probe_built(&app, "a", "0.2.0"), "the unlocked crate's build script ran before the refusal");
    assert_eq!(lock(&app).as_deref(), Some(first.as_str()), "--locked wrote {LOCK}");
    let (ok, text) = build(&app, &["--locked"]);
    assert!(!ok && text.contains("+almide_lock_probe_a 0.2.0"), "the next --locked build did not re-resolve:\n{text}");
    assert!(!probe_built(&app, "a", "0.2.0"), "a refused --locked build ran the unlocked crate's build script");
    assert_eq!(lock(&app).as_deref(), Some(first.as_str()), "--locked wrote {LOCK}");
    let (ok, text) = build(&app, &[]);
    assert!(ok, "the build after re-resolving failed:\n{text}");
    let second = lock(&app).expect("the lock");
    assert!(second.contains("version = \"0.2.0\""), "the lock was not re-resolved:\n{second}");
    assert!(probe_built(&app, "a", "0.2.0"), "the re-locked crate was not built");

    set_probe_version(&app, "a", "0.3.0");
    set_main(&app, "three");
    let (ok, text) = build(&app, &[]);
    assert!(!ok && text.contains("`almide_lock_probe_a 0.2.0` (resolved to 0.3.0)"), "{text}");
    assert!(!probe_built(&app, "a", "0.3.0"), "the unlocked crate's build script ran before the refusal");
    assert_eq!(lock(&app).as_deref(), Some(second.as_str()), "a failed build wrote {LOCK}");
    let (ok, text) = build(&app, &[]);
    assert!(ok, "the build after re-resolving failed:\n{text}");
    assert!(lock(&app).is_some_and(|l| l.contains("version = \"0.3.0\"")), "the lock was not re-resolved");
    cleanup(&app);
}
