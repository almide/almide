use crate::{parse_file, canonicalize, check as check_mod, diagnostic, lexer, parser, resolve, project, out, err};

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

#[derive(Clone, Copy)]
enum WholeIr {
    No,
    WithModules,
    Always,
}

fn resolve_and_typecheck_for_check(file: &str, program: &mut almide::ast::Program, source_text: &str, critical: Option<&[String]>, whole_ir: WholeIr) -> (Vec<diagnostic::Diagnostic>, check_mod::Checker, Option<almide::ir::IrProgram>) {
    let dep_paths = super::dep_paths_for(file);

    let mut resolved = resolve::resolve_imports_with_deps(file, program, &dep_paths)
        .unwrap_or_else(|e| { err(&e); std::process::exit(1); });
    let self_versioned = resolve::include_native_callback_modules(file, &dep_paths, &mut resolved)
        .unwrap_or_else(|e| { err(&e); std::process::exit(1); });

    let canon = canonicalize::canonicalize_program(
        program,
        resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)),
    );
    let mut checker = check_mod::Checker::from_env(canon.env);
    checker.set_source(file, source_text);
    checker.diagnostics = canon.diagnostics;
    almide::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    if let Some(grants) = critical {
        checker.profile_critical = true;
        checker.critical_allow = grants.to_vec();
    }
    let diagnostics = checker.infer_program(program);
    checker.profile_critical = false;
    let entry_types = checker.type_map.clone();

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

    let sources = std::mem::take(&mut resolved.sources);
    let mut module_diags = Vec::new();
    for (name, mod_prog, pkg_id, _) in &mut resolved.modules {
        if almide::stdlib::is_stdlib_module(name) && !almide::stdlib::is_bundled_module(name) { continue; }
        let saved_self = checker.env.self_module_name;
        if pkg_id.is_some() {
            checker.env.self_module_name = Some(almide::intern::sym(almide::project::package_module(name)));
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
    if timings {
        almide_base::profile::phase_accounting_on();
    }
    let total_timer = almide_base::profile::ProfileTimer::start(timings);

    let (mut program, source_text, parse_errors) = parse_file(file);
    let wants = if parse_errors.is_empty() { WholeIr::WithModules } else { WholeIr::No };
    let (diagnostics, checker, whole) = resolve_and_typecheck_for_check(file, &mut program, &source_text, critical, wants);

    let has_type_errors = diagnostics.iter().any(|d| d.level == diagnostic::Level::Error);
    let mut effect_value_errors = Vec::new();
    let mut whole_ir: Option<almide::ir::IrProgram> = whole;
    let unused_warnings = if parse_errors.is_empty() && !has_type_errors {
        let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);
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
    super::gpu::survey(file, whole_ir.as_ref());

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

    report_check_errors_or_exit(&parse_errors, &diagnostics, &warnings, &source_text, deny_warnings);

    for d in whole_ir.iter().flat_map(|ir| almide::codegen::fan_note::sequential_fan_notes(ir, file)) {
        err(&crate::diagnostic_render::display_with_source(&d, &source_text).to_string());
    }

    if target == CheckTarget::NativeRoute
        && let Some(ir) = whole_ir.as_ref()
        && super::native_extern_gate::check(ir, file).is_err()
    {
        std::process::exit(1);
    }

    if let Some(proj) = project::permissions_project_for(file) {
        if critical.is_some() && (super::proc_grant_of_every_command(&proj).is_err() || super::unchecked_dependencies(&proj).is_err()) {
            std::process::exit(1);
        }
        let ir = whole_ir.unwrap_or_else(|| almide::lower::lower_program(&program, &checker.env, &checker.type_map));
        if super::enforce_project_permissions_as(&ir, &proj, super::run_kind_of_entry(file)).is_err() {
            std::process::exit(1);
        }
    }

    if target == CheckTarget::Wasm && super::wasm_compile::compile_to_wasm_bytes(file, false, true, true, false).is_err() {
        std::process::exit(1);
    }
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

    if let (Some(t), Some(r)) = (total_timer.as_ref(), almide_base::profile::phase_report()) {
        report_timings(&r, t.elapsed_secs());
    }

    if stamp {
        write_dialect_stamp(file, &source_text);
    }
}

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

fn parse_for_json(file: &str) -> (Option<almide::ast::Program>, String, Vec<diagnostic::Diagnostic>) {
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
        all_clean &= check_json_one(file, critical, target);
    }
    if !all_clean {
        std::process::exit(1);
    }
}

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

    for d in &parse_errors {
        out(&format!("{}", crate::diagnostic_render::to_json(d)));
    }
    for d in &diagnostics {
        out(&format!("{}", crate::diagnostic_render::to_json(d)));
    }
    if let Some(d) = almide::lint_shebang::split_string_warning(file, &source_text) {
        out(&crate::diagnostic_render::to_json(&d));
    }

    let has_type_errors = diagnostics.iter().any(|d| d.level == diagnostic::Level::Error);
    let mut clean = parse_errors.is_empty() && !has_type_errors;
    if clean {
        let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);
        let effect_value_errors = almide::effect_value_gate::effect_value_diagnostics(whole.as_ref().unwrap_or(&ir), file);
        for d in &effect_value_errors {
            out(&format!("{}", crate::diagnostic_render::to_json(d)));
        }
        clean = effect_value_errors.is_empty();
        let unused = almide::ir::collect_unused_var_warnings(&ir, file);
        for d in unused.iter().chain(&almide::codegen::fan_note::sequential_fan_notes(whole.as_ref().unwrap_or(&ir), file)) {
            out(&format!("{}", crate::diagnostic_render::to_json(d)));
        }
        if target == CheckTarget::NativeRoute {
            let rows = super::native_extern_gate::refusals(whole.as_ref().unwrap_or(&ir), file);
            for (code, text) in &rows {
                out(&crate::diagnostic_render::to_json(&route_refusal_diagnostic(file, code, text, "--target native")));
            }
            clean &= rows.is_empty();
        }
        if let Some(proj) = project::permissions_project_for(file) {
            if critical.is_some() && (super::proc_grant_of_every_command(&proj).is_err() || super::unchecked_dependencies(&proj).is_err()) {
                clean = false;
            } else {
                clean &= super::enforce_project_permissions_as(whole.as_ref().unwrap_or(&ir), &proj, super::run_kind_of_entry(file)).is_ok();
            }
        }
    }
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

