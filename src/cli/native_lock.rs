//! `almide-native.lock` (ADR-0046 D3, D4): the crates a build's
//! `[native-deps]` resolve to, locked as a fact anyone can re-check.
//!
//! **What is locked.** The `[native-deps]` and `[target.<platform>.native-deps]`
//! of the building package and of every dependency package the build reaches
//! — the crates [`super::crate_inputs::CrateInputs`] writes into the generated
//! crate — resolved as one Cargo package of their own. The program's code
//! does not enter it: the crates the inlined runtime needs follow the stdlib
//! modules a program happens to call, so a lock of the generated crate itself
//! would differ between two entries of one package, and between `build` and
//! `test`. Cargo locks every platform's crates whatever the build's target,
//! so a target table is locked on every host.
//!
//! **The format** is Cargo's own `Cargo.lock`, byte for byte as cargo wrote
//! it: every crate of the closure with its version, its source and, for a
//! registry crate, the sha256 of its `.crate`. Cargo reads it back, and so
//! can any tool that reads a `Cargo.lock`.
//!
//! **How it is kept**, as `almide.lock` is: the first build writes it at the
//! package root; a later build resolves with it, so cargo keeps every locked
//! version, and rewrites it only when `[native-deps]` change what it holds.
//! The generated crate is then built from it (its `Cargo.lock` starts as
//! this file). Under `--locked` a missing lock is refused, and so is a lock
//! that resolving would change; nothing is written.

use super::cargo_toml::{build_cargo_toml, insert_cargo_dep};
use crate::project::NativeDep;
use std::path::Path;

/// The lock's file name, beside `almide.toml` and `almide.lock`.
pub(super) const LOCK_FILE: &str = "almide-native.lock";

/// The name of the package the lock is the resolution of. It is the lock's
/// root entry, and its `dependencies` are the declared crates.
const LOCK_PACKAGE: &str = "almide-native-deps";

