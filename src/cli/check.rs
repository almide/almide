use crate::{parse_file, canonicalize, check as check_mod, diagnostic, lexer, parser, resolve, project, out, err};

/// `cmd_check`'s combined parse+checker error reporting and
/// `--deny-warnings` gate. Extracted verbatim — exits the process exactly
/// where the original code did.
fn report_check_errors_or_exit(
    parse_errors: &[diagnostic::Diagnostic],
    diagnostics: &[diagnostic::Diagnostic],
    warnings: &[&diagnostic::Diagnostic],
    source_text: &str,
    deny_warnings: bool,
) {
    let mut all_errors: Vec<&diagnostic::Diagnostic> = parse_errors.iter().collect();
    let checker_errors: Vec<_> = diagnostics.iter()
        .filter(|d| d.level == diagnostic::Level::Error)
        .collect();
    all_errors.extend(checker_errors);
    if deny_warnings && !warnings.is_empty() {
        // Treat warnings as errors
        for d in &all_errors {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, source_text)));
        }
        let total = all_errors.len() + warnings.len();
        err(&format!("\n{} error(s) found (--deny-warnings: {} warning(s) treated as errors)", total, warnings.len()));
        std::process::exit(1);
    }
    if !all_errors.is_empty() {
        for d in &all_errors {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, source_text)));
        }
        err(&format!("\n{} error(s) found", all_errors.len()));
        std::process::exit(1);
    }
}

/// Resolve dependencies, resolve imports, canonicalize, and type-check an
/// already-parsed program — the common middle section shared by
/// `cmd_check`/`cmd_check_json`/`cmd_check_effects`, which had near-
/// identical copies of this pipeline. Exits the process on a dependency-
/// fetch or import-resolution failure (matching the original
/// `.unwrap_or_else(|e| {err;exit;})` chain at each call site). Doesn't
/// call `parse_file` itself so each caller keeps its own parse + any
/// pre-resolve early-exit check (`cmd_check_effects`'s parse-error gate)
/// at exactly its original point in the control flow.
/// When [`resolve_and_typecheck_for_check`] also lowers the whole program.
#[derive(Clone, Copy)]
enum WholeIr {
    /// Never (the entry did not parse).
    No,
    /// When the program has user modules: the gates then judge them too.
    WithModules,
    /// Always (the project-permissions gate of `check --effects`).
    Always,
}

