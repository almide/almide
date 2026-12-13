//! The wasm leg of `almide test`: compile one file through the product's
//! wasm leg, run it on the embedded host (or the opt-in wasmtime CLI), and
//! classify what happened — plus the standalone `--target wasm` harness and
//! the two parallel phases `cmd_test_fast` drives.

use crate::{parse_file, project, project_fetch, resolve, canonicalize, check, diagnostic, err, err_no_nl};
use almide_driver::test_progress::{ProgressMark, TestProgress};
use super::commands::{discover_test_files, finish_test_run};
use super::test_report::{TestCounts, TestRun};
use super::test_scratch::TestScratch;
use super::worker_pool::{bounded_parallel, cpu_slots, guard_worker_panic};

pub(super) enum WasmTestOutcome {
    /// `printed` is what the run printed — `--show-output` shows it.
    Pass { file: String, count: usize, filtered_out: usize, bytes: usize, printed: super::test_output::TestOutput },
    /// `raw` is the run's whole stdout+stderr (the same concatenation the
    /// native capture makes) — the accept step reads the snapshot block out
    /// of it (#1314); `detail` is the two-line summary the harness prints;
    /// `printed` is what the program printed, per test where the stream
    /// allows (#2538 — `test_output`).
    Fail { file: String, detail: String, raw: String, printed: super::test_output::TestOutput },
    /// The file does not compile on ANY target: resolve/type errors in the
    /// entry file or an imported module. Distinct from `Skip` — a SKIP means
    /// "correct program outside the verified renderer's subset", and the skip
    /// ledger must never absorb diagnostics (#957). The default harness
    /// routes these to the native fallback (which reports them
    /// authoritatively); the standalone `--target wasm` harness counts them
    /// FAILED, matching the default harness's verdict on the same file.
    CompileError { file: String, detail: String },
    Skip { file: String, reason: String, kind: SkipKind },
    /// No `main` and no `test` block: nothing for ANY leg to run. Not a wall
    /// (no renderer declined it) and not a skip (nothing was declined), so it
    /// contributes zero to the counts and lets `finish_test_run` reach the same
    /// exit-5 verdict native does on the same file (#2204).
    Empty { file: String },
}

/// WHY a file's tests did not run on wasm. The distinction is the whole point
/// of #2121: a skip the author DECLARED and a skip a RENDERER decided are not
/// the same verdict, and reporting both as "skipped" let `almide test --target
/// wasm` exit 0 having run nothing on the target the caller asked for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SkipKind {
    /// `// wasm:skip` in the first three lines — the author said so, with a
    /// reason a reader can audit. Benign.
    Declared,
    /// The host cannot run the lane at all (the opt-in `wasmtime` CLI route
    /// with no `wasmtime` on PATH, an unwritable scratch path). Not a
    /// statement about the program. Benign — but never silent: each cause is
    /// named once per run (`note_wasm_leg_unavailable`, #3046).
    Environment,
    /// A RENDERER declined this program. The caller asked for wasm and this
    /// file's tests did not run there — so the summary says exactly that,
    /// separately from the skips the author declared. `// wasm:skip` is NOT
    /// the place to park one: that marker means "wasm cannot do this", and a
    /// wall means "this leg has not lowered this shape yet"
    /// (tests/wasm_skip_ledger_test.rs, #812). This repository's own walls are
    /// registered in proofs/wasm-test-walls.txt and gated shrink-only by
    /// scripts/check-wasm-test-walls.sh.
    Wall,
    /// The program imports an `@extern(wasm, module, name)` function the
    /// embedded host does not serve (#4324). Not a miscompile and not a wall:
    /// the module is fine, this HOST has no such import — the refusal
    /// `almide run --target wasm` gives the same program. `reason` is that
    /// refusal's text. The default lane runs the file on the native fallback
    /// and says why; `--target wasm` fails it, as `run --target wasm` does —
    /// a file that cannot run on this host says so with `// wasm:skip`.
    NoHost,
}

/// Compile one `.almd` file to WASM and run it under wasmtime. Pure per-file
/// work (no shared mutable state) so it runs in parallel — the WASM path takes
/// no rustc/cargo, so there's no global build lock to serialize on.
/// `compile_and_run_wasm_test`'s independent pre-flight gates: `// wasm:skip`
/// marker, parse errors (a real failure, not a skip — see the comment at the
/// call site), and the main+test co-presence gap in the v1 test-mode runner.
/// Extracted verbatim — each check only reads its parameters; whichever
/// fires first determines the outcome, matching the original code's
/// early-return order exactly.
fn wasm_test_preflight_outcome(
    test_file: &str,
    _program: &almide_lang::ast::Program,
    source_text: &str,
    parse_errors: &[crate::diagnostic::Diagnostic],
) -> Option<WasmTestOutcome> {
    if source_text.lines().take(3).any(|line| line.contains("// wasm:skip")) {
        return Some(WasmTestOutcome::Skip {
            file: test_file.to_string(),
            reason: "wasm:skip".to_string(),
            kind: SkipKind::Declared,
        });
    }
    if parse_errors.iter().any(|d| d.level == crate::diagnostic::Level::Error) {
        let mut detail = String::new();
        for d in parse_errors.iter().filter(|d| d.level == crate::diagnostic::Level::Error).take(3) {
            detail.push_str(&format!("  parse error: {}\n", d.message));
        }
        return Some(WasmTestOutcome::Fail { file: test_file.to_string(), raw: detail.clone(), detail, printed: Default::default() });
    }
    None
}

