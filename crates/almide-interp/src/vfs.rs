//! The sandboxed fs floor (#1218): an in-memory overlay per interpreter.
//!
//! The backend legs run as CHILD PROCESSES (harness tempdir; wasmtime with a
//! preopen), so their fs effects are isolated per run. The interp runs
//! IN-PROCESS, and `cargo test` runs the ledger and voting gates in parallel
//! threads — a real-`std::fs` floor would have two threads racing the same
//! fixture's writes in one shared cwd (`chdir` is process-global, no help).
//! So: WRITES land in this overlay, never on disk; READS consult the overlay
//! first and fall back to the REAL filesystem read-only — a fixture observes
//! its own writes plus the host truth, which is exactly what the other two
//! legs observe. Deterministic, race-free, grep-provably write-free
//! (`std::fs::` appears here only in read forms).
//!
//! Error strings mirror the native runtime's `io_err` (= `Display` of
//! `std::io::Error`, `runtime/rs/src/fs.rs`); overlay-synthesized errors read
//! `almide_base::fs_errno` (#2206), the one table every leg spells from,
//! pinned against the host's `Display` by its own test; a host error goes
//! through the same classifier native's does (`fs_io_error_text`, C-273), so
//! ENOTEMPTY / ENAMETOOLONG / EXDEV read their errno-free text here too.

use std::collections::HashMap;

pub(crate) enum VfsEntry {
    /// The file's BYTES — not a String: `fs.write_bytes` lands raw bytes
    /// (a latin1 line, a truncated sequence) and the text read must then
    /// answer the backends' InvalidData error, not silently re-encode.
    File(Vec<u8>),
    Dir,
}

pub(crate) type Vfs = HashMap<String, VfsEntry>;

fn parent_of(path: &str) -> Option<&str> {
    path.rsplit_once('/').map(|(p, _)| p).filter(|p| !p.is_empty())
}

/// Overlay-key normalization: `.` segments and doubled slashes collapse, so
/// `/tmp/./x` and `/tmp/x` name the SAME entry — the exact identity C-042's
/// fixture pins (`fs.write_text(path)` then `fs.read_text` through the
/// `./`-normalized spelling of the same path; the wasm leg's `$path_norm`
/// makes the same collapse). Without this the read misses the overlay and
/// falls back to the real fs — where a leftover from another leg's earlier
/// run answers with stale bytes (measured: the voting gate caught exactly
/// that). `..` is deliberately NOT resolved: none of the legs' contracts pin
/// it, and a wrong collapse would be a wrong vote.
pub(crate) fn normalize(path: &str) -> String {
    let absolute = path.starts_with('/');
    let joined = path
        .split('/')
        .filter(|seg| !seg.is_empty() && *seg != ".")
        .collect::<Vec<_>>()
        .join("/");
    if absolute {
        format!("/{joined}")
    } else {
        joined
    }
}

const ENOENT: &str = almide_base::fs_errno::ENOENT.text;
const ENOTEMPTY: &str = almide_base::fs_errno::FS_ENOTEMPTY.text;
const ENAMETOOLONG: &str = almide_base::fs_errno::FS_ENAMETOOLONG.text;

/// NAME_MAX on every compared host (linux and macos): a longer component is
/// the host's ENAMETOOLONG, which an overlay write must refuse alike rather
/// than store a name the host could never hold.
const NAME_MAX: usize = 255;

fn name_too_long(path: &str) -> bool {
    path.split('/').any(|c| c.len() > NAME_MAX)
}

/// A host error's text, classified exactly as the native runtime's.
fn host_err(e: std::io::Error) -> String {
    almide_base::fs_errno::fs_io_error_text(&e)
}

/// The real-fs fallback read: native's bounded reader (#4201) — a regular
/// file only, at most `FS_READ_MAX_BYTES` — so a fixture naming `/dev/zero`
/// or a FIFO answers native's err instead of hanging the in-process leg.
fn host_read(path: &str) -> std::io::Result<Vec<u8>> {
    almide_base::fs_errno::fs_read_bounded_path(std::path::Path::new(path), almide_base::fs_errno::FS_READ_MAX_BYTES)
}

