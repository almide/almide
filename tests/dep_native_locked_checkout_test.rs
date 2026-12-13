#[path = "support/git_host.rs"]
mod git_host;

use std::path::{Path, PathBuf};
use std::process::Command;

fn write(path: PathBuf, body: &str) {
    std::fs::create_dir_all(path.parent().unwrap()).expect("mkdir");
    std::fs::write(path, body).expect("write");
}

fn git(dir: &Path, args: &[&str]) {
    let out = Command::new("git")
        .current_dir(dir)
        .args(["-c", "user.name=t", "-c", "user.email=t@t", "-c", "commit.gpgsign=false"])
        .args(args)
        .output()
        .expect("spawn git");
    assert!(out.status.success(), "git {:?}: {}", args, String::from_utf8_lossy(&out.stderr));
}

fn native_rs(n: i64) -> String {
    format!("pub fn number() -> i64 {{ {n} }}\n")
}

fn real_home_dir(var: &str, below_home: &str) -> PathBuf {
    std::env::var_os(var).map(PathBuf::from).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("HOME").expect("HOME")).join(below_home)
    })
}

fn run(root: &Path) -> String {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.current_dir(root.join("app"))
        .env("CARGO_HOME", real_home_dir("CARGO_HOME", ".cargo"))
        .env("RUSTUP_HOME", real_home_dir("RUSTUP_HOME", ".rustup"))
        .env("HOME", root.join("home"))
        .env("ALMIDE_RUN_PROJECT_DIR", root.join(".run"))
        .args(["run", "src/main.almd"]);
    let out = git_host::shared().env(&mut cmd).output().expect("spawn almide");
    assert!(out.status.success(), "almide run failed\n{}", String::from_utf8_lossy(&out.stderr));
    String::from_utf8_lossy(&out.stdout).into_owned()
}

#[test]
fn a_locked_git_dependency_builds_its_natives_from_the_locked_commit() {
    let root = std::env::temp_dir().join(format!("almide-issue3094-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let repo = root.join("natrepo");
    write(repo.join("almide.toml"), "[package]\nname = \"nat\"\nversion = \"0.1.0\"\n");
    write(repo.join("src/mod.almd"), "@extern(rust, \"crate::natval\", \"number\")\nfn number() -> Int = _\n");
    write(repo.join("native/natval.rs"), &native_rs(1));
    git(&repo, &["init", "-q", "-b", "main"]);
    git(&repo, &["add", "."]);
    git(&repo, &["commit", "-q", "-m", "one"]);

    let url = git_host::shared().url_of(&repo);
    write(
        root.join("app/almide.toml"),
        &format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\nnat = {{ git = \"{url}\" }}\n\n[permissions]\nallow = [\"IO.stdout\"]\nnative = [\"nat\"]\n"),
    );
    write(
        root.join("app/src/main.almd"),
        "import nat\n\neffect fn main() -> Unit = println(int.to_string(nat.number()))\n",
    );

    assert_eq!(run(&root), "1\n", "baseline");
    assert!(root.join("app/almide.lock").exists(), "the first build writes almide.lock");

    write(repo.join("native/natval.rs"), &native_rs(2));
    git(&repo, &["commit", "-q", "-am", "two"]);

    let _ = std::fs::remove_dir_all(root.join("home"));
    let _ = std::fs::remove_dir_all(root.join(".run"));
    assert_eq!(run(&root), "1\n", "the natives came from the branch head, not the locked commit");

    let _ = std::fs::remove_dir_all(&root);
}
