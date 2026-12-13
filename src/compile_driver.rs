use crate::{ast, canonicalize, check, codegen, diagnostic, diagnostic_render, err, lexer, parser, project, project_fetch, resolve};
use crate::{cli, warnings_suppressed};

pub(crate) fn parse_file(file: &str) -> (ast::Program, String, Vec<diagnostic::Diagnostic>) {
    cli::install_place_guards(file);
    let input = almide::source_overlay::read_to_string(file)
        .unwrap_or_else(|e| { err(&format!("Error reading {}: {}", file, e)); std::process::exit(1); });

    if file.ends_with(".json") {
        let value: serde_json::Value = serde_json::from_str(&input)
            .unwrap_or_else(|e| { err(&format!("JSON parse error: {}", e)); std::process::exit(1); });
        if let Some(s) = first_hidden_string(&value) {
            err(&format!(
                "error[E101]: {file}: the AST entry holds a hidden character in `{}`\n  hint: hidden characters are refused in source; write the text without it, or as an escape in a string literal",
                almide_base::err_text::escape_hidden(s)
            ));
            std::process::exit(1);
        }
        let prog = serde_json::from_value(value)
            .unwrap_or_else(|e| { err(&format!("JSON parse error: {}", e)); std::process::exit(1); });
        (prog, input, Vec::new())
    } else {
        let tokens = lexer::Lexer::tokenize(&input);
        let mut parser = parser::Parser::new(tokens).with_file(file);
        let prog = parser.parse()
            .unwrap_or_else(|e| { err(&format!("{}", e)); std::process::exit(1); });
        let parse_errors = std::mem::take(&mut parser.errors);
        (prog, input, parse_errors)
    }
}

fn first_hidden_string(v: &serde_json::Value) -> Option<&str> {
    let hidden = |s: &str| matches!(almide_base::err_text::escape_hidden(s), std::borrow::Cow::Owned(_));
    match v {
        serde_json::Value::String(s) => hidden(s).then_some(s.as_str()),
        serde_json::Value::Array(xs) => xs.iter().find_map(first_hidden_string),
        serde_json::Value::Object(m) => m.iter().find_map(|(k, x)| if hidden(k) { Some(k.as_str()) } else { first_hidden_string(x) }),
        _ => None,
    }
}

pub(crate) fn try_compile(file: &str, no_check: bool) -> Result<String, String> {
    try_compile_with_ir(file, no_check, &codegen::CodegenOptions::default()).map(|(code, _)| code)
}

fn report_check_diagnostics(
    parse_errors: &[diagnostic::Diagnostic],
    diagnostics: &[diagnostic::Diagnostic],
    source_text: &str,
) -> Result<(), String> {
    let mut all_errors: Vec<&diagnostic::Diagnostic> = parse_errors.iter().collect();
    let checker_errors: Vec<_> = diagnostics.iter()
        .filter(|d| d.level == diagnostic::Level::Error)
        .collect();
    all_errors.extend(checker_errors);
    if !all_errors.is_empty() {
        for d in &all_errors {
            err(&format!("{}", diagnostic_render::display_with_source(d, source_text)));
        }
        err(&format!("\n{} error(s) found", all_errors.len()));
        return Err(format!("{} error(s) found", all_errors.len()));
    }
    if !warnings_suppressed() {
        for d in diagnostics.iter().filter(|d| d.level == diagnostic::Level::Warning) {
            err(&format!("{}", diagnostic_render::display_with_source(d, source_text)));
        }
    }
    Ok(())
}

pub(crate) fn report_module_diagnostics(
    module_diags: &[(String, String, Vec<diagnostic::Diagnostic>)],
) -> Result<(), String> {
    let mut errors = 0usize;
    for (path, source, diags) in module_diags {
        for d in diags.iter().filter(|d| d.level == diagnostic::Level::Error) {
            let mut d = d.clone();
            if d.file.is_none() {
                d.file = Some(path.clone());
            }
            err(&format!("{}", diagnostic_render::display_with_source(&d, source)));
            errors += 1;
        }
    }
    if errors > 0 {
        err(&format!("\n{} error(s) found in imported module(s)", errors));
        return Err(format!("{} error(s) found in imported module(s)", errors));
    }
    Ok(())
}