fn resolve_and_typecheck_for_check(file: &str, program: &mut almide::ast::Program, source_text: &str, critical: Option<&[String]>, whole_ir: WholeIr) -> (Vec<diagnostic::Diagnostic>, check_mod::Checker, Option<almide::ir::IrProgram>) {
    let dep_paths = super::dep_paths_for(file);

    let mut resolved = resolve::resolve_imports_with_deps(file, program, &dep_paths)
        .unwrap_or_else(|e| { err(&e); std::process::exit(1); });
    // #4187: the modules a package's native code calls back into, as the
    // build loads them, so the whole program judged here is the one it builds.
    let self_versioned = resolve::include_native_callback_modules(file, &dep_paths, &mut resolved)
        .unwrap_or_else(|e| { err(&e); std::process::exit(1); });

    let canon = canonicalize::canonicalize_program(
        program,
        resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)),
    );
    let mut checker = check_mod::Checker::from_env(canon.env);
    checker.set_source(file, source_text);
    checker.diagnostics = canon.diagnostics;
    // #785: module top-let types must be fully inferred before the entry
    // program reads them (drivers infer the entry FIRST; without this the
    // readers see the registration seed — Unknown for non-literal inits).
    almide::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    // #567: the critical profile scopes to the ENTRY program only — armed for
    // exactly this inference call and cleared before the module loop below,
    // so imported modules (stdlib above all — the trusted runtime BELOW the
    // profile, full of while loops by design) are never profiled.
    if let Some(grants) = critical {
        checker.profile_critical = true;
        checker.critical_allow = grants.to_vec();
    }
    let diagnostics = checker.infer_program(program);
    checker.profile_critical = false;
    // The entry's expression types, as the build path lowers them: it lowers
    // the entry before any module is inferred. Module inference below writes
    // its own expressions into the same map and overwrites entries of the
    // entry program, so a later `lower_program(program, ..)` read the wrong
    // types (`let f = make()!` lowered as a Float64 call with no unwrap) —
    // invisible to a type-blind analysis, wrong for the category-set flow of
    // ADR-0026 D1, which follows fn-typed values.
    let entry_types = checker.type_map.clone();

    // The whole program's IR, for the gates that judge every module (E109,
    // the project permissions): lowered here, in the build's order — the
    // entry once its own inference is done, each user module right after
    // its inference — so `check` runs the front end once (#4187; it used to
    // parse, resolve and check every source a second time from disk).
    let has_errors = diagnostics.iter().any(|d| d.level == diagnostic::Level::Error);
    let build_whole = !has_errors && match whole_ir {
        WholeIr::No => false,
        WholeIr::WithModules => !checker.env.user_modules.is_empty(),
        WholeIr::Always => true,
    };
    let saved_versioned = checker.env.module_versioned_names.clone();
    let mut whole: Option<almide::ir::IrProgram> = None;
    if build_whole {
        crate::compile_driver::register_versioned_module_names(&mut checker, &resolved.modules);
        for (name, versioned) in &self_versioned {
            checker.env.module_versioned_names.insert(almide::intern::sym(name), almide::intern::sym(versioned));
        }
        whole = Some(almide::lower::lower_program(program, &checker.env, &checker.type_map));
    }

    // #862: an imported module's OWN body was never inferred on the check
    // path, so an E006 (or any other body-level error) inside it stayed
    // invisible to every importer while `almide check` reported "No errors
    // found". Infer each user module here — the same step the build drivers
    // run — and report its errors against its own file before the entry's.
    let sources = std::mem::take(&mut resolved.sources);
    let mut module_diags = Vec::new();
    for (name, mod_prog, pkg_id, _) in &mut resolved.modules {
        if almide::stdlib::is_stdlib_module(name) && !almide::stdlib::is_bundled_module(name) { continue; }
        let saved_self = checker.env.self_module_name;
        if let Some(pid) = pkg_id.as_ref() {
            checker.env.self_module_name = Some(almide::intern::sym(&pid.name));
        }
        crate::compile_driver::infer_module_capturing(
            &mut checker, name, mod_prog, &sources, &mut module_diags,
        );
        if whole.is_some() {
            let is_test = resolved.test_modules.contains(name);
            whole = lower_module_quietly(&mut checker, name, mod_prog, pkg_id.as_ref(), whole.take(), is_test);
        }
        checker.env.self_module_name = saved_self;
    }
    if crate::compile_driver::report_module_diagnostics(&module_diags).is_err() {
        std::process::exit(1);
    }
    checker.type_map = entry_types;
    checker.env.module_versioned_names = saved_versioned;

    (diagnostics, checker, whole)
}

/// One user module lowered onto the whole-program IR, or `None` when its
/// lowering panics: a debug-build assertion in module lowering (`increment_use`
/// on a `self.` module lowered from outside its package directory) must not
/// turn a clean `check` into a crash — the gates then judge the entry's own
/// IR, and the build route reports the defect.
fn lower_module_quietly(
    checker: &mut check_mod::Checker,
    name: &str,
    mod_prog: &almide::ast::Program,
    pkg_id: Option<&crate::project::PkgId>,
    whole: Option<almide::ir::IrProgram>,
    is_test: bool,
) -> Option<almide::ir::IrProgram> {
    let hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    let lowered = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        let mut whole = whole;
        crate::compile_driver::lower_user_module_ir(checker, name, mod_prog, pkg_id, &mut whole, is_test, false);
        whole
    }));
    std::panic::set_hook(hook);
    lowered.ok().flatten()
}

