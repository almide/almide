use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

pub(crate) const DEFAULT_CACHE_MAX_BYTES: u64 = 4 << 30;

pub(crate) const EVICT_GRACE: Duration = Duration::from_secs(120);

const SIZE_SWEEP_INTERVAL: Duration = Duration::from_secs(60);

const SIZE_STAMP_FILE: &str = ".almide-size-stamp";

pub(crate) fn cache_max_bytes() -> Option<u64> {
    match almide_base::env::var("ALMIDE_CACHE_MAX_BYTES") {
        None => Some(DEFAULT_CACHE_MAX_BYTES),
        Some(v) => parse_size(&v).unwrap_or_else(|| {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| crate::err(&format!(
                "ALMIDE_CACHE_MAX_BYTES={v:?} is not a size (e.g. `4G`, `512M`, `1073741824`, or `off`); using the default 4G"
            )));
            Some(DEFAULT_CACHE_MAX_BYTES)
        }),
    }
}

pub(crate) fn parse_size(s: &str) -> Option<Option<u64>> {
    let s = s.trim();
    if s.eq_ignore_ascii_case("off") {
        return Some(None);
    }
    let lower = s.to_ascii_lowercase();
    let body = lower.strip_suffix("ib").or_else(|| lower.strip_suffix('b')).unwrap_or(&lower);
    let (digits, shift) = match body.chars().last()? {
        'k' => (&body[..body.len() - 1], 10),
        'm' => (&body[..body.len() - 1], 20),
        'g' => (&body[..body.len() - 1], 30),
        't' => (&body[..body.len() - 1], 40),
        _ => (body, 0),
    };
    let n: u64 = digits.trim().parse().ok()?;
    let bytes = n.checked_shl(shift).filter(|b| b >> shift == n)?;
    Some(if bytes == 0 { None } else { Some(bytes) })
}

fn claim_size_sweep(root: &Path) -> bool {
    claim_size_sweep_by(&root.join(SIZE_STAMP_FILE))
}

fn claim_size_sweep_by(stamp: &Path) -> bool {
    let due = match std::fs::metadata(stamp).and_then(|m| m.modified()) {
        Ok(t) => SystemTime::now().duration_since(t).map(|since| since >= SIZE_SWEEP_INTERVAL).unwrap_or(true),
        Err(_) => true,
    };
    if due {
        let _ = std::fs::File::create(stamp);
    }
    due
}

const RTLIB_SIZE_STAMP_FILE: &str = ".almide-rtlib-size-stamp";

pub(crate) fn bound_rtlib_dirs(temp: &Path, in_use: &Path, cap: u64) -> usize {
    if !claim_size_sweep_by(&temp.join(RTLIB_SIZE_STAMP_FILE)) {
        return 0;
    }
    bound_rtlib_dirs_now(temp, in_use, cap, SystemTime::now())
}

pub(crate) fn bound_rtlib_dirs_now(temp: &Path, in_use: &Path, cap: u64, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(temp) else { return 0 };
    let dirs: Vec<(PathBuf, SystemTime, u64)> = entries
        .flatten()
        .filter(|e| e.file_name().to_string_lossy().starts_with(super::build_dir::RTLIB_DIR_PREFIX))
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let dir = e.path();
            let used = last_used(&dir)?;
            let bytes = dir_bytes(&dir);
            Some((dir, used, bytes))
        })
        .collect();
    let mut emptied = 0;
    for dir in lru_victims(&dirs, cap, now, EVICT_GRACE) {
        if dir == in_use {
            continue;
        }
        let seen = dirs.iter().find(|(d, ..)| *d == dir).map(|(_, used, _)| *used);
        if super::build_dir::clear_build_dir_if_idle(&dir, || last_used(&dir) <= seen) {
            emptied += 1;
        }
    }
    emptied
}

