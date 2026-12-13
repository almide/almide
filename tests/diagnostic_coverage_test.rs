use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

const SOFT_GATE: bool = false;

const FIXTURE_ALLOWLIST: &[&str] = &[
    "E054",
];

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn scan_diagnostic_codes() -> BTreeSet<String> {
    let mut codes = BTreeSet::new();
    fn walk(dir: &Path, codes: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n == "target") { continue; }
                walk(&path, codes);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                let mut rest = text.as_str();
                while let Some(pos) = rest.find("with_code(\"E") {
                    rest = &rest[pos + "with_code(\"E".len()..];
                    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if !digits.is_empty() && rest[digits.len()..].starts_with('"') {
                        codes.insert(format!("E{:03}", digits.parse::<u32>().unwrap_or(0)));
                    }
                }
            }
        }
    }
    walk(&repo_root().join("crates"), &mut codes);
    walk(&repo_root().join("src"), &mut codes);
    codes
}

fn scan_cli_codes() -> BTreeSet<String> {
    fn walk(dir: &Path, codes: &mut BTreeSet<String>) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                walk(&path, codes);
            } else if path.extension().is_some_and(|e| e == "rs") {
                let Ok(text) = std::fs::read_to_string(&path) else { continue };
                let mut rest = text.as_str();
                while let Some(pos) = rest.find("error[E") {
                    rest = &rest[pos + "error[E".len()..];
                    let digits: String = rest.chars().take_while(|c| c.is_ascii_digit()).collect();
                    if digits.len() == 3 && rest[digits.len()..].starts_with(']') {
                        codes.insert(format!("E{digits}"));
                    }
                }
            }
        }
    }
    let mut codes = BTreeSet::new();
    walk(&repo_root().join("src"), &mut codes);
    codes
}

fn scan_fixture_codes() -> BTreeMap<String, Vec<String>> {
    let mut out: BTreeMap<String, Vec<String>> = BTreeMap::new();
    let root = repo_root().join("tests/diagnostics");
    let Ok(entries) = std::fs::read_dir(&root) else { return out; };
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_dir() { continue; }
        let meta = path.join("meta.toml");
        let Ok(text) = std::fs::read_to_string(&meta) else { continue };
        for line in text.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("expects_code") {
                let value = rest
                    .trim_start_matches(|c: char| c == '=' || c.is_whitespace())
                    .trim_matches('"');
                let case = path.file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                out.entry(value.to_string()).or_default().push(case);
            }
        }
    }
    out
}

fn scan_doc_codes() -> BTreeSet<String> {
    let root = repo_root().join("docs/diagnostics");
    let Ok(entries) = std::fs::read_dir(&root) else { return BTreeSet::new(); };
    entries
        .flatten()
        .filter_map(|e| e.file_name().into_string().ok())
        .filter_map(|n| n.strip_suffix(".md").map(|s| s.to_string()))
        .filter(|n| n.starts_with('E') && n.len() >= 4)
        .collect()
}

#[test]
fn diagnostic_fixture_and_doc_coverage_report() {
    let codes = scan_diagnostic_codes();
    assert!(!codes.is_empty(), "no diagnostic codes found under crates/ or src/");

    let fixtures = scan_fixture_codes();
    let docs = scan_doc_codes();

    let mut missing_fixture: Vec<&String> = Vec::new();
    let mut allowlisted_fixture: Vec<&String> = Vec::new();
    let mut missing_doc: Vec<&String> = Vec::new();
    for code in &codes {
        if !fixtures.contains_key(code) {
            if FIXTURE_ALLOWLIST.contains(&code.as_str()) {
                allowlisted_fixture.push(code);
            } else {
                missing_fixture.push(code);
            }
        }
        if !docs.contains(code)         { missing_doc.push(code); }
    }

    eprintln!();
    eprintln!("── Diagnostic coverage report ───────────────────────────");
    eprintln!("  Codes in source    : {}", codes.len());
    eprintln!("  Fixture-covered    : {} ({})",
        codes.len() - missing_fixture.len() - allowlisted_fixture.len(),
        fixtures.values().map(|v| v.len()).sum::<usize>());
    eprintln!("  Doc-covered        : {}", codes.len() - missing_doc.len());
    if !missing_fixture.is_empty() {
        eprintln!("  Missing fixtures    : {}", missing_fixture.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", "));
    }
    if !allowlisted_fixture.is_empty() {
        eprintln!("  Allowlisted         : {}", allowlisted_fixture.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", "));
    }
    if !missing_doc.is_empty() {
        eprintln!("  Missing docs        : {}", missing_doc.iter().map(|c| c.as_str()).collect::<Vec<_>>().join(", "));
    }
    eprintln!("─────────────────────────────────────────────────────────");
    eprintln!();

    if !SOFT_GATE && (!missing_fixture.is_empty() || !missing_doc.is_empty()) {
        panic!(
            "diagnostic coverage incomplete:\n  missing fixtures: {:?}\n  missing docs: {:?}",
            missing_fixture, missing_doc
        );
    }
}