/// Render the `--timings` per-phase breakdown (#1311).
///
/// TWO LINES, on stderr next to the rest of `check`'s output: a human summary,
/// and one `almide-timings ` + JSON line for harnesses. The JSON keys are API —
/// `scripts/check-frontend-phases.sh` ratchets phase SHARES computed from them,
/// so renaming one silently blinds that gate.
///
/// `other` is the front-end work that is none of the three: reading files off
/// disk, import resolution, canonicalization, and the IR lowering that feeds the
/// unused-variable warnings. It is reported rather than hidden — a phase
/// accounting whose residual is unnamed can absorb an arbitrary regression.
fn report_timings(r: &almide_base::profile::PhaseReport, total_secs: f64) {
    use almide_base::profile::PHASE_NAMES;
    let ms = |ns: u64| ns as f64 / 1e6;
    let total_ms = total_secs * 1000.0;
    let accounted: u64 = r.nanos.iter().sum();
    let other_ms = (total_ms - ms(accounted)).max(0.0);
    let kls = |ns: u64| if ns == 0 { 0.0 } else { r.lines as f64 / (ns as f64 / 1e9) / 1000.0 };

    let mut human = String::from("timings:");
    for (i, name) in PHASE_NAMES.iter().enumerate() {
        human.push_str(&format!(
            " {} {:.1}ms ({:.1}%, {:.0}k lines/s)",
            name,
            ms(r.nanos[i]),
            if total_ms > 0.0 { ms(r.nanos[i]) / total_ms * 100.0 } else { 0.0 },
            kls(r.nanos[i]),
        ));
    }
    human.push_str(&format!(
        " | other {:.1}ms | total {:.1}ms over {} lines in {} sources",
        other_ms, total_ms, r.lines, r.sources
    ));
    err(&human);

    err(&format!(
        "almide-timings {{\"lex_ns\":{},\"parse_ns\":{},\"check_ns\":{},\"total_ns\":{},\
         \"lines\":{},\"bytes\":{},\"sources\":{}}}",
        r.nanos[0], r.nanos[1], r.nanos[2], (total_secs * 1e9) as u64, r.lines, r.bytes, r.sources
    ));
}

pub fn cmd_check(file: &str, deny_warnings: bool, timings: bool, stamp: bool, critical: Option<&[String]>, target: CheckTarget) {
    check_one(file, deny_warnings, timings, stamp, critical, target);
    err(&format!("No errors found"));
}

/// `almide check` with no file inside a package (#2165): every `.almd` under
/// `src/` is an entry the package owns, so every one is judged. Before this,
/// the bare form checked `src/mod.almd` alone and still printed
/// `No errors found` while `src/main.almd` in the same package did not
/// type-check — a green that meant nothing. Each file names itself on its
/// own line so the verdict says what it covered; the summary keeps the
/// `No errors found` wording so existing readers of that line still match.
///
/// A failure in any file exits through the same path a single-file check
/// does, after printing its diagnostics — the files before it have already
/// reported `ok`, so the reader sees how far the check got.
pub fn cmd_check_package(files: &[String], deny_warnings: bool, timings: bool, stamp: bool, critical: Option<&[String]>, target: CheckTarget) {
    for file in files {
        check_one(file, deny_warnings, timings, stamp, critical, target);
        err(&format!("{file}: ok"));
    }
    err(&format!("Checked {} files — No errors found", files.len()));
}