pub(crate) fn infer_module_capturing(
    checker: &mut check::Checker,
    name: &str,
    mod_prog: &mut ast::Program,
    sources: &std::collections::HashMap<String, (String, String)>,
    out: &mut Vec<(String, String, Vec<diagnostic::Diagnostic>)>,
) {
    almide::wasm_leg::infer_module_capturing(checker, name, mod_prog, sources, out)
}

pub(crate) fn register_versioned_module_names(
    checker: &mut check::Checker,
    resolved_modules: &[(String, ast::Program, Option<project::PkgId>, bool)],
) {
    almide::wasm_leg::register_versioned_module_names(checker, resolved_modules)
}

fn lower_root_program_if_ready(
    has_parse_errors: bool,
    program: &ast::Program,
    checker: &check::Checker,
    source_text: &str,
    file: &str,
) -> Option<almide::ir::IrProgram> {
    if has_parse_errors {
        return None;
    }
    let ir = almide::lower::lower_program(program, &checker.env, &checker.type_map);
    if !warnings_suppressed() {
        let unused_warnings = almide::ir::collect_unused_var_warnings(&ir, file);
        for d in &unused_warnings {
            err(&format!("{}", diagnostic_render::display_with_source(d, source_text)));
        }
    }
    Some(ir)
}

pub(crate) fn lower_user_modules(
    checker: &mut check::Checker,
    resolved: &mut crate::resolve::ResolvedModules,
    module_irs: &mut std::collections::HashMap<String, almide::ir::IrProgram>,
    ir_program: &mut Option<almide::ir::IrProgram>,
) -> Vec<(String, String, Vec<diagnostic::Diagnostic>)> {
    let mut module_diags = Vec::new();
    let sources = std::mem::take(&mut resolved.sources);
    for module in &mut resolved.modules {
        let is_test = resolved.test_modules.contains(&module.0);
        lower_one_user_module(checker, module, module_irs, ir_program, &sources, &mut module_diags, is_test);
    }
    resolved.sources = sources;
    if let Some(ir) = ir_program.as_mut() {
        almide::lower::place_guard::apply_declared(ir);
    }
    module_diags
}

fn lower_one_user_module(
    checker: &mut check::Checker,
    module: &mut (String, ast::Program, Option<project::PkgId>, bool),
    module_irs: &mut std::collections::HashMap<String, almide::ir::IrProgram>,
    ir_program: &mut Option<almide::ir::IrProgram>,
    sources: &std::collections::HashMap<String, (String, String)>,
    module_diags: &mut Vec<(String, String, Vec<diagnostic::Diagnostic>)>,
    is_test_file: bool,
) {
    let (name, mod_prog, pkg_id, _) = module;
    if almide::stdlib::is_stdlib_module(name) && !almide::stdlib::is_bundled_module(name) { return; }
    let saved_self = checker.env.self_module_name;
    if let Some(pid) = pkg_id.as_ref() {
        checker.env.self_module_name = Some(almide::intern::sym(&pid.name));
    }
    infer_module_capturing(checker, name, mod_prog, sources, module_diags);
    let mod_ir_program = lower_user_module_ir(checker, name, mod_prog, pkg_id.as_ref(), ir_program, is_test_file, true);
    checker.env.self_module_name = saved_self;
    if let Some(p) = mod_ir_program {
        module_irs.insert(name.clone(), p);
    }
}

