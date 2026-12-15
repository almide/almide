
fn discover_self_modules(
    path: &Path,
    prog: &almide_lang::ast::Program,
) -> Vec<(String, almide_lang::ast::Program, bool)> {
    let needs_resolve = prog.imports.iter().any(|d| {
        matches!(d, almide_lang::ast::Decl::Import { path, .. }
            if path.first().map(|s| {
                let s = s.as_str();
                s == "self"
                    || !almide_lang::stdlib_info::is_stdlib_module(s)
                    || almide_lang::stdlib_info::is_bundled_module(s)
            }).unwrap_or(false))
    });
    if !needs_resolve {
        return Vec::new();
    }
    let deps = dep_paths_for(path);
    match almide::resolve::resolve_imports_with_deps(&path.to_string_lossy(), prog, &deps) {
        Ok(resolved) => resolved
            .modules
            .into_iter()
            .map(|(name, p, _pkg, is_self)| (name, p, is_self))
            .collect(),
        Err(_) => Vec::new(),
    }
}

fn user_module_fn_name(module: &str, func: &str) -> String {
    format!("almide_rt_{}_{}", almide_base::names::module_ident(module), func.replace('.', "_"))
}

fn compute_native_ffi_set(ir: &almide_ir::IrProgram) -> HashSet<String> {
    use almide_ir::CallTarget;
    let mut nodes: Vec<(String, &almide_ir::IrFunction, Option<&str>)> = Vec::new();
    for f in &ir.functions {
        nodes.push((f.name.as_str().to_string(), f, None));
    }
    for m in &ir.modules {
        for f in &m.functions {
            let stdlib = almide_lang::stdlib_info::is_any_stdlib(m.name.as_str()).then_some(m.name.as_str());
            nodes.push((user_module_fn_name(m.name.as_str(), f.name.as_str()), f, stdlib));
        }
    }
    let is_native_extern = |f: &almide_ir::IrFunction| {
        f.extern_attrs.iter().any(|a| matches!(a.target.as_str(), "rust" | "rs" | "c"))
    };
    struct Collector<'m> {
        edges: Vec<String>,
        native_call: bool,
        module: Option<&'m str>,
    }
    fn is_native_only_stdlib_call(module: &str, func: &str) -> bool {
        module == "net"
            || module == "unix"
            || module == "zlib"
            || (module == "process"
                && matches!(
                    func,
                    "exec"
                        | "exit"
                        | "run"
                        | "kill"
                        | "env"
                        | "__os_output"
                        | "__os_run"
                        | "__os_start"
                        | "__os_poll"
                        | "__os_wait"
                        | "__os_stop"
                        | "__os_read_new"
                        | "__os_child_pid"
                ))
            || (module == "http"
                && matches!(func, "request" | "serve" | "get_response" | "__request" | "__request_response"))
            || (module == "fs"
                && matches!(
                    func,
                    "read_text_if_exists"
                        | "read_bytes_if_exists"
                        | "read_lines_if_exists"
                        | "create_temp_file"
                        | "create_temp_dir"
                ))
    }
    impl almide_ir::visit::IrVisitor for Collector<'_> {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            use almide_ir::IrExprKind::{Call, TailCall};
            let target = match &e.kind {
                Call { target, .. } | TailCall { target, .. } => Some(target),
                _ => None,
            };
            if let Some(t) = target {
                match t {
                    CallTarget::Named { name } => {
                        if self.module.is_some_and(|m| is_native_only_stdlib_call(m, name.as_str())) {
                            self.native_call = true;
                        }
                        self.edges.push(name.as_str().to_string())
                    }
                    CallTarget::Module { module, func, .. } => {
                        if is_native_only_stdlib_call(module.as_str(), func.as_str()) {
                            self.native_call = true;
                        }
                    }
                    _ => {}
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut native: HashSet<String> = HashSet::new();
    let mut fwd: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for (key, f, module) in &nodes {
        let mut c = Collector { edges: Vec::new(), native_call: false, module: *module };
        almide_ir::visit::IrVisitor::visit_expr(&mut c, &f.body);
        if is_native_extern(f) || c.native_call {
            native.insert(key.clone());
        }
        fwd.insert(key.clone(), c.edges);
    }
    loop {
        let mut changed = false;
        for (caller, callees) in &fwd {
            if native.contains(caller) {
                continue;
            }
            if callees.iter().any(|c| native.contains(c)) {
                native.insert(caller.clone());
                changed = true;
            }
        }
        if !changed {
            break;
        }
    }
    native
}

fn for_each_program_expr_mut(
    ir: &mut almide_ir::IrProgram,
    visit: impl FnMut(&mut almide_ir::IrExpr),
) {
    let main =
        ir.functions.iter_mut().map(|f| &mut f.body).chain(ir.top_lets.iter_mut().map(|tl| &mut tl.value));
    let modules = ir.modules.iter_mut().flat_map(|m| {
        m.functions.iter_mut().map(|f| &mut f.body).chain(m.top_lets.iter_mut().map(|tl| &mut tl.value))
    });
    main.chain(modules).for_each(visit);
}

fn resolve_user_module_calls(ir: &mut almide_ir::IrProgram) {
    use almide_ir::{CallTarget, IrExprKind, IrMutVisitor, walk_expr_mut};
    use almide_lang::intern::sym;
    let user_mods: BTreeMap<String, HashSet<String>> = ir
        .modules
        .iter()
        .map(|m| (m.name.as_str().to_string(), almide_mir::pipeline::linkable_module_fns(m)))
        .filter(|(_, fns): &(String, HashSet<String>)| !fns.is_empty())
        .collect();
    if user_mods.is_empty() {
        return;
    }
    struct Rw<'a> {
        user_mods: &'a BTreeMap<String, HashSet<String>>,
    }
    impl IrMutVisitor for Rw<'_> {
        fn visit_expr_mut(&mut self, e: &mut almide_ir::IrExpr) {
            walk_expr_mut(self, e);
            if let IrExprKind::Call { target, .. } = &mut e.kind {
                if let CallTarget::Module { module, func, .. } = target {
                    let (m, f) = (module.as_str(), func.as_str());
                    if self.user_mods.get(m).is_some_and(|fs| fs.contains(f)) {
                        *target = CallTarget::Named { name: sym(&user_module_fn_name(m, f)) };
                    }
                }
            }
        }
    }
    let mut rw = Rw { user_mods: &user_mods };
    for_each_program_expr_mut(ir, |e| rw.visit_expr_mut(e));
}

