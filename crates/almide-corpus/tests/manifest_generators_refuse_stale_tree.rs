use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    almide_corpus::workspace_root(env!("CARGO_MANIFEST_DIR"))
}

const GOLDENS: &[&str] = &[
    "crates/almide-syntax/tests/golden/spec-ast-manifest.txt",
    "crates/almide-syntax/tests/golden/spec-ast-exclusions.txt",
    "crates/almide-spine/tests/golden/spec-check-manifest.txt",
    "crates/almide-spine/tests/golden/spec-check-exclusions.txt",
    "crates/almide-spine/tests/golden/spec-run-manifest.txt",
    "crates/almide-spine/tests/golden/spec-run-exclusions.txt",
];

const GENERATORS: &[&str] = &["gen-ast-manifest", "gen-check-manifest", "gen-run-manifest"];

fn fake_oracle(at: &Path, line: &str) -> PathBuf {
    mkdir(at.parent().expect("the oracle path has a directory"));
    write(at, &format!("#!/bin/sh\n[ \"$1\" = --version ] && echo '{line}'\n"));
    fs::set_permissions(at, fs::Permissions::from_mode(0o755)).unwrap_or_else(|e| panic!("chmod {}: {e}", at.display()));
    at.to_path_buf()
}

fn mkdir(at: &Path) {
    fs::create_dir_all(at).unwrap_or_else(|e| panic!("mkdir -p {}: {e}", at.display()));
}

fn write(at: &Path, text: &str) {
    fs::write(at, text).unwrap_or_else(|e| panic!("write {}: {e}", at.display()));
}

fn tempdir() -> tempfile::TempDir {
    tempfile::tempdir().expect("create a temp dir")
}

fn retouch(at: &Path, stamp: &str) {
    let touched = Command::new("touch").args(["-t", stamp]).arg(at).status().expect("spawn touch");
    assert!(touched.success(), "touch -t {stamp} {}", at.display());
}

fn bash_in(root: &Path, oracle: &Path, script: &str, mode: Option<&str>) -> Run {
    let mut cmd = Command::new("bash");
    cmd.args(["-c", script]).current_dir(root).env("ORACLE", oracle);
    match mode {
        Some(m) => cmd.env("ALMIDE_MANIFEST_TREE_CHECK", m),
        None => cmd.env_remove("ALMIDE_MANIFEST_TREE_CHECK"),
    };
    Run::from(cmd.output().expect("spawn bash"))
}

fn snapshot(root: &Path) -> Vec<Vec<u8>> {
    GOLDENS.iter().map(|g| fs::read(root.join(g)).unwrap_or_else(|e| panic!("read {g}: {e}"))).collect()
}

struct Run {
    code: Option<i32>,
    err: String,
    out: String,
}

impl From<std::process::Output> for Run {
    fn from(o: std::process::Output) -> Run {
        Run {
            code: o.status.code(),
            err: String::from_utf8_lossy(&o.stderr).into_owned(),
            out: String::from_utf8_lossy(&o.stdout).into_owned(),
        }
    }
}

fn run_generator(generator: &str, oracle: &Path, mode: Option<&str>) -> Run {
    let mut cmd = Command::new("bash");
    cmd.arg(format!("scripts/{generator}.sh")).current_dir(root()).env("ORACLE", oracle);
    cmd.env_remove("ALMIDE_CI_SLICE");
    match mode {
        Some(m) => cmd.env("ALMIDE_MANIFEST_TREE_CHECK", m),
        None => cmd.env_remove("ALMIDE_MANIFEST_TREE_CHECK"),
    };
    Run::from(cmd.output().expect("spawn bash"))
}

fn every_generator_refuses(oracle: &Path, needle: &str) {
    let root = root();
    let before = snapshot(&root);
    for generator in GENERATORS {
        let r = run_generator(generator, oracle, None);
        assert_eq!(r.code, Some(1), "{generator}: must refuse (exit 1); stderr:\n{}\nstdout:\n{}", r.err, r.out);
        assert!(r.err.contains(needle), "{generator}: refusal must say `{needle}`; stderr:\n{}", r.err);
        assert!(
            r.err.contains("refusing to record goldens from this tree (#2405); nothing was written"),
            "{generator}: the refusal must say nothing was written; stderr:\n{}",
            r.err
        );
        assert!(!r.out.contains("manifest:"), "{generator}: must not reach the summary line; stdout:\n{}", r.out);
    }
    assert_eq!(before, snapshot(&root), "a refused generator changed a committed golden");
}

fn tree_version() -> String {
    almide_corpus::tree_version(&root())
}

#[test]
fn a_released_binary_is_refused_by_every_generator() {
    let dir = tempdir();
    let oracle = fake_oracle(&dir.path().join("almide"), &format!("almide {} (release, 000000000)", tree_version()));
    every_generator_refuses(&oracle, "a release binary comes from the release workflow, never from this tree");
}