pub(crate) fn lower_user_module_ir(
    checker: &mut check::Checker,
    name: &str,
    mod_prog: &ast::Program,
    pkg_id: Option<&project::PkgId>,
    ir_program: &mut Option<almide::ir::IrProgram>,
    is_test_file: bool,
    want_program: bool,
) -> Option<almide::ir::IrProgram> {
    let versioned = pkg_id.map(|pid| {
        let base = pid.mod_name();
        if let Some(suffix) = name.strip_prefix(&pid.name) {
            format!("{}{}", base, suffix)
        } else {
            base
        }
    }).or_else(|| {
        checker.env.module_versioned_names.get(&almide::intern::sym(name)).map(|v| v.to_string())
    });
    if let Some(ref v) = versioned {
        checker.env.module_versioned_names.insert(almide::intern::sym(name), almide::intern::sym(v));
    }
    let self_name = checker.env.self_module_name.map(|s| s.to_string());
    let import_table_name = self_name.as_deref().unwrap_or(name);
    let (mod_table, _) = almide::import_table::build_import_table(mod_prog, Some(import_table_name), &checker.env.user_modules);
    let saved_table = std::mem::replace(&mut checker.env.import_table, mod_table);
    let mod_ir_module = if is_test_file {
        almide::lower::lower_test_module(name, mod_prog, &checker.env, &checker.type_map)
    } else {
        almide::lower::lower_module(name, mod_prog, &checker.env, &checker.type_map, versioned, pkg_id.map(|pid| pid.mod_name()))
    };
    let mod_ir_program = want_program.then(|| almide::lower::lower_program(mod_prog, &checker.env, &checker.type_map));
    checker.env.import_table = saved_table;
    if let Some(ir) = ir_program {
        ir.modules.push(mod_ir_module);
    }
    mod_ir_program
}

fn verify_ir_or_err(ir: &almide::ir::IrProgram) -> Result<(), String> {
    let verify_errors = almide::ir::verify_program(ir);
    if !verify_errors.is_empty() {
        for e in &verify_errors {
            err(&format!("internal compiler error: {}", e));
        }
        return Err(format!("{} IR verification error(s)", verify_errors.len()));
    }
    Ok(())
}

pub(crate) fn optimize_gate_and_link(
    ir: &mut almide::ir::IrProgram,
    proj: Option<&project::Project>,
    entry: (&str, &str),
    verify: impl FnOnce(&almide::ir::IrProgram) -> Result<(), String>,
) -> Result<(), String> {
    enforce_effect_values(ir, entry)?;
    almide_driver::optimize_half(ir);
    verify(ir)?;
    cli::permission_section::forget();
    if let Some(proj) = proj {
        cli::enforce_project_permissions(ir, proj)?;
        cli::places_held(proj)?;
        if cli::run_kind() == cli::RunKind::Program {
            cli::permission_section::record_checked(entry.0, proj);
        }
    } else {
        almide_wasm_run::set_fs_scope(None);
    }
    almide_driver::link_half(ir);
    if let Some(d) = almide_driver::budget_refusal() {
        err(&diagnostic_render::display_with_source(&d, entry.1));
        err("\n1 error(s) found");
        return Err("1 error(s) found".to_string());
    }
    Ok(())
}

pub(crate) fn enforce_effect_values(ir: &almide::ir::IrProgram, entry: (&str, &str)) -> Result<(), String> {
    let diags = almide::effect_value_gate::effect_value_diagnostics(ir, entry.0);
    if diags.is_empty() {
        return Ok(());
    }
    for d in &diags {
        err(&format!("{}", diagnostic_render::display_with_source(d, entry.1)));
    }
    err(&format!("\n{} error(s) found", diags.len()));
    Err(format!("{} error(s) found", diags.len()))
}

#[allow(clippy::type_complexity)]
fn parse_and_resolve_for_compile(file: &str) -> Result<(ast::Program, String, Vec<diagnostic::Diagnostic>, bool, resolve::ResolvedModules, Option<project::Project>, resolve::SelfVersionedNames), String> {
    let (program, source_text, parse_errors) = parse_file(file);
    let has_parse_errors = !parse_errors.is_empty();

    let parsed_project = project::permissions_project_for(file);

    if let Some(ref proj) = parsed_project {
        project::check_compiler_version(proj)
            .map_err(|e| { err(&format!("{}", e)); e })?;
    }

    let dep_paths: Vec<(project::PkgId, std::path::PathBuf)> = if let Some(ref proj) = parsed_project {
        project_fetch::fetch_all_deps(proj)
            .map_err(|e| { err(&format!("{}", e)); e.to_string() })?
            .into_iter()
            .map(|fd| (fd.pkg_id, fd.source_dir))
            .collect()
    } else {
        vec![]
    };

    let mut resolved = resolve::resolve_imports_with_deps(file, &program, &dep_paths)
        .map_err(|e| { err(&format!("{}", e)); e.clone() })?;
    let self_versioned = resolve::include_native_callback_modules(file, &dep_paths, &mut resolved)
        .map_err(|e| { err(&format!("{}", e)); e.clone() })?;

    Ok((program, source_text, parse_errors, has_parse_errors, resolved, parsed_project, self_versioned))
}

