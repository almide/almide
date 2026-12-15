use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn forge_root(tag: &str, ledger_ids: &[&str], body: &str) -> PathBuf {
    let root = std::env::temp_dir().join(format!(
        "almide-contract-citation-{tag}-{}",
        std::process::id()
    ));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("docs/contracts")).unwrap();
    fs::create_dir_all(root.join("stdlib")).unwrap();
    let mut ledger = String::new();
    for id in ledger_ids {
        ledger.push_str(&format!(
            "[[contract]]\nid        = \"{id}\"\ntitle     = \"t\"\nstatus    = \"active\"\n\n"
        ));
    }
    fs::write(root.join("docs/contracts/contracts.toml"), ledger).unwrap();
    fs::write(root.join("stdlib/probe.almd"), body).unwrap();
    root
}

fn run_gate(root: &Path) -> (i32, String) {
    let out = Command::new("bash")
        .arg("scripts/check-contract-citations.sh")
        .env("CONTRACT_CITATION_ROOT", root)
        .current_dir(repo_root())
        .output()
        .expect("spawn bash scripts/check-contract-citations.sh");
    let text = format!(
        "{}{}",
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr)
    );
    (out.status.code().unwrap_or(-1), text)
}

fn cid(n: &str) -> String {
    format!("C{}{n}", '-')
}

#[test]
fn a_well_formed_citation_absent_from_the_ledger_fails_the_gate() {
    let dangling = cid("904");
    let body = format!(
        "// a comment\n// the silent ok(\"\") class (the fuzz {dangling} class)\nfn f() -> Int = 1\n"
    );
    let root = forge_root("dangling", &["C-001", "C-002"], &body);
    let (code, text) = run_gate(&root);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(
        code, 1,
        "a dangling citation must be exit 1; output:\n{text}"
    );
    assert!(
        text.contains(&format!(
            "stdlib/probe.almd:2: `{dangling}` names no contract"
        )),
        "the verdict must name file:line and the id; output:\n{text}"
    );
    assert!(
        text.contains("1 dangling citation"),
        "the summary must count the one dangling citation; output:\n{text}"
    );
}

#[test]
fn a_four_digit_or_one_digit_id_is_reported_as_malformed() {
    let four = cid("1063");
    let one = cid("1");
    let body = format!("// see {four}\n// and {one}\n// and the real C-001\n");
    let root = forge_root("malformed", &["C-001"], &body);
    let (code, text) = run_gate(&root);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(code, 1, "a malformed id must be exit 1; output:\n{text}");
    assert!(
        text.contains(&format!(
            "stdlib/probe.almd:1: `{four}` is not a contract id"
        )) && text.contains("line number"),
        "the four-digit id must be named as the line-number class; output:\n{text}"
    );
    assert!(
        text.contains(&format!(
            "stdlib/probe.almd:2: `{one}` is not a contract id"
        )),
        "the one-digit id must be named as malformed; output:\n{text}"
    );
    assert!(
        text.contains("2 malformed, 0 dangling"),
        "the summary must count two malformed and no dangling; output:\n{text}"
    );
}

#[test]
fn a_clean_root_with_the_known_decoys_passes() {
    let body = "// RFC-7386 merge patch; not C-01a either; contract C-002 is real\n";
    let root = forge_root("clean", &["C-001", "C-002"], body);
    let (code, text) = run_gate(&root);
    let _ = fs::remove_dir_all(&root);
    assert_eq!(code, 0, "a clean root must be exit 0; output:\n{text}");
    assert!(
        text.contains("contract-citations: OK — 3 citations in 2 files"),
        "exactly three citations must be counted, none from the decoys; output:\n{text}"
    );
}

#[test]
fn the_real_tree_is_clean_and_the_gate_is_wired() {
    let (code, text) = run_gate(&repo_root());
    assert_eq!(
        code, 0,
        "the tree carries a dangling or malformed citation:\n{text}"
    );
    for consumer in [".github/workflows/ci.yml", "lefthook.yml"] {
        let src = fs::read_to_string(repo_root().join(consumer)).unwrap();
        assert!(
            src.contains("scripts/check-contract-citations.sh"),
            "{consumer} must invoke the citation gate"
        );
    }
}