#[test]
fn a_binary_of_another_version_is_refused_by_every_generator() {
    let dir = tempdir();
    let oracle = fake_oracle(&dir.path().join("almide"), "almide 0.0.1 (dev)");
    every_generator_refuses(&oracle, &format!("ORACLE is `almide 0.0.1 (dev)` but this tree is version {}", tree_version()));
}

#[test]
fn a_binary_stamped_with_another_commit_is_refused_by_every_generator() {
    let dir = tempdir();
    let oracle = fake_oracle(&dir.path().join("almide"), &format!("almide {} (dev, 000000000)", tree_version()));
    every_generator_refuses(&oracle, "ORACLE was built at 000000000");
}

#[test]
fn an_unstamped_binary_from_outside_this_tree_is_refused_by_every_generator() {
    let dir = tempdir();
    let oracle = fake_oracle(&dir.path().join("almide"), &format!("almide {} (dev)", tree_version()));
    every_generator_refuses(&oracle, "carries no build sha");
}

#[test]
fn an_unstamped_binary_older_than_the_sources_is_refused_by_every_generator() {
    let at = root().join(format!("target/almide-corpus-stale-oracle-{}/almide", std::process::id()));
    let oracle = fake_oracle(&at, &format!("almide {} (dev)", tree_version()));
    retouch(&oracle, "200001010000");
    every_generator_refuses(&oracle, "ORACLE predates the sources");
    if let Some(dir) = at.parent() {
        fs::remove_dir_all(dir).ok();
    }
}

#[test]
fn the_override_is_explicit_and_says_so() {
    let dir = tempdir();
    let oracle = fake_oracle(&dir.path().join("almide"), "almide 0.0.1 (dev)");
    let r = run_generator("gen-ast-manifest", &oracle, Some("of"));
    assert_eq!(r.code, Some(2), "a misspelled mode must not pass; stderr:\n{}", r.err);
    assert!(r.err.contains("ALMIDE_MANIFEST_TREE_CHECK=of: expected strict, gate or off"), "{}", r.err);
    let Run { out, err, .. } =
        bash_in(&root(), &oracle, ". scripts/lib/oracle-header.sh; refuse_stale_tree; echo rc=$?", Some("off"));
    assert!(out.contains("rc=0"), "off must pass the check; stdout:\n{out}\nstderr:\n{err}");
    assert!(err.contains("::warning::ALMIDE_MANIFEST_TREE_CHECK=off"), "off must leave a trace; stderr:\n{err}");
}

struct Forge {
    _dir: tempfile::TempDir,
    root: PathBuf,
    oracle: PathBuf,
}

impl Forge {
    fn new() -> Forge {
        let dir = tempdir();
        let root = dir.path().to_path_buf();
        mkdir(&root.join("scripts/lib"));
        fs::copy(self::root().join("scripts/lib/oracle-header.sh"), root.join("scripts/lib/oracle-header.sh"))
            .expect("copy the shared oracle-header library");
        write(
            &root.join("Cargo.toml"),
            "[workspace.package]\nversion = \"0.12.2\"\n\n[package]\nname = \"almide\"\nversion = \"9.9.9\"\n",
        );
        mkdir(&root.join("spec/lang"));
        write(&root.join("spec/lang/committed.almd"), "fn f() -> Int = 1\n");
        mkdir(&root.join("crates/almide-wasm/src"));
        write(&root.join("crates/almide-wasm/src/emit.rs"), "// emitter\n");
        write(&root.join(".gitignore"), "target/\n");
        let f = Forge { _dir: dir, root: root.clone(), oracle: PathBuf::new() };
        f.git(&["init", "-q", "-b", "main"]);
        f.git(&["add", "-A"]);
        f.git(&["commit", "-q", "-m", "seed"]);
        let oracle = fake_oracle(&root.join("target/release/almide"), "almide 9.9.9 (dev)");
        retouch(&oracle, "203001010000");
        Forge { oracle, ..f }
    }

    fn git(&self, args: &[&str]) -> String {
        let o = Command::new("git")
            .args(["-c", "user.name=forge", "-c", "user.email=forge@example.invalid", "-c", "commit.gpgsign=false"])
            .args(args)
            .current_dir(&self.root)
            .output()
            .expect("spawn git");
        assert!(o.status.success(), "git {args:?}: {}", String::from_utf8_lossy(&o.stderr));
        String::from_utf8_lossy(&o.stdout).trim().to_string()
    }

    fn check(&self, mode: Option<&str>) -> Run {
        bash_in(&self.root, &self.oracle, ". scripts/lib/oracle-header.sh; refuse_stale_tree", mode)
    }
}

#[test]
fn a_clean_tree_with_its_own_fresh_binary_passes() {
    let f = Forge::new();
    let r = f.check(None);
    assert_eq!(r.code, Some(0), "stderr:\n{}\nstdout:\n{}", r.err, r.out);
    assert!(r.err.is_empty(), "a passing check says nothing; stderr:\n{}", r.err);
}