struct ParsedSource<'a> {
    file: &'a str,
    source_text: &'a str,
    parse_errors: &'a [diagnostic::Diagnostic],
    has_parse_errors: bool,
}

fn typecheck_and_lower_for_compile(
    parsed: ParsedSource,
    program: &mut ast::Program,
    resolved: &mut resolve::ResolvedModules,
    self_versioned: &resolve::SelfVersionedNames,
    module_irs: &mut std::collections::HashMap<String, almide::ir::IrProgram>,
) -> Result<(Option<almide::ir::IrProgram>, Vec<String>, check::Checker), String> {
    let canon = canonicalize::canonicalize_program(
        program,
        resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)),
    );
    let mut checker = check::Checker::from_env(canon.env);
    checker.set_source(parsed.file, parsed.source_text);
    checker.diagnostics = canon.diagnostics;
    almide::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    let diagnostics = checker.infer_program(program);
    report_check_diagnostics(parsed.parse_errors, &diagnostics, parsed.source_text)?;
    register_versioned_module_names(&mut checker, &resolved.modules);
    for (name, versioned) in self_versioned {
        checker.env.module_versioned_names.insert(almide::intern::sym(name), almide::intern::sym(versioned));
    }

    let mut ir_program = lower_root_program_if_ready(parsed.has_parse_errors, program, &checker, parsed.source_text, parsed.file);

    let module_diags = lower_user_modules(&mut checker, resolved, module_irs, &mut ir_program);
    report_module_diagnostics(&module_diags)?;
    Ok((ir_program, std::mem::take(&mut checker.outside_guarantee), checker))
}

fn optimize_verify_and_link(ir_program: &mut Option<almide::ir::IrProgram>, parsed_project: &Option<project::Project>, entry: (&str, &str)) -> Result<(), String> {
    match ir_program.as_mut() {
        Some(ir) => optimize_gate_and_link(ir, parsed_project.as_ref(), entry, verify_ir_or_err),
        None => Ok(()),
    }
}

pub(crate) fn try_compile_with_ir(file: &str, no_check: bool, codegen_opts: &codegen::CodegenOptions) -> Result<(String, Option<almide::ir::IrProgram>), String> {
    try_compile_reporting(file, no_check, codegen_opts).map(|(code, metered, _)| (code, metered))
}

pub(crate) fn try_compile_reporting(file: &str, no_check: bool, codegen_opts: &codegen::CodegenOptions) -> Result<(String, Option<almide::ir::IrProgram>, Vec<String>), String> {
    try_compile_pending(file, no_check, codegen_opts).map(|(pending, metered, outside)| (pending.generate(), metered, outside))
}

include!("compile_driver_native.rs");

pub(crate) fn check_through_link(file: &str) -> Result<Option<almide::ir::IrProgram>, String> {
    compile_to_linked_ir(file, false, &cli::PhaseTimer::start()).map(|(ir, _)| ir)
}

fn compile_to_linked_ir(file: &str, no_check: bool, t: &cli::PhaseTimer) -> Result<(Option<almide::ir::IrProgram>, Vec<String>), String> {
    compile_to_linked_ir_with_source(file, no_check, t).map(|(ir, outside, _, _, _)| (ir, outside))
}

