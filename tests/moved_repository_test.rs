#[path = "support/git_host.rs"]
mod git_host;

use git_host::GitHost;
use std::path::{Path, PathBuf};
use std::process::Command;

fn project(root: &Path, url: &str, trust: &str) -> PathBuf {
    let proj = root.join("proj");
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    std::fs::write(proj.join("src/main.almd"), "import moved\n\neffect fn main() -> Unit = println(moved.word())\n").expect("write entry");
    std::fs::write(
        proj.join("almide.toml"),
        format!("[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\nmoved = {{ git = \"{url}\", tag = \"v1.0.0\" }}\n\n{trust}[permissions]\nallow = [\"IO.stdout\"]\n"),
    )
    .expect("write manifest");
    let _ = std::fs::remove_file(proj.join("almide.lock"));
    proj
}

fn check(host: &GitHost, root: &Path, proj: &Path) -> (bool, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.args(["check", "src/main.almd"]).current_dir(proj).env("HOME", root.join("home"));
    let out = host.env(&mut cmd).output().expect("spawn almide");
    (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
}

#[test]
fn a_repository_moved_to_another_owner_is_refused_under_its_old_url_before_anything_is_fetched() {
    let root = std::env::temp_dir().join(format!("almide-moved-repo-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home")).expect("mkdir");
    let host = GitHost::start(&root);
    let old = format!("https://github.com/almide/moved-{}", std::process::id());
    let new = format!("https://github.com/elsewhere-{}/moved", std::process::id());
    let manifest = "[package]\nname = \"moved\"\nversion = \"1.0.0\"\n";
    host.publish(&old, &root.join("repo"), &[("almide.toml", manifest), ("src/mod.almd", "fn word() -> String = \"served\"\n")], &["v1.0.0"]);
    host.serve(&new, &root.join("repo"));

    let proj = project(&root, &old, "");
    let (ok, text) = check(&host, &root, &proj);
    assert!(ok, "an unmoved repository was refused:\n{text}");

    host.moved(&old, &new);
    let _ = std::fs::remove_dir_all(root.join("home/.almide"));
    let proj = project(&root, &old, "");
    let before = host.requests();
    let (ok, text) = check(&host, &root, &proj);
    assert!(!ok && text.contains("has moved") && text.contains(&new) && text.contains("[trust] owners"), "the moved repository was taken under its old URL:\n{text}");
    assert_eq!(host.requests(), before + 1, "something past the page was fetched:\n{text}");
    assert!(!proj.join("almide.lock").exists(), "the moved repository was locked");

    let owner = new.trim_start_matches("https://").rsplit_once('/').map(|(o, _)| o.to_string()).expect("owner");
    let proj = project(&root, &new, &format!("[trust]\nowners = [\"{owner}\"]\n\n"));
    let (ok, text) = check(&host, &root, &proj);
    assert!(ok, "the new URL with its owner trusted was refused:\n{text}");

    let _ = std::fs::remove_dir_all(&root);
}
