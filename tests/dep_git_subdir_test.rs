#[path = "support/git_host.rs"]
mod git_host;

use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn host() -> &'static git_host::GitHost {
    static HOST: std::sync::OnceLock<git_host::GitHost> = std::sync::OnceLock::new();
    HOST.get_or_init(|| git_host::GitHost::start(&std::env::temp_dir().join(format!("almide-issue3381-host-{}", std::process::id()))))
}

fn url_for(repo: &Path) -> String {
    let tag = repo.parent().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let url = format!("https://github.com/almide/almide-ui-{}", tag.rsplit('-').nth(1).unwrap_or("x"));
    host().serve(&url, repo);
    url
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

fn commit_monorepo(repo: &Path) -> String {
    std::fs::create_dir_all(repo).expect("mkdir");
    git(repo, &["init", "-q", "-b", "main"]);
    for pkg in ["almide_ui", "snaidhm"] {
        let dir = repo.join(pkg).join("src");
        std::fs::create_dir_all(&dir).expect("mkdir");
        std::fs::write(
            repo.join(pkg).join("almide.toml"),
            format!("[package]\nname = \"{pkg}\"\nversion = \"0.1.0\"\n"),
        )
        .expect("write manifest");
        std::fs::write(dir.join("mod.almd"), format!("fn hello() -> String = \"{pkg}\"\n")).expect("write module");
    }
    std::fs::write(repo.join("README.md"), "two packages\n").expect("write readme");
    git(repo, &["add", "-A"]);
    git(repo, &["commit", "-q", "-m", "packages"]);
    git(repo, &["tag", "v0.1.0"]);
    git(repo, &["rev-parse", "v0.1.0"])
}

fn dep(name: &str, repo: &Path, subdir: &str) -> String {
    format!("{name} = {{ git = \"{}\", tag = \"v0.1.0\", subdir = \"{subdir}\" }}", url_for(repo))
}

fn write_project(proj: &Path, deps: &[String], main: &str) {
    std::fs::create_dir_all(proj.join("src")).expect("mkdir");
    let _ = std::fs::remove_file(proj.join("almide.lock"));
    std::fs::write(
        proj.join("almide.toml"),
        format!("[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\n{}\n\n[permissions]\nallow = [\"IO.stdout\"]\n", deps.join("\n")),
    )
    .expect("write manifest");
    std::fs::write(proj.join("src").join("main.almd"), main).expect("write entry");
}

fn almide(proj: &Path, home: &Path, args: &[&str]) -> Output {
    let mut cmd = Command::new(almide_bin());
    cmd.args(args).current_dir(proj).env("HOME", home);
    host().env(&mut cmd).output().expect("spawn almide")
}

fn stderr(o: &Output) -> String {
    String::from_utf8_lossy(&o.stderr).to_string()
}

fn shared_checkouts(home: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(home.join(".almide/cache/trees"))
        .map(|r| r.flatten().map(|e| e.path()).filter(|p| !p.file_name().unwrap().to_string_lossy().starts_with('.')).collect())
        .unwrap_or_default()
}

fn scratch(tag: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!("almide-issue3381-{tag}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("home")).expect("mkdir");
    root
}

const MAIN_BOTH: &str = "import io\nimport almide_ui\nimport snaidhm\n\n\
     effect fn main() -> Unit = {\n  io.print(almide_ui.hello() + snaidhm.hello())\n}\n";

#[test]
fn two_subdir_packages_of_one_repository_resolve_lock_and_share_a_clone() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = scratch("ok");
    let home = root.join("home");
    let repo = root.join("almide-ui");
    let commit = commit_monorepo(&repo);
    let proj = root.join("proj");
    write_project(&proj, &[dep("almide_ui", &repo, "almide_ui"), dep("snaidhm", &repo, "./snaidhm/")], MAIN_BOTH);

    let out = almide(&proj, &home, &["check", "src/main.almd"]);
    assert!(out.status.success(), "check should succeed:\n{}", stderr(&out));
    let fetches = stderr(&out).matches("Fetching").count();
    assert_eq!(fetches, 1, "two packages of one repository at one ref must be fetched once:\n{}", stderr(&out));
    assert_eq!(shared_checkouts(&home).len(), 1, "one shared checkout: {:?}", shared_checkouts(&home));

    let lock = almide::project::parse_lock_file(&proj.join("almide.lock")).expect("lock");
    assert_eq!(lock.len(), 2, "{lock:?}");
    for (name, sub) in [("almide_ui", "almide_ui"), ("snaidhm", "snaidhm")] {
        let e = lock.iter().find(|l| l.name == name).unwrap_or_else(|| panic!("no {name} entry: {lock:?}"));
        assert_eq!(e.subdir.as_deref(), Some(sub));
        assert_eq!(e.commit.as_str(), commit);
        assert_eq!(e.ref_name, "v0.1.0");
    }

    let out = almide(&proj, &home, &["check", "src/main.almd"]);
    assert!(out.status.success(), "the locked check should succeed:\n{}", stderr(&out));
    assert_eq!(stderr(&out).matches("Fetching").count(), 0, "{}", stderr(&out));
    assert_eq!(shared_checkouts(&home).len(), 1, "the ref checkout, reused at the locked commit: {:?}", shared_checkouts(&home));

    let out = almide(&proj, &home, &["deps", "--path", "snaidhm"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let printed = String::from_utf8_lossy(&out.stdout).trim().to_string();
    assert!(printed.ends_with("snaidhm/src"), "deps --path printed {printed}");
    assert!(Path::new(&printed).join("mod.almd").is_file(), "{printed}");

    let out = almide(&proj, &home, &["deps"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("(v0.1.0) subdir almide_ui"), "{}", String::from_utf8_lossy(&out.stdout));

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn a_subdir_that_is_not_this_package_is_refused_with_what_was_found() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = scratch("bad");
    let home = root.join("home");
    let repo = root.join("almide-ui");
    commit_monorepo(&repo);
    let proj = root.join("proj");
    let main_one = "import io\nimport almide_ui\n\neffect fn main() -> Unit = {\n  io.print(almide_ui.hello())\n}\n";
    let check = |deps: &[String]| {
        write_project(&proj, deps, main_one);
        let out = almide(&proj, &home, &["check", "src/main.almd"]);
        assert!(!out.status.success(), "check must fail for {deps:?}");
        stderr(&out)
    };

    let e = check(&[dep("almide_ui", &repo, "snaidhm")]);
    assert!(e.contains("almide.toml:6: dependency `almide_ui` names subdir `snaidhm`, whose package is `snaidhm`"), "{e}");
    assert!(e.contains("rename the key to `snaidhm`"), "{e}");

    let e = check(&[dep("almide_ui", &repo, "pkgs/almide_ui")]);
    assert!(e.contains("subdir `pkgs/almide_ui` of dependency `almide_ui` does not exist"), "{e}");
    assert!(e.contains("`almide_ui`, `snaidhm`"), "{e}");

    let e = check(&[format!("almide_ui = {{ git = \"{}\", tag = \"v0.1.0\" }}", url_for(&repo))]);
    assert!(e.contains("needs a `subdir`") && e.contains("`subdir = \"almide_ui\"`"), "{e}");

    let e = check(&[dep("almide_ui", &repo, "../almide_ui")]);
    assert!(e.contains("almide.toml:6: invalid `subdir = \"../almide_ui\"`") && e.contains("`..` is not allowed"), "{e}");
    let e = check(&[dep("almide_ui", &repo, "/abs")]);
    assert!(e.contains("it is an absolute path"), "{e}");
    let e = check(&["almide_ui = { path = \"../almide-ui\", subdir = \"almide_ui\" }".to_string()]);
    assert!(e.contains("`subdir` applies to git dependencies only"), "{e}");
    assert!(e.contains("write `path = \"../almide-ui/almide_ui\"`"), "{e}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn add_with_subdir_writes_the_entry_only_after_the_package_resolves() {
    if !tools_available() {
        eprintln!("skipping: almide or git not available");
        return;
    }
    let root = scratch("add");
    let home = root.join("home");
    let repo = root.join("almide-ui");
    commit_monorepo(&repo);
    let proj = root.join("proj");
    std::fs::create_dir_all(&proj).expect("mkdir");
    let manifest = "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n";
    std::fs::write(proj.join("almide.toml"), manifest).expect("write");
    let url = url_for(&repo);

    let out = almide(&proj, &home, &["add", "ui", "--git", &url, "--tag", "v0.1.0", "--subdir", "almide_ui"]);
    assert!(!out.status.success());
    assert!(stderr(&out).contains("whose package is `almide_ui`"), "{}", stderr(&out));
    assert_eq!(std::fs::read_to_string(proj.join("almide.toml")).unwrap(), manifest);

    let out = almide(&proj, &home, &["add", "almide_ui", "--git", &url, "--tag", "v0.1.0", "--subdir", "almide_ui/"]);
    assert!(out.status.success(), "{}", stderr(&out));
    let written = std::fs::read_to_string(proj.join("almide.toml")).unwrap();
    assert!(written.contains(&format!("almide_ui = {{ git = \"{url}\", tag = \"v0.1.0\", subdir = \"almide_ui\" }}")), "{written}");

    let _ = std::fs::remove_dir_all(&root);
}

#[test]
fn the_manifest_reader_normalizes_and_refuses_subdirs() {
    let dir = std::env::temp_dir().join(format!("almide-issue3381-parse-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir");
    let toml = dir.join("almide.toml");
    let parse = |dep: &str| {
        std::fs::write(&toml, format!("[package]\nname = \"app\"\n\n[dependencies]\n{dep}\n\n[permissions]\nallow = [\"IO.stdout\"]\n")).unwrap();
        almide::project::parse_toml(&toml)
    };
    let p = parse("c = { git = \"https://x.example/o/r\", subdir = \"./pkgs//c/\" }").expect("parse");
    assert_eq!(p.dependencies[0].subdir.as_deref(), Some("pkgs/c"));
    let p = parse("c = { git = \"https://x.example/o/r\" }").expect("parse");
    assert_eq!(p.dependencies[0].subdir, None);
    for (bad, why) in [
        ("\"\"", "it is empty"),
        ("\".\"", "names the repository root"),
        ("\"a/../b\"", "`..` is not allowed"),
        ("\"a\\\\b\"", "uses `/` on every platform"),
        ("\"C:/x\"", "absolute path"),
        ("3", "must be a string"),
    ] {
        let e = parse(&format!("c = {{ git = \"https://x.example/o/r\", subdir = {bad} }}")).expect_err(bad);
        assert!(e.contains(":5:") && e.contains(why), "{bad}: {e}");
        let content = std::fs::read_to_string(&toml).unwrap();
        assert!(almide::project::check_manifest(&toml, &content).is_err(), "{bad}");
    }
    let _ = std::fs::remove_dir_all(&dir);
}
