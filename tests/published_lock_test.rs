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

struct World {
    root: PathBuf,
    tag: String,
}

impl World {
    fn new(name: &str) -> Option<World> {
        let ready = Command::new(almide_bin()).arg("--version").output().is_ok() && Command::new("git").arg("--version").output().is_ok_and(|o| o.status.success());
        if !ready {
            eprintln!("skipping: almide or git not available");
            return None;
        }
        let root = std::env::temp_dir().join(format!("almide-published-lock-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("mkdir");
        Some(World { root, tag: format!("{name}-{}", std::process::id()) })
    }

    fn url(&self, pkg: &str) -> String {
        format!("https://github.com/almide/{pkg}-{}", self.tag)
    }

    fn tagged(&self, pkg: &str) -> String {
        format!("{pkg} = {{ git = \"{}\", tag = \"v1.0.0\" }}\n", self.url(pkg))
    }

    fn branch(&self, pkg: &str) -> String {
        format!("{pkg} = {{ git = \"{}\" }}\n", self.url(pkg))
    }

    fn leaf(&self, word: &str) -> String {
        self.publish("leaf", "", &format!("fn word() -> String = \"{word}\"\n"))
    }

    fn publish(&self, pkg: &str, deps: &str, body: &str) -> String {
        let table = if deps.is_empty() { String::new() } else { format!("\n[dependencies]\n{deps}") };
        let manifest = format!("[package]\nname = \"{pkg}\"\nversion = \"1.0.0\"\n{table}");
        git_host::shared().publish(&self.url(pkg), &self.root.join(pkg), &[("almide.toml", &manifest), ("src/mod.almd", body)], &["v1.0.0"])
    }

    fn requirer(&self, pkg: &str, deps: &str) {
        self.publish(pkg, deps, "import leaf\n\nfn word() -> String = leaf.word()\n");
    }

    fn locked_requirer(&self, pkg: &str, deps: &str) {
        self.requirer(pkg, deps);
        let (ok, text) = self.almide(&format!("author-{pkg}"), &self.root.join(pkg), &["check", "src/mod.almd"]);
        assert!(ok, "the author of {pkg} could not check it:\n{text}");
        assert!(self.root.join(pkg).join("almide.lock").exists(), "{text}");
        self.requirer(pkg, deps);
    }

    fn rewrite_lock(&self, pkg: &str, deps: &str, edit: impl Fn(&str) -> String) {
        let path = self.root.join(pkg).join("almide.lock");
        let text = std::fs::read_to_string(&path).expect("read the published lock");
        let edited = edit(&text);
        assert_ne!(text, edited, "the edit changed nothing");
        std::fs::write(&path, edited).expect("write the published lock");
        self.requirer(pkg, deps);
    }

    fn project(&self, deps: &str) -> PathBuf {
        let proj = self.root.join("proj");
        std::fs::create_dir_all(proj.join("src")).expect("mkdir");
        let names: Vec<&str> = deps.lines().filter_map(|l| l.split(" = ").next()).collect();
        let imports: String = names.iter().map(|n| format!("import {n}\n")).collect();
        let words: Vec<String> = names.iter().map(|n| format!("{n}.word()")).collect();
        std::fs::write(proj.join("src/main.almd"), format!("{imports}\neffect fn main() -> Unit = println({})\n", words.join(" + "))).expect("write entry");
        std::fs::write(
            proj.join("almide.toml"),
            format!("[package]\nname = \"consumer\"\nversion = \"0.1.0\"\n\n[dependencies]\n{deps}\n[permissions]\nallow = [\"IO.stdout\"]\n"),
        )
        .expect("write manifest");
        proj
    }

    fn almide(&self, home: &str, cwd: &Path, args: &[&str]) -> (bool, String) {
        let home = self.root.join(format!("home-{home}"));
        std::fs::create_dir_all(&home).expect("mkdir");
        let mut cmd = Command::new(almide_bin());
        cmd.args(args).current_dir(cwd).env("HOME", home);
        let out = git_host::shared().env(&mut cmd).output().expect("spawn almide");
        (out.status.success(), format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr)))
    }

