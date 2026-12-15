use crate::{out, err, err_no_nl};
use super::collect_test_files;
use super::test_scratch::TestScratch;
use super::worker_pool::{bounded_parallel, cpu_slots, guard_worker_panic};
use super::test_native::{compile_native_tests, NativeTestBin};
use super::test_wasm::{
    compile_and_run_wasm_test, note_wasm_leg_unavailable, report_wasm_verdict_without_native, run_native_fallback_phase,
    run_wasm_test_phase, WasmTestOutcome,
};

pub fn cmd_init() {
    if std::path::Path::new("almide.toml").exists() {
        err(&format!("almide.toml already exists"));
        std::process::exit(1);
    }
    let dir_name = std::env::current_dir()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().to_string()))
        .unwrap_or_else(|| "myapp".to_string());

    let toml = format!("[package]\nname = \"{}\"\nversion = \"0.1.0\"\nedition = \"2026\"\n\n[permissions]\nallow = [\"IO.stdout\"]\n", dir_name);

    if let Err(e) = std::fs::write("almide.toml", toml) {
        err(&format!("Failed to write almide.toml: {}", e));
        std::process::exit(1);
    }
    if let Err(e) = std::fs::create_dir_all("src") {
        err(&format!("Failed to create src/: {}", e));
        std::process::exit(1);
    }
    if let Err(e) = std::fs::create_dir_all("tests") {
        err(&format!("Failed to create tests/: {}", e));
        std::process::exit(1);
    }

    if !std::path::Path::new("src/main.almd").exists() {
        if let Err(e) = std::fs::write("src/main.almd", "effect fn main() -> Unit = {\n  println(\"Hello, Almide!\")\n}\n") {
            err(&format!("Failed to write src/main.almd: {}", e));
            std::process::exit(1);
        }
    }

    if !std::path::Path::new("CLAUDE.md").exists() {
        let claude_md = include_str!("../../docs/project/CLAUDE_TEMPLATE.md");
        if let Err(e) = std::fs::write("CLAUDE.md", claude_md) {
            err(&format!("Failed to write CLAUDE.md: {}", e));
            std::process::exit(1);
        }
    }

    err(&format!("Initialized project in ./"));
    err(&format!("  almide.toml"));
    err(&format!("  src/main.almd"));
    err(&format!("  tests/"));
    err(&format!("  CLAUDE.md"));
}

pub(super) fn finish_test_run(counts: TestCounts, files: usize, skipped: usize, allow_no_tests: bool) {
    let mut summary = counts.summary(files);
    if skipped > 0 {
        summary.push_str(&format!(", {} file{} skipped", skipped, if skipped == 1 { "" } else { "s" }));
    }
    err(&summary);
    if counts.ran == 0 && !allow_no_tests {
        if skipped > 0 {
            err(&no_test_ran_all_skipped(skipped));
        } else if counts.found_nothing() {
            err("no tests to run — pass --allow-no-tests if a run with no tests is expected");
        } else {
            err(&no_test_matched(counts));
        }
        std::process::exit(NO_TESTS_EXIT);
    }
}

fn no_test_ran_all_skipped(skipped: usize) -> String {
    format!(
        "no test ran: {} file(s) were skipped and nothing else ran — a skip passes only beside a test that ran; \
         pass --allow-no-tests if a run that executes nothing is expected",
        skipped
    )
}

fn no_test_matched(counts: TestCounts) -> String {
    format!(
        "the --run pattern matched no test ({} filtered out) — it is matched against each test's own name, \
         as written in `test \"…\"`; pass --allow-no-tests if a run that selects nothing is expected",
        counts.filtered_out
    )
}

const NON_PROJECT_TEST_DIRS: [&str; 2] = ["spec", "exercises"];

