use crate::{parse_file, canonicalize, check, diagnostic, resolve, project, project_fetch, err};

pub(super) fn lower_wasm_modules(
    checker: &mut check::Checker,
    resolved: &mut resolve::ResolvedModules,
    ir_program: &mut almide::ir::IrProgram,
) -> Vec<(String, String, Vec<crate::diagnostic::Diagnostic>)> {
    let mut module_diags = Vec::new();
    let sources = std::mem::take(&mut resolved.sources);
    for module in &mut resolved.modules {
        lower_one_wasm_module(checker, module, ir_program, &sources, &mut module_diags);
    }
    resolved.sources = sources;
    module_diags
}

fn lower_one_wasm_module(
    checker: &mut check::Checker,
    module: &mut (String, almide::ast::Program, Option<project::PkgId>, bool),
    ir_program: &mut almide::ir::IrProgram,
    sources: &std::collections::HashMap<String, (String, String)>,
    module_diags: &mut Vec<(String, String, Vec<crate::diagnostic::Diagnostic>)>,
) {
    let (name, mod_prog, pkg_id, _) = module;
    if almide::stdlib::is_stdlib_module(name) && !almide::stdlib::is_bundled_module(name) { return; }
    let saved_self = checker.env.self_module_name;
    if let Some(pid) = pkg_id.as_ref() {
        checker.env.self_module_name = Some(almide::intern::sym(&pid.name));
    }
    crate::compile_driver::infer_module_capturing(checker, name, mod_prog, sources, module_diags);
    let versioned = pkg_id.as_ref().map(|pid| {
        let base = pid.mod_name();
        if let Some(suffix) = name.strip_prefix(&pid.name) {
            format!("{}{}", base, suffix)
        } else {
            base
        }
    });
    if let Some(ref v) = versioned {
        checker.env.module_versioned_names.insert(almide::intern::sym(name), almide::intern::sym(v));
    }
    let self_name = checker.env.self_module_name.map(|s| s.to_string());
    let import_table_name = self_name.as_deref().unwrap_or(name);
    let (mod_table, _) = almide::import_table::build_import_table(mod_prog, Some(import_table_name), &checker.env.user_modules);
    let saved_table = std::mem::replace(&mut checker.env.import_table, mod_table);
    let package = pkg_id.as_ref().map(|pid| pid.mod_name());
    let mod_ir_module = almide::lower::lower_module(name, mod_prog, &checker.env, &checker.type_map, versioned, package);
    checker.env.import_table = saved_table;
    checker.env.self_module_name = saved_self;
    ir_program.modules.push(mod_ir_module);
}

#[allow(clippy::type_complexity)]
pub(crate) fn parse_and_resolve_wasm(file: &str) -> Result<(almide::ast::Program, String, resolve::ResolvedModules, Vec<(project::PkgId, std::path::PathBuf)>), ()> {
    let (program, source_text, parse_errors) = parse_file(file);

    if !parse_errors.is_empty() {
        for e in &parse_errors {
            err(&format!("{}", crate::diagnostic_render::display_with_source(e, &source_text)));
        }
        return Err(());
    }

    let dep_paths: Vec<(project::PkgId, std::path::PathBuf)> = match project::permissions_project_for(file) {
        Some(proj) => match project_fetch::fetch_all_deps(&proj) {
            Ok(deps) => deps.into_iter().map(|fd| (fd.pkg_id, fd.source_dir)).collect(),
            Err(e) => { err(&format!("{}", e)); return Err(()); }
        },
        None => vec![],
    };

    let resolved = match resolve::resolve_imports_with_deps(file, &program, &dep_paths) {
        Ok(r) => r,
        Err(e) => { err(&format!("{}", e)); return Err(()); }
    };

    Ok((program, source_text, resolved, dep_paths))
}