/// Push an `ALMIDE_PROFILE` timing mark when profiling is enabled — guards
/// `compile_and_run_wasm_test`'s repeated `if prof { marks.push(...) }`
/// call sites behind one named function instead of six inline branches.
fn mark(prof: bool, marks: &mut Vec<(&'static str, std::time::Instant)>, label: &'static str) {
    if prof {
        marks.push((label, std::time::Instant::now()));
    }
}

/// Print the `ALMIDE_PROFILE` per-phase timing breakdown for one test file.
/// Extracted verbatim from `compile_and_run_wasm_test`'s trailing profiling
/// block.
fn print_wasm_test_profile(test_file: &str, marks: &[(&'static str, std::time::Instant)]) {
    let (Some(first), Some(last)) = (marks.first(), marks.last()) else {
        return;
    };
    let total = last.1.duration_since(first.1).as_secs_f64();
    let mut line = format!("[prof] {} total={:.3}s", test_file, total);
    for w in marks.windows(2) {
        line.push_str(&format!(" | {}={:.3}", w[1].0, w[1].1.duration_since(w[0].1).as_secs_f64()));
    }
    err(&format!("{}", line));
}

/// `compile_and_run_wasm_test`'s dependency-fetch + import-resolution
/// phase. Extracted verbatim.
fn resolve_wasm_test_deps(test_file: &str, program: &almide_lang::ast::Program) -> Result<resolve::ResolvedModules, String> {
    resolve::resolve_imports_with_deps(test_file, program, &wasm_test_dep_paths(test_file))
}

/// The dependency table the test runner resolves `test_file` against — its
/// own project's fetched deps (the one lookup, #4830), or nothing outside a
/// package.
fn wasm_test_dep_paths(test_file: &str) -> Vec<(project::PkgId, std::path::PathBuf)> {
    match project::permissions_project_for(test_file) {
        Some(proj) => project_fetch::fetch_all_deps(&proj)
            .unwrap_or_else(|_| vec![])
            .into_iter()
            .map(|fd| (fd.pkg_id, fd.source_dir))
            .collect(),
        None => vec![],
    }
}

/// The test lane's rendering of a test file (#2179): the product's wasm
/// leg, so the lane and `almide build --target wasm` are one compiler. A
/// main-only file runs its `main`; a file that declares tests gets the
/// shared `__test_runner` synthesis. Validated and audited against the p1
/// host surface wasmtime serves; a decline at any stage is a wall, and the
/// file routes to the authoritative native leg (#2752: there is no second
/// wasm renderer to hand it to).
/// The test module, as the embedded host runs it (`almide.*` imports) and as
/// the stock-runtime artifact `almide build --target wasm` ships (`to_wasi`).
/// Both are produced so the wall verdict stays the build's own; which one RUNS
/// is `WasmTestRunner`'s choice.
struct TestModule {
    almide: Vec<u8>,
    /// None when there is no stock artifact to run, and `no_stock` says why:
    /// the module runs `testing.assert_aborts` sites (the abort-site ops,
    /// ADR-0029, start a fresh instance, which only the embedded host can), or
    /// it emits an op the p1 shim does not serve (#4857: the embedded host
    /// serves it, as it does for `almide run --target wasm`).
    wasi: Option<Vec<u8>>,
    no_stock: Option<String>,
}

impl TestModule {
    /// The size the pass line reports: the stock artifact's when there is one.
    fn reported_len(&self) -> usize {
        self.wasi.as_ref().map_or(self.almide.len(), Vec::len)
    }
}

fn structural_test_render(test_file: &str, source_text: &str, run_filter: Option<&str>, mark: &ProgressMark, explain: bool) -> Option<TestModule> {
    let wall = |stage: &str, detail: String| {
        if explain { err(&format!("[wall] {}: structural {}: {}", test_file, stage, detail)); }
    };
    // ALMIDE_WASM_ALLOC_COUNT (#2407): arm the counters as `almide run
    // --target wasm` does; the embedded run below prints the line.
    let _alloc_count = almide_base::env::flag("ALMIDE_WASM_ALLOC_COUNT").then(almide_wasm::alloc_count::CountGuard::set);
    // `[permissions]` bound the wasm test lane as they bound the native one
    // (#4159 audit: this lane ran a test the manifest forbids). A refusal
    // falls to the native fallback, which refuses it with the report.
    let gate = |ir: &almide::ir::IrProgram| {
        if wasm_test_permissions_refuse(test_file, ir) { Err("[permissions] refuse this program".to_string()) } else { Ok(()) }
    };
    // The ONE rendering of a test module — proofs/structural-wall.sh's
    // stdlib-test leg judges exactly these bytes.
    // #4836: judged by the linked verifier like the module `build` writes.
    let mut walled: Option<(&'static str, String)> = None;
    let routed = super::verify::certified_test(test_file, || {
        match almide::wasm_route::route_wasm_tests(test_file, source_text, &wasm_test_dep_paths(test_file), run_filter, Some(mark), &gate) {
            Ok(r) => Ok((r.bytes, r.host_ops)),
            Err(w) => {
                walled = Some(w);
                Err(())
            }
        }
    });
    let (bytes, host_ops) = match routed {
        Ok(r) => r,
        Err(()) => {
            if let Some((stage, detail)) = walled { wall(stage, detail); }
            // #4959: the default lane sends an INCOMPLETE module to native.
            if let Some(verdict) = super::verify::take_routed_incomplete() {
                err(&super::verify::routed_incomplete_note(test_file, &verdict));
            }
            return None;
        }
    };
    // The abort-site ops are test-only and embedded-only (ADR-0029): they are
    // not a wall of the leg, and there is no stock artifact to rewrite.
    let abort_sites = host_ops.iter().any(|op| almide_wasm::ABORT_SITE_OPS.contains(op));
    // #4857: the p1-shim audit decides whether a STOCK artifact exists, not
    // whether the module runs: the embedded host (this lane's default runner,
    // and `almide run --target wasm`'s) serves every op the module emits, so
    // an op the shim lacks leaves the embedded module runnable — the same
    // decision the run route makes — and only the opt-in stock runner refuses.
    if let Some(op) = host_ops
        .iter()
        .find(|op| !almide_wasm_run::wasi::P1_SERVED_OPS.contains(op) && !almide_wasm::ABORT_SITE_OPS.contains(op))
    {
        wall("host audit (stock artifact)", format!("op {op} is not served by the p1 shim"));
        return Some(TestModule { almide: bytes, wasi: None, no_stock: Some(format!("op {op} is not served by the p1 shim, so there is no stock artifact; the embedded host serves it")) });
    }
    if abort_sites {
        return Some(TestModule { almide: bytes, wasi: None, no_stock: Some("testing.assert_aborts needs the embedded host to start a fresh instance (almide:test/abort-site); a stock runtime cannot".to_string()) });
    }
    // The structural module imports `almide.*` (the embedded host's surface,
    // which runs it by default); the same `to_wasi` rewrite the build ships
    // is a wall stage here too, and is what the opt-in stock-runtime route runs.
    let ops: Vec<i32> = host_ops.iter().copied().collect();
    let wasi = match almide_wasm_run::wasi::to_wasi(&bytes, &ops) {
        Ok(w) => w,
        Err(e) => { wall("to_wasi", e.to_string()); return None; }
    };
    if explain {
        err(&format!("[route] {}: structural leg rendered the test module ({} bytes)", test_file, wasi.len()));
    }
    Some(TestModule { almide: bytes, wasi: Some(wasi), no_stock: None })
}

/// ALMIDE_WASM_ALLOC_COUNT (#2407): the armed test module's counters, in
/// `almide run --target wasm`'s `__ALMD_WASM_ALLOC` line form. They count the
/// run's own instance: an `assert_aborts` child is a store of its own.
fn report_alloc_count(r: &almide_wasm_run::RunResult) {
    if !almide_base::env::flag("ALMIDE_WASM_ALLOC_COUNT") {
        return;
    }
    match r.alloc_count {
        Some(c) => crate::err(&format!("__ALMD_WASM_ALLOC {c} heap_end={}", r.heap_end.map_or_else(|| "?".to_string(), |h| h.to_string()))),
        None => crate::err("__ALMD_WASM_ALLOC absent (the module carries no counters)"),
    }
}

/// Which runtime executes the wasm leg of `almide test` (#3046).
///
/// The EMBEDDED host is the default: the same wasmtime `almide run --target
/// wasm` uses, compiled into every `almide` binary, so the lane needs nothing
/// on PATH. It used to spawn the `wasmtime` CLI, and where that binary was
/// missing (a fresh CI runner, a container) every file fell to the native
/// fallback with nothing but the count to say so — for a package with heavy
/// `[native-deps]` that read as a hang.
///
/// `ALMIDE_TEST_WASM_RUNNER=wasmtime` keeps the CLI route: it runs the stock
/// `to_wasi` artifact the build ships under a stock runtime, the comparison
/// the embedded default is measured against.
#[derive(Clone, Copy, PartialEq, Eq)]
enum WasmTestRunner {
    Embedded,
    WasmtimeCli,
}

impl WasmTestRunner {
    fn from_env() -> Self {
        match almide_base::env::var("ALMIDE_TEST_WASM_RUNNER").as_deref() {
            Some("wasmtime") => WasmTestRunner::WasmtimeCli,
            _ => WasmTestRunner::Embedded,
        }
    }
}

/// How a wasm test run ended, as the HARNESS saw it (#4255). The exit status
/// alone is not the verdict: `process.exit(0)` inside a test ends the run with
/// status 0 before the runner `main` reached the remaining tests, and reading
/// that 0 as "every test passed" greened a file whose later tests failed or
/// never ran.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RunEnd {
    /// The runner `main` ran to its end: every selected test reported.
    Completed,
    /// Status 0, but the runner did not reach its end.
    ExitedZeroEarly,
    /// A non-zero status: a failing test, an abort, a trap.
    Failed,
}

impl RunEnd {
    /// The embedded host knows whether `main` returned.
    fn embedded(r: &almide_wasm_run::RunResult) -> RunEnd {
        match (r.exit, r.main_returned) {
            (0, true) => RunEnd::Completed,
            (0, false) => RunEnd::ExitedZeroEarly,
            _ => RunEnd::Failed,
        }
    }

    /// A stock runtime reports only the status, so a status-0 run completed
    /// when the runner's own record of its end is there (#5290: counting the
    /// `test: ` lines of stdout counted the ones a test printed). A runner
    /// over no test has no record to make.
    fn stock(success: bool, progress: &TestProgress, selected: usize) -> RunEnd {
        match (success, progress.ended || selected == 0) {
            (true, true) => RunEnd::Completed,
            (true, false) => RunEnd::ExitedZeroEarly,
            (false, _) => RunEnd::Failed,
        }
    }
}

/// A finished run's verdict from how it ENDED ([`RunEnd`]) — shared by both
/// runners so the classification is one rule. `selected` is how many tests the
/// runner was synthesized over ([`almide_driver::test_runner::runs_test`]): the
/// runner runs them in order and any failure ends the run non-zero, so a run
/// that reached the end of `main` ran all of them (exit status 0 alone does
/// not say that, #4255). Nothing is read off the lines of stdout (#3489,
/// #5290): the tests share it with the runner and print any line the runner
/// prints. Which test the run stopped in and how many finished come from
/// `progress`, the records only the runner can make.
fn wasm_run_outcome(test_file: &str, (declared_tests, selected): (usize, usize), bytes_len: usize, run: RunEnd, progress: &TestProgress, stderr: &str) -> WasmTestOutcome {
    let printed = super::test_output::TestOutput::wasm(progress, stderr);
    if run == RunEnd::Completed {
        let ran = selected;
        return WasmTestOutcome::Pass {
            file: test_file.to_string(),
            count: ran,
            // The runner is synthesized over the SELECTED tests, so
            // what `--run` excluded is only knowable from the source.
            filtered_out: declared_tests.saturating_sub(ran),
            bytes: bytes_len,
            printed,
        };
    }
    let mut detail = String::new();
    if let Some(test) = progress.stopped_in() {
        detail.push_str(&format!("  trapped at: test: {} ... \n", almide_base::err_text::escape_hidden(&test.name)));
    }
    if run == RunEnd::ExitedZeroEarly {
        detail.push_str(&format!(
            "  the test run ended with exit status 0 before every test reported (process.exit inside a test?) — {} of {} selected test(s) never finished\n",
            selected.saturating_sub(progress.finished()),
            selected,
        ));
    }
    // From the failure block when there is one: the first
    // stderr lines may be the program's own (#2538), which
    // `printed` carries under their own label.
    for line in super::test_output::wasm_failure_lines(stderr) {
        detail.push_str(&format!("  {}\n", line));
    }
    WasmTestOutcome::Fail { file: test_file.to_string(), detail, raw: format!("{}{stderr}", progress.stdout), printed }
}

/// The one-line note for every cause that kept the wasm leg from STARTING on
/// some files (`SkipKind::Environment`), once per run and cause (#3046): the
/// files still run on the native fallback, and the summary's count must not
/// be the only trace of why.
pub(super) fn note_wasm_leg_unavailable(outcomes: &[WasmTestOutcome]) {
    let mut causes: Vec<(&str, usize)> = Vec::new();
    for o in outcomes {
        if let WasmTestOutcome::Skip { reason, kind: SkipKind::Environment, .. } = o {
            match causes.iter_mut().find(|(r, _)| *r == reason.as_str()) {
                Some((_, n)) => *n += 1,
                None => causes.push((reason.as_str(), 1)),
            }
        }
    }
    for (reason, n) in causes {
        err(&format!("note: the wasm leg could not start for {n} file(s) ({reason}); they run on the native fallback"));
    }
}

/// The default lane's note for a file whose extern import the embedded host
/// does not serve (#4324): the refusal, and where the file's tests run
/// instead — not the miscompile verdict a failed instantiation used to get.
pub(super) fn note_wasm_leg_no_host(outcomes: &[WasmTestOutcome]) {
    for o in outcomes {
        if let WasmTestOutcome::Skip { file, reason, kind: SkipKind::NoHost } = o {
            err(&format!("note: {file}: the wasm leg cannot run this file; its tests run on the native fallback"));
            for line in reason.lines() {
                err(&format!("  {}", line.trim_start_matches("error: ")));
            }
        }
    }
}

/// `compile_and_run_wasm_test`'s type-check phase. Unlike `almide
/// build`/`run --target wasm` (which print full diagnostics on a type
/// error), test mode returns the errors compactly: the default harness
/// routes the file to the native fallback, which re-runs and reports them
/// authoritatively (printing here would duplicate every diagnostic); the
/// standalone `--target wasm` harness prints this summary itself (#957).
fn typecheck_wasm_test_program(test_file: &str, source_text: &str, program: &mut almide_lang::ast::Program, resolved: &resolve::ResolvedModules) -> Result<check::Checker, String> {
    let canon = canonicalize::canonicalize_program(
        program,
        resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)),
    );
    let mut checker = check::Checker::from_env(canon.env);
    checker.set_source(test_file, source_text);
    checker.diagnostics = canon.diagnostics;
    // #785: module top-let types must be fully inferred before the entry
    // program reads them (drivers infer the entry FIRST; without this the
    // readers see the registration seed — Unknown for non-literal inits).
    almide::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    let diagnostics = checker.infer_program(program);
    if diagnostics.iter().any(|d| d.level == diagnostic::Level::Error) {
        return Err(render_error_summary(diagnostics.iter().filter(|d| d.level == diagnostic::Level::Error)));
    }
    Ok(checker)
}

/// Compact per-file error summary for the standalone wasm harness's FAIL
/// output: the first three error diagnostics, one line each.
fn render_error_summary<'a>(errors: impl Iterator<Item = &'a diagnostic::Diagnostic>) -> String {
    let mut detail = String::new();
    for d in errors.take(3) {
        let loc = match (d.line, d.col) {
            (Some(l), Some(c)) => format!(":{}:{}", l, c),
            _ => String::new(),
        };
        detail.push_str(&format!("  type error{}: {}\n", loc, d.message));
    }
    detail
}

