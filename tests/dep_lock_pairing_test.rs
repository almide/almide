//! Every `almide.lock` entry records the commit of the dependency it names
//! — #2529.
//!
//! `update_lock_file` paired the manifest's DIRECT dependency list to the
//! walk's result by position. The walk is the flattened graph and pushes a
//! dependency before recursing into its own, so the two only lined up while
//! nothing had transitive dependencies. As soon as one did, every later direct
//! dependency was shifted by one and had another package's commit written
//! under its own url.
//!
//! The lock then named a real repository beside a commit that repository does
//! not contain, so the very next build failed for everyone — the same false
//! `(git, ref, commit)` triple as #2523 and #2522, but produced where the
//! entry is WRITTEN rather than where it is looked up. #2522 tightened the
//! lookup to `(name, git, ref)`, and all three match here: only the value is
//! another package's. A lookup key cannot catch a wrong value.

#[path = "support/git_host.rs"]
mod git_host;

use std::path::{Path, PathBuf};
use std::process::Command;

/// The URL `repo` is served at by the test binary's git host.
fn src_url(repo: &Path) -> String {
    git_host::shared().url_of(repo)
}

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().unwrap().to_string();
    }
    "almide".to_string()
}

fn tools_available() -> bool {
    Command::new(almide_bin()).arg("--version").output().is_ok()
        && Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn git(repo: &Path, args: &[&str]) -> String {
    let out = Command::new("git")
        .arg("-C")
        .arg(repo)
        .args(["-c", "user.email=test@example.com", "-c", "user.name=test"])
        .args(args)
        .output()
        .expect("spawn git");
    assert!(out.status.success(), "git {args:?} failed:\n{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).trim().to_string()
}

fn dep_line(name: &str, repo: &Path) -> String {
    format!("{name} = {{ git = \"{}\", tag = \"v1.0.0\" }}", src_url(repo))
}

/// A package exporting one function, optionally depending on other packages,
/// committed and tagged `v1.0.0`. Answers the tagged commit.
fn commit_package(root: &Path, pkg: &str, deps: &[String]) -> (PathBuf, String) {
    let repo = root.join(pkg);
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    let mut manifest = format!("[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\n");
    if !deps.is_empty() {
        manifest.push_str("\n[dependencies]\n");
        for d in deps {
            manifest.push_str(d);
            manifest.push('\n');
        }
    }
    std::fs::write(repo.join("almide.toml"), manifest).expect("write manifest");
    std::fs::write(
        repo.join("src").join("mod.almd"),
        format!("fn {pkg}_fn() -> String = \"{pkg}\"\n"),
    )
    .expect("write module");
    git(&repo, &["add", "-A"]);
    git(&repo, &["commit", "-q", "-m", pkg]);
    git(&repo, &["tag", "v1.0.0"]);
    let commit = git(&repo, &["rev-parse", "v1.0.0"]);
    (repo, commit)
}

fn lock_entries(proj: &Path) -> Vec<almide::project::LockedDep> {
    let path = proj.join("almide.lock");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    almide::project::parse_lock_file(&path)
        .unwrap_or_else(|e| panic!("parse lock:\n{text}\n{e}"))
}

fn commit_of(entries: &[almide::project::LockedDep], name: &str) -> String {
    entries
        .iter()
        .find(|l| l.name == name)
        .unwrap_or_else(|| panic!("no '{name}' entry in the lock"))
        .commit
        .to_string()
}

fn check(proj: &Path, home: &Path) -> (bool, String) {
    let mut cmd = Command::new(almide_bin());
    cmd.args(["check", "src/main.almd"]).current_dir(proj).env("HOME", home);
    let out = git_host::shared().env(&mut cmd).output().expect("spawn almide");
    (out.status.success(), String::from_utf8_lossy(&out.stderr).to_string())
}

/// Two direct dependencies where the FIRST has a transitive dependency of its
/// own — the shape that shifts the positional pairing by one.
#[test]
fn a_direct_dep_after_one_with_transitive_deps_records_its_own_commit() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = std::env::temp_dir().join(format!("almide-issue2529-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("mkdir");

    let (lib, lib_commit) = commit_package(&root, "fizz_lib", &[]);
    let (mid, mid_commit) = commit_package(&root, "fizz_mid", &[dep_line("fizz_lib", &lib)]);
    let (other, other_commit) = commit_package(&root, "fizz_other", &[]);
    // The walk is [fizz_mid, fizz_lib, fizz_other]; the manifest list is
    // [fizz_mid, fizz_other]. Position puts fizz_lib's commit under fizz_other.
    assert_ne!(lib_commit, other_commit);

    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    std::fs::write(
        proj.join("almide.toml"),
        format!(
            "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\n{}\n{}\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
            dep_line("fizz_mid", &mid),
            dep_line("fizz_other", &other),
        ),
    )
    .expect("write manifest");
    std::fs::write(
        proj.join("src").join("main.almd"),
        "import io\nimport fizz_mid\nimport fizz_other\n\n\
         effect fn main() -> Unit = {\n  io.print(fizz_mid.fizz_mid_fn() + fizz_other.fizz_other_fn())\n}\n",
    )
    .expect("write entry");

    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "the first check should succeed:\n{stderr}");

    let entries = lock_entries(&proj);
    assert_eq!(commit_of(&entries, "fizz_mid"), mid_commit);
    let got_other = commit_of(&entries, "fizz_other");
    assert_eq!(
        got_other, other_commit,
        "fizz_other's lock entry names its own url beside {got_other}, which is \
         fizz_lib's commit ({lib_commit}) — the transitive dependency shifted the \
         positional pairing (#2529)"
    );
    assert_eq!(commit_of(&entries, "fizz_lib"), lib_commit, "the package fizz_mid pulled in is locked at its own commit");
    assert_eq!(entries.len(), 3, "the lock carries every walked package: {entries:?}");

    // The consequence, not just the record: a lock naming a commit its
    // repository does not contain cannot be fetched by anyone, including the
    // machine that wrote it.
    let (ok, stderr) = check(&proj, &home);
    assert!(
        ok,
        "the second check could not resolve the lock this build just wrote:\n{stderr}"
    );
    let _ = std::fs::remove_dir_all(&root);
}

// ── #2532: the lock records what MVS selected, not what the manifest asked ──
//
// The root asks for `raise_foo@v1.0.0`; `raise_mid@v1.0.0` asks for
// `raise_foo@v1.1.0`. MVS builds v1.1.0. The lock used to record the root's
// REQUEST (`ref = "v1.0.0"` and v1.0.0's commit): a true triple, but not the
// one that was built, so reading the lock could not say what was compiled.
// Decision (2026-09-28): the lock records the resolved result — the selected
// version's ref and that version's commit, as Cargo.lock does. The request
// lives only in almide.toml.

/// `raise_foo` with one commit per version, each tagged `v<ver>`. Version
/// 1.1.0 and later export `since_1_1`, so a build that type-checks against it
/// proves the raised version is the one compiled. Answers each tag's commit.
fn commit_versioned_foo(root: &Path, versions: &[&str]) -> (PathBuf, Vec<String>) {
    let repo = root.join("raise_foo");
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    let mut commits = Vec::new();
    for ver in versions {
        std::fs::write(
            repo.join("almide.toml"),
            format!("[package]\nname = \"raise_foo\"\nversion = \"{ver}\"\n"),
        )
        .expect("write manifest");
        let extra = if *ver == "1.0.0" { "" } else { "fn since_1_1() -> String = \"raised\"\n" };
        std::fs::write(
            repo.join("src").join("mod.almd"),
            format!("fn foo_version() -> String = \"{ver}\"\n{extra}"),
        )
        .expect("write module");
        git(&repo, &["add", "-A"]);
        git(&repo, &["commit", "-q", "-m", ver]);
        git(&repo, &["tag", &format!("v{ver}")]);
        commits.push(git(&repo, &["rev-parse", "HEAD"]));
    }
    (repo, commits)
}

fn tagged(name: &str, repo: &Path, tag: &str) -> String {
    format!("{name} = {{ git = \"{}\", tag = \"{tag}\" }}", src_url(repo))
}

fn write_consumer(proj: &Path, foo_line: &str, mid_line: &str) {
    std::fs::write(
        proj.join("almide.toml"),
        format!("[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\n{foo_line}\n{mid_line}\n\n[permissions]\nallow = [\"IO.stdout\"]\n"),
    )
    .expect("write manifest");
}

fn entry<'a>(entries: &'a [almide::project::LockedDep], name: &str) -> &'a almide::project::LockedDep {
    entries
        .iter()
        .find(|l| l.name == name)
        .unwrap_or_else(|| panic!("no '{name}' entry in the lock: {entries:?}"))
}

