use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

#[derive(Default, Debug)]
struct Meta {
    expects_error: Option<String>,
    expects_code: Option<String>,
    hint_substring: Option<String>,
    expects_line_col: Option<String>,
    check_target: Option<String>,
    check_profile: Option<String>,
    check_allow: Option<String>,
}

fn parse_meta(path: &Path) -> Meta {
    let Ok(text) = std::fs::read_to_string(path) else { return Meta::default(); };
    let mut fields: HashMap<&str, String> = HashMap::new();
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') { continue; }
        let Some((key, rest)) = line.split_once('=') else { continue };
        let key = key.trim();
        let value = rest.trim().trim_matches('"').to_string();
        fields.insert(
            match key {
                "expects_error" => "expects_error",
                "expects_code" => "expects_code",
                "hint_substring" => "hint_substring",
                "expects_line_col" => "expects_line_col",
                "check_target" => "check_target",
                "check_profile" => "check_profile",
                "check_allow" => "check_allow",
                _ => continue,
            },
            value,
        );
    }
    Meta {
        expects_error: fields.remove("expects_error"),
        expects_code: fields.remove("expects_code"),
        hint_substring: fields.remove("hint_substring"),
        expects_line_col: fields.remove("expects_line_col"),
        check_target: fields.remove("check_target"),
        check_profile: fields.remove("check_profile"),
        check_allow: fields.remove("check_allow"),
    }
}

fn fixtures_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/diagnostics")
}

fn collect_cases() -> Vec<PathBuf> {
    let root = fixtures_root();
    let mut cases = Vec::new();
    if let Ok(entries) = std::fs::read_dir(&root) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) && entry.file_name() != "silent" {
                cases.push(entry.path());
            }
        }
    }
    cases.sort();
    cases
}

fn judged_cases(gate: &str) -> Vec<PathBuf> {
    let cases = collect_cases();
    assert!(!cases.is_empty(), "no fixtures found under tests/diagnostics/");
    almide_corpus::select(cases, gate, |c| {
        format!("tests/diagnostics/{}", c.file_name().unwrap_or_default().to_string_lossy())
    })
}

fn run_check(file: &Path) -> (bool, String, String) {
    run_check_target(file, None)
}

fn profile_args(file: &Path) -> Vec<String> {
    let meta = file.parent().map(|d| parse_meta(&d.join("meta.toml"))).unwrap_or_default();
    let mut args = meta.check_profile.map(|p| vec!["--profile".to_string(), p]).unwrap_or_default();
    for cap in meta.check_allow.iter().flat_map(|a| a.split_whitespace()) {
        args.extend(["--allow".to_string(), cap.to_string()]);
    }
    args
}

fn run_check_target(file: &Path, target: Option<&str>) -> (bool, String, String) {
    let profile = profile_args(file);
    let mut args = vec!["check", file.to_str().unwrap()];
    if let Some(t) = target {
        args.extend(["--target", t]);
    }
    args.extend(profile.iter().map(String::as_str));
    let out = Command::new(almide())
        .args(&args)
        .output()
        .expect("almide check");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    (out.status.success(), stdout, stderr)
}

fn copy_tree(from: &Path, to: &Path) {
    let Ok(entries) = std::fs::read_dir(from) else { return };
    for e in entries.flatten() {
        let target = to.join(e.file_name());
        if e.path().is_dir() {
            std::fs::create_dir_all(&target).expect("stage a directory");
            copy_tree(&e.path(), &target);
        } else {
            std::fs::copy(e.path(), &target).expect("stage a file");
        }
    }
}