/// `compile_and_run_wasm_test`'s pre-register + lower phase: pre-register
/// versioned module names, lower the entry program, then lower each
/// resolved user module via the shared `wasm_compile::lower_wasm_modules` (the
/// same per-module lowering `compile_to_wasm_bytes` uses — this loop body
/// used to be a byte-for-byte duplicate of it). link/optimize/monomorphize
/// stay in the caller so the ALMIDE_PROFILE "lower_modules" mark lands at
/// the same point as before. Extracted verbatim.
fn lower_wasm_test_modules(program: &almide_lang::ast::Program, checker: &mut check::Checker, resolved: &mut resolve::ResolvedModules) -> Result<almide::ir::IrProgram, String> {
    almide::wasm_leg::register_versioned_module_names(checker, &resolved.modules);
    let mut ir_program = almide::lower::lower_program(program, &checker.env, &checker.type_map);
    let module_diags = super::wasm_compile::lower_wasm_modules(checker, resolved, &mut ir_program);
    // An imported module's own type errors are NOT printed here: like the
    // entry program's, they route the file to the authoritative native
    // fallback, which prints them (#862) — printing twice would duplicate
    // every diagnostic in `almide test`'s output. They ARE returned
    // compactly, so the standalone `--target wasm` harness can report its
    // own FAIL verdict instead of absorbing them as a skip (#957).
    if module_diags.iter().any(|(_, _, ds)| ds.iter().any(|d| d.level == diagnostic::Level::Error)) {
        return Err(render_error_summary(
            module_diags.iter().flat_map(|(_, _, ds)| ds.iter()).filter(|d| d.level == diagnostic::Level::Error),
        ));
    }
    // E109 (#4151): the gate every route runs.
    let refused = almide::effect_value_gate::effect_value_diagnostics(&ir_program, "");
    if !refused.is_empty() {
        return Err(render_error_summary(refused.iter()));
    }
    Ok(ir_program)
}