pub(crate) fn lru_victims<K: Clone>(
    entries: &[(K, SystemTime, u64)],
    cap: u64,
    now: SystemTime,
    grace: Duration,
) -> Vec<K> {
    let mut total: u64 = entries.iter().map(|(_, _, b)| *b).sum();
    if total <= cap {
        return Vec::new();
    }
    let mut order: Vec<&(K, SystemTime, u64)> = entries.iter().collect();
    order.sort_by_key(|(_, used, _)| *used);
    let mut victims = Vec::new();
    for (key, used, bytes) in order {
        if total <= cap {
            break;
        }
        let recent = now.duration_since(*used).map(|age| age < grace).unwrap_or(true);
        if recent {
            break;
        }
        victims.push(key.clone());
        total = total.saturating_sub(*bytes);
    }
    victims
}

pub(crate) fn dir_bytes(dir: &Path) -> u64 {
    let Ok(entries) = std::fs::read_dir(dir) else { return 0 };
    entries
        .flatten()
        .map(|e| match e.file_type() {
            Ok(t) if t.is_dir() => dir_bytes(&e.path()),
            Ok(t) if t.is_file() => e.metadata().map(|m| m.len()).unwrap_or(0),
            _ => 0,
        })
        .sum()
}

pub(crate) fn last_used(dir: &Path) -> Option<SystemTime> {
    [dir.to_path_buf(), dir.join("target").join("debug"), dir.join("target").join("release")]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(|rd| rd.flatten())
        .filter(|e| e.file_type().map(|t| t.is_file()).unwrap_or(false))
        .filter(|e| e.file_name() != super::build_dir::BUILD_LOCK_FILE)
        .filter_map(|e| e.metadata().and_then(|m| m.modified()).ok())
        .max()
}

pub(crate) fn bound_worker_cache(root: &Path, cap: u64) -> usize {
    if !claim_size_sweep(root) {
        return 0;
    }
    bound_worker_cache_now(root, cap, SystemTime::now())
}

pub(crate) fn bound_worker_cache_now(root: &Path, cap: u64, now: SystemTime) -> usize {
    let Ok(entries) = std::fs::read_dir(root) else { return 0 };
    let workers: Vec<(PathBuf, SystemTime, u64)> = entries
        .flatten()
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .filter_map(|e| {
            let dir = e.path();
            let used = last_used(&dir)?;
            let bytes = dir_bytes(&dir);
            Some((dir, used, bytes))
        })
        .collect();
    let mut emptied = 0;
    for dir in lru_victims(&workers, cap, now, EVICT_GRACE) {
        let seen = workers.iter().find(|(d, ..)| *d == dir).map(|(_, used, _)| *used);
        if super::build_dir::clear_build_dir_if_idle(&dir, || last_used(&dir) <= seen) {
            emptied += 1;
        }
    }
    emptied
}

pub(crate) fn bound_build_artifacts(project_dir: &Path, cap: u64) -> usize {
    if !claim_size_sweep(project_dir) {
        return 0;
    }
    bound_build_artifacts_now(project_dir, cap, SystemTime::now())
}

