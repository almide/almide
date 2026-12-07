#![cfg(unix)]

use almide_rt_core::fs_beneath_core::fs_scope_resolve_parts;
use std::path::{Component, Path, PathBuf};

fn backward_scan(path: &str) -> Option<(PathBuf, Option<std::io::Error>)> {
    let abs = Path::new(path).to_path_buf();
    let comps: Vec<Component> = abs.components().collect();
    let dotdot = comps.iter().enumerate().skip(1).filter(|(_, c)| matches!(c, Component::ParentDir)).find_map(|(j, _)| {
        let before: PathBuf = comps[..j].iter().collect();
        match std::fs::metadata(&before) {
            Err(e) => Some(e),
            Ok(m) if !m.is_dir() => Some(std::io::Error::from_raw_os_error(20)),
            Ok(_) => None,
        }
    });
    let mut k = comps.len();
    while k > 0 {
        let prefix: PathBuf = comps[..k].iter().collect();
        if let Ok(mut out) = std::fs::canonicalize(&prefix) {
            for c in &comps[k..] {
                match c {
                    Component::CurDir => {}
                    Component::ParentDir => {
                        out.pop();
                    }
                    other => {
                        out.push(other.as_os_str());
                        if std::fs::symlink_metadata(&out).is_ok_and(|m| m.file_type().is_symlink()) {
                            return None;
                        }
                    }
                }
            }
            return Some((out, dotdot));
        }
        k -= 1;
    }
    None
}

fn shown(r: Option<(PathBuf, Option<std::io::Error>)>) -> Option<(PathBuf, Option<i32>)> {
    r.map(|(out, e)| (out, e.and_then(|e| e.raw_os_error())))
}

fn tree() -> (tempfile::TempDir, PathBuf) {
    let t = tempfile::tempdir().expect("test fixture setup");
    let base = std::fs::canonicalize(t.path()).expect("test fixture setup");
    std::fs::create_dir_all(base.join("data/dir/inner")).expect("test fixture setup");
    std::fs::create_dir_all(base.join("outside")).expect("test fixture setup");
    std::fs::write(base.join("data/file"), "inside").expect("test fixture setup");
    std::fs::write(base.join("data/dir/file"), "inside").expect("test fixture setup");
    std::fs::write(base.join("outside/file"), "outside").expect("test fixture setup");
    std::os::unix::fs::symlink("dir", base.join("data/link")).expect("test fixture setup");
    std::os::unix::fs::symlink("nowhere", base.join("data/dangling")).expect("test fixture setup");
    std::os::unix::fs::symlink("../outside", base.join("data/out")).expect("test fixture setup");
    std::os::unix::fs::symlink("link", base.join("data/dir/link")).expect("test fixture setup");
    (t, base)
}

const NAMES: [&str; 11] = ["data", "dir", "inner", "file", "link", "dangling", "out", "outside", "missing", "..", "."];

fn every_path(depth: usize) -> Vec<String> {
    let mut all = vec![String::new()];
    let mut last = vec![String::new()];
    for _ in 0..depth {
        last = last.iter().flat_map(|p| NAMES.iter().map(move |n| format!("{p}/{n}"))).collect();
        all.extend(last.iter().cloned());
    }
    all
}

#[test]
fn the_resolution_answers_as_the_backward_scan_does_on_every_shape_of_path() {
    let (_t, base) = tree();
    let root = base.to_str().expect("test fixture setup");
    let paths = every_path(5);
    assert_eq!(paths.len(), 1 + 11 + 121 + 1331 + 14641 + 161051);
    let mut refused = 0;
    let mut stepped_back = 0;
    for tail in &paths {
        let path = format!("{root}{tail}");
        let got = shown(fs_scope_resolve_parts(&path));
        let want = shown(backward_scan(&path));
        assert_eq!(got, want, "{path}");
        refused += usize::from(got.is_none());
        stepped_back += usize::from(matches!(got, Some((_, Some(_)))));
    }
    assert!(refused > 1000, "{refused} paths pass a link that cannot be vouched for");
    assert!(stepped_back > 1000, "{stepped_back} paths step back over what is no directory");
}

fn timed(path: &str) -> (Option<(PathBuf, Option<i32>)>, std::time::Duration) {
    let t = std::time::Instant::now();
    let got = shown(fs_scope_resolve_parts(path));
    (got, t.elapsed())
}

const WITHIN: std::time::Duration = std::time::Duration::from_secs(10);

#[test]
fn a_path_of_very_many_missing_names_resolves_in_time_linear_in_its_length() {
    let (_t, base) = tree();
    let root = base.to_str().expect("test fixture setup");
    let n = 200_000;
    let path = format!("{root}/data{}/x", "/a".repeat(n));
    let (got, took) = timed(&path);
    assert_eq!(got, Some((PathBuf::from(&path), None)));
    assert!(took < WITHIN, "resolving {n} missing names took {took:?}");
}

#[test]
fn very_many_missing_names_with_a_step_back_at_the_end_resolve_in_time_linear_in_the_length() {
    let (_t, base) = tree();
    let root = base.to_str().expect("test fixture setup");
    let n = 200_000;
    let path = format!("{root}/data{}/..", "/a".repeat(n));
    let (got, took) = timed(&path);
    let want = PathBuf::from(format!("{root}/data{}", "/a".repeat(n - 1)));
    assert_eq!(got.map(|(out, e)| (out, e.is_some())), Some((want, true)));
    assert!(took < WITHIN, "resolving {n} missing names and a step back took {took:?}");
}

#[test]
fn very_many_steps_into_a_missing_name_and_back_resolve_in_time_linear_in_the_length() {
    let (_t, base) = tree();
    let root = base.to_str().expect("test fixture setup");
    let n = 200_000;
    let path = format!("{root}/data{}/file", "/missing/..".repeat(n));
    let (got, took) = timed(&path);
    assert_eq!(got.map(|(out, e)| (out, e.is_some())), Some((base.join("data/file"), true)));
    assert!(took < WITHIN, "resolving {n} steps in and back took {took:?}");
}

#[test]
fn very_many_steps_into_a_directory_and_back_resolve_in_time_linear_in_the_length() {
    let (_t, base) = tree();
    let root = base.to_str().expect("test fixture setup");
    let n = 200_000;
    let path = format!("{root}/data{}/file", "/dir/..".repeat(n));
    let (got, took) = timed(&path);
    assert_eq!(got.map(|(out, _)| out), Some(base.join("data/file")));
    assert!(took < WITHIN, "resolving {n} steps in and back took {took:?}");
}

#[test]
fn a_link_after_very_many_steps_in_and_back_is_still_refused() {
    let (_t, base) = tree();
    let root = base.to_str().expect("test fixture setup");
    let path = format!("{root}/data{}/out/file", "/missing/..".repeat(50_000));
    let (got, took) = timed(&path);
    assert_eq!(got, None);
    assert!(took < WITHIN, "refusing took {took:?}");
}