fn check_one(file: &str, deny_warnings: bool, timings: bool, stamp: bool, critical: Option<&[String]>, target: CheckTarget) {
    // Arm the accounting BEFORE the first source is read; a phase counter that
    // starts mid-pipeline reports a front end with no lexer.
    if timings {
        almide_base::profile::phase_accounting_on();
    }
    let total_timer = almide_base::profile::ProfileTimer::start(timings);

    let (mut program, source_text, parse_errors) = parse_file(file);
    let wants = if parse_errors.is_empty() { WholeIr::WithModules } else { WholeIr::No };
    let (diagnostics, checker, whole) = resolve_and_typecheck_for_check(file, &mut program, &source_text, critical, wants);

    // Lower to IR for unused variable analysis (only if no parse or type errors)
    let has_type_errors = diagnostics.iter().any(|d| d.level == diagnostic::Level::Error);
    let mut effect_value_errors = Vec::new();
    // The gates below judge the whole program (#4159 audit — a module's
    // function was never judged by `check`): with user modules, the IR the
    // front end lowered them into in its one pass (#4187).
    let mut whole_ir: Option<almide::ir::IrProgram> = whole;
    let unused_warnings = if parse_errors.is_empty() && !has_type_errors {
        let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);
        // E109 (#4151): the same gate the build routes run.
        effect_value_errors = almide::effect_value_gate::effect_value_diagnostics(whole_ir.as_ref().unwrap_or(&ir), file);
        let unused = almide::ir::collect_unused_var_warnings(&ir, file);
        if whole_ir.is_none() {
            whole_ir = Some(ir);
        }
        unused
    } else {
        Vec::new()
    };
    let diagnostics: Vec<diagnostic::Diagnostic> = diagnostics.into_iter().chain(effect_value_errors).collect();

    // #2159: a shebang that only runs on macOS. Text-only, so it sits with
    // the other file-level warnings rather than in the checker.
    let shebang_warning = almide::lint_shebang::split_string_warning(file, &source_text);

    let mut warnings: Vec<&diagnostic::Diagnostic> = diagnostics.iter()
        .filter(|d| d.level == diagnostic::Level::Warning)
        .collect();
    for d in &unused_warnings {
        warnings.push(d);
    }
    if let Some(d) = &shebang_warning {
        warnings.push(d);
    }
    for d in &warnings {
        err(&format!("{}", crate::diagnostic_render::display_with_source(d, &source_text)));
    }

    // Combine parse errors + checker errors
    report_check_errors_or_exit(&parse_errors, &diagnostics, &warnings, &source_text, deny_warnings);

    // C-461: `--target native` — the native build route's verdict: a
    // reachable `@extern` fn with no native binding and no Almide body is
    // refused (E081), as `build` / `run` refuse it. A program for another
    // target's host stays a clean language check without the flag.
    if target == CheckTarget::NativeRoute
        && let Some(ir) = whole_ir.as_ref()
        && super::native_extern_gate::check(ir, file).is_err()
    {
        std::process::exit(1);
    }

    // Security Layer 2: the `[permissions]` of the entry file's project
    // (the nearest almide.toml at or above it, else the working directory's).
    if let Some(proj) = project::permissions_project_for(file) {
        // #4155: under `--profile critical`, granting `Proc` without a
        // command list is refused (elsewhere it is a warning).
        if critical.is_some() && super::proc_grant_without_list(&proj, true).is_err() {
            std::process::exit(1);
        }
        if proj.is_judged() {
            let ir = whole_ir.unwrap_or_else(|| almide::lower::lower_program(&program, &checker.env, &checker.type_map));
            if super::enforce_project_permissions_as(&ir, &proj, super::run_kind_of_entry(file)).is_err() {
                std::process::exit(1);
            }
        }
    }

    // #1922: `--target wasm` — the wasm build's ROUTING decision at check
    // time. The same pipeline `build --target wasm` runs (front, the
    // structural leg, the stock-p1 host-op audit) minus the write: a fn
    // wall is E081, a shape the leg declines is E082, each with its reason. Measured, never
    // declared, so it cannot drift from what the build does.
    if target == CheckTarget::Wasm && super::wasm_compile::compile_to_wasm_bytes(file, false, true, true, false).is_err() {
        std::process::exit(1);
    }
    // #4913: `--target wasi` — the rustc wasm32-wasip1 route's verdict, on
    // the same checked and linked program `build --target wasi` judges.
    // The refusals print as they are found; any refusal, or a driver that
    // refused the program, fails the check.
    if target == CheckTarget::Wasi {
        let verdict = wasi_route_refusals(file, |ir, package| {
            match super::wasm_compile::check_wasi_rustc_availability(ir, package) {
                Ok(()) => Vec::new(),
                Err(()) => vec![("E081", String::new())],
            }
        });
        if !verdict.is_some_and(|rows| rows.is_empty()) {
            std::process::exit(1);
        }
    }

    // After the last front-end work, before the verdict line. Only on the clean
    // path on purpose: a check that errored out spent its time in the diagnostic
    // renderer, and timing that would report the wrong thing.
    if let (Some(t), Some(r)) = (total_timer.as_ref(), almide_base::profile::phase_report()) {
        report_timings(&r, t.elapsed_secs());
    }

    // Reaching here means the file checked clean, which is exactly the
    // verification a `@dialect` stamp records — so this is the only place
    // allowed to write one.
    if stamp {
        write_dialect_stamp(file, &source_text);
    }
}