/// `prim.read_text_file` — overlay first, then a READ-ONLY real-fs fallback.
pub(crate) fn read_text(vfs: &Vfs, path: &str) -> Result<String, String> {
    let path = &normalize(path);
    match vfs.get(path.as_str()) {
        // The exact `std::fs::read_to_string` InvalidData Display the native
        // runtime's `io_err` forwards (and the wasm text floor spells, #1506).
        Some(VfsEntry::File(content)) => String::from_utf8(content.clone())
            .map_err(|_| almide_base::fs_errno::INVALID_UTF8_TEXT.to_string()),
        Some(VfsEntry::Dir) => Err(EISDIR.to_string()),
        None => host_read(path).and_then(almide_base::fs_errno::fs_read_bounded_text).map_err(host_err),
    }
}

/// `prim.write_text_file` — into the overlay only. The parent must exist
/// (overlay dir, or a real directory), the same precondition `std::fs::write`
/// enforces natively.
/// The content is BYTES: what `prim.write_text_file` really carries once a
/// stdlib body has filled an `alloc_str` block byte by byte
/// (`fs.write_bytes`) — a String arrives as its UTF-8.
pub(crate) fn write_bytes(vfs: &mut Vfs, path: &str, content: &[u8]) -> Result<(), String> {
    let path = &normalize(path);
    if name_too_long(path) {
        return Err(ENAMETOOLONG.to_string());
    }
    if matches!(vfs.get(path.as_str()), Some(VfsEntry::Dir)) {
        return Err(EISDIR.to_string());
    }
    if ancestor_is_file(vfs, path) {
        return Err(ENOTDIR.to_string());
    }
    if let Some(parent) = parent_of(path) {
        let in_overlay = matches!(vfs.get(parent), Some(VfsEntry::Dir));
        if !in_overlay && !std::path::Path::new(parent).is_dir() {
            return Err(ENOENT.to_string());
        }
    }
    vfs.insert(path.to_string(), VfsEntry::File(content.to_vec()));
    Ok(())
}

/// `fs.append_bytes` (#4382): `data` after what the file holds — the overlay's
/// content, else the real file's (read-only), else nothing (native's O_CREAT).
/// A directory is native's EISDIR from the open; every other precondition is
/// [`write_bytes`]'s, which stores the result in the overlay.
pub(crate) fn append_bytes(vfs: &mut Vfs, path: &str, data: &[u8]) -> Result<(), String> {
    let key = normalize(path);
    let host = std::path::Path::new(key.as_str());
    let mut content = match vfs.get(key.as_str()) {
        Some(VfsEntry::File(content)) => content.clone(),
        Some(VfsEntry::Dir) => return Err(EISDIR.to_string()),
        None if host.is_dir() => return Err(EISDIR.to_string()),
        None if host.is_file() => host_read(&key).map_err(host_err)?,
        None => Vec::new(),
    };
    content.extend_from_slice(data);
    write_bytes(vfs, path, &content)
}

/// A path component ABOVE `path` that is a file — in the overlay or on the
/// real filesystem: every write-side floor answers the native ENOTDIR for
/// it (`std::fs::write` / `create_dir_all` through a plain file), before any
/// "parent missing" verdict.
fn ancestor_is_file(vfs: &Vfs, path: &str) -> bool {
    let mut p = path;
    while let Some(parent) = parent_of(p) {
        if matches!(vfs.get(parent), Some(VfsEntry::File(_)))
            || std::path::Path::new(parent).is_file()
        {
            return true;
        }
        p = parent;
    }
    false
}

