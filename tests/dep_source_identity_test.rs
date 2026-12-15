#[path = "support/git_host.rs"]
mod git_host;

use std::path::{Path, PathBuf};
use std::process::Command;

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

fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir()
        .join(format!("almide-dep-source-identity-{}-{}", std::process::id(), name));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).expect("mkdir");
    root
}

fn commit_marker(repo: &Path, marker: &str, tag: &str) -> String {
    std::fs::create_dir_all(repo.join("src")).expect("mkdir");
    std::fs::write(
        repo.join("almide.toml"),
        "[package]\nname = \"fizz_protocol\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n",
    )
    .expect("write manifest");
    std::fs::write(
        repo.join("src").join("mod.almd"),
        format!("fn {marker}() -> String = \"{marker}\"\n"),
    )
    .expect("write module");
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", marker]);
    git(repo, &["tag", tag]);
    git(repo, &["rev-parse", tag])
}

fn init_repo(root: &Path, name: &str) -> PathBuf {
    let repo = root.join(name);
    std::fs::create_dir_all(&repo).expect("mkdir");
    git(&repo, &["init", "-q", "-b", "main"]);
    repo
}

fn write_consumer(proj: &Path, git_url: &str, tag: &str, marker: &str) {
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    std::fs::write(
        proj.join("almide.toml"),
        format!(
            "[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n\
             [dependencies]\nfizz_protocol = {{ git = \"{git_url}\", tag = \"{tag}\" }}\n\n[permissions]\nallow = [\"IO.stdout\"]\n"
        ),
    )
    .expect("write manifest");
    std::fs::write(
        proj.join("src").join("main.almd"),
        format!(
            "import io\nimport fizz_protocol\n\n\
             effect fn main() -> Unit = {{\n  io.print(fizz_protocol.{marker}())\n}}\n"
        ),
    )
    .expect("write entry");
}

fn check(proj: &Path, home: &Path) -> (bool, String) {
    let mut cmd = Command::new(almide_bin());
    cmd.args(["check", "src/main.almd"]).current_dir(proj).env("HOME", home);
    let out = git_host::shared().env(&mut cmd).output().expect("spawn almide");
    (out.status.success(), String::from_utf8_lossy(&out.stderr).to_string())
}

fn locked(proj: &Path) -> (String, String) {
    let path = proj.join("almide.lock");
    let text = std::fs::read_to_string(&path)
        .unwrap_or_else(|e| panic!("read {}: {e}", path.display()));
    let entry = almide::project::parse_lock_file(&path)
        .unwrap_or_else(|e| panic!("parse lock:\n{text}\n{e}"))
        .into_iter()
        .find(|l| l.name == "fizz_protocol")
        .unwrap_or_else(|| panic!("no fizz_protocol entry in:\n{text}"));
    (entry.ref_name, entry.commit.to_string())
}

#[test]
fn two_sources_sharing_a_name_and_tag_each_resolve_their_own_commit() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = scratch("two-sources");
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("mkdir");

    let src_a = init_repo(&root, "srcA");
    let commit_a = commit_marker(&src_a, "from_a", "v0.2.2");
    let src_b = init_repo(&root, "srcB");
    let commit_b = commit_marker(&src_b, "from_b", "v0.2.2");
    assert_ne!(commit_a, commit_b, "the two sources must differ for this to test anything");

    let proj_a = root.join("projA");
    write_consumer(&proj_a, &git_host::shared().url_of(&src_a), "v0.2.2", "from_a");
    let (ok_a, stderr_a) = check(&proj_a, &home);
    assert!(ok_a, "projA should check against its own source:\n{stderr_a}");
    assert_eq!(locked(&proj_a), ("v0.2.2".into(), commit_a.clone()));

    let proj_b = root.join("projB");
    write_consumer(&proj_b, &git_host::shared().url_of(&src_b), "v0.2.2", "from_b");
    let (ok_b, stderr_b) = check(&proj_b, &home);
    assert!(
        ok_b,
        "projB got a different source's checkout — `from_b` is undefined in srcA:\n{stderr_b}"
    );
    let (ref_b, got_b) = locked(&proj_b);
    assert_eq!(ref_b, "v0.2.2");
    assert_eq!(
        got_b, commit_b,
        "projB's lock names srcB but records {got_b}; srcA's commit is {commit_a}. \
         That triple is unresolvable anywhere but this machine's cache (#2523)"
    );
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_fetch_negotiates_the_hybrid_key_exchange() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = scratch("hybrid-key-exchange");
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("mkdir");

    let src = init_repo(&root, "src");
    commit_marker(&src, "from_src", "v0.1.0");
    let proj = root.join("proj");
    write_consumer(&proj, &git_host::shared().url_of(&src), "v0.1.0", "from_src");
    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "the consumer should check against its source:\n{stderr}");

    let (hybrid, other) = git_host::shared().key_exchanges();
    assert!(hybrid > 0, "no handshake negotiated X25519MLKEM768 ({other} negotiated another group)");
    assert_eq!(other, 0, "{other} handshake(s) fell back from X25519MLKEM768 ({hybrid} negotiated it)");
    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn bumping_a_tag_records_the_new_tags_commit() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = scratch("tag-bump");
    let home = root.join("home");
    std::fs::create_dir_all(&home).expect("mkdir");

    let src = init_repo(&root, "src");
    let old_commit = commit_marker(&src, "in_v020", "v0.2.0");
    let new_commit = commit_marker(&src, "in_v022", "v0.2.2");
    assert_ne!(old_commit, new_commit);

    let proj = root.join("proj");
    write_consumer(&proj, &git_host::shared().url_of(&src), "v0.2.0", "in_v020");
    let (ok, stderr) = check(&proj, &home);
    assert!(ok, "the v0.2.0 pin should check:\n{stderr}");
    assert_eq!(locked(&proj), ("v0.2.0".into(), old_commit.clone()));

    write_consumer(&proj, &git_host::shared().url_of(&src), "v0.2.2", "in_v022");
    let (ok, stderr) = check(&proj, &home);
    assert!(
        ok,
        "the bumped manifest still built v0.2.0 — `in_v022` is undefined there:\n{stderr}"
    );
    let (ref_name, commit) = locked(&proj);
    assert_eq!(ref_name, "v0.2.2");
    assert_eq!(
        commit, new_commit,
        "the lock says ref v0.2.2 beside {commit}, which is v0.2.0's commit {old_commit} — \
         the entry was relabelled, not re-resolved (#2522)"
    );
    let _ = std::fs::remove_dir_all(&root);
}
