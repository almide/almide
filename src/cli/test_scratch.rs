use std::path::{Path, PathBuf};

pub(crate) struct TestScratch {
    root: PathBuf,
    native_cache: PathBuf,
    keep: bool,
}

pub(crate) fn native_worker_cache() -> PathBuf {
    super::build_dir::cache_base().join("test").join("native")
}

impl TestScratch {
    pub(crate) fn new() -> Self {
        let scratch = Self::unswept();
        scratch.evict_stale_workers();
        scratch.bound_worker_bytes();
        scratch
    }

    fn unswept() -> Self {
        static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let nonce = {
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or(0);
            let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            super::hash64(format!("{}:{}:{}", std::process::id(), nanos, seq).as_bytes())
        };
        let root = super::build_dir::cache_base().join(format!("test-run-{}-{:016x}", std::process::id(), nonce));
        std::fs::create_dir_all(root.join("wasm")).ok();
        let native_cache = native_worker_cache();
        let keep = almide_base::env::flag("ALMIDE_KEEP_SCRATCH");
        TestScratch { root, native_cache, keep }
    }

    fn evict_stale_workers(&self) {
        if self.keep || !super::build_dir::sweep_due(&self.native_cache) {
            return;
        }
        let Some(cutoff) = std::time::SystemTime::now().checked_sub(super::build_dir::CACHE_MAX_AGE) else { return };
        let Ok(entries) = std::fs::read_dir(&self.native_cache) else { return };
        for entry in entries.flatten() {
            if !entry.file_type().map(|t| t.is_dir()).unwrap_or(false) {
                continue;
            }
            let dir = entry.path();
            if Self::is_empty_worker(&dir) || super::build_dir::used_since(&dir, cutoff) {
                continue;
            }
            super::build_dir::clear_build_dir_if_idle(&dir, || !super::build_dir::used_since(&dir, cutoff));
        }
        super::build_dir::stamp_sweep(&self.native_cache);
    }

    fn bound_worker_bytes(&self) {
        if self.keep {
            return;
        }
        if let Some(cap) = super::cache_bound::cache_max_bytes() {
            super::cache_bound::bound_worker_cache(&self.native_cache, cap);
        }
    }

    fn is_empty_worker(dir: &Path) -> bool {
        std::fs::read_dir(dir)
            .map(|rd| rd.flatten().all(|e| e.file_name() == super::build_dir::BUILD_LOCK_FILE))
            .unwrap_or(false)
    }

    pub(crate) fn wasm_module_path(&self, test_file: &str) -> PathBuf {
        self.root.join("wasm").join(format!("{}.wasm", Self::file_key(test_file)))
    }

    pub(crate) fn native_worker_dir(&self, test_file: &str) -> PathBuf {
        self.native_cache.join(Self::file_key(test_file))
    }

    pub(crate) fn native_merged_dir(&self, context: &str) -> PathBuf {
        let cwd = std::env::current_dir().ok().and_then(|d| std::fs::canonicalize(d).ok()).unwrap_or_default();
        let key = format!("{}\n{}", cwd.display(), context);
        self.native_cache.join(format!("run-{:016x}", super::hash64(key.as_bytes())))
    }

    pub(crate) fn native_program_cache(&self) -> PathBuf {
        self.native_cache.join("programs")
    }

    pub(crate) fn run_file(&self, name: &str) -> PathBuf {
        self.root.join(name)
    }

    fn file_key(test_file: &str) -> String {
        let path = Path::new(test_file);
        let abs = std::fs::canonicalize(path)
            .unwrap_or_else(|_| std::env::current_dir().map(|cwd| cwd.join(path)).unwrap_or_else(|_| path.to_path_buf()));
        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("test");
        format!("{}-{:016x}", stem, super::hash64(abs.to_string_lossy().as_bytes()))
    }

    pub(crate) fn finish(&self) {
        if self.keep {
            crate::err(&format!(
                "scratch kept (ALMIDE_KEEP_SCRATCH): {} (native build cache: {})",
                self.root.display(),
                self.native_cache.display()
            ));
        } else {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

impl Drop for TestScratch {
    fn drop(&mut self) {
        if !self.keep {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::TestScratch;

    #[test]
    fn same_name_different_directories_never_share_a_path() {
        let s = TestScratch::unswept();
        let a = s.wasm_module_path("a/x_test.almd");
        let b = s.wasm_module_path("b/x_test.almd");
        assert_ne!(a, b);
        assert_ne!(s.native_worker_dir("a/x_test.almd"), s.native_worker_dir("b/x_test.almd"));
        assert!(a.starts_with(s.root.join("wasm")));
        let t = TestScratch::unswept();
        assert_eq!(s.native_worker_dir("a/x_test.almd"), t.native_worker_dir("a/x_test.almd"));
        assert!(!s.native_worker_dir("a/x_test.almd").starts_with(&s.root));
    }

    #[test]
    fn two_runs_never_share_a_root() {
        let a = TestScratch::unswept();
        let b = TestScratch::unswept();
        assert_ne!(a.root, b.root);
        assert!(a.root.is_dir() && b.root.is_dir());
        let root = a.root.clone();
        a.finish();
        assert!(!root.exists());
    }
}
