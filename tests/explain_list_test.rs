use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::process::Command;

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn list_rows() -> Vec<serde_json::Value> {
    let tmp = tempfile::tempdir().expect("tempdir");
    let out = Command::new(env!("CARGO_BIN_EXE_almide"))
        .args(["explain", "--list", "--json"])
        .current_dir(tmp.path())
        .output()
        .expect("almide explain --list --json");
    assert!(out.status.success(), "explain --list failed: {}", String::from_utf8_lossy(&out.stderr));
    let v: serde_json::Value = serde_json::from_slice(&out.stdout).expect("explain --list --json is JSON");
    v["result"]["codes"].as_array().expect("a JSON array at result.codes").clone()
}

fn emitted_codes() -> BTreeSet<String> {
    fn walk(dir: &Path, codes: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
            if path.is_dir() {
                if name == "target" || name == "tests" { continue; }
                walk(&path, codes);
            } else if name.ends_with(".rs") {
                let text = std::fs::read_to_string(&path).unwrap_or_default();
                for line in text.lines() {
                    if line.trim_start().starts_with("//") { continue; }
                    for (open, close) in [("with_code(\"E", '"'), ("error[E", ']')] {
                        let mut rest = line;
                        while let Some(i) = rest.find(open) {
                            rest = &rest[i + open.len()..];
                            let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                            if digits.len() == 3 && rest[digits.len()..].starts_with(close) {
                                codes.insert(format!("E{digits}"));
                            }
                        }
                    }
                }
            }
        }
    }
    let mut codes = BTreeSet::new();
    walk(&root().join("crates"), &mut codes);
    walk(&root().join("src"), &mut codes);
    codes
}

#[test]
fn explain_list_rows_equal_the_emitted_codes() {
    let rows = list_rows();
    let listed: BTreeSet<String> = rows.iter().map(|r| r["code"].as_str().unwrap().to_string()).collect();
    assert_eq!(listed.len(), rows.len(), "duplicate codes in explain --list");
    let emitted = emitted_codes();
    let unlisted: Vec<&String> = emitted.difference(&listed).collect();
    let dead: Vec<&String> = listed.difference(&emitted).collect();
    assert!(
        unlisted.is_empty() && dead.is_empty(),
        "explain --list ({} rows) drifted from the {} emitted codes — emitted but not listed \
         (add docs/diagnostics/<CODE>.md and a codes.toml row): {:?}; listed but never emitted: {:?}",
        rows.len(), emitted.len(), unlisted, dead
    );
    eprintln!("explain --list: {} rows = {} emitted codes", rows.len(), emitted.len());
}

#[test]
fn every_explain_list_row_is_complete() {
    let mut bad = Vec::new();
    for r in list_rows() {
        let f = |k: &str| r[k].as_str().unwrap_or("").to_string();
        let since_ok = {
            let s = f("since");
            let parts: Vec<&str> = s.split('.').collect();
            parts.len() == 3 && parts.iter().all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()))
        };
        if f("mnemonic").is_empty()
            || !matches!(f("severity").as_str(), "error" | "warning" | "note" | "error|warning")
            || !since_ok
            || !matches!(f("verdict").as_str(), "mechanical" | "conditional" | "not-fixable")
        {
            bad.push(r.to_string());
        }
    }
    assert!(bad.is_empty(), "incomplete explain --list rows:\n{}", bad.join("\n"));
}

#[test]
fn every_severity_matches_what_the_binary_emits() {
    let severity: BTreeMap<String, String> = list_rows()
        .iter()
        .map(|r| (r["code"].as_str().unwrap().to_string(), r["severity"].as_str().unwrap().to_string()))
        .collect();
    let mut seen = 0usize;
    let mut wrong: BTreeSet<String> = BTreeSet::new();
    let dir = root().join("tests/diagnostics");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&dir).expect("tests/diagnostics").flatten().map(|e| e.path()).collect();
    cases.sort();
    let cases = almide_corpus::select(cases, "explain_list::every_severity_matches_what_the_binary_emits", |c| {
        format!("tests/diagnostics/{}", c.file_name().unwrap_or_default().to_string_lossy())
    });
    for case in &cases {
        let broken = case.join("broken.almd");
        if !broken.exists() { continue; }
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["check", "--json"])
            .arg(&broken)
            .output()
            .expect("almide check --json");
        let envelope = serde_json::from_slice::<serde_json::Value>(&out.stdout).unwrap_or_default();
        for d in envelope["diagnostics"].as_array().into_iter().flatten() {
            let (Some(code), Some(level)) = (d["code"].as_str(), d["level"].as_str()) else { continue };
            if code.is_empty() { continue; }
            seen += 1;
            let declared = severity.get(code).map(String::as_str).unwrap_or("");
            if !declared.split('|').any(|s| s == level) {
                wrong.insert(format!("{code}: emitted as {level}, codes.toml says {declared:?}"));
            }
        }
    }
    let floor = if almide_corpus::full_run() { 500 } else { 0 };
    assert!(seen > floor, "only {seen} coded diagnostics across the fixtures — the scan went vacuous");
    assert!(wrong.is_empty(), "docs/diagnostics/codes.toml severity drifted:\n{}", wrong.into_iter().collect::<Vec<_>>().join("\n"));
}
