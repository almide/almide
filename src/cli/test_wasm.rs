use crate::{parse_file, project, project_fetch, resolve, canonicalize, check, diagnostic, err, err_no_nl};
use almide_driver::test_progress::{ProgressMark, TestProgress};
use super::commands::{discover_test_files, finish_test_run};
use super::test_report::{TestCounts, TestRun};
use super::test_scratch::TestScratch;
use super::worker_pool::{bounded_parallel, cpu_slots, guard_worker_panic};

pub(super) enum WasmTestOutcome {
    Pass { file: String, count: usize, filtered_out: usize, bytes: usize, printed: super::test_output::TestOutput },
    Fail { file: String, detail: String, raw: String, printed: super::test_output::TestOutput },
    CompileError { file: String, detail: String },
    Skip { file: String, reason: String, kind: SkipKind },
    Empty { file: String },
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum SkipKind {
    Declared,
    Environment,
    Wall,
    NoHost,
}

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

fn mark(prof: bool, marks: &mut Vec<(&'static str, std::time::Instant)>, label: &'static str) {
    if prof {
        marks.push((label, std::time::Instant::now()));
    }
}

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

fn resolve_wasm_test_deps(test_file: &str, program: &almide_lang::ast::Program) -> Result<resolve::ResolvedModules, String> {
    resolve::resolve_imports_with_deps(test_file, program, &wasm_test_dep_paths(test_file))
}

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

struct TestModule {
    almide: Vec<u8>,
    wasi: Option<Vec<u8>>,
    no_stock: Option<String>,
}

impl TestModule {
    fn reported_len(&self) -> usize {
        self.wasi.as_ref().map_or(self.almide.len(), Vec::len)
    }
}

fn structural_test_render(test_file: &str, source_text: &str, run_filter: Option<&str>, mark: &ProgressMark, explain: bool) -> Option<TestModule> {
    let wall = |stage: &str, detail: String| {
        if explain { err(&format!("[wall] {}: structural {}: {}", test_file, stage, detail)); }
    };
    let _alloc_count = almide_base::env::flag("ALMIDE_WASM_ALLOC_COUNT").then(almide_wasm::alloc_count::CountGuard::set);
    let gate = |ir: &almide::ir::IrProgram| {
        if wasm_test_permissions_refuse(test_file, ir) { Err("[permissions] refuse this program".to_string()) } else { Ok(()) }
    };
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
            if let Some(verdict) = super::verify::take_routed_incomplete() {
                err(&super::verify::routed_incomplete_note(test_file, &verdict));
            }
            return None;
        }
    };
    let abort_sites = host_ops.iter().any(|op| almide_wasm::ABORT_SITE_OPS.contains(op));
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

fn report_alloc_count(r: &almide_wasm_run::RunResult) {
    if !almide_base::env::flag("ALMIDE_WASM_ALLOC_COUNT") {
        return;
    }
    match r.alloc_count {
        Some(c) => crate::err(&format!("__ALMD_WASM_ALLOC {c} heap_end={}", r.heap_end.map_or_else(|| "?".to_string(), |h| h.to_string()))),
        None => crate::err("__ALMD_WASM_ALLOC absent (the module carries no counters)"),
    }
}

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

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum RunEnd {
    Completed,
    ExitedZeroEarly,
    Failed,
}

impl RunEnd {
    fn embedded(r: &almide_wasm_run::RunResult) -> RunEnd {
        match (r.exit, r.main_returned) {
            (0, true) => RunEnd::Completed,
            (0, false) => RunEnd::ExitedZeroEarly,
            _ => RunEnd::Failed,
        }
    }

