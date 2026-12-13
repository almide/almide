use sha2::{Digest, Sha256};

const MAGIC: &str = "almide-wasm-run-cache 1";

pub(super) fn entry_path(
    file: &str,
    source_text: &str,
    resolved: &crate::resolve::ResolvedModules,
    dep_paths: &[(crate::project::PkgId, std::path::PathBuf)],
    verified: bool,
    certifying: bool,
) -> Option<std::path::PathBuf> {
    if almide_base::env::flag("ALMIDE_VERIFIED_DEBUG") {
        return None;
    }
    let mut h = Sha256::new();
    let mut field = |label: &str, value: &[u8]| {
        h.update(label.as_bytes());
        h.update((value.len() as u64).to_le_bytes());
        h.update(value);
    };
    field("magic", MAGIC.as_bytes());
    field("compiler", compiler_identity().as_bytes());
    field("verified", &[verified as u8]);
    let judge = if certifying { super::verify::verifier_identity() } else { String::new() };
    field("judged-by", judge.as_bytes());
    let cwd = std::env::current_dir().map(|d| d.to_string_lossy().into_owned()).unwrap_or_default();
    field("cwd", cwd.as_bytes());
    field("entry", file.as_bytes());
    field("entry-source", source_text.as_bytes());
    let mut sources: Vec<(&String, &(String, String))> = resolved.sources.iter().collect();
    sources.sort_by(|a, b| a.0.cmp(b.0));
    for (name, (path, text)) in sources {
        field("module", name.as_bytes());
        field("module-path", path.as_bytes());
        field("module-source", text.as_bytes());
    }
    let mut names: Vec<&str> = resolved.modules.iter().map(|(n, ..)| n.as_str()).collect();
    names.sort_unstable();
    field("module-set", names.join(",").as_bytes());
    for (pkg, dir) in dep_paths {
        field("dep", format!("{pkg:?}={}", dir.display()).as_bytes());
    }
    let mut vars = super::crate_inputs::env_pairs(|k| k.starts_with("ALMIDE_"));
    vars.sort();
    for (k, v) in vars {
        field("env", format!("{k}={v}").as_bytes());
    }
    field("places", almide::lower::place_guard::fingerprint().as_bytes());
    field("left-out", almide::wasm_leg::left_out().join("\n").as_bytes());
    let digest: String = h.finalize().iter().take(16).map(|b| format!("{b:02x}")).collect();
    Some(super::build_dir::shared_run_project_dir().join("target").join("wasm").join(format!("almide-{digest}")))
}

pub(super) fn lookup(entry: &std::path::Path) -> Option<(Vec<u8>, Vec<i32>)> {
    if !super::run::cached_binary_intact(entry) {
        return None;
    }
    let raw = std::fs::read(entry).ok()?;
    let decoded = decode(&raw)?;
    super::build_dir::touch_used(entry);
    super::build_dir::touch_used(&super::run::binary_digest_path(entry));
    Some(decoded)
}

pub(super) fn store(entry: &std::path::Path, bytes: &[u8], host_ops: &[i32]) {
    let Some(dir) = entry.parent() else { return };
    if std::fs::create_dir_all(dir).is_err() {
        return;
    }
    let project_dir = super::build_dir::shared_run_project_dir();
    if let Some(_lock) = super::build_dir::BuildDirLock::try_acquire(&project_dir) {
        super::build_dir::evict_stale_artifacts(&project_dir);
        if let Some(cap) = super::cache_bound::cache_max_bytes() {
            super::cache_bound::bound_build_artifacts(&project_dir, cap);
        }
    }
    let staged = entry.with_extension(format!("stage-{}", std::process::id()));
    if std::fs::write(&staged, encode(bytes, host_ops)).is_err() {
        let _ = std::fs::remove_file(&staged);
        return;
    }
    if std::fs::rename(&staged, entry).is_err() {
        let _ = std::fs::remove_file(&staged);
        return;
    }
    let _ = super::run::record_binary_digest(entry);
}

static JUDGED_PENDING: std::sync::Mutex<Option<(std::path::PathBuf, Vec<u8>, Vec<i32>)>> = std::sync::Mutex::new(None);
static JUDGED_HIT: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub(super) fn store_once_judged(entry: &std::path::Path, bytes: &[u8], host_ops: &[i32]) {
    *JUDGED_PENDING.lock().unwrap_or_else(|p| p.into_inner()) = Some((entry.to_path_buf(), bytes.to_vec(), host_ops.to_vec()));
}

pub(super) fn note_judged_hit() {
    JUDGED_HIT.store(true, std::sync::atomic::Ordering::SeqCst);
}

pub(super) fn reset_judged() {
    JUDGED_HIT.store(false, std::sync::atomic::Ordering::SeqCst);
    *JUDGED_PENDING.lock().unwrap_or_else(|p| p.into_inner()) = None;
}

pub(super) fn took_judged_hit() -> bool {
    JUDGED_HIT.swap(false, std::sync::atomic::Ordering::SeqCst)
}

pub(super) fn commit_judged() {
    if let Some((entry, bytes, ops)) = JUDGED_PENDING.lock().unwrap_or_else(|p| p.into_inner()).take() {
        store(&entry, &bytes, &ops);
    }
}

fn compiler_identity() -> String {
    let exe = std::env::current_exe().ok();
    let meta = exe.as_ref().and_then(|p| std::fs::metadata(p).ok());
    let mtime = meta
        .as_ref()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_nanos());
    format!(
        "{}|{}|{}|{}",
        env!("ALMIDE_VERSION_LINE"),
        exe.map(|p| p.display().to_string()).unwrap_or_default(),
        meta.map_or(0, |m| m.len()),
        mtime
    )
}

fn encode(bytes: &[u8], host_ops: &[i32]) -> Vec<u8> {
    let ops = host_ops.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
    let mut out = format!("{MAGIC}\n{ops}\n").into_bytes();
    out.extend_from_slice(bytes);
    out
}

fn decode(raw: &[u8]) -> Option<(Vec<u8>, Vec<i32>)> {
    let rest = raw.strip_prefix(format!("{MAGIC}\n").as_bytes())?;
    let nl = rest.iter().position(|&b| b == b'\n')?;
    let ops_line = std::str::from_utf8(&rest[..nl]).ok()?;
    let ops = if ops_line.is_empty() {
        Vec::new()
    } else {
        ops_line.split(',').map(|s| s.parse().ok()).collect::<Option<Vec<i32>>>()?
    };
    Some((rest[nl + 1..].to_vec(), ops))
}

#[cfg(test)]
mod tests {
    use super::{decode, encode};

    #[test]
    fn an_entry_round_trips() {
        let bytes = b"\0asm\x01\0\0\0\n\nbody".to_vec();
        for ops in [vec![], vec![3], vec![1, -2, 40]] {
            assert_eq!(decode(&encode(&bytes, &ops)), Some((bytes.clone(), ops.clone())));
        }
    }

    #[test]
    fn a_foreign_file_is_not_an_entry() {
        assert_eq!(decode(b"\0asm\x01\0\0\0"), None);
        assert_eq!(decode(b"almide-wasm-run-cache 1\nx\n"), None);
    }
}
