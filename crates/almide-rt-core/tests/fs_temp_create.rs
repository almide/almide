#![cfg(unix)]

use almide_rt_core::fs_beneath_core::*;

#[test]
fn a_planted_symlink_at_the_temp_name_is_skipped_never_written_through() {
    let t = tempfile::tempdir().unwrap();
    let base = std::fs::canonicalize(t.path()).unwrap();
    std::fs::write(base.join("victim"), "keep").unwrap();
    std::os::unix::fs::symlink(base.join("victim"), base.join("tmpAAAA")).unwrap();
    std::fs::create_dir(base.join("tmpDDDD")).unwrap();
    let mut names = ["AAAA", "BBBB"].into_iter().map(str::to_string);
    let f = fs_temp_create_in(&base, "tmp", false, &mut || names.next().unwrap()).unwrap();
    assert!(f.ends_with("/tmpBBBB"), "{f}");
    assert_eq!(std::fs::read_to_string(base.join("victim")).unwrap(), "keep", "written through the planted link");
    assert!(std::fs::symlink_metadata(base.join("tmpAAAA")).unwrap().file_type().is_symlink());
    let mut names = ["DDDD", "EEEE"].into_iter().map(str::to_string);
    let d = fs_temp_create_in(&base, "tmp", true, &mut || names.next().unwrap()).unwrap();
    assert!(d.ends_with("/tmpEEEE"), "an existing directory was reused: {d}");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(std::fs::metadata(&f).unwrap().permissions().mode() & 0o777, 0o600);
    assert_eq!(std::fs::metadata(&d).unwrap().permissions().mode() & 0o777, 0o700);
    let r = fs_temp_create_in(&base, "tmp", false, &mut || "AAAA".to_string());
    assert!(matches!(&r, Err((p, e)) if p.ends_with("/tmpAAAA") && e.kind() == std::io::ErrorKind::AlreadyExists), "{r:?}");
    let (a, b) = (fs_temp_suffix(), fs_temp_suffix());
    assert!(a != b && a.len() == 16 && a.chars().all(|c| c.is_ascii_hexdigit()), "{a} {b}");
}