    fn stock(success: bool, progress: &TestProgress, selected: usize) -> RunEnd {
        match (success, progress.ended || selected == 0) {
            (true, true) => RunEnd::Completed,
            (true, false) => RunEnd::ExitedZeroEarly,
            (false, _) => RunEnd::Failed,
        }
    }
}

fn wasm_run_outcome(test_file: &str, (declared_tests, selected): (usize, usize), bytes_len: usize, run: RunEnd, progress: &TestProgress, stderr: &str) -> WasmTestOutcome {
    let printed = super::test_output::TestOutput::wasm(progress, stderr);
    if run == RunEnd::Completed {
        let ran = selected;
        return WasmTestOutcome::Pass {
            file: test_file.to_string(),
            count: ran,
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
    for line in super::test_output::wasm_failure_lines(stderr) {
        detail.push_str(&format!("  {}\n", line));
    }
    WasmTestOutcome::Fail { file: test_file.to_string(), detail, raw: format!("{}{stderr}", progress.stdout), printed }
}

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

fn typecheck_wasm_test_program(test_file: &str, source_text: &str, program: &mut almide_lang::ast::Program, resolved: &resolve::ResolvedModules) -> Result<check::Checker, String> {
    let canon = canonicalize::canonicalize_program(
        program,
        resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)),
    );
    let mut checker = check::Checker::from_env(canon.env);
    checker.set_source(test_file, source_text);
    checker.diagnostics = canon.diagnostics;
    almide::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    let diagnostics = checker.infer_program(program);
    if diagnostics.iter().any(|d| d.level == diagnostic::Level::Error) {
        return Err(render_error_summary(diagnostics.iter().filter(|d| d.level == diagnostic::Level::Error)));
    }
    Ok(checker)
}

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

fn lower_wasm_test_modules(program: &almide_lang::ast::Program, checker: &mut check::Checker, resolved: &mut resolve::ResolvedModules) -> Result<almide::ir::IrProgram, String> {
    almide::wasm_leg::register_versioned_module_names(checker, &resolved.modules);
    let mut ir_program = almide::lower::lower_program(program, &checker.env, &checker.type_map);
    let module_diags = super::wasm_compile::lower_wasm_modules(checker, resolved, &mut ir_program);
    if module_diags.iter().any(|(_, _, ds)| ds.iter().any(|d| d.level == diagnostic::Level::Error)) {
        return Err(render_error_summary(
            module_diags.iter().flat_map(|(_, _, ds)| ds.iter()).filter(|d| d.level == diagnostic::Level::Error),
        ));
    }
    let refused = almide::effect_value_gate::effect_value_diagnostics(&ir_program, "");
    if !refused.is_empty() {
        return Err(render_error_summary(refused.iter()));
    }
    Ok(ir_program)
}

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

    almide_wasm_run::set_fs_scope(file_fs_scope(test_file));
    let (mut program, source_text, parse_errors) = parse_file(test_file);
    let declared_tests = program
        .decls
        .iter()
        .filter(|d| matches!(d, almide_lang::ast::Decl::Test { .. }))
        .count();
    mark(prof, &mut marks, "parse");
    if let Some(outcome) = wasm_test_preflight_outcome(test_file, &program, &source_text, &parse_errors) {
        return outcome;
    }