pub(super) fn discover_test_files(file: &str) -> Vec<String> {
    if !file.is_empty() {
        let path = std::path::Path::new(file);
        if path.is_dir() {
            let mut files = collect_test_files(path);
            files.sort();
            if files.is_empty() {
                err(&format!("No .almd files with test blocks found in {}", file));
            }
            files
        } else {
            vec![file.to_string()]
        }
    } else {
        let mut files = if std::path::Path::new("almide.toml").exists() {
            collect_test_files(std::path::Path::new("."))
        } else {
            let mut files = Vec::new();
            for dir in NON_PROJECT_TEST_DIRS {
                let path = std::path::Path::new(dir);
                if path.exists() {
                    files.extend(collect_test_files(path));
                }
            }
            if files.is_empty() {
                err("No file specified and no almide.toml found.");
                err("Run 'almide init' to create a project, or specify a file or directory.");
                std::process::exit(1);
            }
            files
        };
        files.sort();
        if files.is_empty() {
            err(&format!("No .almd files with test blocks found."));
        }
        files
    }
}

pub(super) fn test_files_of_the_project() -> Vec<String> {
    let mut files = if std::path::Path::new("almide.toml").exists() { collect_test_files(std::path::Path::new(".")) } else { Vec::new() };
    files.sort();
    files
}

use super::test_report::{
    libtest_counts, report_passing_output, report_test_failure, report_test_failure_io, test_harness_args, TestCounts,
    TestRun, NO_TESTS_EXIT,
};

pub(super) fn run_test_binaries_parallel(compiled: Vec<(String, Result<NativeTestBin, String>)>, program_args: &std::sync::Arc<Vec<String>>) -> Vec<TestRun> {
    let args = program_args.clone();
    let mut results: Vec<TestRun> = bounded_parallel(compiled, cpu_slots(), move |(file, compile_result)| {
        let (code, stdout, stderr) = match compile_result {
            Ok(bin) => guard_worker_panic(
                || super::test_report::run_native_test_binary_in(&file, &bin.path, &args, bin.module.as_ref()),
                |msg| (1, msg, String::new()),
            ),
            Err(e) => (1, format!("Compile error for {}:\n{}", file, e), String::new()),
        };
        (file, code, stdout, stderr)
    });
    results.sort_by(|a, b| a.0.cmp(&b.0));
    results
}

pub fn cmd_test(file: &str, no_check: bool, run_filter: Option<&str>, allow_no_tests: bool, show_output: bool) {
    super::mark_test_run();
    crate::resolve::parse_cache::enable();
    let test_files: Vec<String> = discover_test_files(file);

    let program_args = test_harness_args(run_filter);
    let scratch = std::sync::Arc::new(TestScratch::new());

    let compiled = compile_native_tests(&test_files, no_check, &scratch);

    let results = run_test_binaries_parallel(compiled, &program_args);

    let mut failed = 0;
    let mut skipped = 0;
    let mut counts = TestCounts::default();
    for (file, code, stdout, stderr) in &results {
        if *code != 0 && skipped_by_declaration(file, stdout) {
            skipped += 1;
            continue;
        }
        counts.add(libtest_counts(&format!("{stdout}{stderr}")).unwrap_or_default());
        if *code != 0 {
            report_test_failure_io(file, stdout, stderr, show_output);
            failed += 1;
        } else if show_output {
            report_passing_output(file, stdout, stderr);
        }
    }
    err("");
    if failed > 0 {
        err(&counts.summary(test_files.len()));
        err(&format!("{}/{} test file(s) failed", failed, test_files.len()));
        scratch.finish();
        std::process::exit(1);
    }
    err(&format!("All {} test file(s) passed", test_files.len() - skipped));
    scratch.finish();
    finish_test_run(counts, test_files.len(), skipped, allow_no_tests);
}

fn skipped_by_declaration(file: &str, printed: &str) -> bool {
    let off = refused_by_declaration(printed);
    if off {
        err(&format!("SKIP {file} (what it calls is declared off this platform's native build: `@targets`, E081)"));
    }
    off
}

