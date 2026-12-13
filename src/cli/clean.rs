use crate::{project, err};
use super::incremental_cache_dir;

pub fn cmd_clean() {
    let mut cleaned = false;
    cleaned |= remove_cache_dir(&project::cache_dir(), "cache");
    cleaned |= remove_cache_dir(&incremental_cache_dir(), "incremental cache");
    cleaned |= remove_cache_dir(&std::path::PathBuf::from("target/compile"), "compile cache");
    for dir in [super::build_dir::shared_run_project_dir(), super::build_dir::cache_base().join("build-cdylib")] {
        if dir.is_dir() && clear_locked_dir(&dir, "build cache") {
            err(&format!("Cleaned {}", dir.display()));
            cleaned = true;
        }
    }
    let workers = super::test_scratch::native_worker_cache();
    let emptied = clear_locked_subdirs(&workers, |_| true, "test worker cache");
    if emptied > 0 {
        err(&format!("Cleaned {} ({} test worker dir(s))", workers.display(), emptied));
        cleaned = true;
    }
    let temp = super::build_dir::cache_base();
    let is_rtlib = |name: &str| name.starts_with(super::build_dir::RTLIB_DIR_PREFIX);
    let rtlibs = clear_locked_subdirs(&temp, is_rtlib, "runtime rlib cache");
    if rtlibs > 0 {
        err(&format!(
            "Cleaned {}/{}* ({} runtime rlib dir(s))",
            temp.display(),
            super::build_dir::RTLIB_DIR_PREFIX,
            rtlibs
        ));
        cleaned = true;
    }
    if !cleaned {
        err(&format!("No cache to clean"));
    }
}

fn remove_cache_dir(dir: &std::path::Path, what: &str) -> bool {
    if !dir.exists() {
        return false;
    }
    std::fs::remove_dir_all(dir)
        .unwrap_or_else(|e| { err(&format!("Failed to clean {}: {}", what, e)); std::process::exit(1); });
    err(&format!("Cleaned {}", dir.display()));
    true
}

fn clear_locked_dir(dir: &std::path::Path, what: &str) -> bool {
    match super::build_dir::clear_build_dir(dir) {
        Ok(cleared) => cleared,
        Err(e) => {
            err(&format!("Failed to clean {}: {}", what, e));
            std::process::exit(1);
        }
    }
}

fn clear_locked_subdirs(parent: &std::path::Path, keep: impl Fn(&str) -> bool, what: &str) -> usize {
    let Ok(entries) = std::fs::read_dir(parent) else {
        return 0;
    };
    entries
        .flatten()
        .filter(|entry| keep(&entry.file_name().to_string_lossy()))
        .filter(|entry| entry.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter(|entry| clear_locked_dir(&entry.path(), what))
        .count()
}
