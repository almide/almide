use std::collections::{HashSet, VecDeque};

use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrProgram};

struct CallNameCollector<'a> {
    out: &'a mut HashSet<String>,
}

impl IrVisitor for CallNameCollector<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => {
                add_target(target, self.out);
            }
            IrExprKind::RuntimeCall { symbol, .. } => {
                self.out.insert(symbol.to_string());
            }
            IrExprKind::FnRef { name } => {
                self.out.insert(name.to_string());
            }
            IrExprKind::ClosureCreate { func_name, .. } => {
                self.out.insert(func_name.to_string());
            }
            _ => {}
        }
        walk_expr(self, expr);
    }
}

fn add_target(target: &CallTarget, out: &mut HashSet<String>) {
    match target {
        CallTarget::Named { name } => {
            out.insert(name.to_string());
            if let Some(dot) = name.as_str().rfind('.') {
                out.insert(name.as_str()[dot + 1..].to_string());
            }
        }
        CallTarget::Module { module, func, .. } => {
            out.insert(func.to_string());
            out.insert(format!("{}.{}", module, func));
        }
        CallTarget::Computed { .. } | CallTarget::Method { .. } => {}
    }
}

/// All the names under which a function with source name `fname` in module
/// `module` (None for top-level `program.functions`) may be REGISTERED in
/// `func_map`, mirroring `register_func` calls in mod.rs. A function is reachable
/// iff any of these is in the reachable name set.
pub fn registered_keys(module: Option<&str>, fname: &str) -> Vec<String> {
    match module {
        None => vec![fname.to_string()],
        Some(m) => {
            let sanitized = fname.replace(' ', "_").replace('-', "_").replace('.', "_");
            let mod_ident = almide_base::names::module_ident(m);
            vec![
                fname.to_string(),
                format!("{}.{}", m, fname),
                format!("almide_rt_{}_{}", mod_ident, sanitized),
            ]
        }
    }
}

/// Every function name `expr` could call or reference as a value (the
/// collector the reachability walk follows edges with).
pub fn called_names(expr: &IrExpr) -> HashSet<String> {
    let mut out = HashSet::new();
    CallNameCollector { out: &mut out }.visit_expr(expr);
    out
}

pub(super) fn names_called_in(expr: &IrExpr, out: &mut HashSet<String>) {
    CallNameCollector { out }.visit_expr(expr);
}

pub(super) fn compute_reachable_fn_names(
    program: &IrProgram,
    roots: impl IntoIterator<Item = String>,
) -> HashSet<String> {
    let by_name = index_fn_bodies_by_name(program);
    bfs_reachable(&by_name, roots)
}

fn index_fn_bodies_by_name(program: &IrProgram) -> std::collections::HashMap<String, &IrExpr> {
    let mut by_name: std::collections::HashMap<String, &IrExpr> = std::collections::HashMap::new();
    for f in &program.functions {
        for k in registered_keys(None, f.name.as_str()) {
            by_name.entry(k).or_insert(&f.body);
        }
    }
    for m in &program.modules {
        let mname = m.name.to_string();
        for f in &m.functions {
            for k in registered_keys(Some(&mname), f.name.as_str()) {
                by_name.entry(k).or_insert(&f.body);
            }
        }
    }
    by_name
}

fn bfs_reachable(
    by_name: &std::collections::HashMap<String, &IrExpr>,
    roots: impl IntoIterator<Item = String>,
) -> HashSet<String> {
    let mut reachable: HashSet<String> = HashSet::new();
    let mut queue: VecDeque<String> = VecDeque::new();
    for r in roots {
        if reachable.insert(r.clone()) {
            queue.push_back(r);
        }
    }

    while let Some(name) = queue.pop_front() {
        let Some(body) = by_name.get(name.as_str()).copied() else { continue };
        let mut called: HashSet<String> = HashSet::new();
        CallNameCollector { out: &mut called }.visit_expr(body);
        for c in called {
            if reachable.insert(c.clone()) {
                queue.push_back(c);
            }
        }
    }

    reachable
}

/// Reachable-function names of a native PROGRAM (C-461): what its binary can
/// run — `main`, every `@export(c)` fn (a C caller reaches it from outside
/// the Almide call graph) and every fn a top-level `let` initializer names.
/// Tests and plain `pub fn`s are not roots: a native build of the program
/// runs neither, so a call only they make cannot fail it.
pub fn reachable_native_program(program: &IrProgram) -> HashSet<String> {
    let is_c_export = |f: &almide_ir::IrFunction| f.export_attrs.iter().any(|a| a.target.as_str() == "c");
    let mut roots: HashSet<String> = HashSet::new();
    for f in program.functions.iter().filter(|f| !f.is_test) {
        if f.name.as_str() == "main" || is_c_export(f) {
            roots.insert(f.name.to_string());
        }
    }
    for m in &program.modules {
        let mname = m.name.to_string();
        for f in m.functions.iter().filter(|f| !f.is_test && is_c_export(f)) {
            roots.extend(registered_keys(Some(&mname), f.name.as_str()));
        }
    }
    for tl in program.top_lets.iter().chain(program.modules.iter().flat_map(|m| &m.top_lets)) {
        names_called_in(&tl.value, &mut roots);
    }
    compute_reachable_fn_names(program, roots)
}

/// Reachable-function name set for a whole program, using the SAME roots the WASM
/// emitter prunes by: `main`, exported `pub fn`s, tests (when not library mode),
/// and any fn named by a top-level-`let` initializer (run by `__init_globals`).
/// Shared by the emitter's body-compile gate AND the CLI's native-only-op
/// pre-check (lib.rs), so an unreachable native-only intrinsic the emitter stubs
/// is equally ignored by the pre-check — the build no longer fails on dead code
/// the program can never run (#644).
pub fn reachable_fn_names(program: &IrProgram) -> HashSet<String> {
    let has_main = program.functions.iter().any(|f| f.name.as_str() == "main" && !f.is_test);
    let has_tests = program.functions.iter().any(|f| f.is_test);
    let library_mode = !has_main && !has_tests;
    let mut roots: HashSet<String> = HashSet::new();
    if has_main {
        roots.insert("main".to_string());
    }
    for func in &program.functions {
        if func.is_test {
            if !library_mode {
                roots.insert(func.name.to_string());
            }
        } else if matches!(func.visibility, almide_ir::IrVisibility::Public) {
            roots.insert(func.name.to_string());
        }
    }
    for tl in &program.top_lets {
        names_called_in(&tl.value, &mut roots);
    }
    for m in &program.modules {
        for tl in &m.top_lets {
            names_called_in(&tl.value, &mut roots);
        }
    }
    compute_reachable_fn_names(program, roots)
}
