//! `GuestCommand.compiled_dir` (#5198): a guest's compiled code is kept in a
//! directory and the next program loads it, native and compiled to wasm.
//!
//! What is loaded runs as it is, so these tests tell a load from a compile by
//! putting the code of one guest where another's is looked for: a program
//! that loads it runs the wrong guest, and one that refuses it compiles the
//! right one. Only a file of this user's own gets that far; a file or a
//! directory others can write, a link and a damaged file do not. (Another
//! user's file needs another user: crates/almide-rt-core/tests/wasmhost_code.rs.)
#![cfg(unix)]
use std::os::unix::fs::{symlink, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::process::Command;

fn almide() -> String {
    std::env::var("ALMIDE_BIN").unwrap_or_else(|_| env!("CARGO_BIN_EXE_almide").to_string())
}

/// A WASI 0.1 command that writes `says`.
fn guest(says: &str) -> Vec<u8> {
    wat::parse_str(format!(
        r#"(module
  (import "wasi_snapshot_preview1" "fd_write" (func $write (param i32 i32 i32 i32) (result i32)))
  (memory (export "memory") 1)
  (data (i32.const 16) "{says}")
  (func (export "_start")
    (i32.store (i32.const 0) (i32.const 16))
    (i32.store (i32.const 4) (i32.const {}))
    (drop (call $write (i32.const 1) (i32.const 0) (i32.const 1) (i32.const 8)))))"#,
        says.len()
    ))
    .unwrap()
}

/// Runs a guest with its compiled code in `KEEP`, and prints what it wrote.
const HOST: &str = r#"import env
import fs
import wasmhost

effect fn main() -> Unit = {
  let keep = env.get("KEEP") ?? ""
  let dir = if env.get("READONLY") == none then fs.preopen_write(keep, "")! else fs.preopen_read(keep, "")!
  let fuel = if env.get("FUEL") == none then 0 else 100000
  let c = wasmhost.GuestCommand { capture: 64, fuel: fuel, compiled_dir: some(dir) }
  let run = wasmhost.run(fs.read_bytes(env.get("GUEST") ?? "")!, c)!
  println(bytes.to_string_lossy(run.stdout))
}
"#;

struct Bench {
    root: tempfile::TempDir,
    leg: &'static [&'static str],
}

impl Bench {
    fn new(leg: &'static [&'static str]) -> Bench {
        let root = tempfile::tempdir().unwrap();
        std::fs::write(root.path().join("host.almd"), HOST).unwrap();
        std::fs::write(root.path().join("a.wasm"), guest("guest a")).unwrap();
        std::fs::write(root.path().join("b.wasm"), guest("guest b")).unwrap();
        Bench { root, leg }
    }

    /// A directory `name` with this mode.
    fn dir(&self, name: &str, mode: u32) -> PathBuf {
        let dir = self.root.path().join(name);
        std::fs::create_dir(&dir).unwrap();
        chmod(&dir, mode);
        dir
    }

    fn run(&self, guest: &str, keep: &Path, env: &[(&str, &str)]) -> String {
        let out = Command::new(almide())
            .current_dir(self.root.path())
            .arg("run")
            .arg("host.almd")
            .args(self.leg)
            .env("GUEST", guest)
            .env("KEEP", keep)
            .envs(env.iter().copied())
            .output()
            .expect("run the host");
        assert!(out.status.success(), "{:?}: {}", self.leg, String::from_utf8_lossy(&out.stderr));
        String::from_utf8_lossy(&out.stdout).trim().to_string()
    }
}

fn chmod(path: &Path, mode: u32) {
    std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode)).unwrap();
}

fn mode(path: &Path) -> u32 {
    std::fs::symlink_metadata(path).unwrap().mode() & 0o7777
}

fn files(dir: &Path) -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir).unwrap().map(|entry| entry.unwrap().path()).collect();
    files.sort();
    files
}

/// Puts `bytes` at `file` as this user's own code.
fn plant(file: &Path, bytes: &[u8]) {
    let _ = std::fs::remove_file(file);
    std::fs::write(file, bytes).unwrap();
    chmod(file, 0o600);
}

