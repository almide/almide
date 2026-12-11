//! `[build] allocator = "mimalloc"` (#5130): what the manifest key accepts and
//! refuses, on every host. What it does to a static musl binary (allocates
//! through mimalloc, huge pages off) is `tests/native_musl/allocator`, built
//! and run by `scripts/check-native-musl.sh` where there is a musl toolchain.

use std::process::{Command, Output};

const PACKAGE: &str = "[package]\nname = \"alloc\"\nversion = \"0.1.0\"\n";
const KEY: &str = "\n[build]\nallocator = \"mimalloc\"\n";
/// A `#[global_allocator]` a program brings itself, over std's `System` so the
/// test needs no crate from the network.
const NATIVE: &str = "#[global_allocator]\nstatic OWN: std::alloc::System = std::alloc::System;\npub fn one() -> i64 { 1 }\n";

fn project(manifest: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().expect("tempdir");
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    std::fs::write(dir.path().join("almide.toml"), manifest).unwrap();
    std::fs::write(
        dir.path().join("src/main.almd"),
        "effect fn main() -> Unit = println(int.to_string(list.len(list.range(0, 1000))))\n\ntest \"t\" {\n  assert(true)\n}\n",
    )
    .unwrap();
    dir
}

fn almide(dir: &tempfile::TempDir, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(args)
        .current_dir(dir.path())
        .env_remove("CARGO_BUILD_TARGET")
        .output()
        .expect("run almide")
}

fn refusal(dir: &tempfile::TempDir, args: &[&str]) -> String {
    let out = almide(dir, args);
    let err = String::from_utf8_lossy(&out.stderr).into_owned();
    assert!(!out.status.success(), "`almide {}` was accepted: {err}", args.join(" "));
    assert!(!err.contains("rustc"), "refused before any Rust is compiled: {err}");
    err
}

#[test]
fn a_value_that_is_not_an_allocator_is_refused_on_its_line_by_every_command() {
    for (value, shown) in [("\"jemalloc\"", "jemalloc"), ("\"Mimalloc\"", "Mimalloc"), ("\"\"", ""), ("true", "true")] {
        let dir = project(&format!("{PACKAGE}\n[build]\nallocator = {value}\n"));
        for args in [
            &["check", "src/main.almd"][..],
            &["run", "src/main.almd"],
            &["run", "src/main.almd", "--target", "wasm"],
            &["test", "src/main.almd"],
            &["build", "src/main.almd", "-o", "bin"],
        ] {
            let err = refusal(&dir, args);
            assert!(
                err.contains(&format!("almide.toml:6: [build].allocator cannot be `{shown}` — the allocator it can name is \"mimalloc\"")),
                "almide {}: {err}",
                args.join(" ")
            );
        }
    }
    let err = refusal(&project(&format!("build = 1\n{PACKAGE}")), &["check", "src/main.almd"]);
    assert!(err.contains("almide.toml:1: [build] must be a table"), "{err}");
}

#[test]
fn the_key_beside_a_native_allocator_is_refused_on_every_target() {
    let dir = project(&format!("{PACKAGE}{KEY}"));
    std::fs::create_dir_all(dir.path().join("native")).unwrap();
    std::fs::write(dir.path().join("native/own.rs"), NATIVE).unwrap();
    for args in [
        &["build", "src/main.almd", "-o", "bin"][..],
        &["build", "src/main.almd", "--target", "linux-musl", "-o", "bin"],
        &["run", "src/main.almd"],
    ] {
        let err = refusal(&dir, args);
        assert!(
            err.contains("[build] allocator in almide.toml sets the program's allocator, and a native module of this build sets it too")
                && err.contains("hint: delete the key, or the native module's #[global_allocator]"),
            "almide {}: {err}",
            args.join(" ")
        );
    }
}

#[test]
fn heap_cap_is_refused_beside_the_key_where_the_key_acts() {
    let dir = project(&format!("{PACKAGE}{KEY}"));
    let err = refusal(&dir, &["build", "src/main.almd", "--target", "linux-musl", "--heap-cap", "1000000", "-o", "bin"]);
    assert!(
        err.contains("--heap-cap sets the program's allocator, and [build] allocator in almide.toml sets it too for this target: a program has one allocator")
            && err.contains("hint: build without --heap-cap, or without the [build] allocator key"),
        "{err}"
    );
}

/// On a target that is not musl the key changes nothing: the program builds
/// and runs, and `--heap-cap` still installs its own allocator.
#[cfg(not(target_env = "musl"))]
#[test]
fn the_key_changes_nothing_for_a_target_that_is_not_musl() {
    let dir = project(&format!("{PACKAGE}{KEY}"));
    for (args, name) in [
        (&["build", "src/main.almd", "-o", "plain"][..], "plain"),
        (&["build", "src/main.almd", "--heap-cap", "100000000", "-o", "capped"], "capped"),
    ] {
        let built = almide(&dir, args);
        assert!(built.status.success(), "almide {}: {}", args.join(" "), String::from_utf8_lossy(&built.stderr));
        let ran = Command::new(dir.path().join(name)).output().expect("run the binary");
        assert_eq!(String::from_utf8_lossy(&ran.stdout), "1000\n");
        let bytes = std::fs::read(dir.path().join(name)).unwrap();
        assert!(!bytes.windows(8).any(|w| w == b"mimalloc"), "{name} links mimalloc");
    }
}