/// `[permissions]` on a wasm test lane: the entry file's project manifest,
/// judged on the lowered program. The violations are printed by the gate;
/// `true` refuses the file on this lane.
fn wasm_test_permissions_refuse(test_file: &str, ir: &almide::ir::IrProgram) -> bool {
    crate::project::permissions_project_for(test_file)
        .is_some_and(|proj| super::enforce_project_permissions_as(ir, &proj, super::RunKind::Tests).is_err())
}

fn wasm_test_places_unbounded(test_file: &str) -> bool {
    crate::project::permissions_project_for(test_file).is_some_and(|proj| super::places_held(&proj).is_err())
}

pub(super) fn compile_and_run_wasm_test(test_file: &str, wasm_path: std::path::PathBuf, run_filter: Option<&str>) -> WasmTestOutcome {
    let skip = |reason: String| WasmTestOutcome::Skip {
        file: test_file.to_string(),
        reason,
        kind: SkipKind::Wall,
    };
    let skip_env = |reason: String| WasmTestOutcome::Skip {
        file: test_file.to_string(),
        reason,
        kind: SkipKind::Environment,
    };
    let compile_error = |detail: String| WasmTestOutcome::CompileError { file: test_file.to_string(), detail };
    let prof = almide_base::env::flag("ALMIDE_PROFILE");
    let mut marks: Vec<(&'static str, std::time::Instant)> = vec![("start", std::time::Instant::now())];

    // `[permissions] fs` (#4084): the embedded host bounds a test run to the
    // granted directories exactly as it bounds `almide run --target wasm`.
    // The manifest is the test file's own project's (#4816: the working
    // directory's let a run from outside the project read anything);
    // `run_wasm_test_phase` runs files one at a time when their scopes differ.
    almide_wasm_run::set_fs_scope(file_fs_scope(test_file));
    let (mut program, source_text, parse_errors) = parse_file(test_file);
    // Counted before any filtering so the summary can say what `--run` excluded.
    let declared_tests = program
        .decls
        .iter()
        .filter(|d| matches!(d, almide_lang::ast::Decl::Test { .. }))
        .count();
    mark(prof, &mut marks, "parse");
    // `// wasm:skip` marker / parse errors (a real Fail, not a benign skip —
    // see `wasm_test_preflight_outcome`'s doc comment) / the main+test
    // co-presence gap in the v1 test-mode runner.
    if let Some(outcome) = wasm_test_preflight_outcome(test_file, &program, &source_text, &parse_errors) {
        return outcome;
    }

    let mut resolved = match resolve_wasm_test_deps(test_file, &program) {
        Ok(r) => r,
        // An unresolvable import is broken on every target, not a wall.
        Err(e) => return compile_error(format!("  resolve error: {}\n", e)),
    };
    mark(prof, &mut marks, "resolve");

    let mut checker = match typecheck_wasm_test_program(test_file, &source_text, &mut program, &resolved) {
        Ok(c) => c,
        Err(detail) => return compile_error(detail),
    };
    mark(prof, &mut marks, "check_user");

    let mut ir_program = match lower_wasm_test_modules(&program, &mut checker, &mut resolved) {
        Ok(ir) => ir,
        Err(detail) => return compile_error(detail),
    };
    if wasm_test_permissions_refuse(test_file, &ir_program) || wasm_test_places_unbounded(test_file) {
        return compile_error("[permissions] refuse this program".to_string());
    }
    mark(prof, &mut marks, "lower_modules");
    // Nothing to run on any leg — the v1 renderer would refuse this program
    // ("no `main` and no test blocks") and the refusal read as a WALL, i.e. a
    // decline, which the zero-test verdict rightly exempts; so the same file
    // exited 5 on native and 0 here (#2204). Decided after the checks above so
    // a file that does not compile still fails as one on both targets.
    if declared_tests == 0 {
        return WasmTestOutcome::Empty { file: test_file.to_string() };
    }
    // Counted over the lowered test fns (`where` cases expanded), the set the
    // runner is synthesized from (#3489).
    let lowered_tests = ir_program.functions.iter().filter(|f| f.is_test).count();
    let selected = ir_program.functions.iter().filter(|f| almide_driver::test_runner::runs_test(f, run_filter)).count();
    let counts = (lowered_tests, selected);
    // The ONE driver — see the note in src/cli/build.rs. This is the site whose order the
    // migration FLIPPED (ir_link first → last), so its acceptance check is byte-identity of
    // spec/wasm_cross against the pre-migration capture, not merely a green suite.
    almide_driver::link_ir(&mut ir_program);
    // E112 (ADR-0030): linking stopped at the `generic_instances` budget.
    if let Some(d) = almide_driver::budget_refusal() {
        return compile_error(render_error_summary(std::iter::once(&d)));
    }
    mark(prof, &mut marks, "opt_mono");
    // Native-only matrix ops (none today) have no WASM lowering;
    // skip with a clear reason instead of reaching the emitter (whose panic would
    // surface as a generic "WASM codegen panic" skip).
    if let Some(op) = almide::codegen::program_uses_native_only_matrix_on_wasm(&ir_program) {
        return skip(format!("matrix.{op} is native-only — no WASM lowering"));
    }
    // #4857: the availability verdict `almide run --target wasm` gives this
    // program on the same (embedded) host. A refusal is a compile error of
    // this lane: `--target wasm` reports it FAILED, and the default lane
    // routes it to its reported native fallback.
    let package: std::collections::HashSet<String> = resolved
        .modules
        .iter()
        .map(|(name, ..)| name.clone())
        .filter(|name| resolved.sources.contains_key(name))
        .collect();
    if let Err(text) = super::wasm_compile::embedded_leg_availability(&ir_program, &package) {
        return compile_error(format!("{text}\n"));
    }
    // `ALMIDE_WALL_REASON=1` prints WHICH stage declined (lower, emit,
    // validate, host audit, to_wasi).
    let explain = almide_base::env::flag("ALMIDE_WALL_REASON");

    // The SAME leg `almide build --target wasm` uses (#2179): the test lane
    // and the product lane are one compiler.
    let runner_mark = ProgressMark::fresh();
    let module_bytes = structural_test_render(test_file, &source_text, run_filter, &runner_mark, explain);
    let runner = WasmTestRunner::from_env();
    let run_module = |module: &TestModule| -> WasmTestOutcome {
        // #4324: a declared `@extern(wasm, ..)` import no host here serves.
        // Instantiating it fails with wasmtime's "unknown import", which read
        // as a wasm-only miscompile once the native re-run passed. Refuse it
        // up front with `almide run --target wasm`'s own text instead.
        if let Some((module_name, name)) = super::run::foreign_import(&module.almide) {
            return WasmTestOutcome::Skip {
                file: test_file.to_string(),
                reason: super::run::no_host_for_import(test_file, &module_name, &name, "`almide test`'s wasm leg (the embedded host)"),
                kind: SkipKind::NoHost,
            };
        }
        if runner == WasmTestRunner::Embedded {
            // No time limit and no stdin, as the CLI route had: a test runs to
            // completion exactly as its native twin does. The host reads the
            // real environment and cwd, which `-S inherit-env=y` and the
            // ALMIDE_CWD pin gave the CLI route.
            return match almide_wasm_run::run_wasm_unbounded(&module.almide) {
                Ok(r) => {
                    report_alloc_count(&r);
                    wasm_run_outcome(test_file, counts, module.reported_len(), RunEnd::embedded(&r), &runner_mark.read(&r.stdout), &r.stderr)
                }
                // A module the host cannot instantiate FAILS, as the CLI's
                // non-zero exit did — it is not a benign skip.
                Err(e) => wasm_run_outcome(test_file, counts, module.reported_len(), RunEnd::Failed, &runner_mark.read(""), &format!("Error: embedded wasm host: {e:#}\n")),
            };
        }
        // A stock runtime cannot start the fresh instance an abort site runs
        // in (ADR-0029 D3): a declared limit of the host, named, and the file
        // runs on native.
        let Some(wasi) = &module.wasi else {
            return skip_env(format!(
                "ALMIDE_TEST_WASM_RUNNER=wasmtime, and {}",
                module.no_stock.as_deref().unwrap_or("there is no stock artifact")
            ));
        };
        // `ALMIDE_TEST_WASM_RUNNER=wasmtime`: run the stock artifact under the
        // wasmtime CLI. `-S inherit-env=y` mirrors the embedded host:
        // `env.get` in a test observes the same host variables native does
        // (the env cross-target contract).
        if STOCK_MODULE_IN_A_FILE && let Err(e) = std::fs::write(&wasm_path, wasi) {
            return skip_env(format!("write: {}", e));
        }
        let mut cmd = std::process::Command::new("wasmtime");
        let (reads, writes) = file_fs_kinds(test_file);
        if let Err(why) = super::run::wasmtime_fs_args(&mut cmd, file_fs_scope(test_file).as_deref(), reads, writes) {
            return skip_env(format!("ALMIDE_TEST_WASM_RUNNER=wasmtime, and {why}"));
        }
        cmd.arg("-S").arg("inherit-env=y");
        // Same ALMIDE_CWD pin as `cmd_run_wasm` (#874): relative fs paths in a
        // test resolve against the real launcher cwd, not a stale PWD. On
        // Windows the guest spelling (`.`) comes from `wasmtime_fs_args`.
        if !cfg!(windows) {
            if let Some(cwd) = super::run::almide_cwd() {
                cmd.arg(format!("--env=ALMIDE_CWD={}", cwd));
            }
        }
        match output_of_stock_module(cmd, &wasm_path, wasi) {
            Ok(result) => {
                let progress = runner_mark.read(&String::from_utf8_lossy(&result.stdout));
                let end = RunEnd::stock(result.status.success(), &progress, counts.1);
                wasm_run_outcome(test_file, counts, wasi.len(), end, &progress, &String::from_utf8_lossy(&result.stderr))
            }
            Err(e) => skip_env(format!("ALMIDE_TEST_WASM_RUNNER=wasmtime, and the `wasmtime` CLI did not start: {e}")),
        }
    };
    if prof {
        mark(prof, &mut marks, "codegen");
        print_wasm_test_profile(test_file, &marks);
    }
    // v1 is the ONLY wasm path (#782), and where it renders its verdict is FINAL:
    // a v1 run failure routes to the authoritative NATIVE fallback, never to a
    // retry on unverified codegen. The old v0 retry existed for the #790 vein
    // (v1 runtime defects trapping where v0 ran) — that vein is closed, and the
    // retry's real effect had inverted: v0 DCEs whole test bodies (#792 vacuous
    // ok), so a GENUINELY failing test (v1 correctly aborting on `none!`) was
    // overwritten by a hollow v0 "pass". A v1 WALL is an honest skip that routes
    // the file to native — the shrinking #813 remainder.
    match module_bytes {
        Some(m) => run_module(&m),
        // The leg declined — the same verdict `almide build --target wasm`
        // gives this file (E082).
        None => skip(format!(
            "wasm leg walled: the structural leg declined{} — ALMIDE_WALL_REASON=1 names the stage",
            if declared_tests > 0 { format!(" ({declared_tests} test block(s) route to native)") } else { String::new() }
        )),
    }
}

/// Whether the stock lane hands the wasmtime CLI a file. The CLI reads a
/// module from its stdin (`-`) on unix only. Stdin is the better way: the
/// tests may read any file their project's scope grants, and the module's
/// bytes hold the [`ProgressMark`] (#5290). On Windows a test that looks for
/// the scratch file can still find it.
/// [`output_of_stock_module`] turns the CLI's compile cache off for the same
/// reason: it is a copy of the module, in the user's cache directory.
const STOCK_MODULE_IN_A_FILE: bool = cfg!(not(unix));

/// Run the wasmtime CLI `cmd` on the module `wasi` and capture its output. The
/// program's stdin is at its end either way, as it was when the module was a
/// file. `ALMIDE_KEEP_SCRATCH` still leaves the module at `wasm_path`, once
/// the tests are over.
fn output_of_stock_module(mut cmd: std::process::Command, wasm_path: &std::path::Path, wasi: &[u8]) -> std::io::Result<std::process::Output> {
    use std::io::Write;
    use std::process::Stdio;
    cmd.args(["-C", "cache=n"]);
    if STOCK_MODULE_IN_A_FILE {
        return cmd.arg(wasm_path).output();
    }
    let mut child = cmd.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
    // The CLI reads the whole module before it runs any of it. One that gave
    // up earlier closed the pipe, and its status and stderr say why.
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(wasi);
    }
    let out = child.wait_with_output();
    if almide_base::env::flag("ALMIDE_KEEP_SCRATCH") {
        let _ = std::fs::write(wasm_path, wasi);
    }
    out
}

