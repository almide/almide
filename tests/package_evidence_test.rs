use ring::signature::{Ed25519KeyPair, KeyPair};
use std::path::{Path, PathBuf};
use std::process::Command;

const DEP_MANIFEST: &str = "[package]\nname = \"csv\"\nversion = \"0.1.0\"\n";

const DEP_SOURCE: &str = "fn width() -> Int = 3\n";

const MAIN: &str = "import csv\n\nfn main() -> Unit = println(int.to_string(csv.width()))\n";

struct Project {
    _dir: tempfile::TempDir,
    app: PathBuf,
    dep: PathBuf,
    pair: Ed25519KeyPair,
}

fn key_of(pair: &Ed25519KeyPair) -> String {
    format!("ed25519:{}", almide::review_signature::base64(pair.public_key().as_ref()))
}

fn project(evidence: &str) -> Project {
    let dir = tempfile::tempdir().unwrap();
    let app = dir.path().join("app");
    let dep = dir.path().join("csv");
    std::fs::create_dir_all(app.join("src")).unwrap();
    std::fs::create_dir_all(dep.join("src")).unwrap();
    std::fs::write(dep.join("almide.toml"), DEP_MANIFEST).unwrap();
    std::fs::write(dep.join("src/mod.almd"), DEP_SOURCE).unwrap();
    let pair = Ed25519KeyPair::from_seed_unchecked(&[7; 32]).unwrap();
    std::fs::write(
        app.join("almide.toml"),
        format!(
            "[package]\nname = \"app\"\nversion = \"0.1.0\"\n\n[dependencies]\ncsv = {{ path = \"../csv\" }}\n\n[trust]\n{evidence}default_signers = false\n\n[[trust.signer]]\nkey = \"{}\"\nfloors = [\"measured\"]\n",
            key_of(&pair)
        ),
    )
    .unwrap();
    std::fs::write(app.join("src/main.almd"), MAIN).unwrap();
    Project { _dir: dir, app, dep, pair }
}

fn check(dir: &Path, critical: bool) -> (bool, String) {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.current_dir(dir).env_remove("RUSTFLAGS").args(["check", "src/main.almd"]);
    if critical {
        cmd.args(["--profile", "critical"]);
    }
    let out = cmd.output().expect("run almide");
    let text = format!("{}{}", String::from_utf8_lossy(&out.stdout), String::from_utf8_lossy(&out.stderr));
    (out.status.success(), text)
}

fn record_path(p: &Project) -> PathBuf {
    let subject = almide::package_evidence::subject_of(&p.dep).unwrap();
    almide::package_evidence::store_path(&p.app, &subject)
}

fn write_record(p: &Project, allocs: i64, signers: &[&Ed25519KeyPair]) -> PathBuf {
    let subject = almide::package_evidence::subject_of(&p.dep).unwrap();
    let record = format!(
        "unit = \"evidence\"\npackage = \"csv\"\nversion = \"0.1.0\"\nsubject = \"{subject}\"\nalmide = \"{}\"\n\n[[cost]]\nentry = \"bench/width.almd\"\ncounter = \"wasm-alloc\"\nallocs = {allocs}\nbytes = 64\nlimit_allocs = 10\nlimit_bytes = 1024\n",
        env!("CARGO_PKG_VERSION")
    );
    let mut text = record.clone();
    let floors = vec!["measured".to_string()];
    for pair in signers {
        let message = almide::review_signature::message_of_text(&record, &floors).unwrap();
        let sig = almide::review_signature::base64(pair.sign(&message).as_ref());
        text.push_str(&format!("\n[[signature]]\nkey = \"{}\"\nsig = \"ed25519:{sig}\"\nfloors = [\"measured\"]\n", key_of(pair)));
    }
    let path = record_path(p);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    std::fs::write(&path, text).unwrap();
    path
}

#[test]
fn a_package_without_a_stored_record_is_refused_under_critical_only() {
    let p = project("evidence = \"require\"\n");
    let (ok, text) = check(&p.app, true);
    assert!(!ok && text.contains("E100") && text.contains("no evidence record is stored under its content hash"), "{text}");
    assert!(text.contains("package-evidence.py measure") && text.contains("try:"), "the refusal names the command that measures:\n{text}");
    let (ok, text) = check(&p.app, false);
    assert!(ok, "without the profile nothing reads the record:\n{text}");
}

#[test]
fn a_policy_that_does_not_require_evidence_reads_none() {
    let p = project("");
    let (ok, text) = check(&p.app, true);
    assert!(ok && !text.contains("evidence record"), "{text}");
}

#[test]
fn a_matching_record_signed_by_a_trusted_key_for_measured_is_accepted() {
    let p = project("evidence = \"require\"\n");
    write_record(&p, 4, &[&p.pair]);
    let (ok, text) = check(&p.app, true);
    assert!(ok, "{text}");
}

#[test]
fn an_unsigned_or_stranger_signed_record_is_refused_with_the_signer_row() {
    let p = project("evidence = \"require\"\n");
    write_record(&p, 4, &[]);
    let (ok, text) = check(&p.app, true);
    assert!(!ok && text.contains("carries no [[signature]]") && text.contains("floors = [\"measured\"]"), "{text}");
    let stranger = Ed25519KeyPair::from_seed_unchecked(&[9; 32]).unwrap();
    write_record(&p, 4, &[&stranger]);
    let (ok, text) = check(&p.app, true);
    assert!(!ok && text.contains("no key your policy trusts for `measured`") && text.contains(&key_of(&stranger)), "{text}");
}

#[test]
fn a_count_over_its_limit_fails_on_the_counts_even_when_signed() {
    let p = project("evidence = \"require\"\n");
    write_record(&p, 11, &[&p.pair]);
    let (ok, text) = check(&p.app, true);
    assert!(!ok && text.contains("its cost fails on the deterministic counts") && text.contains("bench/width.almd"), "{text}");
}

#[test]
fn a_changed_package_no_longer_finds_its_record() {
    let p = project("evidence = \"require\"\n");
    let old = write_record(&p, 4, &[&p.pair]);
    std::fs::write(p.dep.join("src/mod.almd"), "fn width() -> Int = 4\n").unwrap();
    assert_ne!(record_path(&p), old, "the store is keyed by the package's content hash");
    let (ok, text) = check(&p.app, true);
    assert!(!ok && text.contains("no evidence record is stored under its content hash"), "{text}");
}

#[test]
fn a_record_changed_after_signing_does_not_verify() {
    let p = project("evidence = \"require\"\n");
    let path = write_record(&p, 4, &[&p.pair]);
    let text = std::fs::read_to_string(&path).unwrap().replace("bytes = 64", "bytes = 65");
    std::fs::write(&path, text).unwrap();
    let (ok, text) = check(&p.app, true);
    assert!(!ok && text.contains("does not verify"), "{text}");
}
