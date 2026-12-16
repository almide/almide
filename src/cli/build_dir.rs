pub(crate) struct BuildDirLock {
    #[cfg(any(unix, windows))]
    _file: std::fs::File,
}

impl BuildDirLock {
    pub(crate) fn acquire(project_dir: &std::path::Path) -> Result<Self, String> {
        #[cfg(any(unix, windows))]
        {
            use fs2::FileExt;
            let lock_path = project_dir.join(BUILD_LOCK_FILE);
            let file = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(&lock_path)
                .map_err(|e| format!("Failed to open build lock {}: {}", lock_path.display(), e))?;
            if file.try_lock_exclusive().is_err() {
                let _notice = WaitNotice::start(&lock_path);
                file.lock_exclusive()
                    .map_err(|e| format!("Failed to acquire build lock: {}", e))?;
            }
            Ok(BuildDirLock { _file: file })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = project_dir;
            Ok(BuildDirLock {})
        }
    }

    pub(crate) fn try_acquire(project_dir: &std::path::Path) -> Option<Self> {
        #[cfg(any(unix, windows))]
        {
            use fs2::FileExt;
            let file = std::fs::OpenOptions::new()
                .create(true)
                .write(true)
                .truncate(false)
                .open(project_dir.join(BUILD_LOCK_FILE))
                .ok()?;
            file.try_lock_exclusive().ok()?;
            Some(BuildDirLock { _file: file })
        }
        #[cfg(not(any(unix, windows)))]
        {
            let _ = project_dir;
            Some(BuildDirLock {})
        }
    }
}

#[cfg(any(unix, windows))]
const WAIT_NOTICE_AFTER: std::time::Duration = std::time::Duration::from_secs(1);

#[cfg(any(unix, windows))]
struct WaitNotice {
    stop: Option<std::sync::mpsc::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

#[cfg(any(unix, windows))]
impl WaitNotice {
    fn start(lock_path: &std::path::Path) -> Self {
        if !crate::stderr_is_terminal() {
            return WaitNotice { stop: None, thread: None };
        }
        let text = wait_notice_text(lock_path);
        let (stop, stopped) = std::sync::mpsc::channel::<()>();
        let thread = std::thread::spawn(move || {
            if let Err(std::sync::mpsc::RecvTimeoutError::Timeout) = stopped.recv_timeout(WAIT_NOTICE_AFTER) {
                crate::err(&text);
            }
        });
        WaitNotice { stop: Some(stop), thread: Some(thread) }
    }
}

#[cfg(any(unix, windows))]
impl Drop for WaitNotice {
    fn drop(&mut self) {
        drop(self.stop.take());
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(any(unix, windows))]
fn wait_notice_text(lock_path: &std::path::Path) -> String {
    let dir = lock_path.parent().unwrap_or(lock_path);
    format!(
        "Waiting for another almide build to finish in {} (it holds {})",
        dir.display(),
        lock_path.display()
    )
}

pub(crate) fn shared_run_project_dir() -> std::path::PathBuf {
    match almide_base::env::var("ALMIDE_RUN_PROJECT_DIR") {
        Some(dir) => {
            let dir = std::path::PathBuf::from(dir);
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                let _ = std::fs::DirBuilder::new().recursive(true).mode(0o700).create(&dir);
            }
            #[cfg(unix)]
            if let Err(e) = owned_and_closed_to_writers(&dir) {
                crate::err(&format!("error: ALMIDE_RUN_PROJECT_DIR={}: {e}", dir.display()));
                std::process::exit(1);
            }
            dir
        }
        None => cache_base().join("run"),
    }
}

#[cfg(unix)]
fn owned_and_closed_to_writers(dir: &std::path::Path) -> Result<(), String> {
    use std::os::unix::fs::MetadataExt;
    let md = match std::fs::symlink_metadata(dir) {
        Ok(md) => md,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(format!("cannot read it: {e}")),
    };
    // SAFETY: geteuid has no preconditions and cannot fail.
    let uid = unsafe { libc::geteuid() };
    if !md.file_type().is_dir() {
        return Err("it is not a directory (a symlink or a file)".into());
    }
    if md.uid() != uid {
        return Err(format!("it is owned by uid {}, not by you (uid {uid}); another user could plant a binary that runs as you", md.uid()));
    }
    if md.mode() & 0o022 != 0 {
        return Err(format!("group or other users can write to it (mode {:o}); another user could plant a binary that runs as you", md.mode() & 0o777));
    }
    Ok(())
}

pub(crate) fn cache_base() -> std::path::PathBuf {
    static BASE: std::sync::OnceLock<Result<std::path::PathBuf, String>> = std::sync::OnceLock::new();
    match BASE.get_or_init(|| private_base_in(&std::env::temp_dir())) {
        Ok(dir) => dir.clone(),
        Err(e) => {
            crate::err(&format!("error: {e}"));
            std::process::exit(1);
        }
    }
}

pub(crate) fn private_path(name: &str) -> std::path::PathBuf {
    cache_base().join(name)
}

pub(crate) fn private_base_in(temp: &std::path::Path) -> Result<std::path::PathBuf, String> {
    #[cfg(unix)]
    {
        // SAFETY: geteuid has no preconditions and cannot fail.
        let uid = unsafe { libc::geteuid() };
        let dir = temp.join(format!("almide-{uid}"));
        ensure_private_dir(&dir, uid)?;
        Ok(dir)
    }
    #[cfg(not(unix))]
    {
        let dir = temp.join("almide");
        std::fs::create_dir_all(&dir).map_err(|e| format!("cannot create {}: {e}", dir.display()))?;
        Ok(dir)
    }
}

#[cfg(unix)]
pub(crate) fn ensure_private_dir(dir: &std::path::Path, uid: u32) -> Result<(), String> {
    use std::os::unix::fs::{DirBuilderExt, MetadataExt};
    match std::fs::DirBuilder::new().mode(0o700).create(dir) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
        Err(e) => return Err(format!("cannot create the build cache {}: {e}", dir.display())),
    }
    let md = std::fs::symlink_metadata(dir).map_err(|e| format!("cannot read the build cache {}: {e}", dir.display()))?;
    let refuse = |why: String| {
        Err(format!(
            "refusing the build cache {}: {why}. Another user may have created it to plant a binary that would run as you; remove it and run again",
            dir.display()
        ))
    };
    if !md.file_type().is_dir() {
        return refuse("it is not a directory (a symlink or a file)".into());
    }
    if md.uid() != uid {
        return refuse(format!("it is owned by uid {}, not by you (uid {uid})", md.uid()));
    }
    if md.mode() & 0o077 != 0 {
        return refuse(format!("group or other users can reach it (mode {:o})", md.mode() & 0o777));
    }
    Ok(())
}

