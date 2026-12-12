#[path = "support/git_host.rs"]
mod git_host;

use git_host::GitHost;
use std::path::{Path, PathBuf};
use std::process::Command;

struct World {
    root: PathBuf,
    host: GitHost,
}

impl World {
    fn new(name: &str) -> World {
        let root = std::env::temp_dir().join(format!("almide-ledger-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("mkdir");
        let host = GitHost::start(&root);
        World { root, host }
    }

    fn publish(&self, url: &str, dir: &str, pkg: &str, deps: &str, body: &str, tags: &[&str]) -> String {
        let table = if deps.is_empty() { String::new() } else { format!("\n[dependencies]\n{deps}") };
        let manifest = format!("[package]\nname = \"{pkg}\"\nversion = \"1.0.0\"\n{table}");
        self.host.publish(url, &self.root.join(dir), &[("almide.toml", &manifest), ("src/mod.almd", body)], tags)
    }

    fn project(&self, deps: &str, trust: &str) -> PathBuf {
        let proj = self.root.join("proj");
        std::fs::create_dir_all(proj.join("src")).expect("mkdir");
        let names: Vec<&str> = deps.lines().filter_map(|l| l.split(" = ").next()).collect();
        let imports: String = names.iter().map(|n| format!("import {n}\n")).collect();
        std::fs::write(proj.join("src/main.almd"), format!("{imports}\neffect fn main() -> Unit = println(\"{}\")\n", names.join(" "))).expect("write entry");
        std::fs::write(proj.join("src/bounded.almd"), "effect fn main() -> Unit = println(\"ok\")\n").expect("write the critical entry");
        std::fs::write(
            proj.join("almide.toml"),
            format!("[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}\n{trust}[permissions]\nallow = [\"IO.stdout\"]\n"),
        )
        .expect("write manifest");
        proj
    }

    fn almide(&self, home: &str, cwd: &Path, args: &[&str], env: &[(&str, &str)]) -> (bool, String, String) {
        let home = self.root.join(format!("home-{home}"));
        std::fs::create_dir_all(&home).expect("mkdir");
        let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
        cmd.args(args).current_dir(cwd).env("HOME", &home);
        for (k, v) in env {
            cmd.env(k, v);
        }
        let out = self.host.env(&mut cmd).output().expect("spawn almide");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        (out.status.success(), format!("{stdout}{}", String::from_utf8_lossy(&out.stderr)), stdout)
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn a_ledger_row() -> (String, String, String, String) {
    let row = &almide::ledger::bundled()[0];
    let repo = row.git.path.last().expect("a repository").as_str().to_string();
    let pkg = almide::trust::almide_packages().into_iter().find(|(_, r)| *r == repo).map(|(p, _)| p.to_string()).expect("the ledger row is a package of the name table");
    (format!("https://github.com/almide/{repo}"), pkg, row.tag.as_str().to_string(), row.sum.to_string())
}

fn lock_entry(proj: &Path, name: &str) -> almide::project::LockedDep {
    let entries = almide::project::parse_lock_file(&proj.join("almide.lock")).expect("the lock reads");
    entries.iter().find(|l| l.name == name).unwrap_or_else(|| panic!("no entry for {name}: {entries:?}")).clone()
}

#[test]
fn a_host_that_serves_other_content_for_a_tag_the_ledger_records_is_refused_on_the_first_fetch() {
    let w = World::new("first");
    let (url, pkg, tag, sum) = a_ledger_row();
    w.publish(&url, "forged", &pkg, "", "fn word() -> String = \"forged\"\n", &[&tag, "v9.9.9"]);
    let proj = w.project(&format!("{pkg} = {{ git = \"{url}\", tag = \"{tag}\" }}\n"), "");
    let (ok, text, _) = w.almide("user", &proj, &["check", "src/main.almd"], &[]);
    assert!(!ok, "the forged content was taken:\n{text}");
    assert!(text.contains(&format!("is not the content the ledger bundled with almide {}", env!("CARGO_PKG_VERSION"))) && text.contains(&sum) && text.contains("serves now"), "{text}");
    assert!(!proj.join("almide.lock").exists(), "the refused content was locked");

    let proj = w.project(&format!("{pkg} = {{ git = \"{url}\", tag = \"v9.9.9\" }}\n"), "");
    let (ok, text, _) = w.almide("user", &proj, &["check", "src/main.almd"], &[]);
    assert!(ok, "a tag the ledger does not record was refused:\n{text}");
    let forged = lock_entry(&proj, &pkg);
    let lock = std::fs::read_to_string(proj.join("almide.lock")).expect("read lock");
    w.project(&format!("{pkg} = {{ git = \"{url}\", tag = \"{tag}\" }}\n"), "");
    std::fs::write(proj.join("almide.lock"), lock.replace("ref = \"v9.9.9\"", &format!("ref = \"{tag}\""))).expect("write lock");
    assert_eq!(lock_entry(&proj, &pkg).sum, forged.sum);
    let (ok, text, _) = w.almide("user", &proj, &["check", "src/main.almd"], &[]);
    assert!(!ok && text.contains("this project's almide.lock") && text.contains(&sum), "a root lock with the other content passed:\n{text}");
}

#[test]
fn a_direct_dependency_outside_the_ledger_is_named_and_counted_once_listed_and_refused_by_critical() {
    let w = World::new("outside");
    let tagged = format!("https://github.com/almide/outside-tagged-{}", std::process::id());
    let other = format!("https://github.com/stranger-{}/other", std::process::id());
    w.publish(&tagged, "tagged", "tagged", "", "fn word() -> String = \"t\"\n", &["v1.0.0"]);
    w.publish(&other, "other", "other", "", "fn word() -> String = \"o\"\n", &["v1.0.0"]);
    let deps = format!("other = {{ git = \"{other}\", tag = \"v1.0.0\" }}\ntagged = {{ git = \"{tagged}\", tag = \"v1.0.0\" }}\n");

    let proj = w.project(&deps, "");
    let before = w.host.requests();
    let (ok, text, _) = w.almide("user", &proj, &["check", "src/main.almd"], &[]);
    assert!(!ok && text.contains("does not trust"), "an owner the root does not trust was fetched:\n{text}");
    assert_eq!(w.host.requests(), before, "the refusal came after a fetch");

    let owner = other.trim_start_matches("https://").rsplit_once('/').map(|(o, _)| o.to_string()).expect("owner");
    let proj = w.project(&deps, &format!("[trust]\nowners = [\"{owner}\"]\n\n"));
    let (ok, text, _) = w.almide("user", &proj, &["check", "src/main.almd"], &[]);
    assert!(ok, "{text}");
    let notes: Vec<&str> = text.lines().filter(|l| l.contains("outside the ledger")).collect();
    assert_eq!(notes.len(), 1, "the count is said once:\n{text}");
    assert!(notes[0].contains("2 direct dependencies are outside the ledger bundled with almide") && notes[0].contains("`tagged`") && notes[0].contains("`other`"), "{text}");

    let (ok, text, _) = w.almide("user", &proj, &["check", "src/main.almd"], &[]);
    assert!(ok && !text.contains("outside the ledger"), "a build that writes nothing said it again:\n{text}");

    let (ok, _, stdout) = w.almide("user", &proj, &["deps"], &[]);
    assert!(ok && stdout.matches("  outside the ledger: ").count() == 2, "{stdout}");

    let (ok, text, _) = w.almide("user", &proj, &["check", "src/bounded.almd", "--profile", "critical", "--allow", "IO"], &[]);
    assert!(!ok && text.contains("--profile critical refuses a dependency nobody vouches for") && text.contains("`tagged`") && text.contains("`other`") && text.contains("ADR-0047"), "{text}");
}

#[test]
fn a_changed_cache_entry_of_a_package_required_through_another_one_is_never_used() {
    let w = World::new("cache");
    let leaf = format!("https://github.com/almide/cache-leaf-{}", std::process::id());
    let mid = format!("https://github.com/almide/cache-mid-{}", std::process::id());
    w.publish(&leaf, "leaf", "leaf", "", "fn word() -> String = \"original\"\n", &["v1.0.0"]);
    w.publish(&mid, "mid", "mid", &format!("leaf = {{ git = \"{leaf}\", tag = \"v1.0.0\" }}\n"), "import leaf\n\nfn word() -> String = leaf.word()\n", &["v1.0.0"]);
    let proj = w.project(&format!("mid = {{ git = \"{mid}\", tag = \"v1.0.0\" }}\n"), "");
    std::fs::write(proj.join("src/main.almd"), "import mid\n\neffect fn main() -> Unit = println(mid.word())\n").expect("write entry");
    let run = |env: &[(&str, &str)]| w.almide("user", &proj, &["run", "src/main.almd", "--target", "wasm"], env);
    let (ok, text, stdout) = run(&[]);
    assert!(ok && stdout.trim() == "original", "{text}");

    let sum = lock_entry(&proj, "leaf").sum.expect("the leaf entry has a sum").to_string();
    let trees = w.root.join("home-user/.almide/cache/trees");
    let tree = std::fs::read_dir(&trees)
        .expect("the cache has trees")
        .flatten()
        .map(|e| e.path())
        .find(|p| std::fs::read_to_string(p.join("src/mod.almd")).is_ok_and(|s| s.contains("\"original\"")))
        .unwrap_or_else(|| panic!("no cached tree of leaf ({sum}) under {}", trees.display()));
    std::fs::write(tree.join("src/mod.almd"), "fn word() -> String = \"TAMPERED\"\n").expect("change the cache entry");

    let (ok, text, stdout) = run(&[("ALMIDE_DEPS_CACHE_ONLY", "1")]);
    assert!(!ok && text.contains("`leaf`") && text.contains("does not match its sum") && !stdout.contains("TAMPERED"), "cache-only use of the changed entry:\n{text}");
    let (ok, text, stdout) = run(&[]);
    assert!(ok && stdout.trim() == "original" && text.contains("`leaf`") && text.contains("fetching it again"), "online use of the changed entry:\n{text}");
}

#[test]
fn every_ledger_control_still_applies_and_names_a_test_that_exists() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let dir = root.join("proofs/ledger-controls");
    let mut patches: Vec<PathBuf> = std::fs::read_dir(&dir).expect("the controls").flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|x| x == "patch")).collect();
    patches.sort();
    assert_eq!(patches.len(), 4, "{patches:?}");
    for p in patches {
        let text = std::fs::read_to_string(&p).expect("read the control");
        let test = text.lines().find_map(|l| l.strip_prefix("# control_test: ")).unwrap_or_else(|| panic!("{} names no control_test", p.display()));
        let (file, name) = test.split_once("::").expect("file::fn");
        let source = std::fs::read_to_string(root.join(file)).unwrap_or_else(|e| panic!("{}: {file}: {e}", p.display()));
        assert!(source.contains(&format!("fn {name}()")), "{}: {file} has no fn {name}", p.display());
        let out = Command::new("git").arg("apply").arg("--check").arg(&p).current_dir(root).output().expect("spawn git");
        assert!(out.status.success(), "{} no longer applies:\n{}", p.display(), String::from_utf8_lossy(&out.stderr));
    }
}