/// `--stamp`: advance the file's dialect stamp after a clean check.
fn write_dialect_stamp(file: &str, source_text: &str) {
    use super::dialect_stamp::{plan, StampOutcome};
    let current = almide_lang::dialect::CURRENT_DIALECT;
    match plan(source_text, current) {
        StampOutcome::AlreadyCurrent => {}
        StampOutcome::Ahead { epoch } => {
            err(&format!(
                "{file}: left the @dialect({epoch}) stamp alone — it is ahead of this compiler's dialect {current}"
            ));
        }
        StampOutcome::Write { from, to, source } => {
            if let Err(e) = std::fs::write(file, &source) {
                err(&format!("{file}: could not write the dialect stamp: {e}"));
                std::process::exit(1);
            }
            match from {
                Some(f) => err(&format!("{file}: dialect stamp {f} -> {to}")),
                None => err(&format!("{file}: dialect stamp {to} (added)")),
            }
        }
    }
}

/// `cmd_check_json`'s parse step.
///
/// `Parser::parse` returns `Err` when NO top-level declaration survived
/// (`parser/entry.rs`) — a whole-file syntax error — and `parse_file` renders
/// that in human form and exits. So `almide check --json` emitted no JSON at
/// all for a plain syntax error: the most common thing an LLM gets wrong
/// reached the caller as prose it had to parse back, which is the failure this
/// flag exists to prevent. The diagnostics are still on the parser, so the JSON
/// path takes them from there.
///
/// Returns `None` for the program when the file did not parse at all; the
/// diagnostics are returned in both cases.
fn parse_for_json(file: &str) -> (Option<almide::ast::Program>, String, Vec<diagnostic::Diagnostic>) {
    // `.json` input is an AST dump, not source — leave it on the shared path.
    if file.ends_with(".json") {
        let (program, source, errors) = parse_file(file);
        return (Some(program), source, errors);
    }
    let input = almide::source_overlay::read_to_string(file)
        .unwrap_or_else(|e| { err(&format!("Error reading {}: {}", file, e)); std::process::exit(1); });
    let tokens = lexer::Lexer::tokenize(&input);
    let mut p = parser::Parser::new(tokens).with_file(file);
    let program = p.parse().ok();
    let errors = std::mem::take(&mut p.errors);
    (program, input, errors)
}

pub fn cmd_check_json(file: &str, critical: Option<&[String]>, target: CheckTarget) {
    if !check_json_one(file, critical, target) {
        // 1 = this file did not check clean, which is what `almide check`
        // without `--json` exits on for the same program. A harness that gates
        // on the status must not get a different answer for asking that the
        // diagnostics be machine-readable.
        std::process::exit(1);
    }
}

/// `almide check --json` with no FILE inside a package (#2253): every entry
/// the bare form judges, in the bare form's order, one JSON row per
/// diagnostic — each row names its `file`. The exit code is the single-file
/// form's, aggregated: `1` iff some entry did not check clean, and every
/// remaining entry is still judged so one bad file does not hide the rest.
pub fn cmd_check_json_package(files: &[String], critical: Option<&[String]>, target: CheckTarget) {
    let mut all_clean = true;
    for file in files {
        // NOT `&&`: short-circuiting would stop judging at the first bad entry
        // and the package report would lose every diagnostic after it.
        all_clean &= check_json_one(file, critical, target);
    }
    if !all_clean {
        std::process::exit(1);
    }
}

