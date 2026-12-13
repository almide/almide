use std::io::Write;
use std::process::{Command, Stdio};

fn repo_root() -> std::path::PathBuf {
    std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

fn answers(target: Option<&str>, cases: &str) -> Vec<String> {
    let probe = repo_root().join("proofs/regex/probe.almd");
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_almide"));
    cmd.arg("run").arg(&probe);
    if let Some(t) = target {
        cmd.arg("--target").arg(t);
    }
    let mut child = cmd
        .current_dir(repo_root())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("spawn almide");
    child.stdin.as_mut().expect("stdin").write_all(cases.as_bytes()).expect("write cases");
    let out = child.wait_with_output().expect("wait almide");
    assert!(
        out.status.success(),
        "the {} leg could not answer the probe: {}",
        target.unwrap_or("native"),
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8_lossy(&out.stdout).lines().map(str::to_string).collect()
}

#[test]
fn both_legs_answer_what_an_outside_engine_answers() {
    if !wasmtime_available() {
        eprintln!("skipping: wasmtime not on PATH");
        return;
    }
    let table = std::fs::read_to_string(repo_root().join("proofs/regex/reference-answers.tsv"))
        .expect("proofs/regex/reference-answers.tsv");
    let rows: Vec<(&str, &str)> = table
        .lines()
        .filter(|l| !l.is_empty())
        .map(|l| l.rsplit_once('\t').expect("op/pattern/subject/answer row"))
        .collect();
    assert!(rows.len() >= 6000, "the reference table has only {} rows", rows.len());
    let cases: String = rows.iter().map(|(c, _)| format!("{c}\n")).collect();

    for target in [None, Some("wasm")] {
        let got = answers(target, &cases);
        assert_eq!(
            got.len(),
            rows.len(),
            "the {} leg answered {} of {} cases",
            target.unwrap_or("native"),
            got.len(),
            rows.len()
        );
        let mut diffs = Vec::new();
        for ((case, want), have) in rows.iter().zip(&got) {
            if want != have {
                diffs.push(format!("  {case}\n    reference {want}\n    answered  {have}"));
            }
        }
        assert!(
            diffs.is_empty(),
            "the {} leg differs from the reference on {} of {} cases:\n{}",
            target.unwrap_or("native"),
            diffs.len(),
            rows.len(),
            diffs[..diffs.len().min(10)].join("\n")
        );
    }
}