#[allow(clippy::type_complexity)]
fn compile_to_linked_ir_with_source(file: &str, no_check: bool, t: &cli::PhaseTimer) -> Result<(Option<almide::ir::IrProgram>, Vec<String>, Option<NativeInput>, String, std::collections::HashSet<String>), String> {
    let (mut program, source_text, parse_errors, has_parse_errors, mut resolved, parsed_project, self_versioned) = parse_and_resolve_for_compile(file)?;
    t.lap("parse+resolve");
    let package: std::collections::HashSet<String> = resolved
        .modules
        .iter()
        .map(|(name, ..)| name.clone())
        .filter(|name| resolved.sources.contains_key(name))
        .collect();
    let mut native_input = None;

    let mut ir_program: Option<almide::ir::IrProgram> = None;
    let mut module_irs = std::collections::HashMap::new();
    let mut outside_guarantee = Vec::new();
    if !no_check {
        let parsed = ParsedSource { file, source_text: &source_text, parse_errors: &parse_errors, has_parse_errors };
        let (ir, outside, checker) = typecheck_and_lower_for_compile(parsed, &mut program, &mut resolved, &self_versioned, &mut module_irs)?;
        native_input = ir.as_ref().map(|ir| (ir.clone(), checker));
        (ir_program, outside_guarantee) = (ir, outside);
    }
    t.lap("check+lower");

    let permissions_project = parsed_project;
    optimize_verify_and_link(&mut ir_program, &permissions_project, (file, &source_text))?;
    t.lap("optimize+link");
    Ok((ir_program, outside_guarantee, native_input, source_text, package))
}

pub(crate) fn dependency_capabilities(entry: &str) -> Result<std::collections::HashMap<String, std::collections::BTreeSet<String>>, String> {
    use almide::codegen::pass::NanoPass;
    let (mut program, source_text, parse_errors, has_parse_errors, mut resolved, _proj, self_versioned) = parse_and_resolve_for_compile(entry)?;
    let package_of: std::collections::HashMap<String, String> = resolved.modules.iter()
        .filter_map(|(name, _, pkg, _)| pkg.as_ref().map(|p| (name.clone(), p.name.clone())))
        .collect();
    let parsed = ParsedSource { file: entry, source_text: &source_text, parse_errors: &parse_errors, has_parse_errors };
    let mut module_irs = std::collections::HashMap::new();
    let (ir, _, _) = typecheck_and_lower_for_compile(parsed, &mut program, &mut resolved, &self_versioned, &mut module_irs)?;
    let ir = ir.ok_or("the dependencies did not parse")?;
    let ir = almide::codegen::pass_effect_inference::EffectInferencePass.run(ir, codegen::pass::Target::Rust).program;
    let mut caps: std::collections::HashMap<String, std::collections::BTreeSet<String>> = std::collections::HashMap::new();
    for module in &ir.modules {
        let Some(pkg) = package_of.get(&module.name.to_string()) else { continue };
        let set = caps.entry(pkg.clone()).or_default();
        let own = module.package.map(|p| p.to_string()).unwrap_or_default();
        for func in &module.functions {
            if let Some(fe) = ir.effect_map.functions.get(&format!("{}.{}", module.name, func.name)) {
                set.extend(fe.transitive.iter().map(|e| e.to_string()));
                set.extend(fe.native.keys().filter(|key| **key != own).map(|key| format!("the native code of {}", almide::ir::effect::package_shown(key))));
            }
        }
    }
    Ok(caps)
}

pub(crate) fn codegen_metered(mut ir: almide::ir::IrProgram, codegen_opts: &codegen::CodegenOptions) -> String {
    let opts = codegen::CodegenOptions { meter_in_codegen: true, ..codegen_opts.clone() };
    match codegen::codegen_with(&mut ir, codegen::pass::Target::Rust, &opts) {
        codegen::CodegenOutput::Source(s) => s + &almide_mir::pipeline::native_meter_runtime(),
        codegen::CodegenOutput::Binary(_) => unreachable!(),
    }
}

pub(crate) struct TestRunProgram {
    /// The generated Rust of the whole program.
    pub rs_code: String,
    /// Per file of the batch, in its order: the prefix its tests' paths carry
    /// under the harness's `tests` (`almide_tests_<ident>::almide_rt_<ident>_`:
    /// the file's test module, then the flattened name of a module fn), so
    /// the runner can select and report one file's tests.
    pub test_prefixes: Vec<String>,
}

pub(crate) struct BatchFailure {
    pub message: String,
    pub culprits: Vec<String>,
}

pub(crate) struct PlannedTestFile {
    pub file: String,
    /// Its position in the run: its module is `almide_test_file_<index>`.
    pub index: usize,
}

impl PlannedTestFile {
    fn module(&self) -> String {
        format!("almide_test_file_{}", self.index)
    }
}

pub(crate) struct TestRunContext {
    dep_paths: Vec<(project::PkgId, std::path::PathBuf)>,
    project: Option<project::Project>,
}