/// Default `almide test`: run each file on the fast rustc-free WASM path; for
/// any file the WASM path can't pass (emitter gap, wasm:skip, or a trap), fall
/// back to the native rustc path, which is authoritative. The common case (most
/// tests pass on WASM) is ~9x faster; the native fallback preserves correctness.
pub fn cmd_test_fast(file: &str, no_check: bool, run_filter: Option<&str>, allow_no_tests: bool, show_output: bool) {
    super::mark_test_run();
    crate::resolve::parse_cache::enable();
    super::verify::set_incomplete_routes_native(true);
    let test_files: Vec<String> = discover_test_files(file);

    let cpus = cpu_slots();
    let scratch = std::sync::Arc::new(TestScratch::new());

    let wasm_outcomes = run_wasm_test_phase(&test_files, &scratch, cpus, run_filter);
    note_wasm_leg_unavailable(&wasm_outcomes);
    super::test_wasm::note_wasm_leg_no_host(&wasm_outcomes);

    let mut wasm_pass = 0usize;
    let mut fallback: Vec<String> = Vec::new();
    let mut declared_native: Vec<String> = Vec::new();
    let mut trapped: Vec<(String, String)> = Vec::new();
    let mut wasm_verdicts: std::collections::HashMap<String, super::test_output::TestOutput> = std::collections::HashMap::new();
    let mut counts = TestCounts::default();
    for o in wasm_outcomes {
        match o {
            WasmTestOutcome::Pass { file, count, filtered_out, printed, .. } => {
                if show_output {
                    err_no_nl(&printed.render_passing(&file));
                }
                counts.add(TestCounts { ran: count, filtered_out });
                wasm_pass += 1
            }
            WasmTestOutcome::Empty { .. } => wasm_pass += 1,
            WasmTestOutcome::Fail { file, detail, printed, .. } => {
                trapped.push((file.clone(), detail));
                wasm_verdicts.insert(file.clone(), printed);
                fallback.push(file);
            }
            WasmTestOutcome::CompileError { file, detail } => {
                if refused_by_declaration(&detail) {
                    declared_native.push(file.clone());
                }
                fallback.push(file)
            }
            WasmTestOutcome::Skip { file, .. } => fallback.push(file),
        }
    }

    let program_args = test_harness_args(run_filter);

    let (native_results, native_unbuilt) = run_native_fallback_phase(&fallback, &program_args, no_check, cpus, &scratch);
    let trap_detail: std::collections::HashMap<&String, &String> = trapped.iter().map(|(f, d)| (f, d)).collect();

    let mut failed = 0;
    let mut skipped = 0;
    for (file, code, stdout, stderr) in &native_results {
        if *code != 0 && !trap_detail.contains_key(file) && skipped_by_declaration(file, stdout) {
            skipped += 1;
            continue;
        }
        counts.add(libtest_counts(&format!("{stdout}{stderr}")).unwrap_or_default());
        if let (true, Some(detail)) = (native_unbuilt.contains(file), trap_detail.get(file)) {
            report_wasm_verdict_without_native(file, detail, wasm_verdicts.get(file), stdout, show_output);
            failed += 1;
            continue;
        }
        if *code != 0 {
            report_test_failure_io(file, stdout, stderr, show_output);
            failed += 1;
        } else if show_output {
            report_passing_output(file, stdout, stderr);
        }
    }
    let native_code: std::collections::HashMap<&String, i32> =
        native_results.iter().map(|(f, c, _, _)| (f, *c)).collect();
    let diverged: Vec<&(String, String)> = trapped
        .iter()
        .filter(|(f, _)| native_code.get(f).copied() == Some(0))
        .collect();
    for (file, detail) in &diverged {
        err(&format!("WASM TRAP {} (compiled for wasm, failed at runtime; native re-run PASSED — a wasm-only miscompile)", file));
        err_no_nl(detail);
    }
    if almide_base::env::flag("ALMIDE_FALLBACK_NAMES") {
        let mut sorted: Vec<String> = fallback.iter().filter(|f| !declared_native.contains(f)).cloned().collect();
        sorted.sort();
        for f in &sorted {
            err(&format!("FALLBACK {}", f));
        }
    }
    let trap_note = if diverged.is_empty() {
        String::new()
    } else {
        format!(" ({} after a wasm TRAP)", diverged.len())
    };
    err(&format!("\n{} via WASM, {} via native fallback{}, {} failed (of {} files)",
        wasm_pass, fallback.len().saturating_sub(failed + skipped), trap_note, failed, test_files.len()));
    scratch.finish();
    if failed > 0 {
        std::process::exit(1);
    }
    if !diverged.is_empty() {
        if almide_base::env::flag("ALMIDE_TEST_LAX_WASM") {
            err(&format!(
                "LAX WASM: {} file(s) trapped on the wasm leg (native re-run passed) — passing only because ALMIDE_TEST_LAX_WASM is set",
                diverged.len()
            ));
        } else {
            err(&format!(
                "{} file(s) trapped on the wasm leg (native re-run passed) — a wasm-only miscompile fails a --target wasm run; ALMIDE_TEST_LAX_WASM=1 to pass over it",
                diverged.len()
            ));
            std::process::exit(1);
        }
    }
    err(&format!("All {} test file(s) passed", test_files.len() - skipped));
    finish_test_run(counts, test_files.len(), skipped, allow_no_tests);
}