#[test]
fn the_tree_version_is_the_package_one_not_the_workspace_one() {
    let f = Forge::new();
    let r = bash_in(&f.root, &f.oracle, ". scripts/lib/oracle-header.sh; tree_version", None);
    assert_eq!(r.out.trim(), "9.9.9");
    assert_eq!(almide_corpus::tree_version(&f.root), "9.9.9");
}

#[test]
fn an_untracked_fixture_is_refused_until_it_is_added() {
    let f = Forge::new();
    write(&f.root.join("spec/lang/forgotten.almd"), "fn g() -> Int = 2\n");
    let r = f.check(None);
    assert_eq!(r.code, Some(1), "stderr:\n{}", r.err);
    assert!(r.err.contains("untracked .almd fixture(s) under spec/"), "{}", r.err);
    assert!(r.err.contains("  spec/lang/forgotten.almd"), "the fixture is named; stderr:\n{}", r.err);
    let g = f.check(Some("gate"));
    assert_eq!(g.code, Some(1), "gate mode must still refuse an untracked fixture; stderr:\n{}", g.err);
    assert!(g.err.contains("spec/lang/forgotten.almd"), "{}", g.err);
    f.git(&["add", "spec/lang/forgotten.almd"]);
    let r = f.check(None);
    assert_eq!(r.code, Some(0), "staged is enough; stderr:\n{}", r.err);
}

#[test]
fn a_worktree_behind_its_upstream_is_refused_and_the_emitter_commits_are_named() {
    let f = Forge::new();
    f.git(&["checkout", "-q", "-b", "fix"]);
    f.git(&["checkout", "-q", "main"]);
    write(&f.root.join("crates/almide-wasm/src/emit.rs"), "// emitter, changed\n");
    f.git(&["commit", "-q", "-am", "Change the emitter"]);
    write(&f.root.join("README.md"), "prose\n");
    f.git(&["add", "README.md"]);
    f.git(&["commit", "-q", "-m", "Prose only"]);
    f.git(&["checkout", "-q", "fix"]);
    f.git(&["branch", "-q", "--set-upstream-to=main"]);
    let r = f.check(None);
    assert_eq!(r.code, Some(1), "stderr:\n{}", r.err);
    assert!(r.err.contains("this worktree is 2 commit(s) behind main"), "{}", r.err);
    assert!(r.err.contains("1 of them touch compiler sources:"), "{}", r.err);
    assert!(r.err.contains("Change the emitter"), "the emitter commit is named; stderr:\n{}", r.err);
    assert!(!r.err.contains("Prose only"), "a prose-only commit is not named as an emitter change; stderr:\n{}", r.err);
    let g = f.check(Some("gate"));
    assert_eq!(g.code, Some(0), "gate mode does not compare against upstream; stderr:\n{}", g.err);
}

#[test]
fn a_stale_in_tree_binary_is_refused_and_the_newer_source_is_named() {
    let f = Forge::new();
    retouch(&f.oracle, "200001010000");
    let r = f.check(None);
    assert_eq!(r.code, Some(1), "stderr:\n{}", r.err);
    assert!(r.err.contains("ORACLE predates the sources"), "{}", r.err);
    assert!(r.err.contains("crates/almide-wasm/src/emit.rs"), "the newer source is named; stderr:\n{}", r.err);
}

#[test]
fn the_committed_header_is_verified_before_a_gate_regenerates_over_it() {
    let f = Forge::new();
    let m = f.root.join("manifest.txt");
    let verify = |text: &str| -> Run {
        write(&m, text);
        bash_in(&f.root, &f.oracle, ". scripts/lib/oracle-header.sh; verify_committed_header manifest.txt", None)
    };
    assert_eq!(verify("# oracle: almide 9.9.9 (dev) at 000000000 — x\nrow\n").code, Some(0));
    assert_eq!(verify("# oracle: almide 9.9.9 (dev, 000000000) at 000000000 — x\nrow\n").code, Some(0));
    let r = verify("# oracle: almide 9.9.8 (dev) at 000000000 — x\nrow\n");
    assert_eq!(r.code, Some(1));
    assert!(r.err.contains("does not name the CLI built from this tree (almide 9.9.9 (dev…))"), "{}", r.err);
    let r = verify("# oracle: almide 9.9.9 (release, 000000000) at 000000000 — x\nrow\n");
    assert_eq!(r.code, Some(1), "a release binary's rows are refused; stderr:\n{}", r.err);
    let r = verify("row\n");
    assert_eq!(r.code, Some(1), "no header at all is refused; stderr:\n{}", r.err);
    assert!(almide_corpus::verify_oracle_header(&f.root, "# oracle: almide 9.9.9 (dev) at 0 — x\n").is_ok());
    assert!(almide_corpus::verify_oracle_header(&f.root, "# oracle: almide 9.9.8 (dev) at 0 — x\n").is_err());
    assert!(almide_corpus::verify_oracle_header(&f.root, "# oracle: almide 9.9.9 (release, 0) at 0 — x\n").is_err());
}