#[test]
fn every_covered_code_has_at_least_three_fixture_families() {
    let fixtures = scan_fixture_codes();
    let below: Vec<String> = fixtures
        .iter()
        .filter(|(_, fams)| fams.len() < 3)
        .map(|(c, fams)| format!("{c}({})", fams.len()))
        .collect();
    assert!(
        below.is_empty(),
        "codes below the 3-family tier-1 floor: {} — add families under \
         tests/diagnostics/ (broken/fixed/meta) until each code has three",
        below.join(", ")
    );
}

#[test]
fn every_diagnostic_doc_declares_a_fix_it_verdict() {
    let (missing, _) = scan_fix_it_verdicts();
    assert!(
        missing.is_empty(),
        "diagnostic docs without a '## Fix-it verdict' section: {:?}",
        missing
    );
}

fn scan_fix_it_verdicts() -> (Vec<String>, BTreeSet<String>) {
    let root = repo_root().join("docs/diagnostics");
    let mut missing: Vec<String> = Vec::new();
    let mut mechanical: BTreeSet<String> = BTreeSet::new();
    for entry in std::fs::read_dir(&root).expect("read docs/diagnostics").flatten() {
        let path = entry.path();
        let Some(name) = path.file_name().and_then(|n| n.to_str()) else { continue };
        if !name.starts_with('E') || !name.ends_with(".md") { continue; }
        let text = std::fs::read_to_string(&path).unwrap_or_default();
        let Some(verdict) = text.split("## Fix-it verdict").nth(1) else {
            missing.push(name.to_string());
            continue;
        };
        if verdict.contains("**mechanical**") {
            mechanical.insert(name.trim_end_matches(".md").to_string());
        }
    }
    (missing, mechanical)
}

#[test]
fn every_mechanical_verdict_emits_a_machine_applicable_repair_that_round_trips() {
    let (_, mechanical) = scan_fix_it_verdicts();
    assert!(!mechanical.is_empty(), "no mechanical verdicts found — the scan went vacuous");
    let bin = env!("CARGO_BIN_EXE_almide");
    let fixtures = repo_root().join("tests/diagnostics");
    let mut backlog: Vec<String> = Vec::new();
    let mut broken_round_trips: Vec<String> = Vec::new();
    let mut proven: Vec<String> = Vec::new();
    let mechanical = almide_corpus::select(mechanical.into_iter().collect::<Vec<_>>(), "diagnostic_coverage::mechanical_round_trip", |c| {
        format!("docs/diagnostics/{c}.md")
    });
    for code in &mechanical {
        let prefix = format!("{}-", code.to_ascii_lowercase());
        let mut families: Vec<PathBuf> = std::fs::read_dir(&fixtures).expect("read tests/diagnostics")
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with(&prefix)))
            .collect();
        families.sort();
        let mut machine_families = 0usize;
        for family in &families {
            let out = std::process::Command::new(bin)
                .args(["check", "--json"])
                .arg(family.join("broken.almd"))
                .output()
                .expect("almide check --json");
            let stdout = String::from_utf8_lossy(&out.stdout);
            let envelope = serde_json::from_str::<serde_json::Value>(stdout.trim()).unwrap_or_default();
            let carries = envelope["diagnostics"].as_array().into_iter().flatten()
                .any(|d| {
                    d["code"] == code.as_str()
                        && d["repair"]["primary"]["applicability"] == "machine-applicable"
                });
            if !carries { continue; }
            machine_families += 1;
            let scratch = tempfile::tempdir().expect("tempdir");
            copy_dir(family, scratch.path());
            let fixed = std::process::Command::new(bin)
                .args(["fix", "broken.almd"])
                .current_dir(scratch.path())
                .output()
                .expect("almide fix");
            let check = std::process::Command::new(bin)
                .args(["check", "broken.almd"])
                .current_dir(scratch.path())
                .output()
                .expect("almide check");
            if !fixed.status.success() || !check.status.success() {
                broken_round_trips.push(format!(
                    "{}: after `almide fix` the program does not check:\n{}{}",
                    family.display(),
                    String::from_utf8_lossy(&check.stdout),
                    String::from_utf8_lossy(&check.stderr),
                ));
            }
        }
        if machine_families == 0 {
            backlog.push(code.clone());
        } else {
            proven.push(format!("{code}({machine_families})"));
        }
    }
    eprintln!("mechanical verdicts with a machine-applicable repair: {}", proven.join(", "));
    assert!(
        backlog.is_empty(),
        "fix-it backlog: {} mechanical-verdict code(s) emit no machine-applicable \
         `repair.primary` on any of their fixtures: {:?} — attach one with \
         `with_machine_fix`, or change the doc's verdict to `conditional`",
        backlog.len(),
        backlog
    );
    assert!(
        broken_round_trips.is_empty(),
        "machine-applicable repairs that `almide fix` cannot round-trip:\n{}",
        broken_round_trips.join("\n")
    );
}