/// `almide test --update-snapshots` (#1314): the accept step. Each file runs
/// until it passes or fails for a reason other than snapshot drift; every run
/// that aborts on a `testing.assert_snapshot` mismatch has its expectation
/// literal rewritten in place (src/cli/snapshot.rs) and runs again. One
/// rewrite per run, because the abort is the program's exit — the loop is
/// what makes a file with several drifted snapshots converge. The lanes are
/// the default harness's: wasm first (rustc-free, so a round is cheap),
/// native when the wasm leg walls; `wasm_only` is `--target wasm`.
pub fn cmd_test_update_snapshots(file: &str, no_check: bool, run_filter: Option<&str>, wasm_only: bool) {
    super::mark_test_run();
    super::verify::set_incomplete_routes_native(!wasm_only);
    let test_files: Vec<String> = discover_test_files(file);
    let program_args = test_harness_args(run_filter);
    let tmp_dir = super::private_path("wasm-test");
    std::fs::create_dir_all(&tmp_dir).ok();

    let mut updated = 0usize;
    let mut failed = 0usize;
    for tf in &test_files {
        match accept_snapshots_in_file(tf, &tmp_dir, &program_args, no_check, wasm_only) {
            Ok(n) => updated += n,
            Err(AcceptFailure::Run(output)) => {
                report_test_failure(tf, &output);
                failed += 1;
            }
            Err(AcceptFailure::Reported) => failed += 1,
        }
    }
    err(&format!(
        "\n{} snapshot(s) updated, {} failed (of {} files)",
        updated, failed, test_files.len()
    ));
    if failed > 0 {
        std::process::exit(1);
    }
}

const MAX_SNAPSHOT_ROUNDS: usize = 256;

enum AcceptFailure {
    Run(String),
    Reported,
}

fn accept_snapshots_in_file(
    file: &str,
    tmp_dir: &std::path::Path,
    program_args: &[String],
    no_check: bool,
    wasm_only: bool,
) -> Result<usize, AcceptFailure> {
    let mut n = 0usize;
    for _ in 0..MAX_SNAPSHOT_ROUNDS {
        let (code, output) =
            run_test_file_once(file, tmp_dir, program_args, no_check, wasm_only).map_err(AcceptFailure::Run)?;
        if code == 0 {
            return Ok(n);
        }
        let Some(m) = super::snapshot::parse_snapshot_mismatch(&output) else {
            return Err(AcceptFailure::Run(output));
        };
        match super::snapshot::rewrite_snapshot(file, &m) {
            Ok(rw) => {
                let what = if rw.was_new { "new snapshot written" } else { "snapshot rewritten" };
                err(&format!("{}:{}: {}", file, rw.line, what));
                n += 1;
            }
            Err(e) => {
                report_test_failure(file, &output);
                err(&format!("  update: the snapshot on line {} could not be updated — {e}", m.line));
                return Err(AcceptFailure::Reported);
            }
        }
    }
    Err(AcceptFailure::Run(format!(
        "{file}: snapshots did not converge after {MAX_SNAPSHOT_ROUNDS} rounds — is the value deterministic?\n"
    )))
}