fn typecheck_wasm_program(file: &str, source_text: &str, program: &mut almide::ast::Program, resolved: &resolve::ResolvedModules) -> Result<check::Checker, ()> {
    let canon = canonicalize::canonicalize_program(
        program,
        resolved.modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)),
    );
    let mut checker = check::Checker::from_env(canon.env);
    checker.set_source(file, source_text);
    checker.diagnostics = canon.diagnostics;
    almide::resolve::refresh_module_toplets(&mut checker, &resolved.modules);
    let diagnostics = checker.infer_program(program);
    if diagnostics.iter().any(|d| d.level == diagnostic::Level::Error) {
        for d in &diagnostics {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, source_text)));
        }
        return Err(());
    }
    if !crate::warnings_suppressed() {
        for d in diagnostics.iter().filter(|d| d.level == diagnostic::Level::Warning) {
            err(&format!("{}", crate::diagnostic_render::display_with_source(d, source_text)));
        }
    }
    Ok(checker)
}

fn lower_and_link_wasm_ir(program: &almide::ast::Program, checker: &mut check::Checker, resolved: &mut resolve::ResolvedModules, entry: (&str, &str)) -> Result<almide::ir::IrProgram, ()> {
    almide::wasm_leg::register_versioned_module_names(checker, &resolved.modules);
    let mut ir_program = almide::lower::lower_program(program, &checker.env, &checker.type_map);

    let module_diags = lower_wasm_modules(checker, resolved, &mut ir_program);
    crate::compile_driver::report_module_diagnostics(&module_diags).map_err(|_| ())?;

    let proj = project::permissions_project_for(entry.0);
    crate::compile_driver::optimize_gate_and_link(&mut ir_program, proj.as_ref(), entry, |_| Ok(())).map_err(|_| ())?;

    Ok(ir_program)
}

fn verify_wasm_ir(ir_program: &almide::ir::IrProgram) -> Result<(), ()> {
    let verify_errors = almide::ir::verify_program(ir_program);
    if !verify_errors.is_empty() {
        for e in &verify_errors {
            err(&format!("internal compiler error: {}", e));
        }
        err(&format!("{} IR verification error(s) — no WASM emitted", verify_errors.len()));
        return Err(());
    }
    Ok(())
}