    let mut resolved = match resolve_wasm_test_deps(test_file, &program) {
        Ok(r) => r,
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
    if declared_tests == 0 {
        return WasmTestOutcome::Empty { file: test_file.to_string() };
    }
    let lowered_tests = ir_program.functions.iter().filter(|f| f.is_test).count();
    let selected = ir_program.functions.iter().filter(|f| almide_driver::test_runner::runs_test(f, run_filter)).count();
    let counts = (lowered_tests, selected);
    almide_driver::link_ir(&mut ir_program);
    if let Some(d) = almide_driver::budget_refusal() {
        return compile_error(render_error_summary(std::iter::once(&d)));
    }
    mark(prof, &mut marks, "opt_mono");
    if let Some(op) = almide::codegen::program_uses_native_only_matrix_on_wasm(&ir_program) {
        return skip(format!("matrix.{op} is native-only — no WASM lowering"));
    }
    let package: std::collections::HashSet<String> = resolved
        .modules
        .iter()
        .map(|(name, ..)| name.clone())
        .filter(|name| resolved.sources.contains_key(name))
        .collect();
    if let Err(text) = super::wasm_compile::embedded_leg_availability(&ir_program, &package) {
        return compile_error(format!("{text}\n"));
    }
    let explain = almide_base::env::flag("ALMIDE_WALL_REASON");

    let runner_mark = ProgressMark::fresh();
    let module_bytes = structural_test_render(test_file, &source_text, run_filter, &runner_mark, explain);
    let runner = WasmTestRunner::from_env();
    let run_module = |module: &TestModule| -> WasmTestOutcome {
        if let Some((module_name, name)) = super::run::foreign_import(&module.almide) {
            return WasmTestOutcome::Skip {
                file: test_file.to_string(),
                reason: super::run::no_host_for_import(test_file, &module_name, &name, "`almide test`'s wasm leg (the embedded host)"),
                kind: SkipKind::NoHost,
            };
        }
        if runner == WasmTestRunner::Embedded {
            return match almide_wasm_run::run_wasm_unbounded(&module.almide) {
                Ok(r) => {
                    report_alloc_count(&r);
                    wasm_run_outcome(test_file, counts, module.reported_len(), RunEnd::embedded(&r), &runner_mark.read(&r.stdout), &r.stderr)
                }
                Err(e) => wasm_run_outcome(test_file, counts, module.reported_len(), RunEnd::Failed, &runner_mark.read(""), &format!("Error: embedded wasm host: {e:#}\n")),
            };
        }
        let Some(wasi) = &module.wasi else {
            return skip_env(format!(
                "ALMIDE_TEST_WASM_RUNNER=wasmtime, and {}",
                module.no_stock.as_deref().unwrap_or("there is no stock artifact")
            ));
        };
        if STOCK_MODULE_IN_A_FILE && let Err(e) = std::fs::write(&wasm_path, wasi) {
            return skip_env(format!("write: {}", e));
        }
        let mut cmd = std::process::Command::new("wasmtime");
        let (reads, writes) = file_fs_kinds(test_file);
        if let Err(why) = super::run::wasmtime_fs_args(&mut cmd, file_fs_scope(test_file).as_deref(), reads, writes) {
            return skip_env(format!("ALMIDE_TEST_WASM_RUNNER=wasmtime, and {why}"));
        }
        cmd.arg("-S").arg("inherit-env=y");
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
    match module_bytes {
        Some(m) => run_module(&m),
        None => skip(format!(
            "wasm leg walled: the structural leg declined{} — ALMIDE_WALL_REASON=1 names the stage",
            if declared_tests > 0 { format!(" ({declared_tests} test block(s) route to native)") } else { String::new() }
        )),
    }
}

const STOCK_MODULE_IN_A_FILE: bool = cfg!(not(unix));

fn output_of_stock_module(mut cmd: std::process::Command, wasm_path: &std::path::Path, wasi: &[u8]) -> std::io::Result<std::process::Output> {
    use std::io::Write;
    use std::process::Stdio;
    cmd.args(["-C", "cache=n"]);
    if STOCK_MODULE_IN_A_FILE {
        return cmd.arg(wasm_path).output();
    }
    let mut child = cmd.arg("-").stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped()).spawn()?;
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
                err_no_nl(&printed.failure_stdout(None));
                err_no_nl(&printed.render_rest(&[None], show_output));
                failed += 1;
            }
            WasmTestOutcome::CompileError { file, detail } if super::commands::refused_by_declaration(detail) => {
                err(&format!("SKIP {} (what it calls is declared off wasm: `@targets`, E081)", file));
                declared += 1;
            }
            WasmTestOutcome::CompileError { file, detail } => {
                err(&format!("FAIL {} (does not compile)", file));
                err_no_nl(&format!("{}", detail));
                failed += 1;
            }
            WasmTestOutcome::Skip { file, reason, kind: SkipKind::Wall } => {
                err(&format!("WALL {} (tests did not run on wasm: {})", file, reason));
                walled.push(file.clone());
            }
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
            WasmTestOutcome::Empty { file } => {
                err(&format!("{}: no test blocks (nothing to run)", file));
                passed += 1;
            }
        }
    }

    err("");
    let skipped = walled.len() + declared + environment;
    if skipped > 0 {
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
    finish_test_run(counts, test_files.len(), skipped, allow_no_tests);
}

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