/// The lock of a build whose package is at `root`: `own` is the package's
/// `[native-deps]` (target tables included), `deps` the dependency packages'.
/// `None` when the build declares no native crate.
///
/// Resolves (or confirms) the lock, writes it when it changed and the run is
/// not `--locked`, and returns the bytes the build is to use.
pub(super) fn settle(root: &Path, own: &[NativeDep], deps: &[NativeDep]) -> Result<Option<Vec<u8>>, String> {
    if own.is_empty() && deps.is_empty() {
        return Ok(None);
    }
    let locked = crate::project_fetch::locked_mode();
    let lock_path = root.join(LOCK_FILE);
    let stored = match std::fs::read(&lock_path) {
        Ok(bytes) => Some(bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(format!("failed to read {}: {e}", lock_path.display())),
    };
    if locked && stored.is_none() {
        return Err(format!(
            "error: --locked: there is no {LOCK_FILE}, and --locked writes no lock\n  \
             note: the build declares [native-deps]; {LOCK_FILE} locks the crates they resolve to\n  \
             hint: run the command once without --locked to write {LOCK_FILE}, review it, and commit it"
        ));
    }
    let resolved = resolve(root, &lock_manifest(own, deps), stored.as_deref())?;
    if stored.as_deref() == Some(resolved.as_slice()) {
        return Ok(Some(resolved));
    }
    if locked {
        return Err(drift_text(stored.as_deref().unwrap_or_default(), &resolved));
    }
    write_replacing(&lock_path, &resolved)?;
    Ok(Some(resolved))
}

/// The manifest the lock resolves: the declared crates, written into their
/// tables exactly as the generated crate's manifest writes them
/// (`build_cargo_toml` for the package's own, `insert_cargo_dep` for the
/// dependency packages').
fn lock_manifest(own: &[NativeDep], deps: &[NativeDep]) -> String {
    let base = format!(
        "[package]\nname = \"{LOCK_PACKAGE}\"\nversion = \"0.0.0\"\nedition = \"2021\"\npublish = false\n\n\
         [workspace]\n\n[lib]\npath = \"lib.rs\"\n"
    );
    let mut toml = build_cargo_toml(&base, own);
    for nd in deps {
        insert_cargo_dep(&mut toml, nd);
    }
    toml
}

/// Resolve `manifest` starting from `stored` with `cargo update
/// --workspace`, which keeps every locked crate whose requirement still
/// holds and resolves only what changed (all of it when there is no lock),
/// and return the lock cargo wrote. The work is done in a private scratch
/// directory per package root; nothing is written at the root here.
///
/// A pair of manifest and lock that cargo has already left unchanged is
/// recorded there, and is not resolved again: a rebuild whose
/// `[native-deps]` did not change makes no cargo call and no network access.
fn resolve(root: &Path, manifest: &str, stored: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let root_key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    let dir = super::build_dir::cache_base()
        .join("native-lock")
        .join(format!("{:016x}", super::hash64(root_key.to_string_lossy().as_bytes())));
    std::fs::create_dir_all(&dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
    // Two builds of one package (parallel test workers) resolve in turn.
    let _flock = super::build_dir::BuildDirLock::acquire(&dir)?;
    let stamp_path = dir.join("resolved");
    if let Some(lock) = stored {
        if std::fs::read_to_string(&stamp_path).is_ok_and(|s| s == stamp(manifest, lock)) {
            return Ok(lock.to_vec());
        }
    }
    let _ = std::fs::remove_file(&stamp_path);
    let write = |name: &str, bytes: &[u8]| {
        std::fs::write(dir.join(name), bytes).map_err(|e| format!("failed to write {}: {e}", dir.join(name).display()))
    };
    write("Cargo.toml", manifest.as_bytes())?;
    write("lib.rs", b"")?;
    match stored {
        Some(lock) => write("Cargo.lock", lock)?,
        None => {
            let _ = std::fs::remove_file(dir.join("Cargo.lock"));
        }
    }
    let mut cmd = super::rustc_floor::cargo_command()?;
    cmd.args(["update", "--workspace", "--quiet"]).current_dir(&dir);
    let output = cmd.output().map_err(|e| format!("failed to run cargo: {e}"))?;
    if !output.status.success() {
        return Err(format!(
            "error: cannot resolve the [native-deps] of this build into {LOCK_FILE}:\n{}",
            String::from_utf8_lossy(&output.stderr).trim_end()
        ));
    }
    let lock = std::fs::read(dir.join("Cargo.lock")).map_err(|e| format!("cargo wrote no lock for [native-deps]: {e}"))?;
    let _ = std::fs::write(&stamp_path, stamp(manifest, &lock));
    Ok(lock)
}

/// What a resolution's record is keyed by: the manifest, the lock, and the
/// toolchain whose cargo resolved them.
fn stamp(manifest: &str, lock: &[u8]) -> String {
    format!(
        "{:016x}:{:016x}:{:016x}",
        super::hash64(manifest.as_bytes()),
        super::hash64(lock),
        super::hash64(super::crate_inputs::toolchain_identity().as_bytes())
    )
}

/// The `--locked` refusal of a lock that resolving would change, naming
/// each crate that would come or go.
fn drift_text(stored: &[u8], resolved: &[u8]) -> String {
    let (before, after) = (packages(stored), packages(resolved));
    let mut changes: Vec<String> = after.iter().filter(|p| !before.contains(p)).map(|p| format!("+{}", p.0)).collect();
    changes.extend(before.iter().filter(|p| !after.contains(p)).map(|p| format!("-{}", p.0)));
    let what = if changes.is_empty() {
        "the same crates, written differently (another cargo wrote the file)".to_string()
    } else {
        format!("resolving [native-deps] now would change: {}", changes.join(", "))
    };
    format!(
        "error: --locked: {LOCK_FILE} does not match what [native-deps] resolve to, and --locked writes no lock\n  \
         note: {what}\n  \
         hint: run the command without --locked to update {LOCK_FILE}, review the diff, and commit it"
    )
}

/// Each `[[package]]` of a lock: `("<name> <version>", the rest of the
/// entry)`, so two locks differ where any field of an entry differs and the
/// refusal names the crate by its name and version.
fn packages(lock: &[u8]) -> Vec<(String, String)> {
    let Ok(value) = String::from_utf8_lossy(lock).parse::<toml::Table>() else { return Vec::new() };
    let Some(entries) = value.get("package").and_then(toml::Value::as_array) else { return Vec::new() };
    entries
        .iter()
        .filter_map(toml::Value::as_table)
        .map(|t| {
            let field = |k: &str| t.get(k).and_then(toml::Value::as_str).unwrap_or_default().to_string();
            (format!("{} {}", field("name"), field("version")), format!("{t:?}"))
        })
        .collect()
}

/// Replace `path` with `bytes` through a sibling file and a rename, so a
/// reader never sees half a lock.
fn write_replacing(path: &Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_file_name(format!(".{LOCK_FILE}.{}", std::process::id()));
    std::fs::write(&tmp, bytes).map_err(|e| format!("failed to write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, path).map_err(|e| {
        let _ = std::fs::remove_file(&tmp);
        format!("failed to write {}: {e}", path.display())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dep(name: &str, spec: &str, target: Option<&str>) -> NativeDep {
        NativeDep { name: name.into(), spec: spec.into(), target: target.map(str::to_string) }
    }

    /// The package's own crates, its target tables and the dependency
    /// packages' crates are all in the manifest the lock resolves.
    #[test]
    fn the_lock_manifest_holds_every_declared_crate_in_its_table() {
        let own = [dep("itoa", "1", None), dep("jni", "0.21", Some("cfg(target_os = \"android\")"))];
        let deps = [dep("ryu", "{ version = \"1\" }", None)];
        let manifest = toml::Value::Table(lock_manifest(&own, &deps).parse::<toml::Table>().unwrap());
        assert_eq!(manifest["package"]["name"].as_str(), Some(LOCK_PACKAGE));
        assert_eq!(manifest["dependencies"]["itoa"].as_str(), Some("1"));
        assert_eq!(manifest["dependencies"]["ryu"]["version"].as_str(), Some("1"));
        assert_eq!(manifest["target"]["cfg(target_os = \"android\")"]["dependencies"]["jni"].as_str(), Some("0.21"));
    }

    const LOCK_A: &str = "version = 4\n\n[[package]]\nname = \"almide-native-deps\"\nversion = \"0.0.0\"\ndependencies = [\n \"itoa\",\n]\n\n\
                          [[package]]\nname = \"itoa\"\nversion = \"1.0.11\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"aa\"\n";

    /// A crate that would come and one that would go are both named.
    #[test]
    fn a_drifted_lock_is_refused_naming_what_would_change() {
        let lock_b = LOCK_A.replace("1.0.11", "1.0.15");
        let text = drift_text(LOCK_A.as_bytes(), lock_b.as_bytes());
        assert!(text.contains("+itoa 1.0.15") && text.contains("-itoa 1.0.11"), "{text}");
        assert!(text.contains("--locked writes no lock") && text.contains(LOCK_FILE), "{text}");
    }

    /// A checksum is part of the entry: the same version from other bytes is a change.
    #[test]
    fn a_changed_checksum_is_a_change() {
        let lock_b = LOCK_A.replace("checksum = \"aa\"", "checksum = \"bb\"");
        let text = drift_text(LOCK_A.as_bytes(), lock_b.as_bytes());
        assert!(text.contains("+itoa 1.0.11") && text.contains("-itoa 1.0.11"), "{text}");
    }

    #[test]
    fn a_build_without_native_crates_has_no_lock() {
        let td = tempfile::TempDir::new().unwrap();
        assert!(settle(td.path(), &[], &[]).unwrap().is_none());
        assert!(!td.path().join(LOCK_FILE).exists());
    }
}