pub fn cmd_test_wasm(file: &str, run_filter: Option<&str>, allow_no_tests: bool, show_output: bool) {
    super::mark_test_run();
    crate::resolve::parse_cache::enable();
    let test_files: Vec<String> = discover_test_files(file);
    let scratch = std::sync::Arc::new(TestScratch::new());

    // Parallel: each file's compile+run is independent and rustc/cargo-free,
    // so there's no global build lock to serialize on (unlike the native path).
    // The phase carries `run_filter` into every worker (#2085 — this leg used to drop it).
    let mut outcomes = run_wasm_test_phase(&test_files, &scratch, cpu_slots(), run_filter);
    let file_of = |o: &WasmTestOutcome| match o {
        WasmTestOutcome::Pass { file, .. }
        | WasmTestOutcome::Fail { file, .. }
        | WasmTestOutcome::CompileError { file, .. }
        | WasmTestOutcome::Skip { file, .. }
        | WasmTestOutcome::Empty { file } => file.clone(),
    };
    outcomes.sort_by(|a, b| file_of(a).cmp(&file_of(b)));
    note_wasm_leg_unavailable(&outcomes);

    let mut failed = 0;
    let mut passed = 0;
    let mut walled: Vec<String> = Vec::new();
    let mut declared = 0usize;
    let mut environment = 0usize;
    let mut counts = TestCounts::default();
    for o in &outcomes {
        match o {
            WasmTestOutcome::Pass { file, count, filtered_out, bytes, printed } => {
                err(&format!("{}: {} tests passed ({} bytes)", file, count, bytes));
                if show_output {
                    err_no_nl(&printed.render_passing(file));
                }
                counts.add(TestCounts { ran: *count, filtered_out: *filtered_out });
                passed += 1;
            }
            WasmTestOutcome::Fail { file, detail, printed, .. } => {
                err(&format!("FAIL {}", file));
                err_no_nl(&format!("{}", detail));
                // The wasm runner stops at the first failure, so the test that
                // never printed its `ok` is the failing one.
                err_no_nl(&printed.failure_stdout(None));
                err_no_nl(&printed.render_rest(&[None], show_output));
                failed += 1;
            }
            // Broken on every target — a FAIL verdict here, matching the
            // default harness; SKIP is reserved for honest walls (#957).
            // A file refused only because what it calls is declared off
            // wasm (`@targets(native)`, E081, #5149) has no wasm leg by
            // declaration: a declared skip, as `almide test` without a
            // target counts it (commands.rs).
            WasmTestOutcome::CompileError { file, detail } if super::commands::refused_by_declaration(detail) => {
                err(&format!("SKIP {} (what it calls is declared off wasm: `@targets`, E081)", file));
                declared += 1;
            }
            WasmTestOutcome::CompileError { file, detail } => {
                err(&format!("FAIL {} (does not compile)", file));
                err_no_nl(&format!("{}", detail));
                failed += 1;
            }
            // A DECLARED or ENVIRONMENT skip is a skip. A WALL is not: the
            // caller asked for wasm, this file's tests did not run there, and
            // nothing in the file says that was expected (#2121).
            WasmTestOutcome::Skip { file, reason, kind: SkipKind::Wall } => {
                // A stable, greppable prefix: the wall register's gate reads
                // these lines, and a wall that looked like every other skip is
                // how five of them went unnoticed (#2121).
                err(&format!("WALL {} (tests did not run on wasm: {})", file, reason));
                walled.push(file.clone());
            }
            // The run asked for wasm and this host cannot run the file — the
            // verdict `almide run --target wasm` gives it (#4324), not a skip.
            WasmTestOutcome::Skip { file, reason, kind: SkipKind::NoHost } => {
                err(&format!("FAIL {} (the embedded wasm host cannot run it)", file));
                err(&format!("  {}", reason.lines().collect::<Vec<_>>().join("\n  ")));
                err("  hint: a file whose tests need that host can say so with `// wasm:skip <reason>` in its first three lines");
                failed += 1;
            }
            WasmTestOutcome::Skip { file, reason, kind } => {
                err(&format!("SKIP {} ({})", file, reason));
                match kind {
                    SkipKind::Declared => declared += 1,
                    _ => environment += 1,
                }
            }
            // Counted with the passes, as native counts a file whose binary
            // ran zero tests; the zero-test verdict below is what fails it.
            WasmTestOutcome::Empty { file } => {
                err(&format!("{}: no test blocks (nothing to run)", file));
                passed += 1;
            }
        }
    }

    err("");
    let skipped = walled.len() + declared + environment;
    if skipped > 0 {
        // Which kind of skip each was (#4325): a declared one is the
        // author's statement, a wall is the leg's, an environment one the
        // host's — and none of them ran a test.
        let kinds: Vec<String> = [(walled.len(), "walled"), (declared, "declared `// wasm:skip`"), (environment, "host unavailable")]
            .iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, k)| format!("{n} {k}"))
            .collect();
        err(&format!("{} passed, {} failed, {} skipped: {} (of {} files)",
            passed, failed, skipped, kinds.join(", "), test_files.len()));
    } else {
        err(&format!("{} passed, {} failed (of {} files)",
            passed, failed, test_files.len()));
    }
    if !walled.is_empty() {
        err("");
        err(&format!(
            "{} file(s) did not run on wasm: a renderer declined them. This is not the same \
             verdict as a declared `// wasm:skip`, which says wasm CANNOT run the file —",
            walled.len()
        ));
        for f in &walled {
            err(&format!("  {}", f));
        }
        err("it says a leg has not lowered the shape yet. Fix the wall rather than marking");
        err("the file: a `// wasm:skip` for subset debt is refused by the skip ledger (#812).");
    }
    scratch.finish();
    if failed > 0 {
        std::process::exit(1);
    }
    // A skip is benign only beside a test that ran (#4325) — see finish_test_run.
    finish_test_run(counts, test_files.len(), skipped, allow_no_tests);
}