thread_local! {
    static ROUTE_REFUSALS: std::cell::RefCell<Option<Vec<(&'static str, String)>>> = const { std::cell::RefCell::new(None) };
}

fn route_refusal(code: &'static str, text: String) {
    let captured = ROUTE_REFUSALS.with(|r| match r.borrow_mut().as_mut() {
        Some(rows) => {
            rows.push((code, text.clone()));
            true
        }
        None => false,
    });
    if !captured {
        err(&text);
    }
}

pub(crate) fn capturing_route_refusals<T>(f: impl FnOnce() -> T) -> (T, Vec<(&'static str, String)>) {
    ROUTE_REFUSALS.with(|r| *r.borrow_mut() = Some(Vec::new()));
    let out = f();
    let rows = ROUTE_REFUSALS.with(|r| r.borrow_mut().take()).unwrap_or_default();
    (out, rows)
}

struct AvailRow {
    legs: String,
    block: String,
}

impl AvailRow {
    fn field(&self, k: &str) -> Option<String> {
        let prefix = format!("{k} = \"");
        self.block
            .lines()
            .find_map(|l| l.strip_prefix(prefix.as_str()).and_then(|r| r.strip_suffix('"')).map(str::to_string))
    }

    fn class_on(&self, leg: &str) -> Option<String> {
        self.field(&format!("class-{leg}")).or_else(|| self.field("class"))
    }

    fn walls(&self, leg: &str) -> bool {
        self.legs.contains(&format!("\"{leg}\"")) && self.class_on(leg).as_deref() != Some("host-capability")
    }

    fn reason_on(&self, leg: &str) -> String {
        self.field(&format!("reason-{leg}"))
            .or_else(|| self.field("reason"))
            .unwrap_or_else(|| "declared unavailable on this leg".to_string())
    }

    fn alt_on(&self, leg: &str) -> Option<String> {
        self.field(&format!("alt-{leg}")).or_else(|| self.field("alt"))
    }
}

fn availability_rows() -> &'static std::collections::BTreeMap<String, AvailRow> {
    use std::collections::BTreeMap;
    use std::sync::OnceLock;
    static ROWS: OnceLock<BTreeMap<String, AvailRow>> = OnceLock::new();
    ROWS.get_or_init(|| parse_availability_rows(include_str!("../../proofs/target-availability.toml")))
}

fn parse_availability_rows(toml: &str) -> std::collections::BTreeMap<String, AvailRow> {
    let mut out = std::collections::BTreeMap::new();
    let mut blocks: Vec<String> = Vec::new();
    for line in toml.lines() {
        if line == "[[unavailable]]" {
            blocks.push(String::new());
        } else if let Some(b) = blocks.last_mut() {
            b.push_str(line);
            b.push('\n');
        }
    }
    for block in blocks {
        let legs = block.lines().find_map(|l| l.strip_prefix("legs = [")).unwrap_or("").to_string();
        let row = AvailRow { legs, block };
        if let Some(fn_name) = row.field("fn") {
            out.insert(fn_name, row);
        }
    }
    out
}

#[cfg(test)]
mod availability_rows_tests {
    use super::parse_availability_rows;

    #[test]
    fn the_table_reads_the_same_rows_with_crlf_line_endings() {
        let lf = include_str!("../../proofs/target-availability.toml").replace("\r\n", "\n");
        let crlf = lf.replace('\n', "\r\n");
        let (a, b) = (parse_availability_rows(&lf), parse_availability_rows(&crlf));
        assert!(a.len() > 10, "the LF read found {} rows", a.len());
        assert_eq!(a.keys().collect::<Vec<_>>(), b.keys().collect::<Vec<_>>());
        for (k, row) in &a {
            for leg in ["stock-p1", "embedded", "rustc-wasip1"] {
                assert_eq!(row.walls(leg), b[k].walls(leg), "{k} on {leg}");
                assert_eq!(row.alt_on(leg), b[k].alt_on(leg), "{k} alt on {leg}");
            }
        }
        assert!(b["process.pid"].walls("rustc-wasip1"));
    }
}

type UnavailableScan = (
    std::collections::BTreeMap<String, &'static AvailRow>,
    bool,
    std::collections::BTreeMap<String, String>,
    std::collections::BTreeMap<String, Declared>,
);

pub(crate) type Declared = Result<almide::stdlib_info::targets::Targets, String>;

pub(crate) fn declared_targets(ir_program: &almide::ir::IrProgram) -> std::collections::BTreeMap<String, Declared> {
    ir_program
        .modules
        .iter()
        .flat_map(|m| {
            m.functions.iter().filter_map(move |f| {
                almide_frontend::attr_vocab::declared_targets(&f.attrs).map(|t| (format!("{}.{}", m.name.as_str(), f.name.as_str()), t))
            })
        })
        .collect()
}

pub(crate) fn declared_refusal(key: &str, declared: &Declared, route: &str) -> String {
    let (reason, note) = match declared {
        Ok(t) => (t.reason(key), t.note(key)),
        Err(why) => (format!("its `@targets` declaration does not read: {why}"), "the declaration is on the fn in its module source".to_string()),
    };
    format!("error[E081]: `{key}` is not available on {route}\n  reason: {reason}\n  note: {note}")
}

fn scan_unavailable(
    ir_program: &almide::ir::IrProgram,
    package: &std::collections::HashSet<String>,
    leg: &str,
    derived: &std::collections::BTreeMap<String, String>,
) -> UnavailableScan {
    use std::collections::BTreeMap;
    let table = availability_rows();
    let own: std::collections::HashSet<String> = ir_program
        .modules
        .iter()
        .filter(|m| package.contains(m.name.as_str()))
        .flat_map(|m| m.functions.iter().map(move |f| format!("{}.{}", m.name.as_str(), f.name.as_str())))
        .collect();
    use almide::ir::visit::IrVisitor;
    struct Scan<'a> {
        table: &'static BTreeMap<String, AvailRow>,
        own: &'a std::collections::HashSet<String>,
        leg: &'a str,
        hits: BTreeMap<String, &'static AvailRow>,
        serves: bool,
        derived: &'a BTreeMap<String, String>,
        derived_hits: BTreeMap<String, String>,
        spread: &'a BTreeMap<String, String>,
        declared: &'a BTreeMap<String, Declared>,
        declared_hits: BTreeMap<String, Declared>,
    }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &almide::ir::IrExpr) {
            if let almide::ir::IrExprKind::Call {
                target: almide::ir::CallTarget::Module { module, func, .. }, ..
            } = &e.kind
            {
                let key = format!("{}.{}", module.as_str(), func.as_str());
                let key = self.spread.get(&key).cloned().unwrap_or(key);
                self.serves |= key == "http.serve" && !self.own.contains(&key);
                if let Some(d) = self.declared.get(&key)
                    && !matches!(d, Ok(t) if t.on_leg(self.leg))
                {
                    self.declared_hits.entry(key.clone()).or_insert_with(|| d.clone());
                }
                if let Some(row) = self.table.get(&key)
                    && row.walls(self.leg)
                    && !self.own.contains(&key)
                {
                    self.hits.entry(key).or_insert(row);
                } else if let Some(symbol) = self.derived.get(&key)
                    && !self.own.contains(&key)
                    && !self.table.get(&key).is_some_and(|row| row.walls(self.leg))
                {
                    self.derived_hits.entry(key).or_insert_with(|| symbol.clone());
                }
            }
            almide::ir::visit::walk_expr(self, e);
        }
    }
    let spread = spread_siblings(ir_program);
    let declared = declared_targets(ir_program);
    let mut scan = Scan {
        table,
        own: &own,
        leg,
        hits: BTreeMap::new(),
        serves: false,
        derived,
        derived_hits: BTreeMap::new(),
        spread: &spread,
        declared: &declared,
        declared_hits: BTreeMap::new(),
    };
    let reachable = almide::codegen::reachability::reachable_fn_names(ir_program);
    let is_reachable = |module: Option<&str>, name: &str| {
        almide::codegen::reachability::registered_keys(module, name).iter().any(|k| reachable.contains(k))
    };
    for f in ir_program.functions.iter().filter(|f| is_reachable(None, f.name.as_str())) {
        scan.visit_expr(&f.body);
    }
    for m in &ir_program.modules {
        let mname = m.name.to_string();
        for f in m.functions.iter().filter(|f| is_reachable(Some(&mname), f.name.as_str())) {
            scan.visit_expr(&f.body);
        }
    }
    let mut hits = scan.hits;
    hits.retain(|k, _| !scan.declared_hits.contains_key(k));
    let mut derived_hits = scan.derived_hits;
    derived_hits.retain(|k, _| !scan.declared_hits.contains_key(k));
    (hits, scan.serves, derived_hits, scan.declared_hits)
}