pub(crate) const BUILD_LOCK_FILE: &str = ".almide-build.lock";

pub(crate) fn clear_build_dir(dir: &std::path::Path) -> Result<bool, String> {
    let _lock = BuildDirLock::acquire(dir)?;
    remove_build_dir_contents(dir)
}

pub(crate) fn clear_build_dir_if_idle(
    dir: &std::path::Path,
    still_stale: impl FnOnce() -> bool,
) -> bool {
    let Some(_lock) = BuildDirLock::try_acquire(dir) else { return false };
    if !still_stale() {
        return false;
    }
    remove_build_dir_contents(dir).unwrap_or(false)
}

fn remove_build_dir_contents(dir: &std::path::Path) -> Result<bool, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("Failed to read {}: {}", dir.display(), e))?;
    let mut removed = false;
    for entry in entries {
        let entry = entry.map_err(|e| format!("Failed to read {}: {}", dir.display(), e))?;
        if entry.file_name() == BUILD_LOCK_FILE {
            continue;
        }
        let path = entry.path();
        let is_dir = entry.file_type().map(|t| t.is_dir()).unwrap_or(false);
        let result = if is_dir { std::fs::remove_dir_all(&path) } else { std::fs::remove_file(&path) };
        result.map_err(|e| format!("Failed to remove {}: {}", path.display(), e))?;
        removed = true;
    }
    Ok(removed)
}

pub(crate) const CACHE_MAX_AGE: std::time::Duration = std::time::Duration::from_secs(7 * 24 * 60 * 60);

const SWEEP_INTERVAL: std::time::Duration = std::time::Duration::from_secs(24 * 60 * 60);

const EVICT_STAMP_FILE: &str = ".almide-evict-stamp";

pub(crate) fn sweep_due(root: &std::path::Path) -> bool {
    let stamp = root.join(EVICT_STAMP_FILE);
    match std::fs::metadata(&stamp).and_then(|m| m.modified()) {
        Ok(t) => std::time::SystemTime::now().duration_since(t).map(|since| since >= SWEEP_INTERVAL).unwrap_or(true),
        Err(_) => true,
    }
}