/// `cmd_test_fast`'s Phase 1: run every file on the fast rustc-free WASM
/// path, in parallel (bounded by `cpus`). Extracted verbatim.
/// The `[permissions] fs` roots (anchored to the manifest) of `file`'s own
/// project — the nearest almide.toml at or above it, as `check` and `run`
/// read it (#4816) — or `None` without a manifest or without the key.
fn file_fs_scope(file: &str) -> Option<Vec<String>> {
    crate::project::permissions_project_for(file).and_then(|p| p.fs_scope(true))
}

fn file_fs_kinds(file: &str) -> (bool, bool) {
    use almide::ir::effect::Effect;
    let granted = crate::project::permissions_project_for(file)
        .map(|p| p.permissions.iter().chain(p.test_allow.iter().flatten()).cloned().collect::<Vec<String>>())
        .and_then(|allow| crate::project::allowed_effects(&allow).ok())
        .unwrap_or_default();
    (granted.contains(&Effect::FsRead), granted.contains(&Effect::FsWrite))
}

/// The one fs scope every file of `files` runs under, or `Err` when their
/// projects grant different ones (the host's scope is one per process).
fn one_fs_scope(files: &[String]) -> Result<Option<Vec<String>>, String> {
    let mut scopes = files.iter().map(|f| file_fs_scope(f));
    let first = scopes.next().flatten();
    match scopes.all(|s| s == first) {
        true => Ok(first),
        false => Err("the files' projects grant different [permissions] fs scopes".to_string()),
    }
}