fn spread_siblings(ir_program: &almide::ir::IrProgram) -> std::collections::BTreeMap<String, String> {
    use almide::ast::AttrValue;
    let mut out = std::collections::BTreeMap::new();
    for m in &ir_program.modules {
        for f in &m.functions {
            let Some(attr) = f.attrs.iter().find(|a| a.name.as_str() == "spread_record") else { continue };
            let sibling = attr.args.iter().find_map(|a| match &a.value {
                AttrValue::String { value } => Some(value.as_str()),
                _ => None,
            });
            if let Some(sibling) = sibling {
                out.insert(format!("{}.{sibling}", m.name.as_str()), format!("{}.{}", m.name.as_str(), f.name.as_str()));
            }
        }
    }
    out
}

fn check_wasm_availability(
    ir_program: &almide::ir::IrProgram,
    package: &std::collections::HashSet<String>,
    embedded_leg: bool,
    serve_shape: &Result<(), String>,
) -> Result<bool, ()> {
    if almide_base::env::flag("ALMIDE_NO_AVAIL_CHECK") {
        return Ok(!embedded_leg && serve_shape.is_ok() && reaches_http_serve(ir_program));
    }
    let leg = if embedded_leg { "embedded" } else { "stock-p1" };
    let (mut hits, serves, _, declared) = scan_unavailable(ir_program, package, leg, &std::collections::BTreeMap::new());
    if almide_base::env::flag("ALMIDE_COMPONENT_P3") {
        hits.retain(|_, row| row.class_on(leg).as_deref() != Some("pending-port"));
    }
    let serve_export = !embedded_leg && serves && serve_shape.is_ok();
    let shape_refusal = match serve_shape {
        Err(why) if !embedded_leg && serves => Some(why),
        _ => None,
    };
    if let Some(why) = shape_refusal {
        route_refusal("E081", format!(
            "error[E081]: `http.serve` is not available on --target wasm from this `main`\n  \
             reason: {why}\n  \
             note: `almide run --target wasm` and the native target serve it as written"
        ));
    }
    for (key, d) in &declared {
        route_refusal("E081", declared_refusal(key, d, "--target wasm"));
    }
    if hits.is_empty() && declared.is_empty() {
        return if shape_refusal.is_some() { Err(()) } else { Ok(serve_export) };
    }
    for (key, row) in &hits {
        let reason = row.reason_on(leg);
        let alt_line = row.alt_on(leg).map(|a| format!("\n  try: {a}")).unwrap_or_default();
        route_refusal("E081", format!(
            "error[E081]: `{key}` is not available on --target wasm\n  \
             reason: {reason}{alt_line}\n  \
             note: the availability matrix is proofs/target-availability.toml (#1423); \
             the same program builds with --target rust"
        ));
    }
    Err(())
}

