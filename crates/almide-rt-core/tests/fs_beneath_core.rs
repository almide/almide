#![cfg(unix)]

use almide_rt_core::fs_beneath_core::*;
use std::path::Path;

fn tree() -> (tempfile::TempDir, String, std::path::PathBuf) {
    let t = tempfile::tempdir().expect("test fixture setup");
    let base = std::fs::canonicalize(t.path()).expect("test fixture setup");
    for (top, text) in [("root", "inside"), ("outside", "outside")] {
        std::fs::create_dir_all(base.join(top).join("sub/deep")).expect("test fixture setup");
        std::fs::write(base.join(top).join("sub/deep/a.txt"), text).expect("test fixture setup");
    }
    let root = base.join("root").to_str().expect("test fixture setup").to_string();
    (t, root, base)
}

fn swap(base: &Path) {
    std::fs::rename(base.join("root/sub"), base.join("root/sub.orig")).expect("test fixture setup");
    std::os::unix::fs::symlink(base.join("outside/sub"), base.join("root/sub")).expect("test fixture setup");
}

fn escapes<T: std::fmt::Debug>(r: Result<T, FsBeneathError>) -> bool {
    matches!(r, Err(FsBeneathError::Escape))
}

#[test]
fn a_dir_swapped_for_a_symlink_mid_walk_is_never_followed() {
    for at in 0..=2usize {
        let (_t, root, base) = tree();
        let mut swapped = false;
        let r = fs_beneath_read_with(&root, "sub/deep/a.txt", true, &mut |i| {
            if i == at && !swapped {
                swap(&base);
                swapped = true;
                assert_eq!(std::fs::read_to_string(format!("{root}/sub/deep/a.txt")).expect("test fixture setup"), "outside");
            }
        });
        assert!(swapped, "the hook never ran at {at}");
        match r {
            Err(FsBeneathError::Escape) => assert_eq!(at, 0, "refused although the walk already held sub"),
            Ok(bytes) => {
                assert_ne!(at, 0, "the walk followed the symlink it met");
                assert_eq!(bytes, b"inside", "the walk left the directory it held");
            }
            Err(FsBeneathError::Io(e)) => panic!("swap at {at}: {e}"),
        }
    }
}

#[test]
fn a_symlink_at_any_segment_is_refused_by_every_call() {
    let (_t, root, base) = tree();
    swap(&base);
    std::os::unix::fs::symlink(base.join("outside/sub/deep/a.txt"), base.join("root/flink")).expect("test fixture setup");
    assert!(escapes(fs_beneath_read(&root, "sub/deep/a.txt")));
    assert!(escapes(fs_beneath_read_with(&root, "sub/deep/a.txt", true, &mut |_| {})));
    assert!(escapes(fs_beneath_read(&root, "flink")));
    assert!(escapes(fs_beneath_write(&root, "sub/deep/new.txt", b"x")));
    assert!(escapes(fs_beneath_write(&root, "flink", b"x")));
    assert!(escapes(fs_beneath_list(&root, "sub")));
    assert!(escapes(fs_beneath_list(&root, "sub/deep")));
    assert!(escapes(fs_beneath_exists(&root, "flink")));
    assert!(escapes(fs_beneath_exists(&root, "sub/deep/a.txt")));
    assert!(escapes(fs_beneath_remove(&root, "flink")));
    assert!(escapes(fs_beneath_remove(&root, "sub/deep/a.txt")));
    assert_eq!(std::fs::read_to_string(base.join("outside/sub/deep/a.txt")).expect("test fixture setup"), "outside");
    assert!(!base.join("outside/sub/deep/new.txt").exists());
    assert!(base.join("root/flink").exists(), "the refused remove took the link");
}

#[test]
fn a_path_without_symlinks_is_the_plain_call() {
    let (_t, root, base) = tree();
    assert_eq!(fs_beneath_read_text(&root, "sub/deep/a.txt").expect("test fixture setup"), "inside");
    fs_beneath_write(&root, "sub/b.txt", b"new").expect("test fixture setup");
    assert_eq!(std::fs::read_to_string(base.join("root/sub/b.txt")).expect("test fixture setup"), "new");
    assert_eq!(fs_beneath_list(&root, "sub").expect("test fixture setup"), vec!["b.txt".to_string(), "deep".to_string()]);
    assert_eq!(fs_beneath_list(&root, "").expect("test fixture setup"), vec!["sub".to_string()]);
    assert!(fs_beneath_exists(&root, "sub/b.txt").expect("test fixture setup"));
    assert!(!fs_beneath_exists(&root, "sub/none").expect("test fixture setup"));
    assert!(!fs_beneath_exists(&root, "none/x").expect("test fixture setup"));
    fs_beneath_remove(&root, "sub/b.txt").expect("test fixture setup");
    assert!(!base.join("root/sub/b.txt").exists());
    fs_beneath_remove(&root, "sub/deep/a.txt").expect("test fixture setup");
    fs_beneath_remove(&root, "sub/deep").expect("test fixture setup");
    assert!(!base.join("root/sub/deep").exists());
    assert!(matches!(fs_beneath_read(&root, "none/x"), Err(FsBeneathError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound));
    assert!(matches!(fs_beneath_read(&root, "sub"), Err(FsBeneathError::Io(e)) if e.raw_os_error() == Some(21)));
    for rel in ["../outside/sub/deep/a.txt", "sub/../../outside", "/etc/hosts", "sub//deep", "./sub"] {
        assert!(escapes(fs_beneath_read(&root, rel)), "{rel}");
    }
    assert_eq!(fs_beneath_joined("/r", ""), "/r");
    assert_eq!(fs_beneath_joined("/r", "a/b"), "/r/a/b");
}

#[test]
fn a_concurrent_flip_never_leaks_the_outside() {
    let (_t, root, base) = tree();
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let flipper = {
        let (base, stop) = (base.clone(), stop.clone());
        std::thread::spawn(move || {
            let (sub, aside) = (base.join("root/sub"), base.join("root/sub.real"));
            while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                std::fs::rename(&sub, &aside).expect("test fixture setup");
                std::os::unix::fs::symlink(base.join("outside/sub"), &sub).expect("test fixture setup");
                std::fs::remove_file(&sub).expect("test fixture setup");
                std::fs::rename(&aside, &sub).expect("test fixture setup");
            }
        })
    };
    let (mut inside, mut refused) = (0, 0);
    for _ in 0..20_000 {
        match fs_beneath_read(&root, "sub/deep/a.txt") {
            Ok(b) => {
                assert_eq!(b, b"inside", "a read followed the flipped symlink out");
                inside += 1;
            }
            Err(_) => refused += 1,
        }
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    flipper.join().expect("test fixture setup");
    assert!(inside + refused == 20_000);
}