fn one_fs_scope(files: &[String]) -> Result<Option<Vec<String>>, String> {
    let mut scopes = files.iter().map(|f| file_fs_scope(f));
    let first = scopes.next().flatten();
    match scopes.all(|s| s == first) {
        true => Ok(first),
        false => Err("the files' projects grant different [permissions] fs scopes".to_string()),
    }
}

pub(super) fn run_wasm_test_phase(test_files: &[String], scratch: &std::sync::Arc<TestScratch>, cpus: usize, run_filter: Option<&str>) -> Vec<WasmTestOutcome> {
    let (mut outcomes, rest) = run_one_program_phase(test_files, cpus, run_filter);
    let cpus = if one_fs_scope(&rest).is_ok() { cpus } else { 1 };
    outcomes.extend(run_wasm_test_files(&rest, scratch, cpus, run_filter));
    outcomes
}

fn run_one_program_phase(test_files: &[String], cpus: usize, run_filter: Option<&str>) -> (Vec<WasmTestOutcome>, Vec<String>) {
    if WasmTestRunner::from_env() != WasmTestRunner::Embedded || almide::source_overlay::is_armed() || test_files.len() < 2 {
        return (Vec::new(), test_files.to_vec());
    }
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
    super::wasm_compile::embedded_leg_availability(&ir, &std::collections::HashSet::new()).map_err(|_| "an embedded-leg availability refusal".to_string())?;
    let mut emit_err = String::new();
    let (bytes, host_ops) = super::verify::certified_test(&batch[0], || {
        almide_wasm::emit_program_with_ops(&ir).map(|(b, ops)| (b, ops.into_iter().collect())).map_err(|e| emit_err = format!("emit: {e:?}"))
    })
    .map_err(|()| super::verify::take_routed_incomplete().map_or_else(|| emit_err.clone(), |_| "an INCOMPLETE certificate".to_string()))?;
    wasmparser::validate(&bytes).map_err(|e| format!("validate: {e}"))?;
    t.lap("wasm emit");
    if let Some(op) = host_ops
        .iter()
        .find(|op| !almide_wasm_run::wasi::P1_SERVED_OPS.contains(op) && !almide_wasm::ABORT_SITE_OPS.contains(op))
    {
        return Err(format!("host audit: op {op} is not served by the p1 shim"));
    }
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
        guard_worker_panic(
            || compile_and_run_wasm_test(&tf, scratch.wasm_module_path(&tf), run_filter.as_deref()),
            |detail| WasmTestOutcome::CompileError { file: tf.clone(), detail: format!("{detail}\n") },
        )
    })
}

pub(super) fn run_native_fallback_phase(fallback: &[String], program_args: &std::sync::Arc<Vec<String>>, no_check: bool, _cpus: usize, scratch: &std::sync::Arc<TestScratch>) -> (Vec<TestRun>, std::collections::HashSet<String>) {
    let compiled = super::test_native::compile_native_tests(fallback, no_check, scratch);
    let unbuilt = compiled.iter().filter(|(_, built)| built.is_err()).map(|(f, _)| f.clone()).collect();
    (super::commands::run_test_binaries_parallel(compiled, program_args), unbuilt)
}

pub(super) fn report_wasm_verdict_without_native(file: &str, detail: &str, printed: Option<&super::test_output::TestOutput>, native_error: &str, show_output: bool) {
    err(&format!("FAILED: {}", file));
    err_no_nl(detail);
    if let Some(printed) = printed {
        err_no_nl(&printed.failure_stdout(None));
        err_no_nl(&printed.render_rest(&[None], show_output));
    }
    err("note: this failure is the wasm leg's verdict; the native re-run that checks it could not build:");
    for line in native_error.lines() {
        err(&format!("  {}", line));
    }
}
