/// Front half of `run_file`: parse → check → lower → link, returning the
/// linked IR (unit 6's emission gate shares this exact pipeline so the
/// interpreter and the wasm backend judge the SAME IR). The dep-free form —
/// the spine gates and the corpus judge through here.
pub fn lower_to_ir(path: &str, source_text: &str) -> Result<crate::ir::IrProgram, String> {
    lower_to_ir_with_deps(path, source_text, &[])
}

/// The full-front form: external package dependencies resolve through the
/// SAME table the incumbent driver uses (`resolve_imports_with_deps`), and
/// dependency modules lower under their VERSIONED name (`pkg_v0_1_0[...]`)
/// so two major versions of one package coexist without symbol collision —
/// the incumbent's `lower_one_user_module` versioning, replicated here.
pub fn lower_to_ir_with_deps(
    path: &str,
    source_text: &str,
    dep_paths: &[(crate::project::PkgId, std::path::PathBuf)],
) -> Result<crate::ir::IrProgram, String> {
    lower_to_ir_impl(path, source_text, dep_paths, Tests::None)
}

/// The TEST-MODE form (#2179): the same front, with the leg-independent
/// `__test_runner` synthesis (`almide_driver::test_runner`) applied where the
/// incumbent applies it — after module lowering, BEFORE `link_ir`, so the
/// runner `main` is what keeps the promoted test fns alive through DCE. This
/// is what lets `almide test --target wasm` render through the structural leg
/// with the same routing `almide build --target wasm` uses. `mark` signs the
/// runner's lines for the lane, which reads its verdict from them (#5290).
pub fn lower_to_ir_tests_with_deps(
    path: &str,
    source_text: &str,
    dep_paths: &[(crate::project::PkgId, std::path::PathBuf)],
    run_filter: Option<&str>,
    mark: Option<&ProgressMark>,
    judge: Judge<'_>,
) -> Result<crate::ir::IrProgram, String> {
    lower_to_ir_impl(path, source_text, dep_paths, Tests::File(run_filter, mark, judge))
}

use almide_driver::test_progress::ProgressMark;

pub type Judge<'a> = &'a dyn Fn(&crate::ir::IrProgram) -> Result<(), String>;

static LEFT_OUT: std::sync::RwLock<Vec<String>> = std::sync::RwLock::new(Vec::new());

pub fn leave_out(unreached: Vec<String>) {
    *LEFT_OUT.write().unwrap_or_else(|p| p.into_inner()) = unreached;
}

pub fn left_out() -> Vec<String> {
    LEFT_OUT.read().unwrap_or_else(|p| p.into_inner()).clone()
}

fn lower_to_ir_impl(
    path: &str,
    source_text: &str,
    dep_paths: &[(crate::project::PkgId, std::path::PathBuf)],
    tests: Tests<'_>,
) -> Result<crate::ir::IrProgram, String> {
    let program = parse_entry(path, source_text)?;
    let resolved = resolve_modules(path, &program, ModuleSource::Disk { dep_paths })?;
    lower_resolved(path, source_text, program, resolved, tests)
}

fn drop_registered_intrinsic_stubs(name: &str, module: &mut crate::ir::IrModule) {
    if !crate::stdlib::is_stdlib_module(name) && !crate::stdlib::is_bundled_module(name) {
        return;
    }
    let registered = |f: &crate::ir::IrFunction| {
        let surface = format!("{name}.{}", f.name.as_str());
        almide_types::self_host_registry::self_host_runtime()
            .iter()
            .any(|(_, maps)| maps.iter().any(|(_, s)| *s == surface))
    };
    module
        .functions
        .retain(|f| !(matches!(f.body.kind, crate::ir::IrExprKind::Hole) && registered(f)));
}