pub(crate) fn stamp_sweep(root: &std::path::Path) {
    let _ = std::fs::File::create(root.join(EVICT_STAMP_FILE));
}

pub(crate) const RTLIB_DIR_PREFIX: &str = "almide-rtlib-";

pub(crate) fn sweep_rtlib_cache(in_use: &std::path::Path) {
    let temp = cache_base();
    if let Some(cap) = super::cache_bound::cache_max_bytes() {
        super::cache_bound::bound_rtlib_dirs(&temp, in_use, cap);
    }
    if !sweep_due(&temp) {
        return;
    }
    let Some(cutoff) = std::time::SystemTime::now().checked_sub(CACHE_MAX_AGE) else { return };
    let Ok(entries) = std::fs::read_dir(&temp) else { return };
    for entry in entries.flatten() {
        if !entry.file_name().to_string_lossy().starts_with(RTLIB_DIR_PREFIX)
            || !entry.file_type().map(|t| t.is_dir()).unwrap_or(false)
        {
            continue;
        }
        let dir = entry.path();
        if dir == in_use || used_since(&dir, cutoff) {
            continue;
        }
        clear_build_dir_if_idle(&dir, || !used_since(&dir, cutoff));
    }
    stamp_sweep(&temp);
}

pub(crate) fn used_since(dir: &std::path::Path, cutoff: std::time::SystemTime) -> bool {
    let any_newer = |d: std::path::PathBuf| {
        std::fs::read_dir(d)
            .map(|rd| {
                rd.flatten().any(|e| {
                    e.file_type().map(|t| t.is_file()).unwrap_or(false)
                        && e.metadata().and_then(|m| m.modified()).map(|t| t > cutoff).unwrap_or(false)
                })
            })
            .unwrap_or(false)
    };
    any_newer(dir.to_path_buf())
        || any_newer(dir.join("target").join("debug"))
        || any_newer(dir.join("target").join("release"))
}

pub(crate) fn touch_used(path: &std::path::Path) {
    let mut opts = std::fs::OpenOptions::new();
    opts.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        const GENERIC_READ: u32 = 0x8000_0000;
        const FILE_WRITE_ATTRIBUTES: u32 = 0x0100;
        opts.access_mode(GENERIC_READ | FILE_WRITE_ATTRIBUTES);
    }
    if let Ok(file) = opts.open(path) {
        let _ = file.set_modified(std::time::SystemTime::now());
    }
}

pub(super) struct ProgramUnit {
    pub dir: std::path::PathBuf,
    pub newest: Option<std::time::SystemTime>,
    pub bytes: u64,
}

pub(super) fn program_units(profile_dir: &std::path::Path) -> Vec<ProgramUnit> {
    let Ok(units) = std::fs::read_dir(profile_dir.join("build").join("almide-out")) else { return Vec::new() };
    units
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| {
            let mut unit = ProgramUnit { dir: e.path(), newest: None, bytes: 0 };
            let mut pending = vec![e.path()];
            while let Some(dir) = pending.pop() {
                let Ok(entries) = std::fs::read_dir(dir) else { continue };
                for entry in entries.flatten() {
                    let Ok(meta) = entry.metadata() else { continue };
                    if meta.is_dir() {
                        pending.push(entry.path());
                    } else {
                        unit.bytes += meta.len();
                        unit.newest = unit.newest.max(meta.modified().ok());
                    }
                }
            }
            unit
        })
        .collect()
}

pub(super) fn evict_stale_artifacts(project_dir: &std::path::Path) {
    if !sweep_due(project_dir) {
        return;
    }
    let now = std::time::SystemTime::now();
    let is_stale = |meta: &std::fs::Metadata| {
        meta.modified().ok().and_then(|t| now.duration_since(t).ok()).is_some_and(|age| age > CACHE_MAX_AGE)
    };
    let sweep = |dir: &std::path::Path, prefix: &str| {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if !name.to_string_lossy().starts_with(prefix) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if meta.is_file() && is_stale(&meta) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    };
    for profile in ["debug", "release", "wasm"] {
        let dir = project_dir.join("target").join(profile);
        sweep(&dir, "almide-");
        sweep(&dir.join("deps"), "almide_out-");
        for unit in program_units(&dir) {
            if unit.newest.is_some_and(|t| now.duration_since(t).is_ok_and(|age| age > CACHE_MAX_AGE)) {
                let _ = std::fs::remove_dir_all(&unit.dir);
            }
        }
    }
    stamp_sweep(project_dir);
}
