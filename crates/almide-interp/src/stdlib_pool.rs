use std::collections::HashMap;
use std::sync::OnceLock;

use almide_base::intern::{sym, Sym};
use almide_frontend::canonicalize;
use almide_frontend::check::Checker;
use almide_frontend::lower::lower_stdlib_program;
use almide_ir::IrFunction;
use almide_lang::lexer::Lexer;
use almide_lang::parser::Parser;

pub(crate) struct StdlibPool {
    pub(crate) fns: HashMap<Sym, IrFunction>,
    pub(crate) call_map: HashMap<(Sym, Sym), Sym>,
    pub(crate) impl_to_call: HashMap<Sym, (Sym, Sym)>,
}

pub(crate) fn pool() -> &'static StdlibPool {
    POOL.get_or_init(build)
}

static POOL: OnceLock<StdlibPool> = OnceLock::new();

/// Make the pool ready, unless `stop` is set first (#3809). The first build
/// lowers every registry source and polls nothing; it measured 1.15 s in an
/// idle `ci-test` build, several times that on a loaded runner. A run cut
/// in that window returned only after the build. Here the build runs on its
/// own thread and the caller polls `stop` while it waits: a stopped caller
/// returns `false` at once, and the build still finishes for the next run.
/// The build is bounded, shared and never the fixture's own work, so it
/// does not spin. Returns `true` when the pool is ready.
pub fn pool_ready_unless_stopped(stop: &std::sync::atomic::AtomicBool) -> bool {
    use std::sync::atomic::Ordering;
    use std::sync::mpsc::{self, RecvTimeoutError};
    if POOL.get().is_some() {
        return true;
    }
    let (tx, rx) = mpsc::channel();
    let builder = std::thread::Builder::new()
        .name("almide-interp stdlib pool".to_string())
        .spawn(move || {
            pool();
            let _ = tx.send(());
        })
        .expect("failed to spawn the stdlib pool builder");
    loop {
        match rx.recv_timeout(std::time::Duration::from_millis(10)) {
            Ok(()) => return true,
            Err(RecvTimeoutError::Timeout) if stop.load(Ordering::Relaxed) => return false,
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => match builder.join() {
                Err(panic) => std::panic::resume_unwind(panic),
                Ok(()) => return true,
            },
        }
    }
}

pub(crate) fn impl_fn(module: Sym, func: Sym) -> Option<Sym> {
    pool().call_map.get(&(module, func)).copied()
}

pub(crate) fn body(name: Sym) -> Option<&'static IrFunction> {
    pool().fns.get(&name)
}

pub(crate) fn is_pool_body(f: &IrFunction) -> bool {
    body(f.name).is_some_and(|p| std::ptr::eq(p, f))
}

pub(crate) fn module_of_impl(impl_name: Sym) -> Option<(Sym, Sym)> {
    pool().impl_to_call.get(&impl_name).copied()
}

type BundledBodies = Option<&'static HashMap<Sym, IrFunction>>;

static BUNDLED: OnceLock<std::sync::Mutex<HashMap<Sym, BundledBodies>>> = OnceLock::new();

pub(crate) fn bundled_body(module: Sym, func: Sym) -> Option<&'static IrFunction> {
    bundled_module(module)?.get(&func).filter(|d| !matches!(d.body.kind, almide_ir::IrExprKind::Hole))
}

pub(crate) fn bundled_stub(module: Sym, func: Sym) -> bool {
    bundled_module(module).and_then(|m| m.get(&func)).is_some_and(|d| matches!(d.body.kind, almide_ir::IrExprKind::Hole))
}

pub(crate) fn declared_stub(module: Sym, func: Sym) -> bool {
    static STUBS: OnceLock<std::sync::Mutex<HashMap<Sym, Vec<Sym>>>> = OnceLock::new();
    let cell = STUBS.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let Ok(mut seen) = cell.lock() else { return false };
    seen.entry(module).or_insert_with(|| source_stubs(module.as_str())).contains(&func)
}

fn source_stubs(module: &str) -> Vec<Sym> {
    use almide_lang::ast::{Decl, ExprKind};
    let Some(source) = almide_lang::stdlib_info::bundled_source(module) else { return Vec::new() };
    let mut parser = Parser::new(Lexer::tokenize(source));
    let Ok(prog) = parser.parse() else { return Vec::new() };
    prog.decls
        .iter()
        .filter_map(|d| match d {
            Decl::Fn { name, body: Some(b), .. } if matches!(b.kind, ExprKind::Hole) => Some(*name),
            _ => None,
        })
        .collect()
}

fn bundled_module(module: Sym) -> BundledBodies {
    let name = module.as_str();
    if !almide_lang::stdlib_info::AUTO_IMPORT_BUNDLED.contains(&name) {
        return None;
    }
    let cell = BUNDLED.get_or_init(|| std::sync::Mutex::new(HashMap::new()));
    let mut loaded = cell.lock().ok()?;
    *loaded.entry(module).or_insert_with(|| {
        let source = almide_lang::stdlib_info::bundled_source(name)?;
        let fns: HashMap<Sym, IrFunction> =
            lower_registry_source(source, Some(name))?.into_iter().map(|f| (f.name, f)).collect();
        Some(&*Box::leak(Box::new(fns)))
    })
}

fn build() -> StdlibPool {
    let mut fns: HashMap<Sym, IrFunction> = HashMap::new();
    let mut call_map: HashMap<(Sym, Sym), Sym> = HashMap::new();
    let mut impl_to_call: HashMap<Sym, (Sym, Sym)> = HashMap::new();
    for (source, entries) in almide_lang::self_host_registry::self_host_runtime() {
        for (impl_name, call_name) in entries.iter() {
            if let Some((m, f)) = call_name.split_once('.') {
                call_map.insert((sym(m), sym(f)), sym(impl_name));
                impl_to_call.entry(sym(impl_name)).or_insert((sym(m), sym(f)));
            }
        }
        if let Some(lowered) = lower_registry_source(source, owning_module(entries)) {
            for f in lowered {
                fns.entry(f.name).or_insert(f);
            }
        }
    }
    StdlibPool { fns, call_map, impl_to_call }
}

fn owning_module(entries: &[(&str, &'static str)]) -> Option<&'static str> {
    let mut modules = entries.iter().filter_map(|(_, call)| call.split_once('.').map(|(m, _)| m));
    let first = modules.next()?;
    modules.all(|m| m == first).then_some(first)
}

fn lower_registry_source(source: &str, module: Option<&str>) -> Option<Vec<IrFunction>> {
    let src = source.to_string();
    let module = module.map(str::to_string);
    std::panic::catch_unwind(move || {
        let tokens = Lexer::tokenize(&src);
        let mut parser = Parser::new(tokens);
        let mut prog = parser.parse().ok()?;
        if !parser.errors.is_empty() {
            return None;
        }
        let canon =
            canonicalize::canonicalize_program_in(&prog, std::iter::empty(), module.as_deref());
        let mut checker = Checker::from_env(canon.env);
        let diags = checker.infer_program_of_module(&mut prog, module.as_deref());
        if diags.iter().any(|d| d.level == almide_frontend::diagnostic::Level::Error) {
            return None;
        }
        let ir = lower_stdlib_program(&prog, &checker.env, &checker.type_map);
        Some(ir.functions)
    })
    .ok()
    .flatten()
}