fn code_is_kept_and_only_this_users_own_is_loaded(leg: &'static [&'static str]) {
    let bench = Bench::new(leg);
    let keep = bench.dir("keep", 0o700);

    // Compiled, and kept: one file, whole, this user's alone.
    assert_eq!(bench.run("a.wasm", &keep, &[]), "guest a");
    let [file] = &files(&keep)[..] else { panic!("{:?}", files(&keep)) };
    assert_eq!(mode(file), 0o600);
    let code_a = std::fs::read(file).unwrap();
    let inode = std::fs::metadata(file).unwrap().ino();

    // The next program loads it, and does not write it again.
    assert_eq!(bench.run("a.wasm", &keep, &[]), "guest a");
    assert_eq!((files(&keep).len(), std::fs::metadata(file).unwrap().ino()), (1, inode));

    // An engine with another setting keeps its own; so does another guest.
    assert_eq!(bench.run("a.wasm", &keep, &[("FUEL", "1")]), "guest a");
    assert_eq!(files(&keep).len(), 2);
    let for_b = bench.dir("for-b", 0o700);
    assert_eq!(bench.run("b.wasm", &for_b, &[]), "guest b");
    let code_b = std::fs::read(&files(&for_b)[0]).unwrap();

    // What is in this user's own file is what runs: the other guest's code
    // put there is loaded, so nothing was compiled.
    plant(file, &code_b);
    assert_eq!(bench.run("a.wasm", &keep, &[]), "guest b");
    assert_eq!(bench.run("a.wasm", &keep, &[("READONLY", "1")]), "guest b");

    // A file others can write is not: the guest is compiled, and the file
    // replaced by one of this user's own.
    let replaced = |how: &str| {
        assert_eq!(bench.run("a.wasm", &keep, &[]), "guest a", "{leg:?}: {how}");
        assert!(std::fs::symlink_metadata(file).unwrap().is_file(), "{leg:?}: {how}");
        assert_eq!(mode(file), 0o600, "{leg:?}: {how}");
        assert!(std::fs::read(file).unwrap() == code_a, "{leg:?}: {how}: the file holds the guest's own code again");
    };
    for wide in [0o620, 0o602, 0o666] {
        plant(file, &code_b);
        chmod(file, wide);
        replaced(&format!("mode {wide:o}"));
    }

    // A link is not followed, for reading or for writing.
    let elsewhere = bench.root.path().join("elsewhere");
    plant(&elsewhere, &code_b);
    std::fs::remove_file(file).unwrap();
    symlink(&elsewhere, file).unwrap();
    replaced("a link");
    assert!(std::fs::read(&elsewhere).unwrap() == code_b, "{leg:?}: the link's target is as it was");

    // Damage anywhere in it, the code itself included.
    for at in [0, code_a.len() / 2, code_a.len() - 1] {
        let mut damaged = code_a.clone();
        damaged[at] ^= 0xff;
        plant(file, &damaged);
        replaced(&format!("a changed byte at {at}"));
    }
    for length in [0, 7, code_a.len() / 2, code_a.len() - 1] {
        plant(file, &code_a[..length]);
        replaced(&format!("cut at {length}"));
    }

    // With a read-only directory, code that is refused is compiled and the
    // file left alone.
    plant(file, &code_a[..7]);
    assert_eq!(bench.run("a.wasm", &keep, &[("READONLY", "1")]), "guest a");
    assert_eq!(std::fs::read(file).unwrap(), &code_a[..7]);

    // In a directory others can write, nothing is loaded and nothing kept.
    plant(file, &code_b);
    for wide in [0o770, 0o707, 0o777] {
        chmod(&keep, wide);
        assert_eq!(bench.run("a.wasm", &keep, &[]), "guest a", "{leg:?}: a directory of mode {wide:o}");
        assert!(std::fs::read(file).unwrap() == code_b, "{leg:?}: a directory of mode {wide:o}");
        assert_eq!(mode(&keep), wide);
    }
    chmod(&keep, 0o700);
    assert_eq!(bench.run("a.wasm", &keep, &[]), "guest b");

    // Nor through a link to a directory, whoever's it is.
    let link = bench.root.path().join("link");
    symlink(&keep, &link).unwrap();
    assert_eq!(bench.run("a.wasm", &link, &[]), "guest a");

    // An empty one was only just made (a umask of 002 leaves the group in):
    // it is made this user's alone, and used.
    let fresh = bench.dir("fresh", 0o775);
    assert_eq!(bench.run("a.wasm", &fresh, &[("READONLY", "1")]), "guest a");
    assert_eq!((mode(&fresh), files(&fresh).len()), (0o775, 0));
    assert_eq!(bench.run("a.wasm", &fresh, &[]), "guest a");
    assert_eq!((mode(&fresh), files(&fresh).len()), (0o700, 1));
}

#[test]
fn compiled_code_is_kept_and_only_this_users_own_is_loaded_natively() {
    code_is_kept_and_only_this_users_own_is_loaded(&[]);
}

#[test]
fn compiled_code_is_kept_and_only_this_users_own_is_loaded_on_wasm() {
    code_is_kept_and_only_this_users_own_is_loaded(&["--target", "wasm"]);
}

/// The directory is an `fs.Preopen`, so the program that names one reaches
/// FS.read, and FS.write for one it keeps code in, and `[permissions] fs`
/// judges which.
#[test]
fn the_directory_is_charged_to_the_program_like_any_other() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::create_dir_all(dir.path().join("src")).unwrap();
    let check = |made: &str, allow: &str, places: &str| {
        std::fs::write(dir.path().join("almide.toml"), format!("[package]\nname = \"host\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\", \"Wasm\"{allow}]\n{places}")).unwrap();
        std::fs::write(
            dir.path().join("src/main.almd"),
            format!("import fs\nimport wasmhost\n\neffect fn main() -> Unit = {{\n  let run = wasmhost.run(bytes.new(), wasmhost.GuestCommand {{ compiled_dir: some({made}) }})!\n  println(\"${{bytes.len(run.stdout)}}\")\n}}\n"),
        )
        .unwrap();
        let out = Command::new(almide()).current_dir(dir.path()).args(["check", "src/main.almd"]).output().expect("run almide");
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    };
    let (ok, said) = check("fs.preopen_write(\"keep\", \"\")!", "", "");
    assert!(!ok && said.contains("FS.write is not in [permissions].allow"), "{said}");
    let (ok, said) = check("fs.preopen_write(\"keep\", \"\")!", ", \"FS.read\", \"FS.write\"", "fs = [\"./keep\"]\n");
    assert!(ok, "{said}");
    let (ok, said) = check("\"keep\"", ", \"FS.read\", \"FS.write\"", "fs = [\"./keep\"]\n");
    assert!(!ok && said.contains("Preopen"), "a bare path: {said}");
}