fn route_refusal_diagnostic(file: &str, code: &'static str, text: &str, route: &str) -> diagnostic::Diagnostic {
    let mut lines = text.lines();
    let head = lines.next().unwrap_or("").to_string();
    let message = head.split_once("]: ").map_or(head.as_str(), |(_, m)| m).to_string();
    let hint = lines.map(str::trim).collect::<Vec<_>>().join("\n");
    let mut d = diagnostic::Diagnostic::error(message, hint, route.to_string()).with_code(code);
    d.file = Some(file.to_string());
    d
}

fn wasi_route_refusals(
    file: &str,
    judge: impl FnOnce(&almide::ir::IrProgram, &std::collections::HashSet<String>) -> Vec<(&'static str, String)>,
) -> Option<Vec<(&'static str, String)>> {
    let opts = crate::codegen::CodegenOptions { repr_c: false, allow_unverified: false, trace: false, meter_in_codegen: false };
    let (pending, _, _) = crate::try_compile_pending(file, false, &opts).ok()?;
    Some(judge(pending.ir(), &pending.package))
}

fn enforce_effect_permissions(
    proj: &project::Project,
    entries: &[(&String, &almide::codegen::pass_effect_inference::FunctionEffects)],
    kind: super::RunKind,
) {
    let Ok(allowed) = super::allowed_permissions_or_report(&proj.permissions) else {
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
    err(&format!("\nPermissions OK: all effects within [permissions].allow = {:?}", proj.permissions));
}

pub(super) fn whole_program_ir_or_exit(file: &str) -> almide::ir::IrProgram {
    let (mut program, source_text, parse_errors) = parse_file(file);
    let (diagnostics, checker, whole) = resolve_and_typecheck_for_check(file, &mut program, &source_text, None, WholeIr::Always);
    let errors: Vec<_> = parse_errors.iter().chain(diagnostics.iter().filter(|d| d.level == diagnostic::Level::Error)).collect();
    if !errors.is_empty() {
        for d in &errors {
            err(&crate::diagnostic_render::display_with_source(d, &source_text));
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

    let gated = project::permissions_project_for(file).is_some();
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

    let ir = almide::lower::lower_program(&program, &checker.env, &checker.type_map);

    let refused = almide::effect_value_gate::effect_value_diagnostics(whole.as_ref().unwrap_or(&ir), file);
    if !refused.is_empty() {
        for d in &refused {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, &source_text)));
        }
        err(&format!("\n{} error(s) found", refused.len()));
        std::process::exit(1);
    }

    use almide::codegen::pass_effect_inference::{EffectInferencePass, EffectMap};
    use almide::codegen::pass::NanoPass;
    let result = EffectInferencePass.run(whole.clone().unwrap_or(ir), almide::codegen::pass::Target::Rust);
    let ir = result.program;

    err(&format!("{}:\n", file));
    let own: std::collections::HashSet<String> = ir.functions.iter().map(|f| f.name.to_string()).collect();
    let mut entries: Vec<_> = ir.effect_map.functions.iter().filter(|(n, _)| own.contains(n.as_str())).collect();
    entries.sort_by_key(|(name, _)| (*name).clone());

    for (name, fe) in &entries {
        let marker = if fe.is_effect { " (effect fn)" } else { "" };
        let returns = fe.returns_report().map(|r| format!("; {r}")).unwrap_or_default();
        err(&format!("  {}  → {}{}{}", name, fe.report(), marker, returns));
    }

    let (pure, dependent, effects) = EffectMap::summary_counts(entries.iter().map(|(_, fe)| *fe));
    let dependent_part = if dependent > 0 { format!(", {dependent} callback-dependent") } else { String::new() };
    err(&format!("\n{} functions: {} pure{}, {} with effects", entries.len(), pure, dependent_part, effects));

    if let Some(proj) = project::permissions_project_for(file) {
        let whole = whole
            .unwrap_or_else(|| almide::lower::lower_program(&program, &checker.env, &checker.type_map));
        if super::enforce_project_permissions_as(&whole, &proj, super::run_kind_of_entry(file)).is_err() {
            std::process::exit(1);
        }
        if super::permissions_enforced(&proj) {
            enforce_effect_permissions(&proj, &entries, super::run_kind_of_entry(file));
        }
    }
}