pub(super) fn run_wasm_test_phase(test_files: &[String], scratch: &std::sync::Arc<TestScratch>, cpus: usize, run_filter: Option<&str>) -> Vec<WasmTestOutcome> {
    // #4441: the run's files as ONE program first — one emit, one compile,
    // a fresh instance per file; what it does not cover runs file by file.
    let (mut outcomes, rest) = run_one_program_phase(test_files, cpus, run_filter);
    // #4816: each file runs under its own project's fs scope, which the host
    // holds per process — files whose scopes differ run one at a time.
    let cpus = if one_fs_scope(&rest).is_ok() { cpus } else { 1 };
    outcomes.extend(run_wasm_test_files(&rest, scratch, cpus, run_filter));
    outcomes
}

/// The wasm lane's one-program route (#4441): the files that can share a
/// program (`compile_driver::plan_test_run`) are lowered as one
/// (`wasm_leg::lower_test_run_to_ir`), emitted and compiled once, and run on
/// a fresh instance per FILE, exactly as each file's own module ran — the
/// same runner output, the same verdict, the same isolation. A batch that
/// does not lower, emit or pass the host audit splits in two until its files
/// run alone; a file alone takes the per-file route, which gives every
/// verdict it always gave. Returns the outcomes and the files left over.
fn run_one_program_phase(test_files: &[String], cpus: usize, run_filter: Option<&str>) -> (Vec<WasmTestOutcome>, Vec<String>) {
    // The stock-runtime route runs a written artifact per file, and
    // `almide survive`'s overlay must reach each file's own compile.
    if WasmTestRunner::from_env() != WasmTestRunner::Embedded || almide::source_overlay::is_armed() || test_files.len() < 2 {
        return (Vec::new(), test_files.to_vec());
    }
    // One program takes one project (#4830): files governed by different
    // manifests are different programs.
    let groups = crate::project::group_by_manifest(test_files);
    if groups.len() > 1 {
        let mut outcomes = Vec::new();
        let mut rest = Vec::new();
        for (_, files) in groups {
            let (o, r) = run_one_program_phase(&files, cpus, run_filter);
            outcomes.extend(o);
            rest.extend(r);
        }
        return (outcomes, rest);
    }
    let manifest = groups.into_iter().next().and_then(|(m, _)| m);
    let t = super::run::PhaseTimer::start();
    let Ok(ctx) = crate::compile_driver::test_run_context(manifest.as_deref()) else { return (Vec::new(), test_files.to_vec()) };
    // A file the per-file route decides before it lowers anything (a
    // declared skip, nothing to test) stays there.
    let (candidates, mut rest): (Vec<String>, Vec<String>) = test_files.iter().cloned().partition(|f| {
        let Ok(text) = almide::source_overlay::read_to_string(f) else { return false };
        if text.lines().take(3).any(|l| l.contains("// wasm:skip")) {
            return false;
        }
        let mut parser = crate::parser::Parser::new(crate::lexer::Lexer::tokenize(&text)).with_file(f);
        matches!(parser.parse(), Ok(p) if parser.errors.is_empty() && p.decls.iter().any(|d| matches!(d, almide_lang::ast::Decl::Test { .. })))
    });
    let plan = crate::compile_driver::plan_test_run(&ctx, &candidates, true);
    t.lap("wasm plan");
    rest.extend(plan.alone);
    let mut outcomes = Vec::new();
    // A failure splits the batch, twice at most (as on native).
    let mut work: Vec<(Vec<String>, u32)> = plan.batches.into_iter().map(|b| (b.into_iter().map(|p| p.file).collect(), 0)).collect();
    while let Some((batch, depth)) = work.pop() {
        if batch.len() < 2 || depth > 2 {
            rest.extend(batch);
            continue;
        }
        match guard_worker_panic(|| run_one_program(&batch, ctx.dep_paths(), cpus, run_filter, &t), Err) {
            Ok(done) => outcomes.extend(done),
            Err(why) => {
                if almide_base::env::flag("ALMIDE_WALL_REASON") {
                    err(&format!("[route] a wasm test program of {} file(s) did not build; splitting it: {why}", batch.len()));
                }
                let mut first = batch;
                let second = first.split_off(first.len() / 2);
                work.push((first, depth + 1));
                work.push((second, depth + 1));
            }
        }
    }
    (outcomes, rest)
}