/// Where the modules an entry program imports come from (#2554).
///
/// The CLI reads them off disk through the project resolver; a consumer
/// that has no filesystem — the browser playground, whose tabs are the
/// project — hands the SAME list the incumbent renderer takes, already
/// parsed: `(module name, program, is_self_import)`, leaves first, with the
/// bundled stdlib modules it needs (`almide_mir::pipeline::bundled_self_modules`
/// resolves those for a single entry) — the resolver's auto-import step does
/// not run on this form.
#[derive(Clone, Copy)]
pub enum ModuleSource<'a> {
    /// Resolve `import` declarations relative to the entry file; external
    /// packages through `dep_paths` (`resolve_imports_with_deps`).
    Disk { dep_paths: &'a [(crate::project::PkgId, std::path::PathBuf)] },
    /// Pre-parsed modules; nothing is read from disk.
    Provided(&'a [(String, crate::ast::Program, bool)]),
    /// The resolution the caller already made for this entry from disk —
    /// [`ModuleSource::Disk`]'s answer, not computed twice (#4458).
    Resolved(&'a crate::resolve::ResolvedModules),
}

pub(crate) fn parse_entry(path: &str, source_text: &str) -> Result<crate::ast::Program, String> {
    let tokens = crate::lexer::Lexer::tokenize(source_text);
    let mut parser = crate::parser::Parser::new(tokens).with_file(path);
    let program = parser.parse().map_err(|e| format!("parse: {e}"))?;
    if !parser.errors.is_empty() {
        return Err(format!("parse errors: {}", parser.errors.len()));
    }
    Ok(program)
}

pub(crate) fn resolve_modules(
    path: &str,
    program: &crate::ast::Program,
    modules: ModuleSource<'_>,
) -> Result<crate::resolve::ResolvedModules, String> {
    match modules {
        ModuleSource::Disk { dep_paths } => crate::resolve::resolve_imports_with_deps(path, program, dep_paths)
            .map_err(|e| format!("resolve: {e}")),
        ModuleSource::Resolved(resolved) => Ok(resolved.clone()),
        ModuleSource::Provided(list) => Ok(crate::resolve::ResolvedModules {
            modules: list.iter().map(|(n, p, s)| (n.clone(), p.clone(), None, *s)).collect(),
            sources: std::collections::HashMap::new(),
            test_modules: Default::default(),
        }),
    }
}

/// The entry program checked and lowered — no module lowering, no test
/// synthesis, no linking. Every call the source spells (UFCS and pipes
/// included) is still the `CallTarget` the checker resolved it to, which is
/// what the stdlib test-coverage ledger reads (tests/stdlib_test_coverage_test.rs).
pub fn lower_entry_unlinked(path: &str, source_text: &str) -> Result<crate::ir::IrProgram, String> {
    let mut program = parse_entry(path, source_text)?;
    let resolved = resolve_modules(path, &program, ModuleSource::Disk { dep_paths: &[] })?;
    check_and_lower_entry(path, source_text, &mut program, &resolved).map(|(_, ir)| ir)
}

fn check_and_lower_entry(
    path: &str,
    source_text: &str,
    program: &mut crate::ast::Program,
    resolved: &crate::resolve::ResolvedModules,
) -> Result<(crate::check::Checker, crate::ir::IrProgram), String> {
    let _leg = crate::lower::place_guard::wasm_leg();
    let canon = crate::canonicalize::canonicalize_program(
        program,
        resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)),
    );
    let mut checker = crate::check::Checker::from_env(canon.env);
    checker.set_source(path, source_text);
    checker.diagnostics = canon.diagnostics;
    crate::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    let diagnostics = checker.infer_program(program);
    let n_errors = diagnostics.iter().filter(|d| d.level == crate::diagnostic::Level::Error).count();
    if n_errors > 0 {
        return Err(format!("type errors: {n_errors}"));
    }

    register_versioned_module_names(&mut checker, &resolved.modules);
    let ir = crate::lower::lower_program(program, &checker.env, &checker.type_map);
    Ok((checker, ir))
}

pub(crate) fn lower_resolved(
    path: &str,
    source_text: &str,
    program: crate::ast::Program,
    resolved: crate::resolve::ResolvedModules,
    tests: Tests<'_>,
) -> Result<crate::ir::IrProgram, String> {
    lower_resolved_as(path, source_text, program, resolved, tests).map(|(ir, _)| ir)
}

