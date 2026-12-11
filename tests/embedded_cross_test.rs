//! The native⇄EMBEDDED-lane cross net (#1710 increment 1). The stock
//! sweeps (`spec/wasm_cross` + the WASI/browser gates) cannot cover a
//! host op the p1 shim does not serve — the build-path op audit refuses
//! those artifacts by design. This net covers the lane those fns DO run
//! on: every `spec/embedded_cross/*.almd` fixture runs `almide run`
//! native and `almide run --target wasm` (the embedded almide.* host)
//! and must be byte-identical — stdout AND exit code. Deterministic by
//! construction: the fixtures probe closed ports and invalid names, no
//! live network.
//!
//! The reference interpreter is the third vote where it can evaluate a
//! fixture (`embedded_lane_fixtures_the_interpreter_evaluates_match_native`):
//! it runs the linked IR before any target lowering, so an answer both
//! targets share through a common pass does not pass it.

// interp_leg.rs also serves the wasm_cross oracle and its ledger; this net
// reads the single-fixture entry only.
#![allow(dead_code)]

use std::path::Path;
use std::process::Command;
use std::time::Duration;

#[path = "support/capped_run.rs"]
mod capped_run;

include!("wasm_runtime_test_parts/interp_leg.rs");

fn almide_bin() -> String {
    if let Ok(bin) = std::env::var("ALMIDE_BIN") {
        return bin;
    }
    let cargo_bin = Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/almide");
    if cargo_bin.exists() {
        return cargo_bin.to_str().expect("utf8 path").to_string();
    }
    "almide".to_string()
}

/// C-462: the corpus runs whose wasm certificate is still INCOMPLETE, as
/// proofs/incomplete-verification.toml lists them for `route` — those carry
/// `--allow-incomplete-verification`, every other run is refused if it is.
fn incomplete_allowed(route: &str) -> Vec<String> {
    let ledger = Path::new(env!("CARGO_MANIFEST_DIR")).join("proofs/incomplete-verification.toml");
    let text = std::fs::read_to_string(&ledger).expect("proofs/incomplete-verification.toml");
    let prefix = format!("entry = \"{route} ");
    text.lines().filter_map(|l| l.strip_prefix(prefix.as_str())?.strip_suffix('"').map(str::to_string)).collect()
}

fn wasmtime_available() -> bool {
    Command::new("wasmtime").arg("--version").output().is_ok_and(|o| o.status.success())
}

#[cfg_attr(debug_assertions, ignore = "embedded-cross sweep is release-only (CI: release-shape job)")]
#[test]
fn embedded_lane_fixtures_match_native_byte_for_byte() {
    if !wasmtime_available() {
        eprintln!("wasmtime not on PATH — the embedded lane cannot run; failing (CI installs it)");
        panic!("wasmtime required");
    }
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/embedded_cross");
    let incomplete = incomplete_allowed("run");
    let mut checked = 0usize;
    let mut diverged: Vec<String> = Vec::new();
    let mut refused: Vec<String> = Vec::new();
    for entry in std::fs::read_dir(&dir).expect("spec/embedded_cross exists") {
        let path = entry.expect("dir entry").path();
        if path.extension().and_then(|e| e.to_str()) != Some("almd") {
            continue;
        }
        let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        // A fixture that never returns fails here by name (120 s per run,
        // build included) instead of holding the job until its timeout. A
        // native program that runs a guest links wasmtime (ADR-0043), whose
        // first build on a fresh runner takes minutes: 600 s for those.
        let cap = if source.contains("import wasmhost") { 600 } else { 120 };
        let run = |extra: &[&str]| {
            let mut c = Command::new(almide_bin());
            c.arg("run").arg(&path).args(extra);
            capped_run::output_capped(c, Duration::from_secs(cap))
                .unwrap_or_else(|e| panic!("{} {:?}: {e}", path.display(), extra))
        };
        // #4350: a fixture that does not check fails the same way on both
        // legs (empty stdout, exit 1), so the comparison below would pass
        // and prove nothing. Check it first: it must check clean unless its
        // own header declares it a compile-error fixture (`// @check-error:`).
        let mut check = Command::new(almide_bin());
        check.arg("check").arg(&path);
        let checked_out = capped_run::output_capped(check, Duration::from_secs(120))
            .unwrap_or_else(|e| panic!("{} check: {e}", path.display()));
        let name = path.file_name().expect("name").to_string_lossy().to_string();
        match (checked_out.status.success(), declares_check_error(&source)) {
            (false, false) => {
                refused.push(format!(
                    "{name}: `almide check` exits {:?} and the file does not declare `// @check-error:`\n  {}",
                    checked_out.status.code(),
                    String::from_utf8_lossy(&checked_out.stderr).lines().chain(String::from_utf8_lossy(&checked_out.stdout).lines()).take(3).collect::<Vec<_>>().join("\n  "),
                ));
                continue;
            }
            (true, true) => {
                refused.push(format!("{name}: declares `// @check-error:` but `almide check` passes"));
                continue;
            }
            _ => {}
        }
        let native = run(&[]);
        let rel = format!("spec/embedded_cross/{}", path.file_name().expect("name").to_string_lossy());
        let wasm = if incomplete.contains(&rel) {
            let out = run(&["--target", "wasm", "--allow-incomplete-verification"]);
            // A listed run that certifies now is a stale row (C-462).
            if !String::from_utf8_lossy(&out.stderr).contains("warning[verification-incomplete]") {
                refused.push(format!("{name}: listed in proofs/incomplete-verification.toml but its run is no longer INCOMPLETE — delete the row and lower the ceiling"));
            }
            out
        } else {
            run(&["--target", "wasm"])
        };
        if native.stdout != wasm.stdout || native.status.code() != wasm.status.code() {
            diverged.push(format!(
                "{}: native exit={:?} vs wasm exit={:?}\n  native: {}\n  wasm:   {}",
                path.file_name().expect("name").to_string_lossy(),
                native.status.code(),
                wasm.status.code(),
                first_difference(&native.stdout, &wasm.stdout).0,
                first_difference(&native.stdout, &wasm.stdout).1,
            ));
        }
        checked += 1;
    }
    assert!(checked > 0, "no fixtures found — the net went blind");
    assert!(
        refused.is_empty(),
        "{} embedded-lane fixture(s) do not check as they declare (#4350):\n{}",
        refused.len(),
        refused.join("\n")
    );
    assert!(
        diverged.is_empty(),
        "{} embedded-lane fixture(s) diverge from native:\n{}",
        diverged.len(),
        diverged.join("\n")
    );
}