/// Lower, emit and compile `batch` as one program, then run each file's
/// tests on a fresh instance of it.
fn run_one_program(batch: &[String], dep_paths: &[(project::PkgId, std::path::PathBuf)], cpus: usize, run_filter: Option<&str>, t: &super::run::PhaseTimer) -> Result<Vec<WasmTestOutcome>, String> {
    almide_wasm_run::set_fs_scope(one_fs_scope(batch)?);
    let sources: Vec<(String, String)> = batch
        .iter()
        .map(|f| almide::source_overlay::read_to_string(f).map(|s| (f.clone(), s)).map_err(|e| e.to_string()))
        .collect::<Result<_, _>>()?;
    super::install_place_guards(&batch[0]);
    let refused = || "[permissions] refuse the program".to_string();
    let judge = |ir: &almide::ir::IrProgram| if wasm_test_permissions_refuse(&batch[0], ir) { Err(refused()) } else { Ok(()) };
    let mark = ProgressMark::fresh();
    let (ir, counts) = almide::wasm_leg::lower_test_run_to_ir(&sources, dep_paths, run_filter, Some(&mark), &judge)?;
    t.lap("wasm lower");
    if wasm_test_places_unbounded(&batch[0]) {
        return Err(refused());
    }
    if let Some(op) = almide::codegen::program_uses_native_only_matrix_on_wasm(&ir) {
        return Err(format!("matrix.{op} is native-only"));
    }
    // #4857: a batch holding a file the embedded leg refuses splits, so that
    // file reaches the per-file route and its E081 (the empty package set is
    // the stricter reading: a false hit only costs the split).
    super::wasm_compile::embedded_leg_availability(&ir, &std::collections::HashSet::new()).map_err(|_| "an embedded-leg availability refusal".to_string())?;
    // #4836: judged by the linked verifier like the module `build` writes.
    let mut emit_err = String::new();
    let (bytes, host_ops) = super::verify::certified_test(&batch[0], || {
        almide_wasm::emit_program_with_ops(&ir).map(|(b, ops)| (b, ops.into_iter().collect())).map_err(|e| emit_err = format!("emit: {e:?}"))
    })
    // An INCOMPLETE batch splits; each file's own route says so (#4959).
    .map_err(|()| super::verify::take_routed_incomplete().map_or_else(|| emit_err.clone(), |_| "an INCOMPLETE certificate".to_string()))?;
    wasmparser::validate(&bytes).map_err(|e| format!("validate: {e}"))?;
    t.lap("wasm emit");
    if let Some(op) = host_ops
        .iter()
        .find(|op| !almide_wasm_run::wasi::P1_SERVED_OPS.contains(op) && !almide_wasm::ABORT_SITE_OPS.contains(op))
    {
        return Err(format!("host audit: op {op} is not served by the p1 shim"));
    }
    // The size a pass line reports, as each file's module reported it: the
    // stock artifact's when there is one.
    let reported_len = if host_ops.iter().any(|op| almide_wasm::ABORT_SITE_OPS.contains(op)) {
        bytes.len()
    } else {
        let ops: Vec<i32> = host_ops.iter().copied().collect();
        almide_wasm_run::wasi::to_wasi(&bytes, &ops).map_err(|e| format!("to_wasi: {e}"))?.len()
    };
    if super::run::foreign_import(&bytes).is_some() {
        return Err("a declared import no host serves".into());
    }
    let compiled = std::sync::Arc::new(almide_wasm_run::CompiledModule::new(&bytes).map_err(|e| format!("compile: {e:#}"))?);
    t.lap("wasm compile");
    if almide_base::env::flag("ALMIDE_WALL_REASON") {
        err(&format!("[route] one wasm test program for {} file(s) ({} bytes)", batch.len(), reported_len));
    }
    let jobs: Vec<(usize, String, (usize, usize))> = batch.iter().cloned().zip(counts).enumerate().map(|(k, (f, c))| (k, f, c)).collect();
    let outcomes = bounded_parallel(jobs, cpus, move |(k, file, counts)| {
        let run = guard_worker_panic(
            || compiled.run_selected(almide_base::names::test_run_selection::file(k)).map_err(|e| format!("{e:#}")),
            Err,
        );
        match run {
            Ok(r) => {
                report_alloc_count(&r);
                wasm_run_outcome(&file, counts, reported_len, RunEnd::embedded(&r), &mark.read(&r.stdout), &r.stderr)
            }
            Err(e) => wasm_run_outcome(&file, counts, reported_len, RunEnd::Failed, &mark.read(""), &format!("Error: embedded wasm host: {e}\n")),
        }
    });
    t.lap("wasm runs");
    Ok(outcomes)
}

fn run_wasm_test_files(test_files: &[String], scratch: &std::sync::Arc<TestScratch>, cpus: usize, run_filter: Option<&str>) -> Vec<WasmTestOutcome> {
    let run_filter: Option<String> = run_filter.map(str::to_string);
    let scratch = scratch.clone();
    bounded_parallel(test_files.to_vec(), cpus, move |tf: String| {
        // A panic routes the file to the native fallback like any other
        // compile error; that leg reports it authoritatively.
        guard_worker_panic(
            || compile_and_run_wasm_test(&tf, scratch.wasm_module_path(&tf), run_filter.as_deref()),
            |detail| WasmTestOutcome::CompileError { file: tf.clone(), detail: format!("{detail}\n") },
        )
    })
}

/// `cmd_test_fast`'s Phase 2: native rustc fallback (authoritative) for
/// everything the WASM path didn't pass, parallel with per-file scratch
/// dirs. Output is captured — see [`run_test_binaries_parallel`].
/// The second element names the files whose native build FAILED — no test
/// ran, so their result is a build error, not a verdict (#3424).
pub(super) fn run_native_fallback_phase(fallback: &[String], program_args: &std::sync::Arc<Vec<String>>, no_check: bool, _cpus: usize, scratch: &std::sync::Arc<TestScratch>) -> (Vec<TestRun>, std::collections::HashSet<String>) {
    // One crate for every fallback file (#4441), then one process per file.
    let compiled = super::test_native::compile_native_tests(fallback, no_check, scratch);
    let unbuilt = compiled.iter().filter(|(_, built)| built.is_err()).map(|(f, _)| f.clone()).collect();
    (super::commands::run_test_binaries_parallel(compiled, program_args), unbuilt)
}

/// A file that FAILED on the wasm leg whose native re-run did not build:
/// the wasm failure is the verdict (`FAILED`, the failing test, what it
/// printed), and the native build error follows as a note (#3424).
pub(super) fn report_wasm_verdict_without_native(file: &str, detail: &str, printed: Option<&super::test_output::TestOutput>, native_error: &str, show_output: bool) {
    err(&format!("FAILED: {}", file));
    err_no_nl(detail);
    if let Some(printed) = printed {
        // The wasm runner stops at the first failure, so the test that never
        // printed its `ok` is the failing one.
        err_no_nl(&printed.failure_stdout(None));
        err_no_nl(&printed.render_rest(&[None], show_output));
    }
    err("note: this failure is the wasm leg's verdict; the native re-run that checks it could not build:");
    for line in native_error.lines() {
        err(&format!("  {}", line));
    }
}
