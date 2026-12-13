use std::fs;
use std::path::{Path, PathBuf};

const ALLOWED: &[&str] = &[
    "crates/almide-driver/src/lib.rs",
    "crates/almide-mir/examples/emit_cert_from_source.rs",
    "crates/almide-mir/examples/classify_corpus.rs",
];

const MIGRATION_BACKLOG: &[&str] = &[];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn rust_sources(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = fs::read_dir(dir) else { return };
    for e in entries.flatten() {
        let p = e.path();
        let name = p.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if p.is_dir() {
            if name == "target" || name == ".git" || name == "node_modules" {
                continue;
            }
            rust_sources(&p, out);
        } else if name.ends_with(".rs") {
            out.push(p);
        }
    }
}

const ADJACENCY_LINES: usize = 10;

fn spells_the_order(src: &str) -> bool {
    let mut link: Vec<usize> = Vec::new();
    let mut mono: Vec<usize> = Vec::new();
    for (i, l) in src.lines().enumerate() {
        let t = l.trim_start();
        if t.starts_with("//") || t.starts_with("///") || t.starts_with("//!") {
            continue;
        }
        if l.contains("ir_link(") {
            link.push(i);
        }
        if l.contains("monomorphize(") {
            mono.push(i);
        }
    }
    link.iter()
        .any(|a| mono.iter().any(|b| a.abs_diff(*b) <= ADJACENCY_LINES))
}

#[test]
fn only_the_driver_spells_the_stage_order() {
    let root = repo_root();
    let mut files = Vec::new();
    for sub in ["src", "crates", "tests"] {
        rust_sources(&root.join(sub), &mut files);
    }

    let mut offenders: Vec<String> = Vec::new();
    for f in &files {
        let rel = f.strip_prefix(&root).unwrap().to_string_lossy().replace('\\', "/");
        if ALLOWED.contains(&rel.as_str()) || rel == "tests/one_driver_test.rs" {
            continue;
        }
        let Ok(src) = fs::read_to_string(f) else { continue };
        if spells_the_order(&src) {
            offenders.push(rel);
        }
    }

    offenders.sort();
    let mut expected: Vec<String> = MIGRATION_BACKLOG.iter().map(|s| s.to_string()).collect();
    expected.sort();

    let unexpected: Vec<_> = offenders.iter().filter(|o| !expected.contains(o)).collect();
    assert!(
        unexpected.is_empty(),
        "a NEW file spells the post-typecheck stage order itself instead of calling \
         `almide_driver::link_ir`. That is how the tree ended up shipping `ir_link` FIRST on \
         native and LAST on wasm (#925 / #785):\n  {}",
        unexpected.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  ")
    );

    let migrated: Vec<_> = expected.iter().filter(|e| !offenders.contains(e)).collect();
    assert!(
        migrated.is_empty(),
        "these sites no longer spell the order — the ratchet only counts DOWN, so remove them \
         from MIGRATION_BACKLOG in the same commit that migrated them:\n  {}",
        migrated.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("\n  ")
    );
}

#[test]
fn the_driver_runs_ir_link_after_monomorphize() {
    let src = fs::read_to_string(repo_root().join("crates/almide-driver/src/lib.rs"))
        .expect("the driver crate is missing");
    let body_start = src.find("pub fn link_ir(").expect("link_ir is missing");
    let body = &src[body_start..];
    let opt = body.find("optimize_program(").expect("optimize is missing from the driver");
    let mono = body.find("monomorphize(").expect("monomorphize is missing from the driver");
    let link = body.find("ir_link(").expect("ir_link is missing from the driver");
    assert!(
        opt < mono && mono < link,
        "the driver must run optimize → monomorphize → ir_link, in that order \
         (found optimize@{opt}, monomorphize@{mono}, ir_link@{link})"
    );
}