impl TestRunContext {
    pub(crate) fn dep_paths(&self) -> &[(project::PkgId, std::path::PathBuf)] {
        &self.dep_paths
    }
}

pub(crate) fn test_run_context(manifest: Option<&std::path::Path>) -> Result<TestRunContext, String> {
    let project = manifest.map(project::governing_manifest);
    let dep_paths = match project {
        Some(ref proj) => {
            project::check_compiler_version(proj)?;
            project_fetch::fetch_all_deps(proj).map_err(|e| e.to_string())?.into_iter().map(|fd| (fd.pkg_id, fd.source_dir)).collect()
        }
        None => vec![],
    };
    Ok(TestRunContext { dep_paths, project })
}

pub(crate) struct TestRunPlan {
    /// The batches; each compiles as one program.
    pub batches: Vec<Vec<PlannedTestFile>>,
    /// Files that are built alone, as before: their own compile reports why.
    pub alone: Vec<String>,
}

pub(crate) fn plan_test_run(ctx: &TestRunContext, files: &[String], module_less_alone: bool) -> TestRunPlan {
    type Owners = std::collections::HashMap<String, std::collections::BTreeSet<String>>;
    let mut batches: Vec<(Owners, Vec<PlannedTestFile>)> = Vec::new();
    let mut alone = Vec::new();
    let facts = |file: &String| -> Option<Owners> {
        let (program, resolved, _) = resolve_test_file(file, &ctx.dep_paths).ok()?;
        if program.decls.iter().any(|d| matches!(d, ast::Decl::Fn { name, scoped, .. } if *scoped || name.as_str() == "main")) {
            return None;
        }
        if module_less_alone && !resolved.sources.keys().any(|m| m != file) {
            return None;
        }
        let mut mine: Owners = Owners::new();
        let mut own = |name: String, owner: &str| {
            mine.entry(name).or_default().insert(owner.to_string());
        };
        for n in declared_names(&program) {
            own(n, file);
        }
        for (name, mod_prog, _, _) in &resolved.modules {
            let owner = resolved.sources.get(name).map_or_else(|| format!("<{name}>"), |(p, _)| p.clone());
            own(format!("module {name}"), &owner);
            for n in declared_names(mod_prog) {
                own(n, &owner);
            }
        }
        Some(mine)
    };
    let threads = std::thread::available_parallelism().map_or(4, |n| n.get()).min(files.len().max(1));
    let chunk = files.len().div_ceil(threads).max(1);
    let all: Vec<Option<Owners>> = std::thread::scope(|s| {
        let handles: Vec<_> = files
            .chunks(chunk)
            .map(|c| {
                let h = std::thread::Builder::new()
                    .stack_size(crate::compiler_stack_size())
                    .spawn_scoped(s, move || c.iter().map(facts).collect::<Vec<_>>())
                    .expect("failed to spawn a test planning thread");
                (c.len(), h)
            })
            .collect();
        handles.into_iter().flat_map(|(n, h)| h.join().unwrap_or_else(|_| vec![None; n])).collect()
    });
    for (index, (file, mine)) in files.iter().zip(all).enumerate() {
        let Some(mine) = mine else {
            alone.push(file.clone());
            continue;
        };
        let fits = |have: &Owners| mine.iter().all(|(n, o)| have.get(n).is_none_or(|h| h.is_subset(o) || o.is_subset(h)));
        let planned = PlannedTestFile { file: file.clone(), index };
        match batches.iter_mut().find(|(have, _)| fits(have)) {
            Some((have, members)) => {
                for (n, o) in mine {
                    let h = have.entry(n).or_default();
                    if o.len() > h.len() {
                        *h = o;
                    }
                }
                members.push(planned);
            }
            None => batches.push((mine, vec![planned])),
        }
    }
    TestRunPlan { batches: batches.into_iter().map(|(_, b)| b).collect(), alone }
}