/// `prim.make_dir` — `create_dir_all` semantics: every ancestor becomes a dir,
/// an existing dir is Ok, an existing FILE at the path is the EEXIST error.
pub(crate) fn make_dir(vfs: &mut Vfs, path: &str) -> Result<(), String> {
    let path = &normalize(path);
    if name_too_long(path) {
        return Err(ENAMETOOLONG.to_string());
    }
    if matches!(vfs.get(path.as_str()), Some(VfsEntry::File(_))) {
        return Err(almide_base::fs_errno::EEXIST.text.to_string());
    }
    if ancestor_is_file(vfs, path) {
        return Err(ENOTDIR.to_string());
    }
    let mut p = path.as_str();
    loop {
        vfs.insert(p.to_string(), VfsEntry::Dir);
        match parent_of(p) {
            Some(pp) => p = pp,
            None => break,
        }
    }
    Ok(())
}

/// `prim.path_exists` — overlay hit, or the real filesystem (read-only).
pub(crate) fn exists(vfs: &Vfs, path: &str) -> bool {
    let norm = normalize(path);
    vfs.contains_key(&norm) || std::path::Path::new(path).exists()
}

/// `prim.remove_all` — removes an overlay subtree. A path that exists ONLY on
/// the real filesystem is `Err(Unsupported)`-shaped at the caller (the overlay
/// is read-only toward the host; silently "succeeding" without removing would
/// be a wrong vote), and a path that exists nowhere is the native ENOENT.
pub(crate) enum RemoveOutcome {
    Removed,
    HostOnly,
    Missing,
}

pub(crate) fn remove_all(vfs: &mut Vfs, path: &str) -> RemoveOutcome {
    let path = &normalize(path);
    let sub_prefix = format!("{path}/");
    let keys: Vec<String> = vfs
        .keys()
        .filter(|k| k == &path || k.starts_with(&sub_prefix))
        .cloned()
        .collect();
    if keys.is_empty() {
        return if std::path::Path::new(path).exists() {
            RemoveOutcome::HostOnly
        } else {
            RemoveOutcome::Missing
        };
    }
    for k in keys {
        vfs.remove(&k);
    }
    RemoveOutcome::Removed
}

const ENOTDIR: &str = almide_base::fs_errno::ENOTDIR.text;
const EISDIR: &str = almide_base::fs_errno::EISDIR.text;

/// `prim.read_bytes_file` — the bytes floor: the overlay's bytes as they
/// were written, else a read-only real-fs `std::fs::read`.
pub(crate) fn read_bytes(vfs: &Vfs, path: &str) -> Result<Vec<u8>, String> {
    let path = &normalize(path);
    match vfs.get(path.as_str()) {
        Some(VfsEntry::File(content)) => Ok(content.clone()),
        Some(VfsEntry::Dir) => Err(EISDIR.to_string()),
        None => host_read(path).map_err(host_err),
    }
}

/// `prim.path_filestat` — the three WASI filestat fields the stdlib bodies
/// read back (`filetype@16`: 3 = directory, 4 = regular file; `size@32`;
/// `mtim@48` in nanoseconds), or `None` for a path that exists nowhere. An
/// overlay entry stamps the CURRENT time: the backend legs write real files
/// and stat them in the same run, so "now" is the faithful reading of the
/// field they see (a fixture can only assert its shape, never its value).
pub(crate) fn stat(vfs: &Vfs, path: &str) -> Option<FileStatOf> {
    stat_with(vfs, path, true)
}

/// `prim.path_filestat_nofollow` — the same query without following a
/// symlink at the leaf (filetype 7 = symbolic link on the real fs; the
/// overlay holds no symlinks, so its answer is `stat`'s).
pub(crate) fn stat_nofollow(vfs: &Vfs, path: &str) -> Option<FileStatOf> {
    stat_with(vfs, path, false)
}

