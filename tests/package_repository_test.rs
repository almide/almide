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
    cmd.args(args).current_dir(proj).env("HOME", root.join("home"));
    let out = host.env(&mut cmd).output().expect("spawn almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

fn lock_of(proj: &Path) -> String {
    std::fs::read_to_string(proj.join("almide.lock")).unwrap_or_default()
}

fn scratch(name: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-package-repository-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home")).expect("mkdir");
    root
}

fn publish(host: &GitHost, url: &str, dir: &Path, word: &str, tags: &[&str]) {
    host.publish(url, dir, &[("almide.toml", MANIFEST), ("src/mod.almd", &format!("fn word() -> String = \"{word}\"\n"))], tags);
}

fn publish_naming(host: &GitHost, url: &str, dir: &Path, repository: &str) {
    let manifest = format!("{MANIFEST}repository = \"{repository}\"\n");
    host.publish(url, dir, &[("almide.toml", &manifest), ("src/mod.almd", "fn word() -> String = \"named\"\n")], &["v1.0.0"]);
}

#[test]
fn a_repository_moved_away_is_refused_under_its_old_url_when_it_names_its_new_one() {
    let root = scratch("moved");
    let host = GitHost::start(&root);
    let old = format!("https://github.com/almide/moved-{}", std::process::id());
    let new = format!("https://github.com/elsewhere-{}/moved", std::process::id());
    publish_naming(&host, &old, &root.join("repo"), &old);
    let proj = project(&root, &old, "tag = \"v1.0.0\"");
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(ok, "the repository before its move was refused:\n{text}");

    publish_naming(&host, &new, &root.join("moved"), &new);
    host.serve(&old, &root.join("moved"));
    let _ = std::fs::remove_dir_all(root.join("home/.almide"));
    let _ = std::fs::remove_file(proj.join("almide.lock"));
    let (ok, text) = almide(&host, &root, &proj, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("names its repository as") && text.contains(&new) && text.contains(&old), "the moved repository was taken under its old URL:\n{text}");
    assert!(!proj.join("almide.lock").exists(), "{}", lock_of(&proj));

    let _ = std::fs::remove_dir_all(&root);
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
