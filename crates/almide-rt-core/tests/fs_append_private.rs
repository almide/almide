//! `almide_sfs::append_private_file` (#5200): the file it makes is its owner's
//! alone, and a symlink at its name is refused, with no scope and under one.
//! One test, because the installed scope is the process's.
#![cfg(any(target_os = "linux", target_os = "macos"))]

use almide_rt_core::fs_beneath_core::{almide_sfs, fs_scoped_install};
use std::io::Write as _;
use std::os::unix::fs::PermissionsExt as _;

fn mode(p: &std::path::Path) -> u32 {
    std::fs::symlink_metadata(p).expect("metadata").permissions().mode() & 0o777
}

fn append(p: &std::path::Path, text: &str) -> std::io::Result<()> {
    almide_sfs::append_private_file(p)?.write_all(text.as_bytes())
}

#[test]
fn a_private_append_makes_a_private_file_and_follows_no_link() {
    let dir = std::env::temp_dir().join(format!("almide-append-private-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let dir = std::fs::canonicalize(&dir).expect("canonical");
    for scoped in [false, true] {
        let here = dir.join(if scoped { "scoped" } else { "plain" });
        std::fs::create_dir(&here).expect("mkdir");
        let scope = [here.to_string_lossy().into_owned()];
        fs_scoped_install(scoped.then_some(&scope[..]));

        let fresh = here.join("fresh.log");
        append(&fresh, "one\n").expect("makes the file");
        append(&fresh, "two\n").expect("appends");
        let (text, made) = (std::fs::read_to_string(&fresh).expect("read"), mode(&fresh));

        let held = here.join("held.log");
        std::fs::write(&held, "held\n").expect("write");
        std::fs::set_permissions(&held, std::fs::Permissions::from_mode(0o644)).expect("chmod");
        append(&held, "more\n").expect("appends to a file already there");
        let kept = mode(&held);

        // A link to a file that is there, one to nothing, and one out of here.
        let outside = dir.join(format!("outside-{scoped}"));
        std::fs::write(&outside, "untouched").expect("write");
        let mut refused = Vec::new();
        for (name, to) in [("to-held", held.clone()), ("to-nothing", here.join("absent")), ("out", outside.clone())] {
            let link = here.join(name);
            std::os::unix::fs::symlink(&to, &link).expect("symlink");
            refused.push((name, append(&link, "through").is_err()));
        }
        fs_scoped_install(None);

        assert_eq!((text.as_str(), made), ("one\ntwo\n", 0o600), "scoped={scoped}");
        assert_eq!(kept, 0o644, "a file already there keeps its mode, scoped={scoped}");
        assert!(refused.iter().all(|(_, r)| *r), "scoped={scoped}: {refused:?}");
        assert_eq!(std::fs::read_to_string(&held).expect("read"), "held\nmore\n");
        assert_eq!(std::fs::read_to_string(&outside).expect("read"), "untouched");
        assert!(!here.join("absent").exists(), "a dangling link made nothing, scoped={scoped}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
