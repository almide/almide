use super::cargo_toml::{build_cargo_toml, insert_cargo_dep};
use crate::project::NativeDep;
use std::path::Path;

pub(super) const LOCK_FILE: &str = "almide-native.lock";

const LOCK_PACKAGE: &str = "almide-native-deps";

pub(super) fn settle(root: &Path, own: &[NativeDep], deps: &[NativeDep]) -> Result<Option<NativeLock>, String> {
    let bytes = settle_bytes(root, own, deps)?;
    Ok(bytes.map(|bytes| NativeLock { root: root.to_path_buf(), bytes }))
}

#[derive(Debug)]
pub(super) struct NativeLock {
    root: std::path::PathBuf,
    bytes: Vec<u8>,
}

impl NativeLock {
    pub(super) fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    pub(super) fn seed(&self, project_dir: &Path) -> Result<(), String> {
        let path = project_dir.join("Cargo.lock");
        std::fs::write(&path, &self.bytes).map_err(|e| format!("failed to write {}: {e}", path.display()))
    }

    pub(super) fn resolve_and_check(&self, project_dir: &Path) -> Result<(), String> {
        let mut cmd = super::rustc_floor::cargo_command()?;
        cmd.args(["update", "--workspace", "--quiet"]).current_dir(project_dir);
        let output = cmd.output().map_err(|e| format!("failed to run cargo: {e}"))?;
        if !output.status.success() {
            return Err(format!(
                "error: cannot resolve the generated crate from {LOCK_FILE}:\n{}",
                String::from_utf8_lossy(&output.stderr).trim_end()
            ));
        }
        self.check_resolved(project_dir)
    }

    pub(super) fn check_resolved(&self, project_dir: &Path) -> Result<(), String> {
        let built_path = project_dir.join("Cargo.lock");
        let built = std::fs::read(&built_path).map_err(|e| format!("failed to read {}: {e}", built_path.display()))?;
        let built = entries(&built);
        let missing: Vec<String> = entries(&self.bytes)
            .into_iter()
            .filter(|e| e.name != LOCK_PACKAGE && !built.contains(e))
            .map(|e| {
                let now: Vec<String> = built.iter().filter(|b| b.name == e.name).map(|b| b.version.clone()).collect();
                match now.as_slice() {
                    [] => format!("`{} {}` (dropped)", e.name, e.version),
                    _ if now.contains(&e.version) => format!("`{} {}` (from another source or checksum)", e.name, e.version),
                    _ => format!("`{} {}` (resolved to {})", e.name, e.version, now.join(", ")),
                }
            })
            .collect();
        if missing.is_empty() {
            return Ok(());
        }
        forget_resolution(&self.root);
        Err(format!(
            "error: the build would not compile the crates {LOCK_FILE} locks: {}\n  \
             note: cargo had to change the locked crates for this build; nothing was compiled\n  \
             hint: run the command again without --locked to resolve [native-deps] anew, review the {LOCK_FILE} diff, and commit it",
            missing.join(", ")
        ))
    }
}

fn settle_bytes(root: &Path, own: &[NativeDep], deps: &[NativeDep]) -> Result<Option<Vec<u8>>, String> {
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

fn resolve(root: &Path, manifest: &str, stored: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let dir = scratch_dir(root);
    std::fs::create_dir_all(&dir).map_err(|e| format!("failed to create {}: {e}", dir.display()))?;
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

fn stamp(manifest: &str, lock: &[u8]) -> String {
    format!(
        "{:016x}:{:016x}:{:016x}",
        super::hash64(manifest.as_bytes()),
        super::hash64(lock),
        super::hash64(super::crate_inputs::toolchain_identity().as_bytes())
    )
}

fn drift_text(stored: &[u8], resolved: &[u8]) -> String {
    let (before, after) = (entries(stored), entries(resolved));
    let mut changes: Vec<String> = after.iter().filter(|e| !before.contains(e)).map(|e| format!("+{} {}", e.name, e.version)).collect();
    changes.extend(before.iter().filter(|e| !after.contains(e)).map(|e| format!("-{} {}", e.name, e.version)));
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

#[derive(Debug, PartialEq)]
struct Entry {
    name: String,
    version: String,
    source: String,
    checksum: String,
}

fn entries(lock: &[u8]) -> Vec<Entry> {
    let Ok(value) = String::from_utf8_lossy(lock).parse::<toml::Table>() else { return Vec::new() };
    let Some(packages) = value.get("package").and_then(toml::Value::as_array) else { return Vec::new() };
    packages
        .iter()
        .filter_map(toml::Value::as_table)
        .map(|t| {
            let field = |k: &str| t.get(k).and_then(toml::Value::as_str).unwrap_or_default().to_string();
            Entry { name: field("name"), version: field("version"), source: field("source"), checksum: field("checksum") }
        })
        .collect()
}

fn scratch_dir(root: &Path) -> std::path::PathBuf {
    let root_key = std::fs::canonicalize(root).unwrap_or_else(|_| root.to_path_buf());
    super::build_dir::cache_base()
        .join("native-lock")
        .join(format!("{:016x}", super::hash64(root_key.to_string_lossy().as_bytes())))
}

fn forget_resolution(root: &Path) {
    let dir = scratch_dir(root);
    if let Ok(_flock) = super::build_dir::BuildDirLock::acquire(&dir) {
        let _ = std::fs::remove_file(dir.join("resolved"));
    }
}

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

    #[test]
    fn a_drifted_lock_is_refused_naming_what_would_change() {
        let lock_b = LOCK_A.replace("1.0.11", "1.0.15");
        let text = drift_text(LOCK_A.as_bytes(), lock_b.as_bytes());
        assert!(text.contains("+itoa 1.0.15") && text.contains("-itoa 1.0.11"), "{text}");
        assert!(text.contains("--locked writes no lock") && text.contains(LOCK_FILE), "{text}");
    }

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

    #[test]
    fn the_resolved_crate_holds_every_locked_crate() {
        let td = tempfile::TempDir::new().unwrap();
        let lock = NativeLock { root: td.path().to_path_buf(), bytes: LOCK_A.as_bytes().to_vec() };
        let check = |resolved: &str| {
            std::fs::write(td.path().join("Cargo.lock"), resolved).unwrap();
            lock.check_resolved(td.path())
        };
        let extra = "\n[[package]]\nname = \"flate2\"\nversion = \"1.0.30\"\nsource = \"registry+https://github.com/rust-lang/crates.io-index\"\nchecksum = \"cc\"\n";
        let root_moved = LOCK_A.replace("name = \"almide-native-deps\"", "name = \"almide-out\"");
        assert!(check(&format!("{root_moved}{extra}")).is_ok(), "a superset of the lock was refused");

        let text = check(&LOCK_A.replace("1.0.11", "1.0.15")).unwrap_err();
        assert!(text.contains("`itoa 1.0.11` (resolved to 1.0.15)") && text.contains(LOCK_FILE), "{text}");
        let text = check(&LOCK_A.replace("checksum = \"aa\"", "checksum = \"bb\"")).unwrap_err();
        assert!(text.contains("`itoa 1.0.11` (from another source or checksum)"), "{text}");
        let text = check("version = 4\n").unwrap_err();
        assert!(text.contains("`itoa 1.0.11` (dropped)"), "{text}");
    }
}