/// One file's JSON report. `false` iff the file did not check clean — the same
/// verdict the plain path exits on in `report_check_errors_or_exit`: any parse
/// error, or any diagnostic at `Level::Error`. Warnings alone are clean, on
/// both paths.
///
/// This used to be `false` iff the file did not PARSE, so a type error was
/// reported in the payload and then thrown away in the status (#2350). The
/// consumer this mode exists for — an editor, a CI step, a model's harness —
/// does the normal thing and gates on the status, so every rejected program
/// read as accepted while the reason sat unread on stdout.
fn check_json_one(file: &str, critical: Option<&[String]>, target: CheckTarget) -> bool {
    let (parsed, source_text, parse_errors) = parse_for_json(file);
    let Some(mut program) = parsed else {
        for d in &parse_errors {
            out(&format!("{}", crate::diagnostic_render::to_json(d)));
        }
        return false;
    };
    let wants = if parse_errors.is_empty() { WholeIr::WithModules } else { WholeIr::No };
    let (diagnostics, checker, whole) = resolve_and_typecheck_for_check(file, &mut program, &source_text, critical, wants);

    // Output each diagnostic as JSON (one per line)
    for d in &parse_errors {
        out(&format!("{}", crate::diagnostic_render::to_json(d)));
    }
    for d in &diagnostics {
        out(&format!("{}", crate::diagnostic_render::to_json(d)));
    }
    if let Some(d) = almide::lint_shebang::split_string_warning(file, &source_text) {
        out(&crate::diagnostic_render::to_json(&d));
    }

    // Lower to IR for unused variable warnings (skip if type errors)
    let has_type_errors = diagnostics.iter().any(|d| d.level == diagnostic::Level::Error);
    let mut clean = parse_errors.is_empty() && !has_type_errors;
    if clean {
        let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);
        // E109 (#4151): the same gate the build routes run, over every
        // module when there are user modules.
        let effect_value_errors = almide::effect_value_gate::effect_value_diagnostics(whole.as_ref().unwrap_or(&ir), file);
        for d in &effect_value_errors {
            out(&format!("{}", crate::diagnostic_render::to_json(d)));
        }
        clean = effect_value_errors.is_empty();
        let unused = almide::ir::collect_unused_var_warnings(&ir, file);
        for d in &unused {
            out(&format!("{}", crate::diagnostic_render::to_json(d)));
        }
        // C-461: `--target native` — the native route's refusals (E081).
        if target == CheckTarget::NativeRoute {
            let rows = super::native_extern_gate::refusals(whole.as_ref().unwrap_or(&ir), file);
            for (code, text) in &rows {
                out(&crate::diagnostic_render::to_json(&route_refusal_diagnostic(file, code, text, "--target native")));
            }
            clean &= rows.is_empty();
        }
        // #4815: the `[permissions]` gate `check` runs (rows 17/18, 26), on
        // the same whole-program IR — `check --json` is the MCP `almide_check`.
        if let Some(proj) = project::permissions_project_for(file) {
            if critical.is_some() && super::proc_grant_without_list(&proj, true).is_err() {
                clean = false;
            } else if proj.is_judged() {
                clean &= super::enforce_project_permissions_as(whole.as_ref().unwrap_or(&ir), &proj, super::run_kind_of_entry(file)).is_ok();
            }
        }
    }
    // #4857: `--target wasm` — the wasm route's verdict (E081 / E082 / E083),
    // the same pipeline `check --target wasm` runs, reported as JSON rows.
    if clean && target == CheckTarget::Wasi {
        match wasi_route_refusals(file, super::wasm_compile::wasi_rustc_refusals) {
            Some(rows) => {
                for (code, text) in &rows {
                    out(&format!("{}", crate::diagnostic_render::to_json(&route_refusal_diagnostic(file, *code, text, "--target wasi"))));
                }
                clean = rows.is_empty();
            }
            None => clean = false,
        }
    }
    if clean && target == CheckTarget::Wasm {
        let (built, refusals) = super::wasm_compile::capturing_route_refusals(|| {
            super::wasm_compile::compile_to_wasm_bytes(file, false, true, true, false)
        });
        for (code, text) in &refusals {
            out(&format!("{}", crate::diagnostic_render::to_json(&route_refusal_diagnostic(file, *code, text, "--target wasm"))));
        }
        clean = built.is_ok();
    }
    // The same predicate that gates the unused-variable pass IS the verdict:
    // one expression, so the status cannot drift from what was emitted.
    clean
}

/// The build route `almide check --target` judges besides the language
/// check every target shares: `wasm` (#1922), `wasi` (#4913) or `native`
/// (C-461). `Native` is no `--target`: the language check alone.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum CheckTarget {
    Native,
    Wasm,
    Wasi,
    NativeRoute,
}