fn resolve_test_file(
    file: &str,
    dep_paths: &[(project::PkgId, std::path::PathBuf)],
) -> Result<(ast::Program, resolve::ResolvedModules, resolve::SelfVersionedNames), String> {
    let source = almide::source_overlay::read_to_string(file).map_err(|e| format!("{file}: {e}"))?;
    let tokens = lexer::Lexer::tokenize(&source);
    let mut parser = parser::Parser::new(tokens).with_file(file);
    let program = parser.parse().map_err(|e| format!("{file}: {e}"))?;
    if !parser.errors.is_empty() {
        return Err(format!("{file}: parse errors"));
    }
    let mut resolved = resolve::resolve_imports_with_deps(file, &program, dep_paths)?;
    let self_versioned = resolve::include_native_callback_modules(file, dep_paths, &mut resolved)?;
    resolved.sources.insert(file.to_string(), (file.to_string(), source));
    Ok((program, resolved, self_versioned))
}

fn declared_names(program: &ast::Program) -> Vec<String> {
    let mut names = Vec::new();
    for decl in &program.decls {
        match decl {
            ast::Decl::Fn { name, .. } if name.as_str().contains('.') => names.push(name.to_string()),
            ast::Decl::Protocol { name, .. } => names.push(name.to_string()),
            ast::Decl::Type { name, ty, .. } => {
                names.push(name.to_string());
                if let ast::TypeExpr::Variant { cases, .. } = ty {
                    names.extend(cases.iter().map(|c| match c {
                        ast::VariantCase::Unit { name } | ast::VariantCase::Tuple { name, .. } | ast::VariantCase::Record { name, .. } => name.to_string(),
                    }));
                }
            }
            _ => {}
        }
    }
    names
}

pub(crate) fn culprits_in(text: &str, batch: &[PlannedTestFile]) -> Vec<String> {
    use almide_base::names::{fns_module, module_ident, tests_module};
    batch
        .iter()
        .filter(|p| {
            let ident = module_ident(&p.module());
            text.contains(&format!("almide_rt_{ident}_"))
                || text.contains(&format!("{}.rs", fns_module(&ident)))
                || text.contains(&format!("{}.rs", tests_module(&ident)))
        })
        .map(|p| p.file.clone())
        .collect()
}

pub(crate) struct ResolvedBatch(Vec<(ast::Program, resolve::ResolvedModules, resolve::SelfVersionedNames)>);

pub(crate) fn resolve_test_batch(ctx: &TestRunContext, batch: &[PlannedTestFile]) -> Result<ResolvedBatch, String> {
    batch.iter().map(|p| resolve_test_file(&p.file, &ctx.dep_paths)).collect::<Result<_, _>>().map(ResolvedBatch)
}

pub(crate) fn test_batch_inputs(ctx: &TestRunContext, batch: &[PlannedTestFile], resolved: &ResolvedBatch) -> String {
    let sources: std::collections::BTreeMap<&String, &String> =
        resolved.0.iter().flat_map(|(_, r, _)| r.sources.values().map(|(path, source)| (path, source))).collect();
    let mut inputs = format!("{:?}\n{:?}\n", ctx.project, ctx.dep_paths);
    for p in batch {
        inputs.push_str(&format!("{}={}\n", p.index, p.file));
    }
    for (path, source) in sources {
        inputs.push_str(&format!("{path} {}\n{source}\n", source.len()));
    }
    inputs
}

pub(crate) fn compile_test_batch(ctx: &TestRunContext, batch: &[PlannedTestFile], resolved: ResolvedBatch) -> Result<TestRunProgram, BatchFailure> {
    compile_test_batch_inner(ctx, batch, resolved)
}