fn copy_dir(from: &Path, to: &Path) {
    for entry in std::fs::read_dir(from).expect("read fixture dir").flatten() {
        let src = entry.path();
        let dst = to.join(entry.file_name());
        if src.is_dir() {
            std::fs::create_dir_all(&dst).expect("mkdir");
            copy_dir(&src, &dst);
        } else {
            std::fs::copy(&src, &dst).expect("copy fixture file");
        }
    }
}

#[test]
fn every_fixture_meta_declares_known_code() {
    let mut source_codes = scan_diagnostic_codes();
    source_codes.extend(scan_cli_codes());
    let fixtures = scan_fixture_codes();
    let mut orphans: Vec<String> = Vec::new();
    for (code, cases) in &fixtures {
        if !source_codes.contains(code) {
            for case in cases {
                orphans.push(format!("{} declares {}", case, code));
            }
        }
    }
    if !orphans.is_empty() {
        panic!("fixtures declare unknown codes:\n  {}", orphans.join("\n  "));
    }
}

const UNCODED_ERR_BASELINE: usize = 39;

#[test]
fn uncoded_error_sites_ratchet() {
    let root = repo_root().join("crates");
    let mut uncoded = 0usize;
    let mut by_file: BTreeMap<String, usize> = BTreeMap::new();
    fn walk(dir: &Path, f: &mut impl FnMut(&Path, &str)) {
        let Ok(entries) = std::fs::read_dir(dir) else { return };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                if path.file_name().is_some_and(|n| n == "target") { continue; }
                walk(&path, f);
            } else if path.extension().is_some_and(|e| e == "rs")
                && let Ok(text) = std::fs::read_to_string(&path) { f(&path, &text); }
        }
    }
    walk(&root, &mut |path, text| {
        let mut i = 0usize;
        while let Some(j) = text[i..].find("super::err(") {
            let j = i + j;
            let mut end = (j + 600).min(text.len());
            while !text.is_char_boundary(end) { end -= 1; }
            let window = &text[j..end];
            let seg = match window.find("));") {
                Some(end) => &window[..end + 3],
                None => window,
            };
            if !seg.contains(".with_code(") {
                uncoded += 1;
                *by_file.entry(path.display().to_string()).or_default() += 1;
            }
            i = j + "super::err(".len();
        }
    });
    for (file, n) in &by_file {
        eprintln!("uncoded err sites: {:3}  {}", n, file);
    }
    assert!(
        uncoded <= UNCODED_ERR_BASELINE,
        "uncoded diagnostic sites grew: {} > baseline {} — attach .with_code (+ fixture + doc) to new errors",
        uncoded, UNCODED_ERR_BASELINE
    );
    if uncoded < UNCODED_ERR_BASELINE {
        eprintln!(
            "NOTE: uncoded sites = {} < baseline {} — lower UNCODED_ERR_BASELINE to lock in the progress",
            uncoded, UNCODED_ERR_BASELINE
        );
    }
}