/// A route refusal's text (`error[EXXX]: message` then its indented lines)
/// as a JSON-reportable diagnostic.
fn route_refusal_diagnostic(file: &str, code: &'static str, text: &str, route: &str) -> diagnostic::Diagnostic {
    let mut lines = text.lines();
    let head = lines.next().unwrap_or("").to_string();
    let message = head.split_once("]: ").map_or(head.as_str(), |(_, m)| m).to_string();
    let hint = lines.map(str::trim).collect::<Vec<_>>().join("\n");
    let mut d = diagnostic::Diagnostic::error(message, hint, route.to_string()).with_code(code);
    d.file = Some(file.to_string());
    d
}

/// #4913: the program `build --target wasi` compiles (checked, lowered and
/// linked by the native driver), handed to `judge` with the package's own
/// modules. `None` when the driver refused the program (it printed why).
fn wasi_route_refusals(
    file: &str,
    judge: impl FnOnce(&almide::ir::IrProgram, &std::collections::HashSet<String>) -> Vec<(&'static str, String)>,
) -> Option<Vec<(&'static str, String)>> {
    let opts = crate::codegen::CodegenOptions { repr_c: false, allow_unverified: false, trace: false, meter_in_codegen: false };
    let (pending, _, _) = crate::try_compile_pending(file, false, &opts).ok()?;
    Some(judge(pending.ir(), &pending.package))
}

/// `cmd_check_effects`'s `[permissions].allow` enforcement block. Extracted
/// verbatim — reads only its parameters, exits the process exactly where
/// the original code did.
fn enforce_effect_permissions(
    proj: &project::Project,
    entries: &[(&String, &almide::codegen::pass_effect_inference::FunctionEffects)],
    kind: super::RunKind,
) {
    let Ok(allowed) = super::allowed_permissions_or_report(proj.permissions.as_deref().unwrap_or_default()) else {
        std::process::exit(1);
    };
    let mut allowed_in_tests = allowed.clone();
    allowed_in_tests.extend(project::allowed_effects(proj.test_allow.as_deref().unwrap_or_default()).unwrap_or_default());

    let mut violations = 0;
    for (name, fe) in entries {
        let Some(in_tests) = super::grant_gate::judged_in_tests(fe, kind) else { continue };
        let allowed = if in_tests { &allowed_in_tests } else { &allowed };
        let mut forbidden: Vec<_> = fe.transitive.iter()
            .filter(|e| !allowed.contains(e))
            .collect();
        // `transitive` is a hash set: in its order the report (and the first
        // `path:` line a reader takes) changed from run to run.
        forbidden.sort_by_key(|e| e.to_string());
        if !forbidden.is_empty() {
            err(&format!(
                "\nerror: capability violation in `{}`",
                name
            ));
            for e in &forbidden {
                err(&format!("  {} is not in [permissions].allow", e));
                if let Some(path) = fe.paths.get(*e) {
                    err(&format!("  path: {path}"));
                }
            }
            err(&format!(
                "  hint: add {} to [permissions].allow in almide.toml",
                forbidden.iter().map(|e| format!("\"{}\"", e)).collect::<Vec<_>>().join(", ")
            ));
            violations += 1;
        }
    }
    if violations > 0 {
        err(&format!("\n{} capability violation(s) found", violations));
        std::process::exit(1);
    }
    err(&format!("\nPermissions OK: all effects within [permissions].allow = {:?}", proj.permissions.as_deref().unwrap_or_default()));
}

pub(super) fn whole_program_ir_or_exit(file: &str) -> almide::ir::IrProgram {
    let (mut program, source_text, parse_errors) = parse_file(file);
    let (diagnostics, checker, whole) = resolve_and_typecheck_for_check(file, &mut program, &source_text, None, WholeIr::Always);
    let errors: Vec<_> = parse_errors.iter().chain(diagnostics.iter().filter(|d| d.level == diagnostic::Level::Error)).collect();
    if !errors.is_empty() {
        for d in &errors {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, &source_text)));
        }
        err(&format!("\n{} error(s) found", errors.len()));
        std::process::exit(1);
    }
    whole.unwrap_or_else(|| almide::lower::lower_program(&program, &checker.env, &checker.type_map))
}