pub(crate) fn check_wasi_rustc_availability(
    ir_program: &almide::ir::IrProgram,
    package: &std::collections::HashSet<String>,
) -> Result<(), ()> {
    const LEG: &str = "rustc-wasip1";
    if almide_base::env::flag("ALMIDE_NO_AVAIL_CHECK") {
        return Ok(());
    }
    let (hits, _, derived, declared) = scan_unavailable(ir_program, package, LEG, almide::codegen::runtime_reach::wasip1_aborting_fns());
    if hits.is_empty() && derived.is_empty() && declared.is_empty() {
        return Ok(());
    }
    for (key, d) in &declared {
        route_refusal("E081", declared_refusal(key, d, "--target wasi"));
    }
    for (key, symbol) in &derived {
        route_refusal("E081", format!(
            "error[E081]: `{key}` is not available on --target wasi\n  \
             reason: its runtime `{symbol}` reaches a call the wasm32-wasip1 standard library aborts on (no process id, no threads)\n  \
             note: derived from the runtime source (#4918); the same program builds with --target rust"
        ));
    }
    for (key, row) in &hits {
        let reason = row.reason_on(LEG);
        let alt_line = row.alt_on(LEG).map(|a| format!("\n  try: {a}")).unwrap_or_default();
        route_refusal("E081", format!(
            "error[E081]: `{key}` is not available on --target wasi\n  \
             reason: {reason}{alt_line}\n  \
             note: the availability matrix is proofs/target-availability.toml (leg rustc-wasip1, #4913); \
             the same program builds with --target rust"
        ));
    }
    Err(())
}

pub(crate) fn wasi_rustc_refusals(
    ir_program: &almide::ir::IrProgram,
    package: &std::collections::HashSet<String>,
) -> Vec<(&'static str, String)> {
    capturing_route_refusals(|| check_wasi_rustc_availability(ir_program, package)).1
}

pub(crate) fn embedded_leg_availability(
    ir_program: &almide::ir::IrProgram,
    package: &std::collections::HashSet<String>,
) -> Result<(), String> {
    let (verdict, rows) = capturing_route_refusals(|| check_wasm_availability(ir_program, package, true, &Ok(())));
    match verdict {
        Ok(_) => Ok(()),
        Err(()) => Err(rows.into_iter().map(|(_, text)| text).collect::<Vec<_>>().join("\n")),
    }
}

fn reaches_http_serve(ir_program: &almide::ir::IrProgram) -> bool {
    use almide::ir::visit::IrVisitor;
    struct Find(bool);
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &almide::ir::IrExpr) {
            if let almide::ir::IrExprKind::Call { target: almide::ir::CallTarget::Module { module, func, .. }, .. } = &e.kind
                && module.as_str() == "http"
                && func.as_str() == "serve"
            {
                self.0 = true;
            }
            almide::ir::visit::walk_expr(self, e);
        }
    }
    let mut find = Find(false);
    for f in ir_program.functions.iter().chain(ir_program.modules.iter().flat_map(|m| m.functions.iter())) {
        find.visit_expr(&f.body);
    }
    find.0
}