fn source_to_ir(path: &Path, source: &str) -> FrontendOutcome {
    let result = catch_unwind(AssertUnwindSafe(|| -> Result<almide_ir::IrProgram, String> {
        let tokens = Lexer::tokenize(source);
        let mut parser = Parser::new(tokens);
        let mut prog = parser.parse().map_err(|e| format!("parse error: {e:?}"))?;
        if !parser.errors.is_empty() {
            return Err(format!("parse errors: {:?}", parser.errors));
        }
        let modules = discover_self_modules(path, &prog);
        let canon = canonicalize::canonicalize_program(
            &prog,
            modules.iter().map(|(n, p, s)| (n.as_str(), p, *s)),
        );
        let mut checker = Checker::from_env(canon.env);
        let diags = checker.infer_program(&mut prog);
        let errors: Vec<_> = diags
            .iter()
            .filter(|d| d.level == almide_frontend::diagnostic::Level::Error)
            .map(|d| d.message.clone())
            .collect();
        if !errors.is_empty() {
            return Err(format!("type errors ({} diag)", errors.len()));
        }
        let mut ir = lower_program(&prog, &checker.env, &checker.type_map);
        for (name, mod_prog, _is_self) in &modules {
            if almide_lang::stdlib_info::is_stdlib_module(name)
                && !almide_lang::stdlib_info::is_bundled_module(name)
            {
                continue;
            }
            let mut mod_prog = mod_prog.clone();
            checker.infer_module(&mut mod_prog, name);
            let self_name = checker.env.self_module_name.map(|s| s.to_string());
            let import_table_name = self_name.as_deref().unwrap_or(name.as_str());
            let (mod_table, _) = almide_frontend::import_table::build_import_table(
                &mod_prog,
                Some(import_table_name),
                &checker.env.user_modules,
            );
            let saved_table = std::mem::replace(&mut checker.env.import_table, mod_table);
            let mod_ir = almide_frontend::lower::lower_module(
                name,
                &mod_prog,
                &checker.env,
                &checker.type_map,
                None,
                None,
            );
            checker.env.import_table = saved_table;
            ir.modules.push(mod_ir);
        }
        resolve_user_module_calls(&mut ir);
        almide_driver::link_ir(&mut ir);
        almide_mir::lower::erase_transparent_newtypes(&mut ir);
        almide_ir::entry_split::split_entry_callbacks(&mut ir);
        almide_mir::lower::fill_record_defaults(&mut ir);
        almide_mir::lower::inline_pure_call_globals(&mut ir);
        almide_mir::lower::inline_small_scalar_fns(&mut ir);
        almide_ir::mut_param::lower_mut_params_move_mode(&mut ir);
        almide_mir::lower::bind_heap_unwrap_or_literal_elems(&mut ir);
        almide_mir::lower::hoist_block_call_args(&mut ir);
        almide_mir::lower::desugar_list_rest_matches(&mut ir);
        almide_mir::lower::discard_effect_main_payload(&mut ir);
        almide_mir::lower::desugar_fn_body_guards(&mut ir);
        almide_mir::lower::lift_stmt_arm_exits(&mut ir);
        almide_mir::lower::normalize_tail_err_raise_ifs(&mut ir);
        almide_mir::lower::desugar_loop_early_returns(&mut ir);
        almide_mir::lower::hoist_spread_call_bases(&mut ir);
        almide_mir::lower::hoist_record_literal_args(&mut ir);
        almide_mir::lower::settle_effect_abi(&mut ir);
        almide_mir::lower::lift_poisoning_continuations(&mut ir);
        almide_mir::lower::install_effect_abi_facts(&ir);
        Ok(ir)
    }));
    match result {
        Ok(Ok(ir)) => FrontendOutcome::Ir(ir),
        Ok(Err(_reason)) => FrontendOutcome::Rejected,
        Err(_) => FrontendOutcome::Panicked,
    }
}