/// Why [`stat`] answered `None`, in the text the native leg's `fs.stat`
/// prints after its call head (#4996): ENOTDIR for a path under a FILE the
/// overlay holds (the host never saw that file, so its own answer would be
/// ENOENT), the host's classified error otherwise.
pub(crate) fn stat_err(vfs: &Vfs, path: &str) -> String {
    if ancestor_is_file(vfs, &normalize(path)) {
        return ENOTDIR.to_string();
    }
    match std::fs::metadata(path) {
        Err(e) => host_err(e),
        Ok(_) => ENOENT.to_string(),
    }
}

/// One stat: the WASI filetype, the size, the content's change time in
/// nanoseconds, then the identity (#5133): the device, the inode and the
/// metadata's change time in nanoseconds (0 for an overlay entry, which has
/// none, and on a platform without them).
pub(crate) struct FileStatOf {
    pub ftype: u8,
    pub size: u64,
    pub mtime_ns: i64,
    pub dev: i64,
    pub ino: i64,
    pub ctime_ns: i64,
}

fn stat_with(vfs: &Vfs, path: &str, follow: bool) -> Option<FileStatOf> {
    let norm = normalize(path);
    let now_ns = || {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos() as i64)
            .unwrap_or(0)
    };
    match vfs.get(norm.as_str()) {
        Some(VfsEntry::File(content)) => Some(FileStatOf { ftype: 4, size: content.len() as u64, mtime_ns: now_ns(), dev: 0, ino: 0, ctime_ns: 0 }),
        Some(VfsEntry::Dir) => Some(FileStatOf { ftype: 3, size: 0, mtime_ns: now_ns(), dev: 0, ino: 0, ctime_ns: 0 }),
        None => {
            let md = if follow {
                std::fs::metadata(path).ok()?
            } else {
                std::fs::symlink_metadata(path).ok()?
            };
            let ftype = if md.file_type().is_symlink() {
                7
            } else if md.is_dir() {
                3
            } else if md.is_file() {
                4
            } else {
                0
            };
            let mtime = md
                .modified()
                .ok()
                .and_then(|m| m.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_nanos() as i64)
                .unwrap_or(0);
            #[cfg(unix)]
            let (dev, ino, ctime_ns) = {
                use std::os::unix::fs::MetadataExt as _;
                (md.dev() as i64, md.ino() as i64, md.ctime().saturating_mul(1_000_000_000).saturating_add(md.ctime_nsec()))
            };
            #[cfg(not(unix))]
            let (dev, ino, ctime_ns) = (0i64, 0i64, 0i64);
            Some(FileStatOf { ftype, size: md.len(), mtime_ns: mtime, dev, ino, ctime_ns })
        }
    }
}

/// `prim.read_dir` — the sorted names under `path`: the overlay's direct
/// children (a file or a dir written under it) merged with the real
/// directory's entries when one exists there, `names.sort()`ed like native
/// `almide_rt_fs_list_dir` (the wasm leg sorts the same way). A missing path
/// is the native ENOENT, a file the native ENOTDIR.
pub(crate) fn read_dir(vfs: &Vfs, path: &str) -> Result<Vec<String>, String> {
    let norm = normalize(path);
    let overlay_dir = matches!(vfs.get(norm.as_str()), Some(VfsEntry::Dir));
    if matches!(vfs.get(norm.as_str()), Some(VfsEntry::File(_))) {
        return Err(ENOTDIR.to_string());
    }
    let real = std::path::Path::new(path);
    let mut names: Vec<String> = Vec::new();
    if real.is_dir() {
        let entries = std::fs::read_dir(path).map_err(host_err)?;
        for entry in entries {
            let e = entry.map_err(host_err)?;
            names.push(e.file_name().to_string_lossy().to_string());
        }
    } else if !overlay_dir {
        return Err(if real.exists() { ENOTDIR.to_string() } else { ENOENT.to_string() });
    }
    let prefix = format!("{norm}/");
    for k in vfs.keys() {
        if let Some(rest) = k.strip_prefix(&prefix) {
            let child = rest.split('/').next().unwrap_or(rest).to_string();
            if !child.is_empty() && !names.contains(&child) {
                names.push(child);
            }
        }
    }
    names.sort();
    Ok(names)
}

