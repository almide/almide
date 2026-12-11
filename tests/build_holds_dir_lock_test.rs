//! `almide build` holds the shared build dir's lock from its cache check
//! through the copy to `-o` (#4269): writing the source, cargo and the copy
//! are one critical section, so a concurrent build, run or cache sweep of
//! the same dir waits for it instead of changing the binary under the copy.
//!
//! The negative control: a process holding the dir's lock. Before, a cache
//! hit took no lock at all and copied out while the holder could still be
//! rebuilding or evicting that binary. Now the build waits until the lock
//! is released, then installs the right program.
//!
//! A program that links the guest engine holds a lock of its own instead: the
//! engine's first compile takes minutes, and no other program waits for it.
#![cfg(unix)]

use fs2::FileExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::time::{Duration, Instant};

fn scratch(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-issue4269-lock-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");
    // The run dir override must be closed to other writers (#4842).
    std::os::unix::fs::DirBuilderExt::mode(&mut std::fs::DirBuilder::new(), 0o700).create(root.join("run")).expect("mkdir run");
    std::fs::write(root.join("app.almd"), "fn main() -> Unit = println(\"built by the lock holder's peer\")\n").expect("write");
    root
}

fn build(root: &Path, program: &str, out: &str) -> Command {
    // `ALMIDE_BIN` runs the same check against another compiler binary.
    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    let mut cmd = Command::new(bin);
    cmd.current_dir(root)
        .env("ALMIDE_RUN_PROJECT_DIR", root.join("run"))
        .args(["build", program, "-o", out])
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    cmd
}

fn runs_right(bin: &Path) {
    let out = Command::new(bin).output().expect("run the built binary");
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "built by the lock holder's peer\n");
}

#[test]
fn a_build_waits_for_the_dir_lock_then_installs_its_own_program() {
    let root = scratch("waits");
    // Warm the cache: the second build would be a lock-free hit before.
    let first = build(&root, "app.almd", "first").output().expect("spawn almide");
    assert!(first.status.success(), "{}", String::from_utf8_lossy(&first.stderr));
    runs_right(&root.join("first"));

    let lock = std::fs::OpenOptions::new()
        .create(true)
        .write(true)
        .truncate(false)
        .open(root.join("run").join(".almide-build.lock"))
        .expect("open the dir's lockfile");
    lock.lock_exclusive().expect("hold the dir's lock");

    let mut child = build(&root, "app.almd", "second").spawn().expect("spawn almide");
    let held_until = Instant::now() + Duration::from_secs(3);
    while Instant::now() < held_until {
        assert!(
            child.try_wait().expect("poll the build").is_none(),
            "the build finished while another process held the dir's lock"
        );
        std::thread::sleep(Duration::from_millis(100));
    }
    assert!(!root.join("second").exists(), "the build installed while the lock was held");

    lock.unlock().expect("release the dir's lock");
    let out = child.wait_with_output().expect("wait for the build");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    runs_right(&root.join("second"));
    let _ = std::fs::remove_dir_all(&root);
}

/// Wait up to `limit` for `done`, polling; whether it came true.
fn within(limit: Duration, mut done: impl FnMut() -> bool) -> bool {
    let until = Instant::now() + limit;
    while Instant::now() < until {
        if done() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    done()
}

/// The engine's program stays in "cargo" (a stand-in that says it started and
/// returns only when told to) while a plain program builds in the same shared
/// dir. Before, the plain one waited on the shared lock until cargo returned.
#[test]
fn a_build_does_not_wait_for_another_programs_engine_compile() {
    use std::os::unix::fs::PermissionsExt;
    let root = scratch("engine");
    let (started, go) = (root.join("started"), root.join("go"));
    let bin = root.join("bin");
    std::fs::create_dir_all(&bin).expect("mkdir bin");
    std::fs::write(
        bin.join("cargo"),
        format!(
            "#!/bin/sh\n: > '{}'\nwhile [ ! -e '{}' ]; do sleep 0.05; done\necho 'stopped by the test' >&2\nexit 1\n",
            started.display(),
            go.display()
        ),
    )
    .expect("write the stand-in cargo");
    std::fs::set_permissions(bin.join("cargo"), std::fs::Permissions::from_mode(0o755)).expect("chmod");
    std::fs::write(
        root.join("host.almd"),
        "import wasmhost\n\neffect fn main() -> Unit = {\n  let _ = wasmhost.run(bytes.new(), wasmhost.GuestCommand {})!\n  println(\"ran\")\n}\n",
    )
    .expect("write");

    let path = std::env::var("PATH").unwrap_or_default();
    let mut engine = build(&root, "host.almd", "host")
        .env("PATH", format!("{}:{path}", bin.display()))
        .spawn()
        .expect("spawn almide");
    let compiling = within(Duration::from_secs(120), || started.exists());
    let mut plain = build(&root, "app.almd", "plain").spawn().expect("spawn almide");
    let built = compiling && within(Duration::from_secs(120), || plain.try_wait().expect("poll the build").is_some());
    let still_compiling = engine.try_wait().expect("poll the engine build").is_none();

    std::fs::write(&go, "").expect("let cargo return");
    let engine = engine.wait_with_output().expect("wait for the engine build");
    let plain = plain.wait_with_output().expect("wait for the build");
    assert!(compiling, "the engine's program never reached cargo: {}", String::from_utf8_lossy(&engine.stderr));
    assert!(built, "a plain program's build waited for the engine's compile");
    assert!(still_compiling, "the engine's build ended first, so nothing was compared");
    assert!(plain.status.success(), "{}", String::from_utf8_lossy(&plain.stderr));
    runs_right(&root.join("plain"));
    let _ = std::fs::remove_dir_all(&root);
}

/// `almide clean` empties the engine's dir under its own lock: it waits for a
/// build there, then leaves the lockfile in place, as it does the shared one.
#[test]
fn clean_waits_for_an_engine_build_and_keeps_its_lockfile() {
    let root = scratch("clean");
    let engine = root.join("run").join("guest-engine");
    std::fs::create_dir_all(engine.join("target")).expect("mkdir");
    std::fs::create_dir_all(root.join("tmp")).expect("mkdir");
    let lockfile = engine.join(".almide-build.lock");
    let lock = std::fs::File::create(&lockfile).expect("create the engine dir's lockfile");
    lock.lock_exclusive().expect("hold the engine dir's lock");

    let bin = std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string());
    let mut clean = Command::new(bin)
        .arg("clean")
        .current_dir(&root)
        .env("ALMIDE_RUN_PROJECT_DIR", root.join("run"))
        .env("HOME", &root)
        .env("TMPDIR", root.join("tmp"))
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn almide clean");
    std::thread::sleep(Duration::from_secs(2));
    assert!(clean.try_wait().expect("poll clean").is_none(), "clean did not wait for the engine's build");
    assert!(engine.join("target").is_dir(), "clean emptied a dir whose lock is held");

    lock.unlock().expect("release the lock");
    let out = clean.wait_with_output().expect("wait for clean");
    assert!(out.status.success(), "{}", String::from_utf8_lossy(&out.stderr));
    assert!(!engine.join("target").exists(), "clean left the engine's build");
    assert!(lockfile.is_file(), "clean removed the engine dir's lockfile");
    let _ = std::fs::remove_dir_all(&root);
}
