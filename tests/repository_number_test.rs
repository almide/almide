#[path = "support/git_host.rs"]
mod git_host;

use git_host::GitHost;
use std::path::{Path, PathBuf};
use std::process::Command;

const MANIFEST: &str = "[package]\nname = \"named\"\nversion = \"1.0.0\"\n";

fn project(root: &Path, url: &str, pin: &str) -> PathBuf {
    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    std::fs::write(proj.join("src/main.almd"), "import named\n\neffect fn main() -> Unit = println(named.word())\n").expect("write entry");
    std::fs::write(
        proj.join("almide.toml"),
        format!("[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nnamed = {{ git = \"{url}\", {pin} }}\n\n[permissions]\nallow = [\"IO.stdout\"]\n"),
    )
    .expect("write manifest");
    proj
}

fn almide(host: &GitHost, root: &Path, proj: &Path, args: &[&str]) -> (bool, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.args(args).current_dir(proj).env("HOME", root.join("home")).env_remove("GITHUB_TOKEN");
    let out = host.env(&mut cmd).output().expect("spawn almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn lock_of(proj: &Path) -> String {
    std::fs::read_to_string(proj.join("almide.lock")).unwrap_or_default()
}

fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-repo-number-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home")).expect("mkdir");
    root
}

fn publish(host: &GitHost, url: &str, dir: &Path, word: &str, tags: &[&str]) {
    host.publish(url, dir, &[("almide.toml", MANIFEST), ("src/mod.almd", &format!("fn word() -> String = \"{word}\"\n"))], tags);
}

#[test]
fn the_lock_records_the_repository_number_and_a_later_build_does_not_ask_again() {
    let root = scratch("records");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/named-{}", std::process::id());
    publish(&host, &url, &root.join("repo"), "first", &["v1.0.0"]);
    let proj = project(&root, &url, "tag = \"v1.0.0\"");

    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "{text}");
    let number = host.repository_number(&url).expect("served");
    assert!(lock_of(&proj).contains(&format!(", repo = {number} }}")), "the lock does not record repository {number}:\n{}", lock_of(&proj));

    let asked = host.api_requests();
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "{text}");
    assert_eq!(host.api_requests(), asked, "a build that does not change the lock asked GitHub again");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_repository_created_again_under_the_locked_url_is_refused_on_update() {
    let root = scratch("recreated-branch");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/taken-{}", std::process::id());
    publish(&host, &url, &root.join("repo"), "original", &[]);
    let proj = project(&root, &url, "branch = \"main\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "{text}");
    let locked = lock_of(&proj);
    let was = host.repository_number(&url).expect("served");
    assert!(locked.contains(&format!("repo = {was}")), "{locked}");

    publish(&host, &url, &root.join("other"), "replaced", &[]);
    let now = host.repository_number(&url).expect("served");
    assert_ne!(was, now);
    let (ok, text) = almide(&host, &root, &proj, &["update", "named"]);
    assert!(!ok && text.contains("a different repository answers") && text.contains(&was.to_string()) && text.contains(&now.to_string()), "the repository created again was taken:\n{text}");
    assert_eq!(lock_of(&proj), locked, "the lock changed");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_new_tag_from_a_repository_created_again_is_refused() {
    let root = scratch("recreated-tag");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/retagged-{}", std::process::id());
    publish(&host, &url, &root.join("repo"), "original", &["v1.0.0"]);
    let proj = project(&root, &url, "tag = \"v1.0.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "{text}");
    let locked = lock_of(&proj);

    publish(&host, &url, &root.join("other"), "replaced", &["v1.1.0"]);
    let proj = project(&root, &url, "tag = \"v1.1.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("a different repository answers"), "a tag of the repository created again was taken:\n{text}");
    assert_eq!(lock_of(&proj), locked, "the lock changed");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_lock_written_before_the_number_gets_it_on_the_next_write() {
    let root = scratch("backfill");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/older-{}", std::process::id());
    publish(&host, &url, &root.join("repo"), "first", &["v1.0.0"]);
    let proj = project(&root, &url, "tag = \"v1.0.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "{text}");
    let number = host.repository_number(&url).expect("served");
    let without = lock_of(&proj).replace(&format!(", repo = {number}"), "");
    std::fs::write(proj.join("almide.lock"), &without).expect("write lock");

    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd", "--locked"]);
    assert!(ok, "--locked counted a missing number as a change:\n{text}");
    assert_eq!(lock_of(&proj), without);

    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "{text}");
    assert!(lock_of(&proj).contains(&format!("repo = {number}")), "{}", lock_of(&proj));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_question_github_does_not_answer_writes_no_lock() {
    let root = scratch("unanswered");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/limited-{}", std::process::id());
    publish(&host, &url, &root.join("repo"), "first", &["v1.0.0"]);
    let proj = project(&root, &url, "tag = \"v1.0.0\"");
    host.answer_api_with(403);
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("could not confirm which repository") && text.contains("GITHUB_TOKEN"), "{text}");
    assert!(!proj.join("almide.lock").exists(), "a lock was written for a repository GitHub did not name:\n{}", lock_of(&proj));

    let _ = std::fs::remove_dir_all(&root);
}

fn publish_naming(host: &GitHost, url: &str, dir: &Path, repository: &str) {
    let manifest = format!("{MANIFEST}repository = \"{repository}\"\n");
    host.publish(url, dir, &[("almide.toml", &manifest), ("src/mod.almd", "fn word() -> String = \"named\"\n")], &["v1.0.0"]);
}

#[test]
fn a_package_that_names_the_repository_it_was_fetched_from_passes() {
    let root = scratch("names-itself");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/itself-{}", std::process::id());
    publish_naming(&host, &url, &root.join("repo"), &url.replace("almide/itself", "Almide/Itself"));
    let proj = project(&root, &url, "tag = \"v1.0.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "a package naming its own repository was refused:\n{text}");
    let (ok, text) = almide(&host, &root, &proj, &["deps"]);
    assert!(ok && !text.contains("repository not named"), "{text}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_package_that_names_another_repository_is_refused_and_not_locked() {
    let root = scratch("names-other");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/copy-{}", std::process::id());
    let named = format!("https://github.com/elsewhere-{}/original", std::process::id());
    publish_naming(&host, &url, &root.join("repo"), &named);
    let proj = project(&root, &url, "tag = \"v1.0.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("names its repository as") && text.contains(&named) && text.contains(&url) && text.contains("[trust] owners"), "{text}");
    assert!(!proj.join("almide.lock").exists(), "{}", lock_of(&proj));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_repository_that_is_not_a_git_source_is_refused_naming_it() {
    let root = scratch("names-garbage");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/garbled-{}", std::process::id());
    publish_naming(&host, &url, &root.join("repo"), "a home page");
    let proj = project(&root, &url, "tag = \"v1.0.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("does not read as a git source") && text.contains("a home page"), "{text}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn deps_names_a_direct_dependency_that_does_not_name_its_repository() {
    let root = scratch("unnamed");
    let host = GitHost::start(&root);
    let url = format!("https://github.com/almide/unnamed-{}", std::process::id());
    publish(&host, &url, &root.join("repo"), "first", &["v1.0.0"]);
    let proj = project(&root, &url, "tag = \"v1.0.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["deps"]);
    assert!(ok && text.contains("repository not named: `named`"), "{text}");

    let _ = std::fs::remove_dir_all(&root);
}
