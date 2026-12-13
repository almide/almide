use std::path::{Path, PathBuf};
use std::process::Command;

fn repo_root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
}

fn almide() -> &'static str {
    env!("CARGO_BIN_EXE_almide")
}

struct Answer {
    code: Option<i32>,
    text: String,
}

fn run(program: &str, args: &[&str]) -> Answer {
    run_env(program, args, &[])
}

fn run_env(program: &str, args: &[&str], env: &[(&str, String)]) -> Answer {
    let mut cmd = Command::new(program);
    cmd.args(args).current_dir(repo_root());
    cmd.env_remove("ALMIDE_CI_SLICE");
    for (k, v) in env {
        cmd.env(k, v);
    }
    let out = cmd
        .output()
        .unwrap_or_else(|e| panic!("spawn {program}: {e}"));
    Answer {
        code: out.status.code(),
        text: format!(
            "{}{}",
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        ),
    }
}

fn twin(args: &[&str]) -> Answer {
    twin_env(args, &[])
}

fn twin_env(args: &[&str], env: &[(&str, String)]) -> Answer {
    let main = repo_root().join("tools/almide-gates/src/main.almd");
    let mut argv = vec!["run", main.to_str().expect("path"), "--"];
    argv.extend_from_slice(args);
    run_env(almide(), &argv, env)
}

fn first_divergence(original: &str, port: &str) -> Option<String> {
    let (a, b): (Vec<_>, Vec<_>) = (original.lines().collect(), port.lines().collect());
    for i in 0..a.len().max(b.len()) {
        let (x, y) = (
            a.get(i).copied().unwrap_or(""),
            b.get(i).copied().unwrap_or(""),
        );
        if x != y {
            return Some(format!("line {}\n  original: {x}\n  port:     {y}", i + 1));
        }
    }
    None
}

fn mask_dirty_count(a: Answer) -> Answer {
    let text = a
        .text
        .lines()
        .map(|l| {
            if l.starts_with("  tree:     ") && l.ends_with(" dirty file(s)") {
                let mut parts: Vec<&str> = l.split_whitespace().collect();
                if parts.len() >= 4 {
                    parts[2] = "<n>";
                    return format!("  tree:     {}", parts[1..].join(" "));
                }
            }
            l.to_string()
        })
        .collect::<Vec<_>>()
        .join("\n");
    Answer { code: a.code, text }
}

fn assert_same(label: &str, original: Answer, port: Answer) {
    assert_eq!(
        original.code, port.code,
        "{label}: the port exited {:?} where the original exited {:?}\n--- original ---\n{}\n--- port ---\n{}",
        port.code, original.code, original.text, port.text
    );
    if let Some(d) = first_divergence(&original.text, &port.text) {
        panic!("{label}: the port's output diverged from the original\n{d}");
    }
}

#[test]
fn the_contract_ledger_twin_answers_what_the_shell_gate_answers() {
    assert_same(
        "check-contracts",
        run("bash", &["scripts/check-contracts.sh"]),
        twin(&["check-contracts", "docs/contracts"]),
    );
}

#[test]
fn the_toolchain_stamp_twin_answers_what_the_shell_gate_answers() {
    let root = repo_root();
    let root = root.to_str().expect("path");
    assert_same(
        "stamp",
        run(
            "bash",
            &[
                "-c",
                &format!("set -o pipefail; source proofs/lib/stamp.sh; stamp_toolchain '{root}'"),
            ],
        ),
        twin(&["stamp", "."]),
    );
}

fn recorded_gh_path() -> String {
    let shim = repo_root().join("tests/gate-twin-parity/fuzz-track-record");
    let rest = std::env::var("PATH").unwrap_or_default();
    format!("{}:{rest}", shim.display())
}

#[test]
fn the_fuzz_track_record_twin_answers_what_the_shell_gate_answers() {
    let env = [
        ("PATH", recorded_gh_path()),
        ("FUZZ_NIGHT_RECOVER", "0".to_string()),
    ];
    let original = run_env("bash", &["scripts/fuzz-track-record.sh", "8"], &env);
    for needle in [
        "IN PROGRESS (not scored)",
        "7/8 89%       FINDINGS (verdict delivered, red on findings)",
        "5/8 64%       PARTIAL 64% of planned fuzz-minutes — GREEN; below the 75% line, not a streak night",
        "?             NO VERDICT (verdict job: cancelled)",
        "1/1           FINDINGS (full budget, red on findings)",
        "verdict streak:     1/14  (#924 closes at 14: nights at >= 75% of planned fuzz-minutes)",
        "green streak:       0/2",
    ] {
        assert!(
            original.text.contains(needle),
            "fuzz-track-record: the recorded window no longer produces {needle:?} — the fixture design lost a row shape\n{}",
            original.text
        );
    }
    assert_same(
        "fuzz-track-record (8 nights)",
        original,
        twin_env(&["fuzz-track-record", ".", "8"], &env),
    );
    let short = run_env("bash", &["scripts/fuzz-track-record.sh", "3"], &env);
    assert!(
        short.text.contains("verdict streak:     1/14") && !short.text.contains("35320397098"),
        "{}",
        short.text
    );
    assert_same(
        "fuzz-track-record (3 nights)",
        short,
        twin_env(&["fuzz-track-record", ".", "3"], &env),
    );
}

