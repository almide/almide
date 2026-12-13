use almide::git_source::{CommitId, GitSource};
use almide::project::{parse_lock_file, write_lock_file, LockedDep};

fn src(s: &str) -> GitSource {
    GitSource::parse(s).unwrap()
}

fn cid(marker: &str) -> CommitId {
    CommitId::parse(&marker.repeat(40 / marker.len())).unwrap()
}

fn tsum() -> Option<almide::package_tree::TreeSum> {
    Some(almide::package_tree::TreeSum::of(std::iter::once(("a", [1u8; 32]))))
}

fn scratch(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("almide-issue1465-{}", name));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    dir.join("almide.lock")
}

#[test]
fn hostile_ref_round_trips() {
    let path = scratch("roundtrip");
    let deps = vec![
        LockedDep {
            name: "plain".into(),
            git: src("https://github.com/almide/plain"),
            ref_name: "v0.1.0".into(),
            commit: cid("aaaa1111"),
            sum: tsum(),
            subdir: None,
            unchecked: false,
            repo: None,
        },
        LockedDep {
            name: "hostile".into(),
            git: src("https://github.com/almide/hostile"),
            ref_name: "feat/x,y}z\"w v2".into(),
            commit: cid("bbbb2222"),
            sum: tsum(),
            subdir: None,
            unchecked: false,
            repo: None,
        },
        LockedDep {
            name: "ceangal".into(),
            git: src("https://github.com/almide-graphics/ceangal2"),
            ref_name: "v0.1.0".into(),
            commit: cid("cccc3333"),
            sum: Some(almide::package_tree::TreeSum::of(std::iter::once(("a", [7u8; 32])))),
            subdir: Some("pkgs/ceangal".into()),
            unchecked: false,
            repo: Some(1208461173),
        },
    ];
    write_lock_file(&path, &deps).expect("write");
    let back = parse_lock_file(&path).expect("parse");
    assert_eq!(back.len(), deps.len(), "an entry vanished in the round trip");
    for want in &deps {
        let got = back
            .iter()
            .find(|b| b.name == want.name)
            .unwrap_or_else(|| panic!("entry '{}' vanished", want.name));
        assert_eq!(got.git, want.git);
        assert_eq!(got.ref_name, want.ref_name);
        assert_eq!(got.commit, want.commit);
        assert_eq!(got.sum, want.sum);
        assert_eq!(got.subdir, want.subdir);
        assert_eq!(got.repo, want.repo);
    }
    let text = std::fs::read_to_string(&path).expect("read");
    assert!(
        text.contains(&format!("plain = {{ git = \"https://github.com/almide/plain\", ref = \"v0.1.0\", commit = \"{}\", sum = \"{}\" }}\n", cid("aaaa1111"), tsum().unwrap())),
        "{text}"
    );
}

#[test]
fn a_corrupt_lock_is_an_error_not_an_empty_set() {
    let path = scratch("corrupt");
    std::fs::write(&path, "broken = { git = , commit = \"x\" }\n").expect("write");
    let err = parse_lock_file(&path).expect_err("invalid TOML must not parse");
    assert!(err.contains("not valid TOML"), "unexpected error: {err}");

    std::fs::write(&path, "nogit = { ref = \"v1\", commit = \"abc\" }\n").expect("write");
    let err = parse_lock_file(&path).expect_err("missing git must be an error");
    assert!(
        err.contains("nogit") && err.contains("git"),
        "error must name the entry and the field: {err}"
    );
}

fn one_dep(commit: &str) -> Vec<LockedDep> {
    vec![LockedDep {
        name: "almai".into(),
        git: src("https://github.com/almide/almai"),
        ref_name: "main".into(),
        commit: cid(commit),
        sum: tsum(),
        subdir: None,
        unchecked: false,
        repo: None,
    }]
}

#[test]
fn a_concurrent_reader_never_sees_a_partial_lock() {
    let path = scratch("concurrent");
    write_lock_file(&path, &one_dep("aaaa1111")).expect("write");
    let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    let writers: Vec<_> = (0..4)
        .map(|w| {
            let (path, stop) = (path.clone(), stop.clone());
            std::thread::spawn(move || {
                let mut i = 0u64;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let commit = if (i + w) % 2 == 0 { "aaaa1111" } else { "bbbb2222" };
                    write_lock_file(&path, &one_dep(commit)).expect("write");
                    i += 1;
                }
            })
        })
        .collect();
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let path = path.clone();
            std::thread::spawn(move || {
                for _ in 0..2000 {
                    let got = parse_lock_file(&path).expect("a lock mid-write must still parse");
                    assert_eq!(got.len(), 1, "a reader saw a lock with {} entries", got.len());
                }
            })
        })
        .collect();
    for r in readers {
        r.join().expect("reader");
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for w in writers {
        w.join().expect("writer");
    }
    let leftovers: Vec<_> = std::fs::read_dir(path.parent().unwrap())
        .unwrap()
        .filter_map(|e| e.ok())
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .filter(|n| n != "almide.lock")
        .collect();
    assert!(leftovers.is_empty(), "temp files left behind: {leftovers:?}");
}

#[test]
fn an_unchanged_or_read_only_lock_is_not_rewritten() {
    let path = scratch("unchanged");
    write_lock_file(&path, &one_dep("aaaa1111")).expect("write");
    let mut perms = std::fs::metadata(&path).expect("meta").permissions();
    perms.set_readonly(true);
    std::fs::set_permissions(&path, perms.clone()).expect("chmod");
    write_lock_file(&path, &one_dep("aaaa1111")).expect("identical content is a no-op");
    assert!(write_lock_file(&path, &one_dep("bbbb2222")).is_err(), "a read-only lock was replaced");
    let back = parse_lock_file(&path).expect("parse");
    assert_eq!(back[0].commit, cid("aaaa1111"));
    #[allow(clippy::permissions_set_readonly_false)]
    perms.set_readonly(false);
    std::fs::set_permissions(&path, perms).expect("chmod back");
}