/// The interpreter's answer for one fixture, or a skip when it is still
/// running at the cap: an in-process evaluation cannot be killed, so the wait
/// is what ends.
fn interp_capped(source: &str, cap: Duration) -> InterpLeg {
    let (done, answer) = std::sync::mpsc::channel();
    let source = source.to_string();
    std::thread::spawn(move || {
        let _ = done.send(run_interp_capture(&source));
    });
    answer
        .recv_timeout(cap)
        .unwrap_or_else(|_| InterpLeg::Skip(format!("the interpreter was still running after {}s", cap.as_secs())))
}

/// The fixtures on which the interpreter is known to dissent from native,
/// each with the open issue that tracks it. Held both ways: a dissent that is
/// not listed fails, and so does a listed fixture once the interpreter
/// agrees — delete its row then. No fixture is listed today.
const KNOWN_DISSENT: &[(&str, &str)] = &[];

/// The modules a fixture imports, read from its `import` lines.
fn imports(source: &str) -> Vec<&str> {
    source.lines().filter_map(|l| l.trim().strip_prefix("import ")).map(|m| m.split_whitespace().next().unwrap_or("")).collect()
}

/// The third vote on the embedded lane. The test above holds the embedded
/// host to native; here the reference interpreter, which evaluates the linked
/// IR before any target lowering, must print what native prints and exit as
/// it exits wherever it evaluates the fixture at all. Most of this corpus
/// reaches sockets, subprocesses or http, which the interpreter does not
/// serve: it abstains there, by its own report, and each abstain is listed.
///
/// A fixture that imports `kv` may not abstain (C-467, C-468, C-471): the
/// interpreter restates the store (crates/almide-interp/src/kv_bridge.rs)
/// apart from the one native and the embedded host share, and that second
/// implementation is the vote those contracts cite.
#[cfg_attr(debug_assertions, ignore = "embedded-cross sweep is release-only (CI: release-shape job)")]
#[test]
fn embedded_lane_fixtures_the_interpreter_evaluates_match_native() {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/embedded_cross");
    let mut paths: Vec<_> = std::fs::read_dir(&dir)
        .expect("spec/embedded_cross exists")
        .map(|e| e.expect("dir entry").path())
        .filter(|p| p.extension().and_then(|e| e.to_str()) == Some("almd"))
        .collect();
    paths.sort();
    let mut voted: Vec<String> = Vec::new();
    let mut abstained: Vec<String> = Vec::new();
    let mut dissent: Vec<String> = Vec::new();
    let mut healed: Vec<String> = Vec::new();
    let mut vote_owed: Vec<String> = Vec::new();
    for path in &paths {
        let source = std::fs::read_to_string(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        if declares_check_error(&source) {
            continue;
        }
        let name = path.file_name().expect("name").to_string_lossy().to_string();
        let (code, out) = match interp_capped(&source, Duration::from_secs(120)) {
            InterpLeg::Ran(code, out, _) => (code, out),
            InterpLeg::Skip(reason) => {
                if imports(&source).contains(&"kv") {
                    vote_owed.push(format!("{name}: {reason}"));
                }
                abstained.push(format!("{name}: {reason}"));
                continue;
            }
        };
        let mut run = Command::new(almide_bin());
        run.arg("run").arg(path);
        let native = capped_run::output_capped(run, Duration::from_secs(120)).unwrap_or_else(|e| panic!("{name}: {e}"));
        let native_out = String::from_utf8_lossy(&native.stdout).trim().to_string();
        let known = KNOWN_DISSENT.iter().find(|(fixture, _)| *fixture == name).map(|(_, issue)| *issue);
        let agrees = native.status.code() == Some(code) && native_out == out;
        match (agrees, known) {
            (true, None) => {}
            (true, Some(issue)) => healed.push(format!("{name}: listed under {issue}, and the interpreter now agrees with native — delete its KNOWN_DISSENT row")),
            (false, Some(issue)) => eprintln!("  ~ {name}: known dissent, {issue}"),
            (false, None) => {
                let (a, b) = first_difference(out.as_bytes(), native_out.as_bytes());
                dissent.push(format!("{name}: interp exit={code} vs native exit={:?}\n  interp: {a}\n  native: {b}", native.status.code()));
            }
        }
        voted.push(name);
    }
    let unseen: Vec<&str> = KNOWN_DISSENT.iter().map(|(fixture, _)| *fixture).filter(|f| !voted.iter().any(|v| v == f)).collect();
    eprintln!(
        "embedded lane, third vote: {} fixtures | {} the interpreter evaluated ({}) | {} abstained",
        paths.len(),
        voted.len(),
        voted.join(", "),
        abstained.len()
    );
    for a in &abstained {
        eprintln!("  - {a}");
    }
    assert!(!voted.is_empty(), "the interpreter evaluated no embedded-lane fixture — the third vote went blind");
    assert!(
        vote_owed.is_empty(),
        "{} kv fixture(s) the interpreter did not evaluate — the kv contracts cite its vote:\n{}",
        vote_owed.len(),
        vote_owed.join("\n")
    );
    assert!(healed.is_empty(), "{} stale known-dissent row(s):\n{}", healed.len(), healed.join("\n"));
    assert!(
        unseen.is_empty(),
        "known-dissent row(s) for fixture(s) the interpreter did not evaluate (renamed, removed, or abstaining now) — delete them: {unseen:?}"
    );
    assert!(
        dissent.is_empty(),
        "{} embedded-lane fixture(s) where the interpreter dissents from native (the embedded host agrees with native by the test above, so either the interpreter is wrong or both targets are):\n{}",
        dissent.len(),
        dissent.join("\n")
    );
}

/// #4996: the interpreter answers `fs.stat` itself, with the lines native
/// prints. The sweep above passes on a fixture the interpreter abstains on,
/// so this holds the fixture that was its one known dissent to a vote: it
/// must run to the end, and its `fs.stat` lines are read here. In-process,
/// so it runs in a debug build too; the errno text is the unix one.
#[cfg(unix)]
#[test]
fn the_interpreter_votes_on_the_fs_stat_fixture_with_the_lines_native_prints() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("spec/embedded_cross/fs_stat_glob_structural.almd");
    let source = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
    let (code, out) = match interp_capped(&source, Duration::from_secs(120)) {
        InterpLeg::Ran(code, out, _) => (code, out),
        InterpLeg::Skip(reason) => panic!("the interpreter abstained on the fs.stat fixture: {reason}"),
    };
    assert_eq!(code, 0, "the fixture did not run to the end:\n{out}");
    for line in [
        "stat.file ok size=6 dir=false file=true recent=true",
        "stat.dir ok size=-1 dir=true file=false recent=true",
        "stat.missing err fs.stat(\"<tmp>/nope.txt\"): No such file or directory (os error 2)",
        "stat.gone err fs.stat(\"<tmp>\"): No such file or directory (os error 2)",
    ] {
        assert!(out.lines().any(|l| l == line), "the interpreter did not print `{line}`:\n{out}");
    }
}

/// The first line on which two outputs differ (a missing line reads as
/// `<end>`), so a divergence past line 1 names itself.
fn first_difference(a: &[u8], b: &[u8]) -> (String, String) {
    let (a, b) = (String::from_utf8_lossy(a), String::from_utf8_lossy(b));
    let (mut la, mut lb) = (a.lines(), b.lines());
    loop {
        match (la.next(), lb.next()) {
            (Some(x), Some(y)) if x == y => continue,
            (None, None) => return (String::new(), String::new()),
            (x, y) => return (x.unwrap_or("<end>").to_string(), y.unwrap_or("<end>").to_string()),
        }
    }
}

/// A compile-error fixture says so in its own header: a `// @check-error:`
/// line naming the error it expects (#4350). Read from the file, never from a
/// list of names here.
fn declares_check_error(source: &str) -> bool {
    source.lines().any(|l| l.trim_start().starts_with("// @check-error:"))
}