fn run_test_file_once(
    file: &str,
    tmp_dir: &std::path::Path,
    program_args: &[String],
    no_check: bool,
    wasm_only: bool,
) -> Result<(i32, String), String> {
    let wasm_path = tmp_dir.join(file.replace(['/', '.'], "_") + ".wasm");
    match compile_and_run_wasm_test(file, wasm_path, super::test_report::harness_filter(program_args)) {
        WasmTestOutcome::Pass { .. } | WasmTestOutcome::Empty { .. } => return Ok((0, String::new())),
        WasmTestOutcome::Fail { raw, .. } => return Ok((1, raw)),
        WasmTestOutcome::CompileError { detail, .. } => {
            return Err(format!("Compile error for {file}:\n{detail}"));
        }
        WasmTestOutcome::Skip { reason, .. } => {
            if wasm_only {
                return Err(format!("SKIP {file} ({reason}) — no wasm rendering, and --target wasm has no native fallback\n"));
            }
        }
    }
    let worker_dir = super::build_dir::cache_base()
        .join("test")
        .join(file.replace(['/', '.'], "_"));
    match super::run::compile_to_binary(file, no_check, true, false, Some(&worker_dir)) {
        Ok(bin) => {
            let (code, stdout, stderr) = super::test_report::run_native_test_binary(file, &bin, program_args);
            Ok((code, stdout + &stderr))
        }
        Err(e) => Err(format!("Compile error for {file}:\n{e}")),
    }
}

pub fn cmd_test_json(file: &str, run_filter: Option<&str>, allow_no_tests: bool) {
    super::mark_test_run();
    crate::resolve::parse_cache::enable();
    let test_files: Vec<String> = discover_test_files(file);

    let program_args = test_harness_args(run_filter);
    let mut counts = TestCounts::default();
    let mut failed = 0usize;

    let scratch = std::sync::Arc::new(TestScratch::new());
    let compiled = compile_native_tests(&test_files, false, &scratch);
    for (test_file, built) in &compiled {
        let (code, output) = match built {
            Ok(bin) => {
                let (code, stdout, stderr) = super::test_report::run_native_test_binary_in(test_file, &bin.path, &program_args, bin.module.as_ref());
                (code, stdout + &stderr)
            }
            Err(e) => (1, e.clone()),
        };
        let source = almide::source_overlay::read_to_string(test_file).unwrap_or_default();
        let failures = super::test_report::parse(test_file, &source, &output);
        let file_counts = libtest_counts(&output).unwrap_or_default();
        counts.add(file_counts);
        let status = if code == 0 { "pass" } else { "fail" };
        failed += usize::from(code != 0);
        out(&format!(
            r#"{{"file":{},"status":"{}","exit_code":{},"tests":{},"filtered_out":{},"failures":[{}]}}"#,
            serde_json::Value::from(test_file.as_str()),
            status,
            code,
            file_counts.ran,
            file_counts.filtered_out,
            failures.iter().map(|f| f.to_json()).collect::<Vec<_>>().join(","),
        ));
    }
    if failed > 0 {
        std::process::exit(1);
    }
    if counts.ran == 0 && !allow_no_tests {
        if !counts.found_nothing() {
            err(&no_test_matched(counts));
        }
        std::process::exit(NO_TESTS_EXIT);
    }
}

pub(crate) fn refused_by_declaration(detail: &str) -> bool {
    let errors = detail.matches("error[").count();
    errors > 0 && errors == detail.matches("error[E081]").count() && errors == detail.matches("declares it `@targets(").count()
}
