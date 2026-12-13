use std::path::PathBuf;
use std::process::Command;

fn almide() -> &'static str { env!("CARGO_BIN_EXE_almide") }

fn repo_root() -> PathBuf { PathBuf::from(env!("CARGO_MANIFEST_DIR")) }

fn incomplete_listed() -> Vec<String> {
    let text = std::fs::read_to_string(repo_root().join("proofs/incomplete-verification.toml")).expect("the ledger");
    text.lines().filter_map(|l| l.strip_prefix("entry = \"test ")?.strip_suffix('"').map(str::to_string)).collect()
}

const SKIP_BASELINE: usize = 35;

#[test]
fn stdlib_spec_compiles_and_runs_on_wasm() {
    if Command::new("wasmtime").arg("--version").output().map_or(true, |o| !o.status.success()) {
        eprintln!("skipping: wasmtime not on PATH");
        return;
    }
    let root = repo_root().join("spec/stdlib");
    let targets: Vec<PathBuf> = if almide_corpus::full_run() {
        vec![root.clone()]
    } else {
        let mut files: Vec<PathBuf> = std::fs::read_dir(&root)
            .expect("spec/stdlib")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "almd"))
            .filter(|p| std::fs::read_to_string(p).is_ok_and(|t| t.contains("\ntest ") || t.starts_with("test ")))
            .collect();
        files.sort();
        almide_corpus::select(files, "wasm_dispatch_coverage", |p| {
            format!("spec/stdlib/{}", p.file_name().unwrap_or_default().to_string_lossy())
        })
    };
    let listed = incomplete_listed();
    let rel = |p: &std::path::Path| p.strip_prefix(repo_root()).unwrap_or(p).to_string_lossy().into_owned();
    let (mut stdout, mut stderr, mut summaries) = (String::new(), String::new(), Vec::new());
    for t in &targets {
        let mut cmd = Command::new(almide());
        cmd.args(["test", t.to_str().unwrap(), "--target", "wasm"]);
        if t.is_dir() || listed.contains(&rel(t)) {
            cmd.arg("--allow-incomplete-verification");
        }
        let out = cmd.output().expect("almide test --target wasm");
        let (o, e) = (String::from_utf8_lossy(&out.stdout).to_string(), String::from_utf8_lossy(&out.stderr).to_string());
        summaries.push(
            format!("{o}{e}").lines().find(|l| l.contains(" passed") && l.contains(" failed")).unwrap_or("<no summary>").to_string(),
        );
        stdout.push_str(&o);
        stderr.push_str(&e);
    }
    let combined = format!("{}{}", stdout, stderr);
    let unlisted: Vec<String> = combined
        .lines()
        .filter_map(|l| l.strip_prefix("warning[verification-incomplete]: ")?.split(": passed under ").next())
        .map(|f| f.strip_prefix(&format!("{}/", repo_root().display())).unwrap_or(f).trim_start_matches("./").to_string())
        .filter(|f| !listed.contains(f))
        .collect();
    assert!(unlisted.is_empty(), "INCOMPLETE but not listed in proofs/incomplete-verification.toml: {unlisted:?}");

    let ice_hits: Vec<&str> = combined.lines()
        .filter(|l| l.contains("[ICE] emit_wasm"))
        .collect();

    let summary = summaries.join(" | ");

    let parse_count = |needle: &str| -> usize {
        summaries.iter().map(|summary| summary.split_whitespace()
            .collect::<Vec<_>>()
            .windows(2)
            .find(|w| w[1].starts_with(needle))
            .and_then(|w| w[0].parse::<usize>().ok())
            .unwrap_or(0)).sum()
    };
    let passed = parse_count("passed");
    let failed = parse_count("failed");
    let skipped = parse_count("skipped");

    eprintln!("── WASM dispatch coverage ───────────────────────────");
    eprintln!("  Summary : {}", summary);
    eprintln!("  ICE hits : {}", ice_hits.len());
    for hit in &ice_hits { eprintln!("    {}", hit); }
    eprintln!("─────────────────────────────────────────────────────");

    assert_eq!(failed, 0,
        "stdlib spec has {} WASM failures:\n{}\n{}", failed, stdout, stderr);
    assert!(!almide_corpus::full_run() || skipped <= SKIP_BASELINE,
        "WASM skip count regressed: {} > {} (baseline). New dispatch gap?\nsummary: {}\nstderr:\n{}",
        skipped, SKIP_BASELINE, summary, stderr);
    assert!(passed > 0, "no WASM tests ran — orchestrator failed?\n{}\n{}", stdout, stderr);
}