fn on_path(tool: &str) -> bool {
    Command::new("sh")
        .args(["-c", &format!("command -v {tool}")])
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn oracle() -> String {
    std::env::var("ALMIDE_BIN")
        .ok()
        .filter(|p| Path::new(p).is_file())
        .unwrap_or_else(|| almide().to_string())
}

fn oracle_first_on_path(oracle: &str) -> String {
    let dir = scratch("oracle-bin");
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create the oracle PATH dir");
    let oracle = std::fs::canonicalize(oracle).expect("canonical oracle path");
    #[cfg(unix)]
    std::os::unix::fs::symlink(&oracle, dir.join("almide")).expect("link the oracle");
    #[cfg(not(unix))]
    std::fs::copy(&oracle, dir.join("almide.exe")).expect("copy the oracle");
    let rest = std::env::var_os("PATH").unwrap_or_default();
    let mut parts = vec![dir];
    parts.extend(std::env::split_paths(&rest));
    std::env::join_paths(parts)
        .expect("join PATH")
        .to_string_lossy()
        .into_owned()
}

fn scratch(name: &str) -> PathBuf {
    std::env::temp_dir().join(format!("almide-gate-twin-{}-{name}", std::process::id()))
}

#[test]
fn the_output_parity_twin_answers_what_the_shell_gate_answers() {
    let corpus = "tests/gate-twin-parity/output-parity/spec";
    let oracle = oracle();
    let have_tools = on_path("wasmtime");
    let ledger = scratch("walled-ledger.txt");
    std::fs::write(
        &ledger,
        format!(
            "# forged\n{corpus}/walled_typed_hole.almd :: expr:Todo :: #2933\n"
        ),
    )
    .expect("write forged wall ledger");

    let forged = scratch("forged-baseline.txt");
    std::fs::write(
        &forged,
        format!(
            "{corpus}/hello_match.almd\n{corpus}/no_main_part.almd\n{corpus}/trap_div_zero.almd\n"
        ),
    )
    .expect("write forged baseline");
    let path = oracle_first_on_path(&oracle);
    let env_with = |baseline: &Path, walled: &Path| {
        vec![
            ("PATH", path.clone()),
            ("ALMIDE_BIN", oracle.clone()),
            ("OUTPUT_PARITY_SPEC", corpus.to_string()),
            (
                "OUTPUT_PARITY_BASELINE",
                baseline.to_string_lossy().into_owned(),
            ),
            (
                "OUTPUT_PARITY_WALLED",
                walled.to_string_lossy().into_owned(),
            ),
        ]
    };
    let env_for = |baseline: &Path| env_with(baseline, &ledger);

    let env = env_for(&forged);
    let original = run_env("bash", &["proofs/output-parity.sh"], &env);
    if have_tools {
        for needle in [
            "output-parity: match=",
            " XFAIL=1 ",
            "output-parity: wall ledger OK — 1 claimed file(s) wall on the structural leg",
            "    x tests/gate-twin-parity/output-parity/spec/trap_with_plain_warning.almd",
            "output-parity: NEW matches not yet in baseline",
            "  + tests/gate-twin-parity/output-parity/spec/trap_with_bracket_warning.almd",
            "output-parity: REGRESSION",
            "  - tests/gate-twin-parity/output-parity/spec/no_main_part.almd",
        ] {
            assert!(
                original.text.contains(needle),
                "output-parity: the forged run no longer produces {needle:?} — the fixture design lost a row\n{}",
                original.text
            );
        }
        assert_eq!(
            original.code,
            Some(1),
            "the forged baseline must fail the gate\n{}",
            original.text
        );
    } else {
        assert!(
            std::env::var("ALMIDE_EXPECT_TOOLS").is_err(),
            "ALMIDE_EXPECT_TOOLS=1 but wasmtime is not on PATH — the output-parity comparison would cover only the SKIP branch"
        );
        assert!(
            original.text.contains("wasmtime not found"),
            "{}",
            original.text
        );
    }
    assert_same(
        "output-parity (forged baseline)",
        mask_dirty_count(original),
        mask_dirty_count(twin_env(&["output-parity", ".", &oracle], &env)),
    );
    let _ = std::fs::remove_file(&forged);

    if !have_tools {
        let _ = std::fs::remove_file(&ledger);
        let _ = std::fs::remove_dir_all(scratch("oracle-bin"));
        return;
    }

    let bad_base = scratch("ledger-forged-baseline.txt");
    let bad_ledger = scratch("ledger-forged-walled.txt");
    std::fs::write(
        &bad_base,
        format!("{corpus}/hello_match.almd\n{corpus}/walled_typed_hole.almd\n"),
    )
    .expect("write ledger-forged baseline");
    std::fs::write(
        &bad_ledger,
        format!("{corpus}/hello_match.almd :: phantom :: #0\n"),
    )
    .expect("write ledger-forged wall ledger");
    let env = env_with(&bad_base, &bad_ledger);
    let original = run_env("bash", &["proofs/output-parity.sh"], &env);
    for needle in [
        "walled_typed_hole.almd walls on the structural leg with no row in",
        "hello_match.almd has a row in",
        "but no longer walls — STALE",
        "both a must-match baseline row and a wall-ledger row",
    ] {
        assert!(
            original.text.contains(needle),
            "output-parity: the forged ledger no longer produces {needle:?}\n{}",
            original.text
        );
    }
    assert!(
        !original.text.contains("output-parity: REGRESSION"),
        "a ledger failure must stop the gate before the baseline comparison\n{}",
        original.text
    );
    assert_eq!(
        original.code,
        Some(1),
        "the forged ledger must fail the gate\n{}",
        original.text
    );
    assert_same(
        "output-parity (forged ledger)",
        mask_dirty_count(original),
        mask_dirty_count(twin_env(&["output-parity", ".", &oracle], &env)),
    );
    let _ = std::fs::remove_file(&bad_base);
    let _ = std::fs::remove_file(&bad_ledger);
    let base_a = scratch("update-original.txt");
    let base_b = scratch("update-port.txt");
    let original = run_env(
        "bash",
        &["proofs/output-parity.sh", "--update"],
        &env_for(&base_a),
    );
    assert!(
        original
            .text
            .contains("output-parity: baseline updated -> "),
        "{}",
        original.text
    );
    let port = twin_env(
        &["output-parity", ".", &oracle, "--update"],
        &env_for(&base_b),
    );
    let (wrote_a, wrote_b) = (
        std::fs::read_to_string(&base_a).expect("original wrote its baseline"),
        std::fs::read_to_string(&base_b).expect("port wrote its baseline"),
    );
    let _ = std::fs::remove_file(&base_a);
    let _ = std::fs::remove_file(&base_b);
    let mask = |a: &Answer, p: &Path| {
        mask_dirty_count(Answer {
            code: a.code,
            text: a
                .text
                .replace(&p.to_string_lossy().into_owned(), "<baseline>"),
        })
    };
    assert_same(
        "output-parity (--update)",
        mask(&original, &base_a),
        mask(&port, &base_b),
    );
    assert!(
        wrote_a.lines().count() >= 4,
        "the ratcheted baseline should hold every matching fixture\n{wrote_a}"
    );
    if let Some(d) = first_divergence(&wrote_a, &wrote_b) {
        panic!("output-parity (--update): the written baselines differ\n{d}");
    }

    let short = scratch("incomplete-baseline.txt");
    let dropped = wrote_a.lines().next().expect("ratcheted baseline has rows").to_string();
    std::fs::write(&short, wrote_a.lines().skip(1).map(|l| format!("{l}\n")).collect::<String>())
        .expect("write incomplete baseline");
    let env = env_for(&short);
    let original = run_env("bash", &["proofs/output-parity.sh"], &env);
    for needle in [
        "output-parity: NEW matches not yet in baseline".to_string(),
        format!("  + {dropped}"),
        "INCOMPLETE BASELINE — 1 matching file(s)".to_string(),
    ] {
        assert!(
            original.text.contains(&needle),
            "output-parity: the incomplete baseline no longer produces {needle:?}\n{}",
            original.text
        );
    }
    assert_eq!(
        original.code,
        Some(1),
        "a matching file with no baseline row must fail the gate (#3198)\n{}",
        original.text
    );
    assert_same(
        "output-parity (incomplete baseline)",
        mask_dirty_count(original),
        mask_dirty_count(twin_env(&["output-parity", ".", &oracle], &env)),
    );
    let _ = std::fs::remove_file(&short);
    let _ = std::fs::remove_file(&ledger);
    let _ = std::fs::remove_dir_all(scratch("oracle-bin"));
}

#[test]
fn the_comparison_names_the_first_differing_line() {
    assert_eq!(first_divergence("a\nb\nc\n", "a\nb\nc\n"), None);
    assert_eq!(
        first_divergence("a\nb\nc\n", "a\nB\nc\n").as_deref(),
        Some("line 2\n  original: b\n  port:     B")
    );
    assert_eq!(
        first_divergence("a\n", "a\nb\n").as_deref(),
        Some("line 2\n  original: \n  port:     b")
    );
}