/// `prim.rename` over the overlay. `HostOnly` is the source that exists only
/// on the real filesystem — the overlay is read-only toward the host, and a
/// rename that "succeeded" without moving anything would be a wrong vote,
/// so the caller abstains. A missing source is the native ENOENT; a
/// destination whose parent exists nowhere is ENOENT too (`std::fs::rename`
/// does not create directories); an existing destination file is replaced,
/// as on both legs. A directory renamed onto a NON-EMPTY directory is the
/// host's ENOTEMPTY (an empty one is replaced), and a component past
/// NAME_MAX its ENAMETOOLONG, both in their classified text (C-273).
pub(crate) enum RenameOutcome {
    Renamed,
    HostOnly,
    Failed(String),
}

pub(crate) fn rename(vfs: &mut Vfs, src: &str, dst: &str) -> RenameOutcome {
    let src = normalize(src);
    let dst = normalize(dst);
    if name_too_long(&src) || name_too_long(&dst) {
        return RenameOutcome::Failed(ENAMETOOLONG.to_string());
    }
    let sub_prefix = format!("{src}/");
    let keys: Vec<String> = vfs
        .keys()
        .filter(|k| **k == src || k.starts_with(&sub_prefix))
        .cloned()
        .collect();
    if keys.is_empty() {
        return if std::path::Path::new(&src).exists() {
            RenameOutcome::HostOnly
        } else {
            RenameOutcome::Failed(ENOENT.to_string())
        };
    }
    if let Some(parent) = parent_of(&dst) {
        let in_overlay = matches!(vfs.get(parent), Some(VfsEntry::Dir));
        if !in_overlay && !std::path::Path::new(parent).is_dir() {
            return RenameOutcome::Failed(ENOENT.to_string());
        }
    }
    if matches!(vfs.get(&src), Some(VfsEntry::Dir)) && dir_has_entries(vfs, &dst) {
        return RenameOutcome::Failed(ENOTEMPTY.to_string());
    }
    let moved: Vec<(String, VfsEntry)> = keys
        .into_iter()
        .filter_map(|k| {
            let entry = vfs.remove(&k)?;
            let tail = &k[src.len()..];
            Some((format!("{dst}{tail}"), entry))
        })
        .collect();
    for (k, e) in moved {
        vfs.insert(k, e);
    }
    RenameOutcome::Renamed
}

/// `dst` is a directory with at least one entry, in the overlay or on the
/// real filesystem (a read-only probe).
fn dir_has_entries(vfs: &Vfs, dst: &str) -> bool {
    let prefix = format!("{dst}/");
    vfs.keys().any(|k| k.starts_with(&prefix))
        || std::fs::read_dir(dst).is_ok_and(|mut it| it.next().is_some())
}

#[cfg(test)]
mod append_tests {
    use super::*;

    #[test]
    fn append_bytes_lands_after_the_content_and_refuses_a_directory() {
        let mut vfs = Vfs::new();
        let dir = std::env::temp_dir().join("almide-vfs-append-test");
        let dir = dir.to_str().unwrap().to_string();
        vfs.insert(normalize(&dir), VfsEntry::Dir);
        let f = format!("{dir}/f.bin");
        append_bytes(&mut vfs, &f, &[1, 2]).unwrap();
        append_bytes(&mut vfs, &f, &[]).unwrap();
        append_bytes(&mut vfs, &f, &[255]).unwrap();
        assert_eq!(read_bytes(&vfs, &f).unwrap(), vec![1, 2, 255]);
        assert_eq!(append_bytes(&mut vfs, &dir, &[1]), Err(EISDIR.to_string()));
        assert_eq!(append_bytes(&mut vfs, &format!("{dir}/no/f"), &[1]), Err(ENOENT.to_string()));
    }
}