fn check_no_native_only_matrix(ir_program: &almide::ir::IrProgram) -> Result<(), ()> {
    if let Some(op) = almide::codegen::program_uses_native_only_matrix_on_wasm(ir_program) {
        err(&format!(
            "error: matrix.{op} is native-only (a packed-GGUF fast path with no WASM \
             lowering) — not available on the WASM target. Use --target rust, or compose \
             the block from the primitive matrix ops."
        ));
        return Err(());
    }
    Ok(())
}

fn render_wasm_module_routed(
    file: &str,
    source_text: &str,
    library_ok: bool,
    serve_export: bool,
    inputs: almide::wasm_route::RouteInputs,
    dep_paths: &[(project::PkgId, std::path::PathBuf)],
    resolved: &resolve::ResolvedModules,
) -> Result<(Vec<u8>, Vec<i32>), ()> {
    use almide::wasm_route::{route_wasm, ModuleSource, RouteOptions};
    let opts = RouteOptions { serve_export, ..RouteOptions::from_env(library_ok) };
    let mut trace = |line: &str| err(line);
    let modules = if serve_export { ModuleSource::Disk { dep_paths } } else { ModuleSource::Resolved(resolved) };
    match route_wasm(file, source_text, modules, Some(inputs), opts, &mut trace) {
        Ok(module) => Ok((module.bytes, module.host_ops)),
        Err(e) => {
            report_route_error(e, file, library_ok);
            Err(())
        }
    }
}

fn report_route_error(e: almide::wasm_route::RouteError, file: &str, library_ok: bool) {
    use almide::wasm_route::RouteError;
    match e {
        RouteError::Front(why) => err(&format!("error: {why}")),
        RouteError::NoMain => {
            err(&format!("error: running on `--target wasm` needs a `main` function, and {file} declares none"));
            err(&format!("  hint: `almide build {file} --target wasm` builds a main-less library module (its `pub fn`s become exports)"));
        }
        RouteError::Wall { why } => {
            route_refusal("E082", format!("error[E082]: the wasm target cannot lower this program: {why}"));
            report_structural_wall_site();
            if library_ok {
                err("  note: this is the stock-WASI BUILD route; `almide run --target wasm` (the embedded host serves every op) may still run it");
            }
            err("  note: `almide check --target wasm` reports this verdict at check time; the native target (`--target rust`) is unaffected");
            let reason_one_line = why.split_whitespace().collect::<Vec<_>>().join(" ");
            err(&format!("{}{reason_one_line}", crate::WASM_WALL_MARKER));
        }
        RouteError::OwnershipLowering(d) => route_refusal("E083", d.to_string()),
    }
}

fn report_structural_wall_site() {
    if let Some(site) = almide_wasm::decline_site::last() {
        err(&format!("  --> in {site}"));
    }
}

fn overlapping_where_served(render: impl Fn() -> Result<(Vec<u8>, Vec<i32>), ()>, refused: impl Fn(&[i32]) -> bool) -> Result<(Vec<u8>, Vec<i32>), ()> {
    let overlapped = {
        let _fan_requests = almide_wasm::fan_requests::ServedGuard::set();
        render()?
    };
    if !refused(&overlapped.1) {
        return Ok(overlapped);
    }
    if almide_wasm::witness::collecting() {
        almide_wasm::witness::start_collecting();
    }
    render()
}

pub(crate) fn compile_to_wasm_bytes(file: &str, allow_unverified: bool, verified: bool, library_ok: bool, embedded_leg: bool) -> Result<(Vec<u8>, Vec<i32>), ()> {
    compile_to_wasm_bytes_surfaced(file, allow_unverified, verified, library_ok, embedded_leg).map(|(b, o, _, _)| (b, o))
}