#[test]
fn a_dependency_raised_by_mvs_is_locked_at_the_version_that_was_built() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = std::env::temp_dir().join(format!("almide-issue2532-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("mkdir");

    let (foo, commits) = commit_versioned_foo(&root, &["1.0.0", "1.1.0", "1.2.0"]);
    let (c10, c11, c12) = (commits[0].clone(), commits[1].clone(), commits[2].clone());
    let (mid, mid_commit) =
        commit_package(&root, "raise_mid", &[tagged("raise_foo", &foo, "v1.1.0")]);

    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    // `since_1_1` exists only from 1.1.0: the check passing is itself the
    // proof that the raised version is what gets compiled.
    std::fs::write(
        proj.join("src").join("main.almd"),
        "import io\nimport raise_foo\nimport raise_mid\n\n\
         effect fn main() -> Unit = {\n  io.print(raise_foo.since_1_1() + raise_mid.raise_mid_fn())\n}\n",
    )
    .expect("write entry");
    write_consumer(&proj, &tagged("raise_foo", &foo, "v1.0.0"), &dep_line("raise_mid", &mid));

    // 1. The raise: the lock names v1.1.0 and v1.1.0's commit.
    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "the first check should succeed:\n{stderr}");
    let entries = lock_entries(&proj);
    let foo_entry = entry(&entries, "raise_foo");
    assert_eq!(
        (foo_entry.ref_name.as_str(), foo_entry.commit.as_str()),
        ("v1.1.0", c11.as_str()),
        "the lock must record the version MVS built (v1.1.0 = {c11}), not the root's \
         request (v1.0.0 = {c10}) — #2532"
    );
    assert_eq!(foo_entry.git.to_string(), src_url(&foo));
    // An unraised dependency is locked at its own request, as before.
    let mid_entry = entry(&entries, "raise_mid");
    assert_eq!((mid_entry.ref_name.as_str(), mid_entry.commit.as_str()), ("v1.0.0", mid_commit.as_str()));
    let request = entry(&entries, "raise_foo@v1.0.0");
    assert_eq!((request.ref_name.as_str(), request.commit.as_str()), ("v1.0.0", c10.as_str()), "the request MVS read and did not select is pinned too");
    assert_eq!(entries.len(), 3, "the lock carries every walked fetch: {entries:?}");
    let first = std::fs::read(proj.join("almide.lock")).expect("read lock");

    // 2. A lock whose ref is ABOVE the manifest's request is not drift: a warm
    //    re-run accepts it and leaves it byte-identical…
    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "a warm re-run must accept the resolved lock:\n{stderr}");
    assert_eq!(std::fs::read(proj.join("almide.lock")).expect("read lock"), first, "warm re-run changed the lock");
    //    …and so does a cold cache, which must fetch the locked commit.
    let cold = root.join("home-cold");
    std::fs::create_dir_all(&cold).expect("mkdir");
    let (ok, stderr) = check(&proj, &cold);
    assert!(ok, "a cold-cache re-run must resolve the lock it was given:\n{stderr}");
    assert_eq!(std::fs::read(proj.join("almide.lock")).expect("read lock"), first, "cold re-run changed the lock");

    std::fs::write(
        proj.join("almide.lock"),
        format!(
            "# almide.lock — auto-generated, do not edit\n\n\
             raise_foo = {{ git = \"{}\", ref = \"v1.0.0\", commit = \"{c10}\" }}\n\
             raise_mid = {{ git = \"{}\", ref = \"v1.0.0\", commit = \"{mid_commit}\" }}\n",
            src_url(&foo),
            src_url(&mid)
        ),
    )
    .expect("write old lock");
    let (ok, stderr) = check(&proj, &home);
    assert!(!ok && stderr.contains("has no `sum`"), "a lock entry that pins no content was read:\n{stderr}");
    std::fs::remove_file(proj.join("almide.lock")).expect("remove lock");
    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "the run after deleting the old lock:\n{stderr}");
    assert_eq!(std::fs::read(proj.join("almide.lock")).expect("read lock"), first, "the lock was not rewritten to the resolved record");

    // 4. Changing the manifest's request re-resolves. Above the transitive
    //    requirement there is no raise, and the lock names the request itself.
    write_consumer(&proj, &tagged("raise_foo", &foo, "v1.2.0"), &dep_line("raise_mid", &mid));
    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "the check after raising the request should succeed:\n{stderr}");
    let entries = lock_entries(&proj);
    let foo_entry = entry(&entries, "raise_foo");
    assert_eq!((foo_entry.ref_name.as_str(), foo_entry.commit.as_str()), ("v1.2.0", c12.as_str()));
    //    And back down: the request drops below the transitive one, so MVS
    //    raises it again and the lock returns to the resolved v1.1.0 record.
    write_consumer(&proj, &tagged("raise_foo", &foo, "v1.0.0"), &dep_line("raise_mid", &mid));
    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "the check after lowering the request should succeed:\n{stderr}");
    assert_eq!(std::fs::read(proj.join("almide.lock")).expect("read lock"), first);

    let _ = std::fs::remove_dir_all(&root);
}