fn count_interp_sites(
    body: &almide_ir::IrExpr,
    linkable: &HashSet<String>,
    registry: &almide_mir::lower::RecordLayouts,
) -> (usize, usize) {
    struct InterpCounter<'a> {
        proven: usize,
        walled: usize,
        linkable: &'a HashSet<String>,
        registry: &'a almide_mir::lower::RecordLayouts,
    }
    impl almide_ir::visit::IrVisitor for InterpCounter<'_> {
        fn visit_expr(&mut self, e: &almide_ir::IrExpr) {
            if let almide_ir::IrExprKind::StringInterp { parts } = &e.kind {
                let desugarable = almide_mir::lower::interp_str_desugarable(parts, self.registry);
                let all_linkable = almide_mir::lower::interp_synthetic_call_names(parts, self.registry)
                    .iter()
                    .all(|n| !n.contains('.') || self.linkable.contains(n));
                if desugarable && all_linkable {
                    self.proven += 1;
                } else {
                    self.walled += 1;
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut c = InterpCounter { proven: 0, walled: 0, linkable, registry };
    almide_ir::visit::IrVisitor::visit_expr(&mut c, body);
    (c.proven, c.walled)
}

fn reason_key(reason: &str) -> String {
    reason
        .split(|c| c == ':' || c == '(' || c == '{')
        .next()
        .unwrap_or(reason)
        .trim()
        .to_string()
}

#[derive(Default)]
struct Tally {
    files: usize,
    frontend_rejected: usize,
    frontend_panicked: usize,
    functions: usize,
    in_profile: usize,
    unsupported: BTreeMap<String, usize>,
    walled_real: usize,
    walled_native_ffi: usize,
    lower_panics: Vec<String>,
    cert_backing_breaches: Vec<String>,
    uncounted_host_calls: Vec<String>,
    cert_poisoned_excluded: usize,
    cert_poisoned_names: Vec<String>,
    caps_verified: usize,
    caps_unverified: usize,

    interp_lowered: usize,
    interp_walled: usize,
    would_wall_callees: BTreeMap<String, usize>,
    forbidden_unwalled: Vec<String>,
}

fn auto_linkable_call_names() -> HashSet<String> {
    let mut s: HashSet<String> = almide_mir::mir_ops::self_host_runtime()
        .iter()
        .flat_map(|(_, entries)| entries.iter().map(|(_, call)| call.to_string()))
        .collect();
    s.insert("print_str".to_string());
    s
}

fn collect_almd(path: &Path, out: &mut Vec<PathBuf>) {
    if path.is_dir() {
        let mut entries: Vec<_> = match std::fs::read_dir(path) {
            Ok(rd) => rd.filter_map(|e| e.ok().map(|e| e.path())).collect(),
            Err(_) => return,
        };
        entries.sort();
        for e in entries {
            collect_almd(&e, out);
        }
    } else if path.extension().is_some_and(|x| x == "almd") {
        out.push(path.to_path_buf());
    }
}

struct FileCtx<'a> {
    file: &'a std::path::Path,
    globals: &'a std::collections::HashMap<almide_ir::VarId, almide_lang::types::Ty>,
    global_inits: &'a std::collections::HashMap<almide_ir::VarId, almide_ir::IrExpr>,
    record_layouts: &'a almide_mir::lower::RecordLayouts,
    variant_layouts: &'a almide_mir::lower::VariantLayouts,
    auto_linkable: &'a HashSet<String>,
    file_fn_names: &'a HashSet<String>,
    native_ffi_set: &'a HashSet<String>,
}