pub(crate) type SurfacedWasm = (Vec<u8>, Vec<i32>, crate::cli::js_host::HostSurface, Vec<String>);

pub(crate) fn compile_to_wasm_bytes_surfaced(file: &str, allow_unverified: bool, verified: bool, library_ok: bool, embedded_leg: bool) -> Result<SurfacedWasm, ()> {
    let t = super::run::PhaseTimer::start();
    let (mut program, source_text, mut resolved, dep_paths) = parse_and_resolve_wasm(file)?;
    let fresh_resolved = resolved.clone();
    t.lap("parse+resolve");
    let serve_shape = almide::serve_export::check_serve_shape(&program);
    let _alloc_count = almide_base::env::flag("ALMIDE_WASM_ALLOC_COUNT")
        .then(almide_wasm::alloc_count::CountGuard::set);
    let _canonical_alloc = almide_base::env::flag("ALMIDE_WASM_CANONICAL_ALLOC")
        .then(almide_wasm::canonical_alloc::CanonicalGuard::set);
    let _checked_alloc = almide_base::env::flag("ALMIDE_WASM_CHECKED_ALLOC")
        .then(almide_wasm::checked_alloc::CheckedGuard::set);

    let mut checker = typecheck_wasm_program(file, &source_text, &mut program, &resolved)?;
    t.lap("typecheck");
    let mut ir_program = lower_and_link_wasm_ir(&program, &mut checker, &mut resolved, (file, &source_text))?;
    t.lap("lower+link");
    let outside_guarantee = std::mem::take(&mut checker.outside_guarantee);
    verify_wasm_ir(&ir_program)?;
    check_no_native_only_matrix(&ir_program)?;
    let package: std::collections::HashSet<String> = resolved
        .modules
        .iter()
        .map(|(name, ..)| name.clone())
        .filter(|name| resolved.sources.contains_key(name))
        .collect();
    let serves_export = check_wasm_availability(&ir_program, &package, embedded_leg, &serve_shape)?;
    t.lap("availability");
    let serve_export = library_ok && serves_export;
    if serve_export && almide::serve_export::port_effect_is_dropped(&program) {
        err(almide::serve_export::PORT_NOT_EVALUATED);
    }

    let inputs = almide::wasm_route::RouteInputs::of_ir(&ir_program);
    let surface = crate::cli::js_host::HostSurface::of(&ir_program);
    if almide_wasm::host_exports::js_host() {
        almide_wasm::host_exports::set_string_abi(surface.needs_string_abi());
    }
    let _ = (&mut ir_program, allow_unverified, verified);
    let certifying = almide_wasm::witness::collecting();
    let cache = (embedded_leg && !library_ok && inputs.has_main)
        .then(|| super::wasm_run_cache::entry_path(file, &source_text, &resolved, &dep_paths, verified, certifying))
        .flatten();
    let (bytes, host_ops) = match cache.as_deref().and_then(super::wasm_run_cache::lookup) {
        Some(hit) => {
            t.lap("render (cache hit)");
            if certifying {
                super::wasm_run_cache::note_judged_hit();
            }
            hit
        }
        None => {
            let render = || render_wasm_module_routed(file, &source_text, library_ok, serve_export, inputs, &dep_paths, &fresh_resolved);
            let refused = |ops: &[i32]| match embedded_leg {
                true => almide_wasm_run::component_availability::embedded_split(ops).is_some(),
                false => serve_export && almide_wasm_run::component_availability::check_service(ops).is_err(),
            };
            let rendered = if almide_wasm::host_exports::js_host() { render()? } else { overlapping_where_served(render, refused)? };
            if let Some(entry) = &cache {
                if certifying {
                    super::wasm_run_cache::store_once_judged(entry, &rendered.0, &rendered.1);
                } else {
                    super::wasm_run_cache::store(entry, &rendered.0, &rendered.1);
                }
            }
            t.lap("render");
            rendered
        }
    };
    if serve_export && let Err(message) = almide_wasm_run::component_availability::check_service(&host_ops) {
        err(&message);
        return Err(());
    }
    Ok((bytes, host_ops, surface, outside_guarantee))
}
