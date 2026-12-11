//! `wasmhost`'s compiled code kept in a directory (#5198): the checks a
//! program cannot be made to fail from outside. That a file is loaded at all,
//! and that one others can write, a link and a damaged one are compiled
//! again, is tests/wasmhost_compiled_test.rs's, through a program.
#![cfg(all(unix, feature = "wasmhost"))]
use std::os::unix::fs::PermissionsExt;

use almide_rt_core::wasmhost_core::kept::{is_own, place, user, Sum};
use almide_rt_core::wasmhost_core::Keep;

#[test]
fn a_directory_or_a_file_of_another_user_is_never_used() {
    let dir = tempfile::tempdir().unwrap();
    // Whatever the umask: 002 would leave the group in, and a directory others
    // can write is refused whoever's it is.
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).unwrap();
    let engine = wasmtime::Engine::default();
    let keep = Keep { dir: dir.path().to_str().unwrap().to_string(), readonly: false };
    let file = dir.path().join("code");
    std::fs::write(&file, "code").unwrap();
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    let entry = std::fs::symlink_metadata(&file).unwrap();
    assert!(place(&keep, &engine, false, &[0; 32], user()).is_some(), "this user's own directory");
    assert!(is_own(&entry, user()), "this user's own file");
    // Seen as any other user, both are somebody else's, root included.
    for other in [user() + 1, if user() == 0 { 1 } else { 0 }] {
        assert!(place(&keep, &engine, false, &[0; 32], other).is_none());
        assert!(!is_own(&entry, other));
    }
    // And a wide one of somebody else's is left as it is.
    std::fs::remove_file(&file).unwrap();
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o777)).unwrap();
    assert!(place(&keep, &engine, false, &[0; 32], user() + 1).is_none());
    assert_eq!(std::fs::metadata(dir.path()).unwrap().permissions().mode() & 0o777, 0o777);
}

#[test]
fn the_sum_changes_with_any_byte_and_not_with_how_it_is_read() {
    let sum = |pieces: &[&[u8]]| {
        let mut sum = Sum::default();
        pieces.iter().for_each(|piece| sum.add(piece));
        sum.end()
    };
    let bytes: Vec<u8> = (0..1000u32).map(|i| (i * 7) as u8).collect();
    let whole = sum(&[&bytes]);
    assert_eq!(sum(&[&bytes[..640], &bytes[640..]]), whole);
    for at in 0..bytes.len() {
        let mut changed = bytes.clone();
        changed[at] ^= 1;
        assert_ne!(sum(&[&changed]), whole, "byte {at}");
        assert_ne!(sum(&[&bytes[..at]]), whole, "cut at {at}");
    }
    let zeros = [0; 64];
    assert_ne!(sum(&[&zeros]), sum(&[&zeros[..63]]), "a cut zero");
}