    fn check(&self, proj: &Path) -> (bool, String) {
        self.almide("user", proj, &["check", "src/main.almd"])
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

fn leaf_entry(proj: &Path) -> almide::project::LockedDep {
    let entries = almide::project::parse_lock_file(&proj.join("almide.lock")).expect("the lock reads");
    entries.iter().find(|l| l.name == "leaf").unwrap_or_else(|| panic!("no entry for leaf: {entries:?}")).clone()
}

#[test]
fn a_tag_moved_after_the_requiring_package_locked_it_is_refused_on_the_first_fetch() {
    let Some(w) = World::new("moved") else { return };
    w.leaf("original");
    w.locked_requirer("mid", &w.tagged("leaf"));
    let proj = w.project(&w.tagged("mid"));
    let (ok, text) = w.check(&proj);
    assert!(ok, "the lock mid publishes agrees with the host:\n{text}");
    assert!(!leaf_entry(&proj).unchecked && !text.contains("was not checked"), "{text}");

    std::fs::remove_file(proj.join("almide.lock")).expect("remove the lock");
    w.leaf("replaced");
    let (ok, text) = w.almide("second-user", &proj, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("two contents under one tag") && text.contains("`mid` publishes"), "{text}");
    assert!(!proj.join("almide.lock").exists(), "the refused content was locked");
}

#[test]
fn two_published_locks_that_disagree_on_a_tag_stop_the_build_and_are_both_named() {
    let Some(w) = World::new("disagree") else { return };
    w.leaf("original");
    w.locked_requirer("early", &w.tagged("leaf"));
    w.leaf("replaced");
    w.locked_requirer("late", &w.tagged("leaf"));
    let proj = w.project(&format!("{}{}", w.tagged("early"), w.tagged("late")));
    let (ok, text) = w.check(&proj);
    assert!(!ok && text.contains("`early` publishes") && text.contains("`late` publishes"), "{text}");
}

#[test]
fn a_tag_the_root_locked_wrong_is_found_when_a_package_with_the_other_record_arrives() {
    let Some(w) = World::new("root-side") else { return };
    w.leaf("original");
    w.locked_requirer("honest", &w.tagged("leaf"));
    w.leaf("replaced");
    w.requirer("silent", &w.tagged("leaf"));
    let proj = w.project(&w.tagged("silent"));
    let (ok, text) = w.check(&proj);
    assert!(ok && leaf_entry(&proj).unchecked, "{text}");
    w.project(&format!("{}{}", w.tagged("silent"), w.tagged("honest")));
    let (ok, text) = w.check(&proj);
    assert!(!ok && text.contains("this project's almide.lock") && text.contains("`honest` publishes"), "{text}");
}

#[test]
fn a_package_no_published_lock_records_is_let_through_and_marked() {
    let Some(w) = World::new("marked") else { return };
    w.leaf("x");
    w.requirer("mid", &w.tagged("leaf"));
    let proj = w.project(&w.tagged("mid"));
    let (ok, text) = w.check(&proj);
    assert!(ok && text.contains("`leaf`") && text.contains("was not checked") && text.contains("`mid`"), "{text}");
    assert!(leaf_entry(&proj).unchecked);
    let (ok, text) = w.check(&proj);
    assert!(ok && !text.contains("was not checked"), "a marked entry is announced again:\n{text}");
    let (ok, text) = w.almide("user", &proj, &["deps"]);
    assert!(ok && text.contains("unchecked: the content of `leaf`"), "{text}");
    std::fs::write(proj.join("src/bounded.almd"), "effect fn main() -> Unit = println(\"ok\")\n").expect("write the critical entry");
    let (ok, text) = w.almide("user", &proj, &["check", "src/bounded.almd", "--profile", "critical", "--allow", "IO"]);
    assert!(!ok && text.contains("--profile critical refuses a dependency nobody vouches for"), "{text}");

    let (ok, text) = w.almide("user", &proj, &["run", "--locked", "src/main.almd"]);
    assert!(ok, "{text}");
    let lock = proj.join("almide.lock");
    let marked = std::fs::read_to_string(&lock).expect("read lock");
    std::fs::write(&lock, marked.replace(", unchecked = true", "")).expect("write lock");
    let (ok, text) = w.almide("user", &proj, &["run", "--locked", "src/main.almd"]);
    assert!(!ok && text.contains("does not match"), "the mark was edited out and --locked passed:\n{text}");

    std::fs::remove_file(&lock).expect("remove the lock");
    w.locked_requirer("mid", &w.tagged("leaf"));
    let (ok, text) = w.almide("third-user", &proj, &["check", "src/bounded.almd", "--profile", "critical", "--allow", "IO"]);
    assert!(!ok && !text.contains("was not checked") && text.contains("`mid`") && text.contains("is outside the ledger bundled with almide"), "{text}");
    assert!(!leaf_entry(&proj).unchecked);
}

#[test]
fn a_published_entry_with_no_sum_vouches_for_nothing_and_a_damaged_lock_is_refused() {
    let Some(w) = World::new("damaged") else { return };
    w.leaf("x");
    w.locked_requirer("mid", &w.tagged("leaf"));
    let proj = w.project(&w.tagged("mid"));
    let without_sum = |text: &str| text.lines().map(|l| l.split(", sum = ").next().unwrap().to_string() + if l.contains(", sum = ") { " }\n" } else { "\n" }).collect::<String>();
    w.rewrite_lock("mid", &w.tagged("leaf"), without_sum);
    let (ok, text) = w.almide("one", &proj, &["check", "src/main.almd"]);
    assert!(ok && leaf_entry(&proj).unchecked, "{text}");

    std::fs::remove_file(proj.join("almide.lock")).expect("remove the lock");
    w.rewrite_lock("mid", &w.tagged("leaf"), |text| text.replace("commit = \"", "commit = \"not-a-hash-"));
    let (ok, text) = w.almide("two", &proj, &["check", "src/main.almd"]);
    assert!(!ok && text.contains("the almide.lock dependency `mid` publishes does not read"), "{text}");
}

#[test]
fn a_branch_starts_at_the_commit_the_requiring_package_locked_and_update_moves_it() {
    let Some(w) = World::new("branch") else { return };
    let old = w.leaf("old");
    w.locked_requirer("mid", &w.branch("leaf"));
    let new = w.leaf("new");
    let proj = w.project(&w.tagged("mid"));
    let (ok, text) = w.check(&proj);
    let entry = leaf_entry(&proj);
    assert!(ok && entry.commit.as_str() == old && !entry.unchecked, "the first lock did not start at mid's commit:\n{text}");
    let (ok, text) = w.almide("user", &proj, &["update"]);
    let entry = leaf_entry(&proj);
    assert!(ok && entry.commit.as_str() == new && entry.unchecked, "{text}");
}

#[test]
fn a_published_commit_outside_the_branch_is_not_taken_for_the_branch() {
    let Some(w) = World::new("foreign") else { return };
    w.leaf("genuine");
    w.locked_requirer("mid", &w.branch("leaf"));
    let repo = w.root.join("leaf");
    git_host::git(&repo, &["checkout", "-q", "-b", "somebody-elses"]);
    std::fs::write(repo.join("src/mod.almd"), "fn word() -> String = \"foreign\"\n").expect("write");
    git_host::git(&repo, &["commit", "-qam", "foreign"]);
    git_host::git(&repo, &["checkout", "-q", "main"]);
    let head = git_host::git(&repo, &["rev-parse", "main"]);
    w.publish("other", &format!("leaf = {{ git = \"{}\", branch = \"somebody-elses\" }}\n", w.url("leaf")), "import leaf\n\nfn word() -> String = leaf.word()\n");
    let (ok, text) = w.almide("author-other", &w.root.join("other"), &["check", "src/mod.almd"]);
    assert!(ok, "{text}");
    let foreign = std::fs::read_to_string(w.root.join("other/almide.lock")).expect("read lock").replace("ref = \"somebody-elses\"", "ref = \"main\"");
    w.rewrite_lock("mid", &w.branch("leaf"), |_| foreign.clone());

    let proj = w.project(&w.tagged("mid"));
    let (ok, text) = w.check(&proj);
    let entry = leaf_entry(&proj);
    assert!(ok && entry.commit.as_str() == head.trim() && entry.unchecked, "a commit of another branch was taken as main's:\n{text}\n{entry:?}");
}

#[test]
fn packages_that_locked_one_branch_at_two_commits_get_its_head_in_either_order() {
    let Some(w) = World::new("split") else { return };
    w.leaf("one");
    w.locked_requirer("early", &w.branch("leaf"));
    w.leaf("two");
    w.locked_requirer("late", &w.branch("leaf"));
    let head = w.leaf("three");
    for order in [["early", "late"], ["late", "early"]] {
        let proj = w.project(&order.map(|p| w.tagged(p)).concat());
        let _ = std::fs::remove_file(proj.join("almide.lock"));
        let (ok, text) = w.almide(order[0], &proj, &["check", "src/main.almd"]);
        let entry = leaf_entry(&proj);
        assert!(ok && entry.commit.as_str() == head && entry.unchecked, "{order:?}:\n{text}\n{entry:?}");
    }
}

/// A package that publishes no commit for a branch asked for the branch: what
/// another package recorded does not take it back to an older commit.
#[test]
fn a_published_commit_does_not_roll_back_a_package_that_records_none() {
    let Some(w) = World::new("silent") else { return };
    w.leaf("old");
    w.locked_requirer("stale", &w.branch("leaf"));
    let head = w.leaf("repaired");
    w.requirer("silent", &w.branch("leaf"));
    w.locked_requirer("sumless", &w.branch("leaf"));
    w.rewrite_lock("sumless", &w.branch("leaf"), |text| {
        text.lines().map(|l| l.split(", sum = ").next().unwrap().to_string() + if l.contains(", sum = ") { " }\n" } else { "\n" }).collect()
    });
    for order in [["stale", "silent"], ["silent", "stale"], ["stale", "sumless"], ["sumless", "stale"]] {
        let proj = w.project(&order.map(|p| w.tagged(p)).concat());
        let _ = std::fs::remove_file(proj.join("almide.lock"));
        let (ok, text) = w.almide(&order.concat(), &proj, &["check", "src/main.almd"]);
        let entry = leaf_entry(&proj);
        assert!(ok && entry.commit.as_str() == head, "{order:?} took the older commit:\n{text}\n{entry:?}");
    }
}