fn run_with(proj: &Path, home: &Path, locked: bool) -> (bool, String) {
    let mut cmd = Command::new(almide_bin());
    cmd.arg("run");
    if locked {
        cmd.arg("--locked");
    }
    cmd.arg("src/main.almd").current_dir(proj).env("HOME", home);
    let out = git_host::shared().env(&mut cmd).output().expect("spawn almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn a_package_required_through_another_is_locked_and_held_to_its_entry() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = std::env::temp_dir().join(format!("almide-issue5060-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let host = git_host::shared();
    let leaf_url = format!("https://github.com/almide/leaf5060-{}", std::process::id());
    let leaf_commit = host.publish(
        &leaf_url,
        &root.join("leaf-original"),
        &[("almide.toml", "[package]\nname = \"leaf5060\"\nversion = \"1.0.0\"\n"), ("src/mod.almd", "fn word() -> String = \"original\"\n")],
        &["v1.0.0"],
    );
    let mid_url = format!("https://github.com/almide/mid5060-{}", std::process::id());
    host.publish(
        &mid_url,
        &root.join("mid"),
        &[
            ("almide.toml", &format!("[package]\nname = \"mid5060\"\nversion = \"1.0.0\"\n\n[dependencies]\nleaf5060 = {{ git = \"{leaf_url}\", tag = \"v1.0.0\" }}\n")),
            ("src/mod.almd", "import leaf5060\n\nfn word() -> String = leaf5060.word()\n"),
        ],
        &["v1.0.0"],
    );
    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    std::fs::write(proj.join("src/main.almd"), "import mid5060\n\neffect fn main() -> Unit = println(\"word=\" + mid5060.word())\n").expect("write entry");
    std::fs::write(
        proj.join("almide.toml"),
        format!("[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nmid5060 = {{ git = \"{mid_url}\", tag = \"v1.0.0\" }}\n\n[permissions]\nallow = [\"IO.stdout\"]\n"),
    )
    .expect("write manifest");

    let (ok, text) = run_with(&proj, &root.join("home-1"), false);
    assert!(ok && text.contains("word=original"), "the first run:\n{text}");
    let entries = lock_entries(&proj);
    let leaf = entries.iter().find(|l| l.git.to_string() == leaf_url).unwrap_or_else(|| panic!("the package required through mid5060 has no entry: {entries:?}"));
    assert_eq!((leaf.ref_name.as_str(), leaf.commit.as_str()), ("v1.0.0", leaf_commit.as_str()));
    assert!(leaf.sum.is_some(), "the entry pins no content: {leaf:?}");
    let first = std::fs::read(proj.join("almide.lock")).expect("read lock");

    host.publish(
        &leaf_url,
        &root.join("leaf-moved"),
        &[("almide.toml", "[package]\nname = \"leaf5060\"\nversion = \"1.0.0\"\n"), ("src/mod.almd", "fn word() -> String = \"moved\"\n")],
        &["v1.0.0"],
    );
    for (what, locked) in [("a run on an empty cache", false), ("a --locked run on an empty cache", true)] {
        let home = root.join(format!("home-{what}").replace(' ', "-"));
        let (_, text) = run_with(&proj, &home, locked);
        assert!(!text.contains("word=moved"), "{what} built the tree the host now serves for the tag instead of the locked one:\n{text}");
        assert_eq!(std::fs::read(proj.join("almide.lock")).expect("read lock"), first, "{what} rewrote the lock");
    }

    let without_leaf: String = String::from_utf8(first.clone()).unwrap().lines().filter(|l| !l.contains(&leaf_url)).map(|l| format!("{l}\n")).collect();
    std::fs::write(proj.join("almide.lock"), &without_leaf).expect("write lock");
    let (ok, text) = run_with(&proj, &root.join("home-missing"), true);
    assert!(!ok && text.contains("--locked: not in almide.lock: `leaf5060`") && text.contains("mid5060"), "a walked package the lock does not name was fetched under --locked:\n{text}");

    let unsummed: String = String::from_utf8(first.clone()).unwrap().lines().map(|l| if l.contains(&leaf_url) { format!("{}\n", l.split(", sum = ").next().unwrap().to_string() + " }") } else { format!("{l}\n") }).collect();
    std::fs::write(proj.join("almide.lock"), &unsummed).expect("write lock");
    let (ok, text) = run_with(&proj, &root.join("home-1"), false);
    assert!(!ok && text.contains("has no `sum`") && text.contains("almide update --sums"), "an entry with no sum was read:\n{text}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn locked_accepts_its_own_lock_whatever_order_the_manifest_names_the_dependencies_in() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = std::env::temp_dir().join(format!("almide-locked-order-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("mkdir");
    let host = git_host::shared();
    let url = |name: &str| format!("https://github.com/almide/{name}-{}", std::process::id());
    for name in ["aorder", "zorder"] {
        let manifest = format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n");
        host.publish(&url(name), &root.join(name), &[("almide.toml", &manifest), ("src/mod.almd", "fn word() -> String = \"x\"\n")], &["v1.0.0"]);
    }
    for order in [["aorder", "zorder"], ["zorder", "aorder"]] {
        let proj = root.join(format!("proj-{}", order[0]));
        std::fs::create_dir_all(proj.join("src")).expect("mkdir");
        std::fs::write(proj.join("src/main.almd"), "import aorder\nimport zorder\n\neffect fn main() -> Unit = println(aorder.word() + zorder.word())\n").expect("write entry");
        let deps: String = order.iter().map(|name| format!("{name} = {{ git = \"{}\", tag = \"v1.0.0\" }}\n", url(name))).collect();
        std::fs::write(
            proj.join("almide.toml"),
            format!("[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}\n[permissions]\nallow = [\"IO.stdout\"]\n"),
        )
        .expect("write manifest");
        let (ok, text) = run_with(&proj, &home, false);
        assert!(ok, "{order:?}, the run that writes the lock:\n{text}");
        let written = std::fs::read(proj.join("almide.lock")).expect("read lock");
        let (ok, text) = run_with(&proj, &home, true);
        assert!(ok && text.contains("xx"), "{order:?}, --locked refused the lock the compiler had just written:\n{text}");
        assert_eq!(std::fs::read(proj.join("almide.lock")).expect("read lock"), written, "{order:?}, --locked rewrote the lock");
    }
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn update_advances_a_branch_required_through_another_package_and_leaves_its_tags() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = std::env::temp_dir().join(format!("almide-issue5203-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("mkdir");
    let host = git_host::shared();
    let url = |name: &str| format!("https://github.com/almide/{name}-{}", std::process::id());
    let publish = |name: &str, deps: &str, body: &str| {
        let manifest = format!("[package]\nname = \"{name}\"\nversion = \"1.0.0\"\n{deps}");
        host.publish(&url(name), &root.join(name), &[("almide.toml", &manifest), ("src/mod.almd", body)], &["v1.0.0"])
    };
    let floating_old = publish("floating5203", "", "fn word() -> String = \"old\"\n");
    let tagged_old = publish("tagged5203", "", "fn word() -> String = \"tag\"\n");
    publish(
        "mid5203",
        &format!(
            "\n[dependencies]\nfloating5203 = {{ git = \"{}\" }}\ntagged5203 = {{ git = \"{}\", tag = \"v1.0.0\" }}\n",
            url("floating5203"),
            url("tagged5203")
        ),
        "import floating5203\nimport tagged5203\n\nfn word() -> String = floating5203.word() + tagged5203.word()\n",
    );
    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    std::fs::write(proj.join("src/main.almd"), "import mid5203\n\neffect fn main() -> Unit = println(mid5203.word())\n").expect("write entry");
    std::fs::write(
        proj.join("almide.toml"),
        format!(
            "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nmid5203 = {{ git = \"{}\", tag = \"v1.0.0\" }}\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
            url("mid5203")
        ),
    )
    .expect("write manifest");
    let update = |args: &[&str]| {
        let mut cmd = Command::new(almide_bin());
        cmd.arg("update").args(args).current_dir(&proj).env("HOME", &home);
        let out = host.env(&mut cmd).output().expect("spawn almide");
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    };
    let pins = || {
        let entries = lock_entries(&proj);
        (commit_of(&entries, "floating5203"), commit_of(&entries, "tagged5203"))
    };

    let (ok, text) = check(&proj, &home);
    assert!(ok, "the first check:\n{text}");
    assert_eq!(pins(), (floating_old.clone(), tagged_old.clone()));

    let added = publish("added5203", "", "fn word() -> String = \"added\"\n");
    let floating_new = publish(
        "floating5203",
        &format!("\n[dependencies]\nadded5203 = {{ git = \"{}\", tag = \"v1.0.0\" }}\n", url("added5203")),
        "import added5203\n\nfn word() -> String = added5203.word()\n",
    );
    let tagged_new = publish("tagged5203", "", "fn word() -> String = \"retagged\"\n");
    assert!(floating_new != floating_old && tagged_new != tagged_old);

    let (ok, text) = check(&proj, &home);
    assert!(ok, "{text}");
    assert_eq!(pins(), (floating_old.clone(), tagged_old.clone()), "a check moved a locked package");

    let (ok, text) = update(&["tagged5203"]);
    assert!(ok && text.contains("pinned to tag"), "{text}");
    assert_eq!(pins(), (floating_old.clone(), tagged_old.clone()), "a tag moved");

    let (ok, text) = update(&["nothing5203"]);
    assert!(!ok && text.contains("not found in almide.toml or almide.lock"), "{text}");

    let before = std::fs::read(proj.join("almide.lock")).expect("read lock");
    let (ok, text) = update(&[]);
    assert!(ok && text.contains("floating5203"), "{text}");
    assert_eq!(pins(), (floating_new.clone(), tagged_old.clone()), "update without a name:\n{text}");
    assert_eq!(commit_of(&lock_entries(&proj), "added5203"), added, "the package the new head requires has no entry");
    let (ok, text) = run_with(&proj, &home, true);
    assert!(ok && text.contains("addedtag"), "the updated lock does not satisfy --locked:\n{text}");

    std::fs::write(proj.join("almide.lock"), before).expect("restore lock");
    let (ok, text) = update(&["floating5203"]);
    assert!(ok, "{text}");
    assert_eq!(pins(), (floating_new, tagged_old), "update by the name of the lock entry:\n{text}");

    let _ = std::fs::remove_dir_all(&root);
}