fn check_case(case: &Path, half: &str) -> (bool, String, String) {
    let file = case.join(format!("{half}.almd"));
    let manifest = case.join(format!("{half}.toml"));
    if !manifest.exists() {
        let meta = parse_meta(&case.join("meta.toml"));
        return run_check_target(&file, meta.check_target.as_deref());
    }
    let name = case.file_name().unwrap().to_string_lossy();
    let dir = std::env::temp_dir().join(format!("almide-diagfx-{name}-{half}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("mkdir staged case");
    std::fs::copy(&manifest, dir.join("almide.toml")).expect("stage manifest");
    std::fs::copy(&file, dir.join(format!("{half}.almd"))).expect("stage program");
    copy_tree(&case.join(format!("{half}.tree")), &dir);
    let staged = format!("{half}.almd");
    let mut args = vec!["check".to_string(), staged];
    args.extend(profile_args(&file));
    let out = Command::new(almide())
        .args(&args)
        .current_dir(&dir)
        .output()
        .expect("almide check");
    let _ = std::fs::remove_dir_all(&dir);
    (
        out.status.success(),
        String::from_utf8_lossy(&out.stdout).to_string(),
        String::from_utf8_lossy(&out.stderr).to_string(),
    )
}

#[test]
fn every_case_has_broken_and_fixed_pair() {
    let cases = collect_cases();
    assert!(!cases.is_empty(), "no fixtures found under tests/diagnostics/");
    for case in &cases {
        assert!(
            case.join("broken.almd").exists(),
            "missing broken.almd in {}", case.display()
        );
        assert!(
            case.join("fixed.almd").exists(),
            "missing fixed.almd in {}", case.display()
        );
    }
}

#[test]
fn broken_files_produce_expected_diagnostics() {
    let cases = judged_cases("diagnostic_harness::broken_files_produce_expected_diagnostics");
    for case in &cases {
        let broken = case.join("broken.almd");
        let meta = parse_meta(&case.join("meta.toml"));
        let (success, stdout, stderr) = check_case(case, "broken");
        let combined = format!("{}{}", stdout, stderr);
        assert!(
            !success || combined.contains("error") || combined.contains("warning"),
            "broken.almd in {} unexpectedly passed:\nstdout: {}\nstderr: {}",
            case.display(), stdout, stderr
        );
        if let Some(code) = &meta.expects_code {
            assert!(
                combined.contains(&format!("[{}]", code))
                || combined.contains(&format!("error[{}]", code)),
                "expected code {} not found in diagnostic for {}:\n{}",
                code, case.display(), combined
            );
        }
        if let Some(err) = &meta.expects_error {
            assert!(
                combined.contains(err),
                "expected error substring {:?} not in diagnostic for {}:\n{}",
                err, case.display(), combined
            );
        }
        if let Some(lc) = &meta.expects_line_col {
            let rendered = format!("broken.almd:{lc}");
            assert!(
                combined.contains(&rendered),
                "expected location {rendered:?} not in diagnostic for {}:\n{}",
                case.display(), combined
            );
            let json_lc = run_check_json(&broken).first().and_then(|d| d.span)
                .map(|(l, c, _)| format!("{l}:{c}"));
            assert_eq!(
                json_lc.as_deref(), Some(lc.as_str()),
                "`check --json` primary span disagrees with expects_line_col for {}",
                case.display()
            );
        }
        if let Some(hint) = &meta.hint_substring {
            assert!(
                combined.to_lowercase().contains(&hint.to_lowercase()),
                "expected hint substring {:?} not in diagnostic for {}:\n{}",
                hint, case.display(), combined
            );
        }
    }
}

#[test]
fn every_diagnostic_carries_a_hint() {
    let cases = judged_cases("diagnostic_harness::every_diagnostic_carries_a_hint");
    let mut offenders = Vec::new();
    for case in &cases {
        let diags = run_check_json(&case.join("broken.almd"));
        for d in &diags {
            if d.hint.as_deref().unwrap_or("").trim().is_empty() {
                offenders.push(format!(
                    "{} — code {:?} has an empty hint",
                    case.display(),
                    d.code.as_deref().unwrap_or("<none>")
                ));
            }
        }
    }
    assert!(
        offenders.is_empty(),
        "diagnostics with empty hints (the hint field is mandatory by type — \
         make it mandatory by content):\n  {}",
        offenders.join("\n  ")
    );
}

#[test]
fn fixed_files_compile_cleanly() {
    let cases = judged_cases("diagnostic_harness::fixed_files_compile_cleanly");
    for case in &cases {
        let (success, stdout, stderr) = check_case(case, "fixed");
        assert!(
            success,
            "fixed.almd in {} failed to compile:\nstdout: {}\nstderr: {}",
            case.display(), stdout, stderr
        );
    }
}

fn run_check_json(file: &Path) -> Vec<DiagJson> {
    let out = Command::new(almide())
        .args(["check", "--json", file.to_str().unwrap()])
        .args(profile_args(file))
        .output()
        .expect("almide check --json");
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    check_json_rows(&stdout).iter().map(DiagJson::from_value).collect()
}

fn check_json_rows(stdout: &str) -> Vec<serde_json::Value> {
    serde_json::from_str::<serde_json::Value>(stdout.trim())
        .ok()
        .and_then(|env| env["diagnostics"].as_array().cloned())
        .unwrap_or_default()
}

#[derive(Debug)]
struct DiagJson {
    code: Option<String>,
    hint: Option<String>,
    try_snippet: Option<String>,
    try_replace: Option<(usize, usize, usize)>,
    applicability: Option<String>,
    span: Option<(usize, usize, usize)>,
}

impl DiagJson {
    fn from_value(d: &serde_json::Value) -> Self {
        let str_field = |v: &serde_json::Value| v.as_str().map(String::from);
        let triple = |v: &serde_json::Value| -> Option<(usize, usize, usize)> {
            Some((
                v["line"].as_u64()? as usize,
                v["col"].as_u64()? as usize,
                v["end_col"].as_u64()? as usize,
            ))
        };
        DiagJson {
            code: str_field(&d["code"]),
            hint: str_field(&d["hint"]),
            try_snippet: str_field(&d["try"]),
            try_replace: triple(&d["try_replace"]),
            applicability: str_field(&d["applicability"]),
            span: triple(d),
        }
    }
}

fn apply_try(source: &str, line: usize, col: usize, end_col: usize, snippet: &str) -> Option<String> {
    if line == 0 || col == 0 || end_col < col { return None; }
    let mut line_start = 0usize;
    let mut cur_line = 1usize;
    for (i, b) in source.bytes().enumerate() {
        if cur_line == line { break; }
        if b == b'\n' {
            cur_line += 1;
            line_start = i + 1;
        }
    }
    if cur_line != line { return None; }
    let line_tail = &source[line_start..];
    let line_end = line_tail.find('\n').map(|i| line_start + i).unwrap_or(source.len());
    let line_slice = &source[line_start..line_end];
    let col_to_byte = |target: usize| -> Option<usize> {
        match line_slice.char_indices().nth(target - 1) {
            Some((b, _)) => Some(b),
            None => {
                let n = line_slice.chars().count();
                if target == n + 1 { Some(line_slice.len()) } else { None }
            }
        }
    };
    let start_off = line_start + col_to_byte(col)?;
    let end_off = line_start + col_to_byte(end_col)?;
    if end_off < start_off || end_off > line_end { return None; }
    let mut out = String::with_capacity(source.len() + snippet.len());
    out.push_str(&source[..start_off]);
    out.push_str(snippet);
    out.push_str(&source[end_off..]);
    Some(out)
}

#[test]
fn try_snippets_with_replace_span_apply_cleanly() {
    let cases = judged_cases("diagnostic_harness::try_snippets_with_replace_span_apply_cleanly");
    for case in &cases {
        let broken = case.join("broken.almd");
        let fixed = case.join("fixed.almd");
        let diagnostics = run_check_json(&broken);
        let meta = parse_meta(&case.join("meta.toml"));
        let span_fix_count = diagnostics.iter()
            .filter(|d| d.try_snippet.is_some() && d.try_replace.is_some())
            .count();
        for d in &diagnostics {
            let (Some(snippet), Some((line, col, end_col))) = (&d.try_snippet, d.try_replace) else { continue };
            assert!(
                matches!(d.applicability.as_deref(), Some("machine-applicable" | "maybe-incorrect" | "has-placeholders")),
                "span-anchored fix-it in {} carries applicability {:?} — a span must always be tagged",
                case.display(), d.applicability
            );
            let broken_src = std::fs::read_to_string(&broken).unwrap();
            let rewritten = apply_try(&broken_src, line, col, end_col, snippet)
                .unwrap_or_else(|| panic!(
                    "try_replace failed to apply in {}: line={}, col={}..{}, snippet={:?}",
                    case.display(), line, col, end_col, snippet
                ));
            let scratch = case.join("_applied.almd");
            std::fs::write(&scratch, &rewritten).unwrap();
            let (success, stdout, stderr) = run_check(&scratch);
            let _ = std::fs::remove_file(&scratch);
            assert!(
                success,
                "applied try: did not compile in {}:\nrewritten:\n{}\nstdout: {}\nstderr: {}",
                case.display(), rewritten, stdout, stderr
            );
            let fixes_the_subject = meta.expects_code.as_deref().is_none_or(|c| d.code.as_deref() == Some(c));
            if span_fix_count == 1 && fixes_the_subject {
                let fixed_src = std::fs::read_to_string(&fixed).unwrap();
                let norm = |s: &str| s.replace("\r\n", "\n").trim_end().to_string();
                assert_eq!(
                    norm(&rewritten), norm(&fixed_src),
                    "applied try: does not match fixed.almd in {}", case.display()
                );
            }
        }
    }
}

#[test]
fn e002_underlines_the_span_it_offers_to_replace() {
    let mut checked = 0usize;
    for case in &judged_cases("diagnostic_harness::e002_underlines_the_span_it_offers_to_replace") {
        let broken = case.join("broken.almd");
        for d in run_check_json(&broken) {
            if d.code.as_deref() != Some("E002") { continue; }
            let (Some(replace), Some(span)) = (d.try_replace, d.span) else { continue };
            assert_eq!(
                span, replace,
                "E002 in {} underlines {:?} but offers to replace {:?}",
                case.display(), span, replace
            );
            checked += 1;
        }
    }
    assert!(checked > 0 || !almide_corpus::full_run(), "no E002 fixture carried a replacement span — this test went vacuous");
}

const MACHINE_APPLICABLE_FIXTURE_FLOOR: usize = 27;

#[test]
fn machine_applicable_fixits_stay_populated() {
    let cases = judged_cases("diagnostic_harness::machine_applicable_fixits_stay_populated");
    let mut machine: Vec<String> = Vec::new();
    for case in &cases {
        for d in run_check_json(&case.join("broken.almd")) {
            if d.try_replace.is_none() { continue; }
            if d.applicability.as_deref() != Some("machine-applicable") { continue; }
            machine.push(format!("{} [{}]",
                case.file_name().unwrap_or_default().to_string_lossy(),
                d.code.as_deref().unwrap_or("?")));
        }
    }
    machine.sort();
    eprintln!("machine-applicable fix-its across fixtures: {}", machine.join(", "));
    let docs = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("docs/diagnostics");
    let unpromised: Vec<&String> = machine.iter()
        .filter(|entry| {
            let code = entry.rsplit('[').next().unwrap_or("").trim_end_matches(']');
            let doc = std::fs::read_to_string(docs.join(format!("{code}.md"))).unwrap_or_default();
            !doc.split("## Fix-it verdict").nth(1).is_some_and(|v| v.contains("**mechanical**"))
        })
        .collect();
    assert!(
        unpromised.is_empty(),
        "machine-applicable repairs on codes whose doc verdict is not `**mechanical**`: {:?} — \
         either the edit is a decision (use `with_suggested_fix`) or the doc must say mechanical",
        unpromised
    );
    assert!(
        !almide_corpus::full_run() || machine.len() >= MACHINE_APPLICABLE_FIXTURE_FLOOR,
        "machine-applicable fix-its dropped to {} (floor {}): {:?}",
        machine.len(), MACHINE_APPLICABLE_FIXTURE_FLOOR, machine
    );
}

const REPAIR_GREP_FLOOR: usize = 10;

#[test]
fn repair_grep_needles_appear_in_the_diagnostic() {
    let mut checked = 0usize;
    let mut misses: Vec<String> = Vec::new();
    for case in &judged_cases("diagnostic_harness::repair_grep_needles_appear_in_the_diagnostic") {
        let Ok(grep) = std::fs::read_to_string(case.join("repair.grep")) else { continue };
        checked += 1;
        let meta = parse_meta(&case.join("meta.toml"));
        let out = Command::new(almide())
            .args(["check", "--json", case.join("broken.almd").to_str().unwrap()])
            .args(profile_args(&case.join("broken.almd")))
            .output()
            .expect("almide check --json");
        let stdout = String::from_utf8_lossy(&out.stdout).to_string();
        let said: String = check_json_rows(&stdout)
            .into_iter()
            .filter(|d| meta.expects_code.as_deref().is_none_or(|c| d["code"] == c))
            .map(|d| {
                let mut s = String::new();
                for k in ["message", "hint", "try"] {
                    if let Some(v) = d[k].as_str() { s.push_str(v); s.push('\n'); }
                }
                let r = &d["repair"];
                for e in std::iter::once(&r["primary"]).chain(r["alternatives"].as_array().into_iter().flatten()) {
                    if let Some(v) = e["replacement"].as_str() { s.push_str(v); s.push('\n'); }
                }
                if let Some(v) = r["example"].as_str() { s.push_str(v); s.push('\n'); }
                s
            })
            .collect();
        for needle in grep.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('#')) {
            if !said.contains(needle) {
                misses.push(format!("{}: `{}` not in:\n{}", case.display(), needle, said));
            }
        }
    }
    assert!(misses.is_empty(), "repair.grep needles missing:\n{}", misses.join("\n"));
    assert!(
        !almide_corpus::full_run() || checked >= REPAIR_GREP_FLOOR,
        "only {} case(s) carry repair.grep (floor {})",
        checked, REPAIR_GREP_FLOOR
    );
}