pub(crate) fn bound_build_artifacts_now(project_dir: &Path, cap: u64, now: SystemTime) -> usize {
    let mut files: Vec<(PathBuf, SystemTime, u64)> = Vec::new();
    let mut collect = |dir: &Path, prefix: &str| {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with(prefix) {
                continue;
            }
            let Ok(meta) = entry.metadata() else { continue };
            if !meta.is_file() {
                continue;
            }
            let Ok(modified) = meta.modified() else { continue };
            files.push((entry.path(), modified, meta.len()));
        }
    };
    for profile in ["debug", "release", "wasm"] {
        let dir = project_dir.join("target").join(profile);
        collect(&dir, "almide-");
        collect(&dir.join("deps"), "almide_out-");
    }
    for profile in ["debug", "release", "wasm"] {
        let units = super::build_dir::program_units(&project_dir.join("target").join(profile));
        files.extend(units.into_iter().filter_map(|u| Some((u.dir, u.newest?, u.bytes))));
    }
    lru_victims(&files, cap, now, EVICT_GRACE)
        .into_iter()
        .filter(|path| if path.is_dir() { std::fs::remove_dir_all(path).is_ok() } else { std::fs::remove_file(path).is_ok() })
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(secs_ago: u64, now: SystemTime) -> SystemTime {
        now - Duration::from_secs(secs_ago)
    }

    #[test]
    fn parse_size_reads_units_and_off() {
        assert_eq!(parse_size("4G"), Some(Some(4 << 30)));
        assert_eq!(parse_size("512m"), Some(Some(512 << 20)));
        assert_eq!(parse_size("100MiB"), Some(Some(100 << 20)));
        assert_eq!(parse_size("2kb"), Some(Some(2048)));
        assert_eq!(parse_size("1073741824"), Some(Some(1 << 30)));
        assert_eq!(parse_size(" 8 G "), Some(Some(8 << 30)));
        assert_eq!(parse_size("0"), Some(None));
        assert_eq!(parse_size("off"), Some(None));
        assert_eq!(parse_size("OFF"), Some(None));
        assert_eq!(parse_size("lots"), None);
        assert_eq!(parse_size(""), None);
        assert_eq!(parse_size("-1G"), None);
        assert_eq!(parse_size("99999999999T"), None);
    }

    #[test]
    fn under_the_bound_nothing_is_evicted() {
        let now = SystemTime::now();
        let e = vec![("a", t(9_000, now), 10), ("b", t(8_000, now), 10)];
        assert!(lru_victims(&e, 20, now, EVICT_GRACE).is_empty());
    }

    #[test]
    fn over_the_bound_the_least_recently_used_go_first_until_it_fits() {
        let now = SystemTime::now();
        let e = vec![
            ("new", t(600, now), 40),
            ("oldest", t(9_000, now), 30),
            ("old", t(5_000, now), 30),
            ("mid", t(1_000, now), 30),
        ];
        assert_eq!(lru_victims(&e, 70, now, EVICT_GRACE), vec!["oldest", "old"]);
    }

    #[test]
    fn nothing_used_within_the_grace_window_is_evicted() {
        let now = SystemTime::now();
        let e = vec![("stale", t(3_600, now), 10), ("hot", t(5, now), 100), ("hot2", t(60, now), 100)];
        assert_eq!(lru_victims(&e, 1, now, EVICT_GRACE), vec!["stale"]);
        let skew = vec![("future", now + Duration::from_secs(3_600), 50)];
        assert!(lru_victims(&skew, 1, now, EVICT_GRACE).is_empty());
    }

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!(
            "almide-cache-bound-test-{}-{}-{:x}",
            name,
            std::process::id(),
            SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0)
        ));
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_aged(path: &Path, bytes: usize, secs_ago: u64) {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, vec![0u8; bytes]).unwrap();
        let f = std::fs::OpenOptions::new().write(true).open(path).unwrap();
        f.set_modified(SystemTime::now() - Duration::from_secs(secs_ago)).unwrap();
    }

    fn worker(root: &Path, name: &str, bytes: usize, secs_ago: u64) -> PathBuf {
        let d = root.join(name);
        std::fs::create_dir_all(&d).unwrap();
        std::fs::File::create(d.join(super::super::build_dir::BUILD_LOCK_FILE)).unwrap();
        write_aged(&d.join("src/main.rs"), 10, secs_ago);
        write_aged(&d.join("target/debug/almide-0123456789abcdef"), 10, secs_ago);
        write_aged(&d.join("target/debug/deps/libbulk.rlib"), bytes, secs_ago);
        d
    }

    #[test]
    fn the_worker_cache_is_bounded_by_emptying_the_least_recently_used_dirs() {
        let root = scratch("workers");
        let a = worker(&root, "a_test-1", 4_000, 30_000);
        let b = worker(&root, "b_test-2", 4_000, 20_000);
        let c = worker(&root, "c_test-3", 4_000, 10_000);
        let d = worker(&root, "d_test-4", 4_000, 10);
        assert_eq!(bound_worker_cache_now(&root, 9_000, SystemTime::now()), 2);
        for gone in [&a, &b] {
            let left: Vec<_> = std::fs::read_dir(gone).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(left, vec![std::ffi::OsString::from(super::super::build_dir::BUILD_LOCK_FILE)]);
        }
        assert!(c.join("target/debug/deps/libbulk.rlib").exists());
        assert!(d.join("target/debug/deps/libbulk.rlib").exists());
        assert_eq!(bound_worker_cache_now(&root, 9_000, SystemTime::now()), 0);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_worker_dir_a_build_holds_is_skipped() {
        let root = scratch("held");
        let a = worker(&root, "a_test-1", 4_000, 30_000);
        let _b = worker(&root, "b_test-2", 4_000, 20_000);
        let lock = super::super::build_dir::BuildDirLock::acquire(&a).unwrap();
        assert_eq!(bound_worker_cache_now(&root, 1, SystemTime::now()), 1);
        assert!(a.join("target/debug/deps/libbulk.rlib").exists());
        drop(lock);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn build_artifacts_are_bounded_oldest_first_and_nothing_else_is_touched() {
        let dir = scratch("artifacts");
        let old_bin = dir.join("target/debug/almide-aaaaaaaaaaaaaaaa");
        let new_bin = dir.join("target/debug/almide-bbbbbbbbbbbbbbbb");
        let old_obj = dir.join("target/debug/deps/almide_out-1111.almide_out.0.rcgu.o");
        let dep = dir.join("target/debug/deps/libserde-2222.rlib");
        write_aged(&old_bin, 3_000, 50_000);
        write_aged(&old_obj, 3_000, 40_000);
        write_aged(&new_bin, 3_000, 1_000);
        write_aged(&dep, 50_000, 90_000);
        assert_eq!(bound_build_artifacts_now(&dir, 4_000, SystemTime::now()), 2);
        assert!(!old_bin.exists() && !old_obj.exists());
        assert!(new_bin.exists() && dep.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn the_wasm_run_cache_is_bounded_with_the_native_artifacts() {
        let dir = scratch("wasm-artifacts");
        let old_mod = dir.join("target/wasm/almide-aaaaaaaaaaaaaaaa");
        let old_sum = dir.join("target/wasm/almide-aaaaaaaaaaaaaaaa.blake3");
        let new_bin = dir.join("target/debug/almide-bbbbbbbbbbbbbbbb");
        write_aged(&old_mod, 3_000, 50_000);
        write_aged(&old_sum, 64, 50_000);
        write_aged(&new_bin, 3_000, 1_000);
        assert_eq!(bound_build_artifacts_now(&dir, 3_000, SystemTime::now()), 2);
        assert!(!old_mod.exists() && !old_sum.exists() && new_bin.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn rtlib(root: &Path, key: &str, bytes: usize, secs_ago: u64) -> PathBuf {
        let d = root.join(format!("{}v1-{key}", super::super::build_dir::RTLIB_DIR_PREFIX));
        std::fs::create_dir_all(&d).unwrap();
        std::fs::File::create(d.join(super::super::build_dir::BUILD_LOCK_FILE)).unwrap();
        write_aged(&d.join("lib.rs"), 10, secs_ago);
        write_aged(&d.join("libalmide_v1_rt.rlib"), bytes, secs_ago);
        d
    }

    #[test]
    fn rtlib_dirs_are_bounded_least_recently_used_first_and_nothing_else_is_touched() {
        let root = scratch("rtlib");
        let a = rtlib(&root, "aaaa", 4_000, 30_000);
        let b = rtlib(&root, "bbbb", 4_000, 20_000);
        let c = rtlib(&root, "cccc", 4_000, 10_000);
        let in_use = rtlib(&root, "dddd", 4_000, 0);
        let other = root.join("run");
        write_aged(&other.join("target/debug/deps/libbulk.rlib"), 50_000, 90_000);
        assert_eq!(bound_rtlib_dirs_now(&root, &in_use, 16_100, SystemTime::now()), 0);
        assert_eq!(bound_rtlib_dirs_now(&root, &in_use, 9_000, SystemTime::now()), 2);
        for gone in [&a, &b] {
            let left: Vec<_> = std::fs::read_dir(gone).unwrap().flatten().map(|e| e.file_name()).collect();
            assert_eq!(left, vec![std::ffi::OsString::from(super::super::build_dir::BUILD_LOCK_FILE)]);
        }
        for kept in [&c, &in_use] {
            assert!(kept.join("libalmide_v1_rt.rlib").exists());
        }
        assert!(other.join("target/debug/deps/libbulk.rlib").exists());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn the_size_sweep_is_rate_limited_per_root() {
        let root = scratch("stamp");
        assert!(claim_size_sweep(&root));
        assert!(!claim_size_sweep(&root));
        let _ = std::fs::remove_dir_all(&root);
    }
}