fn compile_test_batch_inner(plan: &TestRunContext, batch: &[PlannedTestFile], resolved_files: ResolvedBatch) -> Result<TestRunProgram, BatchFailure> {
    let unattributed = |message: String| BatchFailure { message, culprits: vec![] };
    let first = batch.first().map(|p| p.file.clone()).ok_or_else(|| unattributed("no test file".into()))?;
    cli::install_place_guards(&first);
    let mut modules: Vec<(String, ast::Program, Option<project::PkgId>, bool)> = Vec::new();
    let mut loaded: std::collections::HashSet<String> = std::collections::HashSet::new();
    let mut sources = std::collections::HashMap::new();
    let mut self_versioned = resolve::SelfVersionedNames::new();
    let mut test_files = Vec::new();
    for (p, (program, resolved, versioned)) in batch.iter().zip(resolved_files.0) {
        self_versioned.extend(versioned);
        for m in resolved.modules {
            if loaded.insert(m.0.clone()) {
                modules.push(m);
            }
        }
        let mut file_sources = resolved.sources;
        if let Some(own) = file_sources.remove(&p.file) {
            sources.insert(p.module(), own);
        }
        sources.extend(file_sources);
        test_files.push((p.module(), program));
    }
    let mut test_modules = std::collections::HashSet::new();
    let mut test_prefixes = Vec::new();
    for (name, program) in test_files {
        let ident = almide_base::names::module_ident(&name);
        test_prefixes.push(format!("{}::almide_rt_{ident}_", almide_base::names::tests_module(&ident)));
        test_modules.insert(name.clone());
        modules.push((name, program, None, false));
    }
    let mut resolved = resolve::ResolvedModules { modules, sources, test_modules };

    let mut entry = parser::Parser::new(lexer::Lexer::tokenize("")).parse().map_err(|e| unattributed(e.to_string()))?;
    let canon = canonicalize::canonicalize_program(&entry, resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)));
    let mut checker = check::Checker::from_env(canon.env);
    checker.set_source(&first, "");
    checker.diagnostics = canon.diagnostics;
    almide::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    let diagnostics = checker.infer_program(&mut entry);
    let errors: Vec<&diagnostic::Diagnostic> = diagnostics.iter().filter(|d| d.level == diagnostic::Level::Error).collect();
    if !errors.is_empty() {
        let culprits = batch.iter().filter(|p| errors.iter().any(|d| d.file.as_deref() == Some(p.file.as_str()))).map(|p| p.file.clone()).collect();
        return Err(BatchFailure { message: format!("{} error(s) found", errors.len()), culprits });
    }
    register_versioned_module_names(&mut checker, &resolved.modules);
    for (name, versioned) in &self_versioned {
        checker.env.module_versioned_names.insert(almide::intern::sym(name), almide::intern::sym(versioned));
    }
    let mut ir_program = lower_root_program_if_ready(false, &entry, &checker, "", &first);
    let mut module_irs = std::collections::HashMap::new();
    let module_diags = lower_user_modules(&mut checker, &mut resolved, &mut module_irs, &mut ir_program);
    let failing: Vec<&String> = module_diags
        .iter()
        .filter(|(_, _, diags)| diags.iter().any(|d| d.level == diagnostic::Level::Error))
        .map(|(path, _, _)| path)
        .collect();
    if !failing.is_empty() {
        let culprits = batch.iter().filter(|p| failing.iter().any(|f| **f == p.file)).map(|p| p.file.clone()).collect();
        return Err(BatchFailure { message: format!("errors in {} module(s)", failing.len()), culprits });
    }
    let permissions_project = plan.project.clone();
    let native_input = (ir_program.clone().ok_or_else(|| unattributed("the test run did not lower".into()))?, checker);
    optimize_verify_and_link(&mut ir_program, &permissions_project, (&first, "")).map_err(unattributed)?;
    let native_text = cli::native_rust_text(&first);
    let host: HostSource = match &ir_program {
        Some(ir) => host_source(ir, &codegen::CodegenOptions::default(), &native_text),
        None => Box::new(String::new),
    };
    let fs_scope = plan.project.as_ref().and_then(|p| p.fs_scope(true));
    let rs_code = match render_native_tests("", native_text, host, native_input, fs_scope).map_err(unattributed)? {
        TestRender::Rendered(rust) => rust,
        TestRender::Walled(why) => {
            let ir = ir_program.as_mut().ok_or_else(|| unattributed("the test run did not lower".into()))?;
            if almide::ir::runtime_use::uses_metered_prims(ir) {
                return Err(unattributed("a test file uses the deterministic meter".into()));
            }
            note_test_wall("", &why);
            match codegen::codegen_with(ir, codegen::pass::Target::Rust, &codegen::CodegenOptions::default()) {
                codegen::CodegenOutput::Source(s) => s,
                codegen::CodegenOutput::Binary(_) => unreachable!(),
            }
        }
    };
    Ok(TestRunProgram { rs_code, test_prefixes })
}