pub fn cmd_check_effects(file: &str) {
    let (mut program, source_text, parse_errors) = parse_file(file);

    if !parse_errors.is_empty() {
        for d in &parse_errors {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, &source_text)));
        }
        err(&format!("\n{} parse error(s)", parse_errors.len()));
        std::process::exit(1);
    }

    let gated = project::permissions_project_for(file).is_some_and(|p| p.is_judged());
    // #4847 needs the whole program when there are user modules; the permissions gate always.
    let wants = if gated { WholeIr::Always } else { WholeIr::WithModules };
    let (diagnostics, checker, whole) = resolve_and_typecheck_for_check(file, &mut program, &source_text, None, wants);

    let errors: Vec<_> = diagnostics.iter()
        .filter(|d| d.level == diagnostic::Level::Error)
        .collect();
    if !errors.is_empty() {
        for d in &errors {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, &source_text)));
        }
        err(&format!("\n{} error(s) found", errors.len()));
        std::process::exit(1);
    }

    // Lower to IR
    let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);

    // #4847: the value gate (E109, E110's flow half) every route that judges
    // one judges both (effect_value_gate.rs) — over every module when there
    // are user modules, as `check` runs it.
    let refused = almide::effect_value_gate::effect_value_diagnostics(whole.as_ref().unwrap_or(&ir), file);
    if !refused.is_empty() {
        for d in &refused {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, &source_text)));
        }
        err(&format!("\n{} error(s) found", refused.len()));
        std::process::exit(1);
    }

    // Run effect inference — over the WHOLE program when it has user
    // modules: a call into one is judged by that module's body, and the
    // entry's IR alone does not hold it (an unresolved call is unknown, so
    // every category: decision row effect.flow-categories).
    use almide::codegen::pass_effect_inference::{EffectInferencePass, EffectMap};
    use almide::codegen::pass::NanoPass;
    let result = EffectInferencePass.run(whole.clone().unwrap_or(ir), almide::codegen::pass::Target::Rust);
    let ir = result.program;

    // Display results: the entry file's own functions, as before the whole
    // program was inferred (the imported modules' are charged to them).
    err(&format!("{}:\n", file));
    let own: std::collections::HashSet<String> = ir.functions.iter().map(|f| f.name.to_string()).collect();
    let mut entries: Vec<_> = ir.effect_map.functions.iter().filter(|(n, _)| own.contains(n.as_str())).collect();
    entries.sort_by_key(|(name, _)| (*name).clone());

    for (name, fe) in &entries {
        let marker = if fe.is_effect { " (effect fn)" } else { "" };
        let returns = fe.returns_report().map(|r| format!("; {r}")).unwrap_or_default();
        err(&format!("  {}  → {}{}{}", name, fe.report(), marker, returns));
    }

    // A function that calls closures it is handed runs whatever they do; their
    // categories are charged at each call site that hands one over (ADR-0026
    // D1), so it is not counted pure (#3268).
    let (pure, dependent, effects) = EffectMap::summary_counts(entries.iter().map(|(_, fe)| *fe));
    let dependent_part = if dependent > 0 { format!(", {dependent} callback-dependent") } else { String::new() };
    err(&format!("\n{} functions: {} pure{}, {} with effects", entries.len(), pure, dependent_part, effects));

    // Check permissions from the entry file's almide.toml: the per-fn
    // report above, then (#4815) the gate `check` runs over the WHOLE
    // program — a capability reached through an imported module, and the
    // `proc` list.
    if let Some(proj) = project::permissions_project_for(file) {
        if proj.is_judged() {
            let whole = whole
                .unwrap_or_else(|| almide::lower::lower_program(&program, &checker.env, &checker.type_map));
            if super::enforce_project_permissions_as(&whole, &proj, super::run_kind_of_entry(file)).is_err() {
                std::process::exit(1);
            }
        }
        if proj.permissions.is_some() {
            enforce_effect_permissions(&proj, &entries, super::run_kind_of_entry(file));
        }
    }
}