pub(crate) enum Tests<'a> {
    None,
    File(Option<&'a str>, Option<&'a ProgressMark>, Judge<'a>),
    Run(Vec<almide_driver::test_runner::TestRunFile>, Option<&'a str>, Option<&'a ProgressMark>, Judge<'a>),
}

/// The wasm test run's one program (#4441): `files` (path, source) each
/// become a module of an empty entry — every module they reach loaded,
/// checked and lowered once — and the runner `main` runs one file's tests per
/// instance (`almide_driver::test_runner::synthesize_test_run_main`).
/// Returns the linked IR and, per file, its lowered and selected test counts.
pub fn lower_test_run_to_ir(
    files: &[(String, String)],
    dep_paths: &[(crate::project::PkgId, std::path::PathBuf)],
    run_filter: Option<&str>,
    mark: Option<&ProgressMark>,
    judge: Judge<'_>,
) -> Result<(crate::ir::IrProgram, Vec<(usize, usize)>), String> {
    let first = files.first().map(|(p, _)| p.clone()).ok_or("no test file")?;
    let mut modules: Vec<(String, crate::ast::Program, Option<crate::project::PkgId>, bool)> = Vec::new();
    let mut loaded = std::collections::HashSet::new();
    let mut sources = std::collections::HashMap::new();
    let mut run_files = Vec::new();
    let mut test_programs = Vec::new();
    for (k, (path, source)) in files.iter().enumerate() {
        let program = parse_entry(path, source)?;
        let resolved = resolve_modules(path, &program, ModuleSource::Disk { dep_paths })?;
        let module = format!("almide_test_file_{k}");
        let reached = resolved.modules.iter().map(|(n, ..)| crate::intern::sym(n)).collect();
        for m in resolved.modules {
            if loaded.insert(m.0.clone()) {
                modules.push(m);
            }
        }
        sources.extend(resolved.sources);
        sources.insert(module.clone(), (path.clone(), source.clone()));
        run_files.push(almide_driver::test_runner::TestRunFile { module: crate::intern::sym(&module), reached });
        test_programs.push((module, program));
    }
    let mut test_modules = std::collections::HashSet::new();
    for (name, program) in test_programs {
        test_modules.insert(name.clone());
        modules.push((name, program, None, false));
    }
    let resolved = crate::resolve::ResolvedModules { modules, sources, test_modules };
    let entry = parse_entry(&first, "")?;
    lower_resolved_as(&first, "", entry, resolved, Tests::Run(run_files, run_filter, mark, judge))
}

fn lower_resolved_as(
    path: &str,
    source_text: &str,
    mut program: crate::ast::Program,
    mut resolved: crate::resolve::ResolvedModules,
    tests: Tests<'_>,
) -> Result<(crate::ir::IrProgram, Vec<(usize, usize)>), String> {
    let _leg = crate::lower::place_guard::wasm_leg();
    let (mut checker, mut ir) = check_and_lower_entry(path, source_text, &mut program, &resolved)?;
    if matches!(tests, Tests::None) {
        let left_out = left_out();
        ir.functions.retain(|f| !left_out.iter().any(|name| name == f.name.as_str()));
    }
    let sources = std::mem::take(&mut resolved.sources);
    let mut module_diags = Vec::new();
    for (name, mod_prog, pkg_id, _) in &mut resolved.modules {
        if crate::stdlib::is_stdlib_module(name) && !crate::stdlib::is_bundled_module(name) {
            continue;
        }
        let has_bridge_surface = mod_prog.decls.iter().any(|d| {
            matches!(d, crate::ast::Decl::Fn { body: None, extern_attrs, .. } if extern_attrs.is_empty())
        });
        if has_bridge_surface {
            continue;
        }
        let saved_self = checker.env.self_module_name;
        if let Some(pid) = pkg_id.as_ref() {
            checker.env.self_module_name = Some(crate::intern::sym(&pid.name));
        }
        infer_module_capturing(&mut checker, name, mod_prog, &sources, &mut module_diags);
        let versioned = versioned_module_name(name, pkg_id.as_ref());
        let self_name = checker.env.self_module_name.map(|s| s.to_string());
        let import_table_name = self_name.as_deref().unwrap_or(name);
        let (mod_table, _) = crate::import_table::build_import_table(mod_prog, Some(import_table_name), &checker.env.user_modules);
        let saved_table = std::mem::replace(&mut checker.env.import_table, mod_table);
        let mut mod_ir_module = if resolved.test_modules.contains(name.as_str()) {
            crate::lower::lower_test_module(name, mod_prog, &checker.env, &checker.type_map)
        } else {
            let package = pkg_id.as_ref().map(|pid| pid.mod_name());
            crate::lower::lower_module(name, mod_prog, &checker.env, &checker.type_map, versioned, package)
        };
        checker.env.import_table = saved_table;
        checker.env.self_module_name = saved_self;
        drop_registered_intrinsic_stubs(name, &mut mod_ir_module);
        ir.modules.push(mod_ir_module);
    }
    let package: std::collections::HashSet<String> = resolved
        .modules
        .iter()
        .map(|(name, ..)| name.clone())
        .filter(|name| sources.contains_key(name))
        .collect();
    almide_wasm::package_keys::rekey_package_modules(&mut ir, &package);
    let refused = crate::effect_value_gate::effect_value_diagnostics(&ir, path);
    if !refused.is_empty() {
        let text: Vec<String> = refused.iter().map(|d| crate::diagnostic_render::display_with_source(d, source_text).to_string()).collect();
        return Err(text.join("\n"));
    }
    if let Tests::File(_, _, judge) | Tests::Run(_, _, _, judge) = &tests {
        judge(&ir)?;
    }
    let mut counts = Vec::new();
    match tests {
        Tests::None => {}
        Tests::File(run_filter, mark, _) => {
            almide_driver::test_runner::desugar_test_asserts(&mut ir);
            almide_driver::test_runner::synthesize_test_runner_main_spaced(&mut ir, run_filter, mark)
                .map_err(|e| format!("tests: {e}"))?;
        }
        Tests::Run(mut files, run_filter, mark, _) => {
            almide_driver::test_runner::desugar_module_test_asserts(&mut ir);
            for f in &mut files {
                if let Some(m) = ir.modules.iter().find(|m| almide_wasm::package_keys::display_key(m.name.as_str()) == f.module.as_str()) {
                    f.module = m.name;
                }
                f.reached = f
                    .reached
                    .iter()
                    .filter_map(|r| ir.modules.iter().find(|m| almide_wasm::package_keys::display_key(m.name.as_str()) == r.as_str()).map(|m| m.name))
                    .collect();
            }
            counts = almide_driver::test_runner::synthesize_test_run_main(&mut ir, &files, run_filter, mark).map_err(|e| format!("tests: {e}"))?;
        }
    }
    almide_wasm::fan_requests::overlap(&mut ir, crate::codegen::pass_fan_lowering::orders_a_fan);
    link_self_host(&mut ir, &mut checker, &sources);
    almide_driver::link_ir(&mut ir);
    if let Some(d) = almide_driver::budget_refusal() {
        return Err(crate::diagnostic_render::display_with_source(&d, source_text).to_string());
    }
    crate::ir::entry_split::split_entry_callbacks(&mut ir);
    almide_mir::lower::inline_small_scalar_fns(&mut ir);
    crate::ir::mut_param::lower_mut_params_move_mode(&mut ir);
    almide_wasm::cells::rebind_cell_params(&mut ir);
    let unbounded = crate::lower::place_guard::take_errors();
    if !unbounded.is_empty() {
        return Err(format!("{} place(s) the build cannot bound:\n  {}", unbounded.len(), unbounded.join("\n  ")));
    }
    Ok((ir, counts))
}

fn link_self_host(
    ir: &mut crate::ir::IrProgram,
    checker: &mut crate::check::Checker,
    sources: &std::collections::HashMap<String, (String, String)>,
) {
    use std::collections::{HashMap, HashSet};

    let mut registry: HashMap<&'static str, &'static str> = HashMap::new();
    let mut impls: HashMap<&'static str, (&'static str, &'static str)> = HashMap::new();
    for (src, maps) in almide_types::self_host_registry::self_host_runtime() {
        for (impl_fn, surface) in *maps {
            registry.insert(*surface, *src);
            impls.insert(*surface, (*src, *impl_fn));
        }
    }

    fn ty_float_free(t: &crate::types::Ty) -> bool {
        use crate::types::Ty;
        match t {
            Ty::Int | Ty::Bool | Ty::String | Ty::Unit => true,
            Ty::Applied(_, args) => args.iter().all(ty_float_free),
            _ => false,
        }
    }

    fn demand_declared_reprs(t: &crate::types::Ty, out: &mut HashSet<String>) {
        if let crate::types::Ty::Named(name, _) = t
            && let Some(surface) = almide_types::stdlib_info::runtime_backed_repr_surface(name.as_str())
        {
            out.insert(surface);
        }
        for c in t.children() {
            demand_declared_reprs(c, out);
        }
    }

    fn demand_requirement(key: &str, out: &mut HashSet<String>) {
        let Some((_, method)) = key.split_once('.') else { return };
        for r in crate::canonicalize::protocols::builtin_conformance_requirements() {
            if r.requirement == method {
                out.insert(format!("{}.{}", r.module, r.function));
            }
        }
    }

    fn scan_node(e: &crate::ir::IrExpr, out: &mut HashSet<String>) {
        demand_declared_reprs(&e.ty, out);
        match &e.kind {
            crate::ir::IrExprKind::Call { target, args, .. }
            | crate::ir::IrExprKind::TailCall { target, args, .. } => {
                match target {
                    crate::ir::CallTarget::Module { module, func, .. } => {
                        if (module.as_str() == "json" && func.as_str() == "stringify")
                            || (module.as_str() == "value" && func.as_str() == "__stringify")
                        {
                            out.insert("float.to_string".to_string());
                        }
                        if module.as_str() == "testing" && func.as_str() == "assert_contains" {
                            out.insert("string.contains".to_string());
                        }
                        out.insert(format!("{}.{}", module.as_str(), func.as_str()));
                    }
                    crate::ir::CallTarget::Named { name }
                        if matches!(name.as_str(), "println" | "print" | "eprintln")
                            && args.iter().any(|a| !ty_float_free(&a.ty)) =>
                    {
                        out.insert("float.to_string_compound".to_string());
                        out.insert("float32.to_string_compound".to_string());
                    }
                    crate::ir::CallTarget::Named { name } if name.as_str().starts_with("__") => {
                        out.insert(name.as_str().to_string());
                    }
                    crate::ir::CallTarget::Named { name } if name.as_str().contains('.') => {
                        demand_requirement(name.as_str(), out);
                    }
                    crate::ir::CallTarget::Method { method, .. } if method.as_str().contains('.') => {
                        demand_requirement(method.as_str(), out);
                    }
                    _ => {}
                }
            }
            crate::ir::IrExprKind::BinOp { op: crate::ir::BinOp::PowFloat, .. } => {
                out.insert("math.__fpow".to_string());
            }
            crate::ir::IrExprKind::BinOp { op: crate::ir::BinOp::ModFloat, .. } => {
                out.insert("float.fmod".to_string());
            }
            crate::ir::IrExprKind::StringInterp { parts } => {
                for p in parts {
                    if let crate::ir::IrStringPart::Expr { expr } = p
                        && !ty_float_free(&expr.ty)
                    {
                        out.insert("float.to_string_compound".to_string());
                        out.insert("float32.to_string_compound".to_string());
                    }
                }
            }
            _ => {}
        }
    }
    struct BodyScan<'a> {
        module: Option<&'a str>,
        keys: HashSet<String>,
        refs: HashSet<String>,
        err_float: bool,
    }
    struct BodyWalk<'s, 'a> {
        s: &'s mut BodyScan<'a>,
    }
    impl almide_ir::visit::IrVisitor for BodyWalk<'_, '_> {
        fn visit_expr(&mut self, e: &crate::ir::IrExpr) {
            scan_body_node(e, self.s);
            almide_ir::visit::walk_expr(self, e);
        }
    }
    fn scan_body_node(e: &crate::ir::IrExpr, s: &mut BodyScan<'_>) {
        use crate::ir::{CallTarget, IrExprKind};
        scan_node(e, &mut s.keys);
        s.err_float |= matches!(
            &e.ty,
            crate::types::Ty::Applied(crate::types::TypeConstructorId::Result, a)
                if a.len() == 2 && !ty_float_free(&a[1]) && !a[1].is_unresolved()
        );
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, .. }
                if !name.as_str().contains('.') =>
            {
                if let Some(m) = s.module {
                    s.keys.insert(format!("{m}.{}", name.as_str()));
                }
                s.refs.insert(name.as_str().to_string());
            }
            IrExprKind::Call { target: CallTarget::Method { method, .. }, .. }
            | IrExprKind::TailCall { target: CallTarget::Method { method, .. }, .. } => {
                s.refs.insert(method.as_str().to_string());
            }
            IrExprKind::FnRef { name } => {
                s.refs.insert(name.as_str().to_string());
                if let Some(m) = s.module.filter(|_| !name.as_str().contains('.')) {
                    s.refs.insert(format!("{m}.{}", name.as_str()));
                }
            }
            _ => {}
        }
    }
    fn scan_program(
        ir: &crate::ir::IrProgram,
        impls: &HashMap<&'static str, (&'static str, &'static str)>,
        loaded: &HashMap<&'static str, String>,
        out: &mut HashSet<String>,
    ) {
        let library = |m: &str| m.starts_with("__selfhost_") || crate::stdlib::is_bundled_module(m);
        let mut by_key: HashMap<String, (usize, usize)> = HashMap::new();
        let mut by_name: HashMap<&str, Vec<(usize, usize)>> = HashMap::new();
        let mut work: Vec<(usize, usize)> = Vec::new();
        for (mi, m) in ir.modules.iter().enumerate() {
            for (fi, f) in m.functions.iter().enumerate() {
                by_key.insert(format!("{}.{}", m.name.as_str(), f.name.as_str()), (mi, fi));
                by_name.entry(f.name.as_str()).or_default().push((mi, fi));
                if !library(m.name.as_str()) {
                    work.push((mi, fi));
                }
            }
        }
        let mut err_float = false;
        let mut absorb = |s: BodyScan<'_>, work: &mut Vec<(usize, usize)>, out: &mut HashSet<String>| {
            err_float |= s.err_float;
            for k in s.keys.iter().chain(s.refs.iter()) {
                work.extend(by_key.get(k).copied());
                if let Some((src, impl_fn)) = impls.get(k.as_str())
                    && let Some(module) = loaded.get(src)
                {
                    work.extend(by_key.get(&format!("{module}.{impl_fn}")).copied());
                }
            }
            let mut helper_demands = Vec::new();
            for (surface, helper) in almide_wasm::VALUE_SELFHOST_HELPERS {
                if !s.keys.contains(*surface) {
                    continue;
                }
                helper_demands.push(almide_wasm::VALUE_HELPER_ANCHOR.to_string());
                if let Some((src, _)) = impls.get(almide_wasm::VALUE_HELPER_ANCHOR)
                    && let Some(module) = loaded.get(src)
                {
                    work.extend(by_key.get(&format!("{module}.{helper}")).copied());
                }
            }
            out.extend(helper_demands);
            for r in &s.refs {
                let bare = r.rsplit('.').next().unwrap_or(r);
                work.extend(by_name.get(bare).into_iter().flatten().copied());
            }
            for k in s.keys.iter().filter(|k| !k.contains('.')) {
                work.extend(by_name.get(k.as_str()).into_iter().flatten().copied());
            }
            out.extend(s.keys);
        };
        let scan = |e: &crate::ir::IrExpr, module: Option<&str>| {
            let mut s = BodyScan { module, keys: HashSet::new(), refs: HashSet::new(), err_float: false };
            almide_ir::visit::IrVisitor::visit_expr(&mut BodyWalk { s: &mut s }, e);
            BodyScan { module: None, keys: s.keys, refs: s.refs, err_float: s.err_float }
        };
        for f in &ir.functions {
            absorb(scan(&f.body, None), &mut work, out);
        }
        for tl in &ir.top_lets {
            absorb(scan(&tl.value, None), &mut work, out);
        }
        for m in &ir.modules {
            for tl in &m.top_lets {
                absorb(scan(&tl.value, Some(m.name.as_str())), &mut work, out);
            }
        }
        let mut seen: HashSet<(usize, usize)> = HashSet::new();
        while let Some((mi, fi)) = work.pop() {
            if !seen.insert((mi, fi)) {
                continue;
            }
            let m = &ir.modules[mi];
            absorb(scan(&m.functions[fi].body, Some(m.name.as_str())), &mut work, out);
        }
        if err_float {
            out.insert("float.to_string_compound".to_string());
            out.insert("float32.to_string_compound".to_string());
        }
    }

    fn mentioned_surfaces(ir: &crate::ir::IrProgram, only: Option<&HashSet<String>>, out: &mut HashSet<String>) {
        use almide_ir::visit::{walk_expr, IrVisitor};
        struct Mentions<'a> {
            module: Option<&'a str>,
            out: &'a mut HashSet<String>,
        }
        impl IrVisitor for Mentions<'_> {
            fn visit_expr(&mut self, e: &crate::ir::IrExpr) {
                use crate::ir::{CallTarget, IrExprKind};
                scan_node(e, self.out);
                if let crate::types::Ty::Applied(crate::types::TypeConstructorId::Result, a) = &e.ty
                    && a.len() == 2
                    && !ty_float_free(&a[1])
                    && !a[1].is_unresolved()
                {
                    self.out.insert("float.to_string_compound".to_string());
                    self.out.insert("float32.to_string_compound".to_string());
                }
                if let (Some(m), IrExprKind::Call { target: CallTarget::Named { name }, .. } | IrExprKind::TailCall { target: CallTarget::Named { name }, .. }) =
                    (self.module, &e.kind)
                    && !name.as_str().contains('.')
                {
                    self.out.insert(format!("{m}.{}", name.as_str()));
                }
                walk_expr(self, e);
            }
        }
        let mut walk = |module: Option<&str>, e: &crate::ir::IrExpr| Mentions { module, out: &mut *out }.visit_expr(e);
        if only.is_none() {
            for f in &ir.functions {
                walk(None, &f.body);
            }
            for tl in &ir.top_lets {
                walk(None, &tl.value);
            }
        }
        for m in ir.modules.iter().filter(|m| only.is_none_or(|o| o.contains(m.name.as_str()))) {
            for f in &m.functions {
                walk(Some(m.name.as_str()), &f.body);
            }
            for tl in &m.top_lets {
                walk(Some(m.name.as_str()), &tl.value);
            }
        }
    }

    let mut by_src: HashMap<*const u8, Vec<(&'static str, &'static str)>> = HashMap::new();
    for (surface, (src, impl_fn)) in &impls {
        by_src.entry(src.as_ptr()).or_default().push((*surface, *impl_fn));
    }
    let mut loaded: HashMap<&'static str, String> = HashMap::new();
    let mut linked_fns: HashMap<&'static str, HashSet<String>> = HashMap::new();
    let keep_whole = almide_base::env::keep_bundled_fns();
    let mut module_diags = Vec::new();
    let mut tried: HashSet<String> = HashSet::new();
    let spelled_only_modules: HashSet<&'static str> = crate::canonicalize::protocols::BUILTIN_PROTOCOLS
        .iter()
        .flat_map(|p| p.conformers.iter())
        .filter(|ty| almide_frontend::bundled_reach::value_needs_spelling(ty))
        .filter_map(|ty| ty.stdlib_module())
        .collect();
    let requirement_keys: HashSet<String> = crate::canonicalize::protocols::builtin_conformance_requirements()
        .into_iter()
        .filter(|r| spelled_only_modules.contains(r.module))
        .map(|r| format!("{}.{}", r.module, r.function))
        .collect();
    let imply = |keys: &mut HashSet<String>| {
        for (lowered, resolved) in almide_wasm::EMITTER_IMPLIED_SURFACES {
            if keys.contains(*lowered) {
                keys.insert(resolved.to_string());
            }
        }
    };
    let mut mentioned: HashSet<String> = HashSet::new();
    let mut fresh: Option<HashSet<String>> = None;
    loop {
        let mut needed = HashSet::new();
        scan_program(ir, &impls, &loaded, &mut needed);
        imply(&mut needed);
        if almide_base::env::flag("ALMIDE_LINK_ALL_SELF_HOST") {
            needed.extend(registry.keys().map(|k| k.to_string()));
        }
        let mut needed: Vec<String> = needed.into_iter().collect();
        needed.sort();
        if almide_base::env::flag("ALMIDE_DBG_LINK") {
            for n in &needed {
                crate::err(&format!("[link] demand {} -> {}", n, registry.get(n.as_str()).map(|_| "registered").unwrap_or("UNREGISTERED")));
            }
        }
        let mut grew = false;
        let mut missing: Vec<(String, HashSet<String>)> = Vec::new();
        for surface in &needed {
            if registry.contains_key(surface.as_str()) {
                continue;
            }
            let Some((module, func)) = surface.split_once('.') else { continue };
            if !crate::stdlib::is_bundled_module(module) {
                continue;
            }
            let present = ir.modules.iter().find(|m| m.name.as_str() == module);
            let has_fn = present.is_some_and(|m| m.functions.iter().any(|f| f.name.as_str() == func));
            let dispatch_only = !keep_whole && present.is_none() && requirement_keys.contains(surface.as_str());
            if has_fn || dispatch_only || !tried.insert(surface.clone()) {
                continue;
            }
            match missing.iter_mut().find(|(m, _)| m == module) {
                Some((_, fs)) => {
                    fs.insert(func.to_string());
                }
                None => missing.push((module.to_string(), HashSet::from([func.to_string()]))),
            }
        }
        for (module, funcs) in missing {
            let module = module.as_str();
            let present = ir.modules.iter().position(|m| m.name.as_str() == module);
            let Some(src) = almide_types::stdlib_info::bundled_source(module) else { continue };
            let Some(whole) = almide_lang::parse_cached(src) else { continue };
            let has_bridge_surface = whole.decls.iter().any(|d| {
                matches!(d, crate::ast::Decl::Fn { body: None, extern_attrs, .. } if extern_attrs.is_empty())
            });
            if has_bridge_surface {
                continue;
            }
            let mut roots = funcs;
            match present {
                Some(i) => roots.extend(ir.modules[i].functions.iter().map(|f| f.name.to_string())),
                None => roots.extend(almide_frontend::bundled_reach::compiler_called_fns(module, whole)),
            }
            let keep = almide_frontend::bundled_reach::reach_within(module, whole, &roots);
            let mut mod_prog = whole.clone_retaining(|d| match d {
                crate::ast::Decl::Fn { name, .. } => keep.contains(name.as_str()),
                _ => true,
            });
            infer_module_capturing(checker, module, &mut mod_prog, sources, &mut module_diags);
            let (mod_table, _) =
                crate::import_table::build_import_table(&mod_prog, Some(module), &checker.env.user_modules);
            let saved_table = std::mem::replace(&mut checker.env.import_table, mod_table);
            let mut mod_ir = crate::lower::lower_module(module, &mod_prog, &checker.env, &checker.type_map, None, None);
            checker.env.import_table = saved_table;
            drop_registered_intrinsic_stubs(module, &mut mod_ir);
            if let Some(f) = fresh.as_mut() {
                f.insert(module.to_string());
            }
            match present {
                Some(i) => ir.modules[i] = mod_ir,
                None => ir.modules.push(mod_ir),
            }
            grew = true;
        }
        mentioned_surfaces(ir, fresh.as_ref(), &mut mentioned);
        imply(&mut mentioned);
        fresh = Some(HashSet::new());
        let mut order: Vec<&'static str> = Vec::new();
        let mut emitter_own: Vec<String> = almide_wasm::EMITTER_IMPLIED_SURFACES
            .iter()
            .map(|(_, resolved)| resolved.to_string())
            .filter(|s| mentioned.contains(s) && !needed.contains(s))
            .collect();
        emitter_own.sort();
        emitter_own.dedup();
        for surface in needed.iter().chain(emitter_own.iter()) {
            if let Some(&(src, _)) = impls.get(surface.as_str())
                && !order.iter().any(|s| std::ptr::eq(*s, src))
            {
                order.push(src);
            }
        }
        let mut earlier: Vec<(&'static str, &String)> =
            loaded.iter().filter(|(s, _)| !order.iter().any(|o| std::ptr::eq(*o, **s))).map(|(s, n)| (*s, n)).collect();
        earlier.sort_by(|a, b| a.1.cmp(b.1));
        order.extend(earlier.into_iter().map(|(s, _)| s));
        let mut wanted: HashSet<String> = mentioned.clone();
        wanted.extend(needed.iter().cloned());
        let demanded: Vec<(&'static str, HashSet<String>)> = order
            .into_iter()
            .map(|src| {
                let mut roots = linked_fns.get(src).cloned().unwrap_or_default();
                for (surface, impl_fn) in by_src.get(&src.as_ptr()).into_iter().flatten() {
                    if !wanted.contains(*surface) {
                        continue;
                    }
                    if keep_whole || almide_wasm::registry_impl_admitted(impl_fn) {
                        roots.insert(impl_fn.to_string());
                    }
                    if *surface == almide_wasm::VALUE_HELPER_ANCHOR {
                        roots.extend(almide_wasm::VALUE_SELFHOST_HELPERS.iter().map(|(_, h)| h.to_string()));
                    }
                }
                (src, roots)
            })
            .collect();
        for (src, mut roots) in demanded {
            let present = loaded.get(src).cloned();
            if present.is_some() && roots.iter().all(|f| linked_fns.get(src).is_some_and(|l| l.contains(f))) {
                continue;
            }
            if present.is_none() && roots.is_empty() {
                continue;
            }
            let name = present.unwrap_or_else(|| format!("__selfhost_{}", loaded.len() + 1));
            loaded.insert(src, name.clone());
            let Some(whole) = almide_lang::parse_cached(src) else { continue };
            let bodyless = whole.decls.iter().any(|d| matches!(d, crate::ast::Decl::Fn { body: None, .. }));
            if bodyless {
                continue;
            }
            roots.extend(whole.decls.iter().filter_map(|d| match d {
                crate::ast::Decl::Fn { name, .. } if name.as_str().contains('.') => Some(name.to_string()),
                _ => None,
            }));
            let keep = almide_frontend::bundled_reach::reach_within("", whole, &roots);
            if linked_fns.get(src) == Some(&keep) {
                continue;
            }
            let mut mod_prog = whole.clone_retaining(|d| match d {
                crate::ast::Decl::Fn { name, .. } => keep.contains(name.as_str()),
                _ => true,
            });
            if almide_base::env::flag("ALMIDE_DBG_LINK") {
                let mut fns: Vec<&String> = keep.iter().collect();
                fns.sort();
                crate::err(&format!("[link] {name} carries {fns:?}"));
            }
            linked_fns.insert(src, keep);
            infer_module_capturing(
                checker,
                &name,
                &mut mod_prog,
                sources,
                &mut module_diags,
            );
            let (mod_table, _) = crate::import_table::build_import_table(
                &mod_prog,
                Some(&name),
                &checker.env.user_modules,
            );
            let saved_table =
                std::mem::replace(&mut checker.env.import_table, mod_table);
            let mod_ir = crate::lower::lower_module(
                &name,
                &mod_prog,
                &checker.env,
                &checker.type_map,
                None,
                None,
            );
            checker.env.import_table = saved_table;
            if let Some(f) = fresh.as_mut() {
                f.insert(name.clone());
            }
            match ir.modules.iter().position(|m| m.name.as_str() == name) {
                Some(i) => ir.modules[i] = mod_ir,
                None => ir.modules.push(mod_ir),
            }
            grew = true;
        }
        if !grew {
            break;
        }
    }
}

/// The name a resolved module lowers under: a dependency module's
/// `pkg_id`-derived versioned name (`<pkg mod_name><suffix>` for a
/// submodule), `None` for a project-local module, which keeps its bare name.
pub fn versioned_module_name(name: &str, pkg_id: Option<&crate::project::PkgId>) -> Option<String> {
    pkg_id.map(|pid| {
        let base = pid.mod_name();
        match name.strip_prefix(&pid.name) {
            Some(suffix) => format!("{base}{suffix}"),
            None => base,
        }
    })
}

/// Register every resolved module's versioned name before ANY program is
/// lowered — the entry's (and each module's) `mod.NAME` use-site resolves its
/// origin through this table (`module_top_let_var`). The one copy every
/// driver calls: the native driver, both incumbent wasm paths and this leg.
pub fn register_versioned_module_names(
    checker: &mut crate::check::Checker,
    modules: &[(String, crate::ast::Program, Option<crate::project::PkgId>, bool)],
) {
    for (name, _, pkg_id, _) in modules {
        if let Some(v) = versioned_module_name(name, pkg_id.as_ref()) {
            checker.env.module_versioned_names.insert(crate::intern::sym(name), crate::intern::sym(&v));
        }
    }
}

/// One checker pass over a module with diagnostics captured against the
/// module's OWN source (not the entry file's). The single copy — the
/// compile driver and almide-spine's s3 both delegate here.
pub fn infer_module_capturing(
    checker: &mut crate::check::Checker,
    name: &str,
    mod_prog: &mut crate::ast::Program,
    sources: &std::collections::HashMap<String, (String, String)>,
    out: &mut Vec<(String, String, Vec<crate::diagnostic::Diagnostic>)>,
) {
    let Some((path, text)) = sources.get(name) else {
        let before = checker.diagnostics.len();
        check_bundled_module(checker, name, mod_prog);
        let file = format!("<bundled stdlib>/{name}.almd");
        let faults: Vec<crate::diagnostic::Diagnostic> = checker.diagnostics[before..]
            .iter()
            .filter(|d| bundled_fault(d))
            .map(|d| crate::diagnostic::Diagnostic { file: Some(file.clone()), ..d.clone() })
            .collect();
        if !faults.is_empty() {
            let text = crate::stdlib_info::bundled_source(name).unwrap_or("");
            out.push((file, text.to_string(), faults));
        }
        return;
    };
    let saved_file = checker.source_file.clone();
    let saved_text = checker.source_text.clone();
    let before = checker.diagnostics.len();
    checker.set_source(path, text);
    checker.infer_module(mod_prog, name);
    let produced: Vec<crate::diagnostic::Diagnostic> = checker.diagnostics[before..].to_vec();
    checker.source_file = saved_file;
    checker.source_text = saved_text;
    if !produced.is_empty() {
        out.push((path.clone(), text.clone(), produced));
    }
}

pub fn check_bundled_module(checker: &mut crate::check::Checker, name: &str, mod_prog: &mut crate::ast::Program) {
    bundled_self_import(name, mod_prog);
    let saved_bundled = checker.in_bundled_module;
    checker.in_bundled_module = true;
    checker.infer_module(mod_prog, name);
    checker.in_bundled_module = saved_bundled;
}

/// The errors a bundled module may not have. E132–E137 are the rules that
/// keep a `Buf` with one owner and `Bytes` unwritten (#5509): the stdlib holds
/// to them as user code does, since the code after the checker trusts them.
pub fn bundled_fault(d: &crate::diagnostic::Diagnostic) -> bool {
    d.level == crate::diagnostic::Level::Error
        && matches!(d.code, Some("E002" | "E003" | "E006" | "E029" | "E132" | "E133" | "E134" | "E135" | "E136" | "E137"))
}

fn bundled_self_import(name: &str, prog: &mut crate::ast::Program) {
    if !crate::stdlib_info::is_bundled_module(name) {
        return;
    }
    if name.contains('.') {
        return;
    }
    let own = |d: &crate::ast::Decl| match d {
        crate::ast::Decl::Import { path, alias: None, .. } => path.as_slice() == [crate::intern::sym(name)],
        _ => false,
    };
    if prog.imports.iter().any(own) {
        return;
    }
    prog.imports.push(crate::ast::Decl::Import {
        path: vec![crate::intern::sym(name)],
        names: None,
        alias: None,
        span: None,
    });
}
