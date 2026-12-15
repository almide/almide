use std::path::PathBuf;
use std::process::Command;

const SILENT_FLOOR: usize = 36;

fn silent_cases() -> Vec<PathBuf> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/diagnostics/silent");
    let mut cases: Vec<PathBuf> = std::fs::read_dir(&dir)
        .expect("read tests/diagnostics/silent")
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "almd"))
        .collect();
    cases.sort();
    cases
}

#[test]
fn silent_programs_check_with_no_diagnostic() {
    let cases = silent_cases();
    assert!(
        cases.len() >= SILENT_FLOOR,
        "silent cases dropped to {} (floor {})",
        cases.len(),
        SILENT_FLOOR
    );
    let mut loud: Vec<String> = Vec::new();
    for case in &cases {
        let out = Command::new(env!("CARGO_BIN_EXE_almide"))
            .args(["check", "--json"])
            .arg(case)
            .output()
            .expect("almide check --json");
        let stdout = String::from_utf8_lossy(&out.stdout);
        let envelope = serde_json::from_str::<serde_json::Value>(stdout.trim()).unwrap_or_default();
        let diagnostics: Vec<String> =
            envelope["diagnostics"].as_array().into_iter().flatten().map(|d| d.to_string()).collect();
        if !out.status.success() || !diagnostics.is_empty() {
            loud.push(format!(
                "{} (exit {:?}):\n  {}{}",
                case.display(),
                out.status.code(),
                diagnostics.join("\n  "),
                String::from_utf8_lossy(&out.stderr),
            ));
        }
    }
    assert!(
        loud.is_empty(),
        "{} silent case(s) drew a diagnostic — a valid program is being rejected or \
         warned about (the #2097 family):\n{}",
        loud.len(),
        loud.join("\n")
    );
}
