/// Module resolution: find and parse imported .almd files.

use std::path::{Path, PathBuf};
use std::collections::HashSet;
use crate::ast;
use crate::lexer;
use crate::parser;
use crate::project;

use crate::stdlib;
use crate::err;

#[path = "resolve_native_callbacks.rs"]
mod native_callbacks;
pub use native_callbacks::{include_native_callback_modules, SelfVersionedNames};

#[derive(Clone)]
pub struct ResolvedModules {
    /// Modules in dependency order (leaves first).
    /// Third element is the PkgId (None for local modules).
    /// Fourth element: true if this is a self-import (same project).
    pub modules: Vec<(String, ast::Program, Option<project::PkgId>, bool)>,
    /// Module name → (display path, source text) for the modules read off
    /// disk. Bundled stdlib modules are absent: their sources are compiled
    /// into the binary and are gated by CI, so a diagnostic in one is a
    /// compiler bug, not user input. Used to attribute a module's own type
    /// errors to its own file when the ENTRY program imports it (#862).
    pub sources: std::collections::HashMap<String, (String, String)>,
    /// The modules that are TEST FILES of the native test run's one program
    /// (#4441): their `test` blocks are lowered with them.
    pub test_modules: HashSet<String>,
}

/// Threaded through the recursive `load_*`/`resolve_*` helpers below.
/// Bundles the 5 params nearly every helper in this file needs (base dir,
/// dependency search path, and the 3 accumulators), so signatures carry a
/// single `ctx: &mut ResolveCtx` instead of 5 individual params.
struct ResolveCtx<'a> {
    base_dir: &'a Path,
    dep_paths: &'a [(project::PkgId, PathBuf)],
    loaded: &'a mut Vec<(String, ast::Program, Option<project::PkgId>, bool)>,
    loaded_names: &'a mut HashSet<String>,
    loading: &'a mut HashSet<String>,
    /// Populated alongside `loaded` — see `ResolvedModules::sources`.
    sources: &'a mut std::collections::HashMap<String, (String, String)>,
    /// The first project module that wrote a bare `import self` (#4551), as
    /// `self.<path>`. Its root load is deferred to [`load_requested_root`]:
    /// loading the root from inside the submodule would see the root's own
    /// `import self.<that submodule>` as a cycle.
    root_requested_by: Option<String>,
    /// Whether the imports being resolved are written in a DEPENDENCY's
    /// module (#4865): E121's local-versus-dependency ambiguity is judged only
    /// for the root package's own imports, whose local modules sit in
    /// `base_dir`. A dependency's `import llm` names its own `[dependencies]`
    /// entry; the root's `src/llm.almd` is not that dependency's module (#4270).
    importer_is_dependency: bool,
    root_pkg: String,
}

fn root_package_name(project_root: Option<&PathBuf>) -> String {
    project_root
        .and_then(|root| project::parse_toml(&root.join("almide.toml")).ok())
        .map(|p| p.package.name)
        .unwrap_or_default()
}

/// Run `f` with [`ResolveCtx::importer_is_dependency`] set for a module whose
/// package is `pkg_id` (a dependency's, or the root's when `None`), restoring
/// the outer importer's value after.
fn as_importer<T>(ctx: &mut ResolveCtx, pkg_id: &Option<project::PkgId>, f: impl FnOnce(&mut ResolveCtx) -> T) -> T {
    let outer = std::mem::replace(&mut ctx.importer_is_dependency, pkg_id.is_some());
    let out = f(ctx);
    ctx.importer_is_dependency = outer;
    out
}

/// Record a disk-loaded module's path + source so its own diagnostics can be
/// rendered against its own file (#862).
fn record_module_source(ctx: &mut ResolveCtx, name: &str, file_path: &Path, source: String) {
    ctx.sources.insert(name.to_string(), (file_path.display().to_string(), source));
}

/// Read + tokenize + parse a module's source file, producing the exact
/// error text each of `load_module`/`load_self_module`/`load_submodule`
/// used to assemble inline. `kind` is "module" or "sub-module" (matches
/// each call site's original wording); `display_label` is the name/path
/// already formatted the way that call site formatted it.
fn parse_module_source(kind: &str, display_label: &str, file_path: &Path) -> Result<(ast::Program, String), String> {
    let source = crate::source_overlay::read_to_string(file_path)
        .map_err(|e| format!("error reading {} '{}': {}", kind, display_label, e))?;
    if let Some(program) = parse_cache::get(&source) {
        return Ok((program, source));
    }

    let tokens = lexer::Lexer::tokenize(&source);
    let mut parser = parser::Parser::new(tokens);
    let program = parser.parse()
        .map_err(|e| format!("parse error in {} '{}': {}", kind, display_label, e))?;
    if !parser.errors.is_empty() {
        return Err(format!("parse error in {} '{}': {}", kind, display_label, parser.errors.iter().map(|d| d.display()).collect::<Vec<_>>().join("\n")));
    }
    parse_cache::put(&source, &program);
    Ok((program, source))
}

/// The parsed modules of a test run (#4441). Every test file of a run
/// resolves its own imports, and 104 test files reaching one project's 108
/// modules parsed the same sources 104 times. A module's AST is a function of
/// its text alone, so a run keys it by the text and parses each once. Off
/// unless a command arms it ([`enable`](parse_cache::enable)): a long-lived
/// process (the LSP) must not keep every text it ever saw.
pub mod parse_cache {
    use crate::ast;
    use std::collections::HashMap;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Mutex, OnceLock};

    static ON: AtomicBool = AtomicBool::new(false);

    fn cache() -> &'static Mutex<HashMap<String, ast::Program>> {
        static CACHE: OnceLock<Mutex<HashMap<String, ast::Program>>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new(HashMap::new()))
    }

    /// Arm the cache for the rest of this process.
    pub fn enable() {
        ON.store(true, Ordering::Relaxed);
    }

    pub(super) fn get(source: &str) -> Option<ast::Program> {
        if !ON.load(Ordering::Relaxed) {
            return None;
        }
        cache().lock().unwrap_or_else(|e| e.into_inner()).get(source).cloned()
    }

    pub(super) fn put(source: &str, program: &ast::Program) {
        if ON.load(Ordering::Relaxed) {
            cache().lock().unwrap_or_else(|e| e.into_inner()).insert(source.to_string(), program.clone());
        }
    }
}

/// Find the project root (directory containing almide.toml), searching upward from base_dir.
fn find_project_root(base_dir: &Path) -> Option<PathBuf> {
    let mut dir = base_dir.to_path_buf();
    loop {
        if dir.join("almide.toml").exists() {
            return Some(dir);
        }
        if !dir.pop() {
            return None;
        }
    }
}

/// #785: refresh every user module's top-let types in `env.top_lets` BEFORE
/// the entry program is inferred, so cross-module constant readers see the
/// fully inferred type instead of the registration seed. One call per driver,
/// right before `infer_program`.
pub fn refresh_module_toplets(
    checker: &mut crate::check::Checker,
    modules: &[(String, ast::Program, Option<project::PkgId>, bool)],
) {
    for (name, mod_prog, pkg_id, _) in modules {
        if crate::stdlib::is_stdlib_module(name) && !crate::stdlib::is_bundled_module(name) {
            continue;
        }
        let saved_self = checker.env.self_module_name;
        if let Some(pid) = pkg_id.as_ref() {
            checker.env.self_module_name = Some(crate::intern::sym(&pid.name));
        }
        checker.refresh_module_top_lets(mod_prog, name);
        checker.env.self_module_name = saved_self;
    }
}

/// `resolve_imports_with_deps`'s `import self` / `import self.xxx` branch.
/// Extracted verbatim — mutates only `ctx`'s accumulators (same idempotent
/// load-if-not-loaded-yet semantics as the sibling `load_*` helpers this
/// delegates to), `?` propagation preserved.
fn resolve_self_import(
    path: &[crate::intern::Sym],
    project_root: Option<&PathBuf>,
    ctx: &mut ResolveCtx,
) -> Result<(), String> {
    if path.len() == 1 {
        // import self → load src/mod.almd (package entry point)
        let root = project_root.ok_or_else(|| {
            "cannot resolve 'import self': no almide.toml found in parent directories".to_string()
        })?;
        let mod_file = root.join("src").join("mod.almd");
        if !mod_file.exists() {
            return Err(format!(
                "cannot resolve 'import self': no src/mod.almd in {}\n  hint: Create src/mod.almd as the package entry point",
                root.display()
            ));
        }
        let mod_name = root_module_canonical(&ctx.root_pkg, ctx.dep_paths);
        if !ctx.loaded_names.contains(&mod_name) {
            let src_dir = root.join("src");
            let mod_path = vec![crate::intern::sym("mod")];
            load_self_module(&mod_name, &mod_path, &src_dir, ctx, true)?;
        }
    } else {
        // self.xxx → local module within the project
        let mod_path = &path[1..]; // skip "self"
        // The canonical name is the whole path under src/ (#2654) — aliases
        // are handled by the import table.
        let mod_name_owned = sub_module_canonical(mod_path, ctx);
        let mod_name = mod_name_owned.as_str();
        let display_name = mod_name;

        if ctx.loaded_names.contains(mod_name) {
            return Ok(());
        }

        let root = project_root.ok_or_else(|| {
            format!("cannot resolve 'import self.{}': no almide.toml found in parent directories", display_name)
        })?;
        let src_dir = root.join("src");
        load_self_module(mod_name, mod_path, &src_dir, ctx, false)?;
    }
    Ok(())
}

/// `resolve_imports_with_deps`'s non-`self` import branch (`import X` /
/// `import pkg.submodule`). Extracted verbatim.
/// Load what a NON-`self` import names — the single rule for every import
/// position (the entry program, a module's imports, a sub-namespace's imports,
/// a dependency submodule's imports).
///
/// `import pkg` loads the package entry point and, through it, the package's
/// sibling sub-namespaces. `import pkg.sub` loads ONLY that sub-module and its
/// transitive imports. Keeping those apart matters: the non-entry positions used
/// to route a dotted import through `load_module(path[0])`, which loaded the
/// dependency's ROOT module and every sibling in its `src/` — a consumer that
/// imported `ceangal.view` from a `self.` submodule got ceangal's demo app and
/// its internal modules linked in, and their calls (into modules the consumer
/// never imports, whose generics monomorphization had dropped as unreachable)
/// failed IR verification (#884). The entry program's own imports always took
/// the correct path, which is why the same import from the ROOT module built.
fn resolve_named_import(path: &[crate::intern::Sym], ctx: &mut ResolveCtx) -> Result<(), String> {
    if path.len() == 1 {
        let name = &path[0];
        // Bundled stdlib modules (written in Almide) need the source
        // loaded so `pass_stdlib_lowering` can see their
        // `@inline_rust` attributes. This check has to precede the
        // legacy "stdlib → skip" fallback, otherwise explicitly
        // imported bundled stdlib (e.g. `import base64`) gets
        // short-circuited before their source reaches the checker.
        if let Some(source) = stdlib::get_bundled_source(name) {
            if !ctx.loaded_names.contains(name.as_str()) {
                load_bundled_module(name, source, ctx)?;
            }
            return Ok(());
        }
        if stdlib::is_stdlib_module(name) {
            return Ok(());
        }
        load_module(name, ctx)?;
    } else {
        // import pkg.submodule — load just the sub-module directly
        let pkg_name = &path[0];
        if stdlib::is_stdlib_module(pkg_name) {
            return Ok(());
        }
        let sub_path = &path[1..];
        // Internal name is always the dotted path (e.g. "nomod_lib.parser")
        let dotted_name = path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".");
        if ctx.loaded_names.contains(&dotted_name) {
            return Ok(());
        }
        load_submodule(pkg_name, sub_path, &dotted_name, ctx)?;
    }
    Ok(())
}

pub fn resolve_imports_with_deps(
    source_file: &str,
    program: &ast::Program,
    dep_paths: &[(project::PkgId, PathBuf)],
) -> Result<ResolvedModules, String> {
    let base_dir = Path::new(source_file).parent().unwrap_or(Path::new("."));
    let project_root = find_project_root(base_dir);
    let mut loaded: Vec<(String, ast::Program, Option<project::PkgId>, bool)> = Vec::new();
    let mut loaded_names: HashSet<String> = HashSet::new();
    let mut loading: HashSet<String> = HashSet::new();
    let mut sources: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
    let mut ctx = ResolveCtx { base_dir, dep_paths, loaded: &mut loaded, loaded_names: &mut loaded_names, loading: &mut loading, sources: &mut sources, root_requested_by: None, importer_is_dependency: false, root_pkg: root_package_name(project_root.as_ref()) };

    for import in &program.imports {
        if let ast::Decl::Import { path, .. } = import {
            let is_self_import = path.first().map(|s| s.as_str()) == Some("self");
            if is_self_import {
                resolve_self_import(path, project_root.as_ref(), &mut ctx)?;
            } else {
                resolve_named_import(path, &mut ctx)?;
            }
        }
    }
    load_requested_root(project_root.as_ref(), &mut ctx)?;

    for judge in almide_frontend::lower::place_guard::judges_to_load(&|name| ctx.loaded_names.contains(name)) {
        if let Some(source) = stdlib::get_bundled_source(&judge) {
            load_bundled_module(&judge, source, &mut ctx)?;
        }
    }

    // Auto-imported bundled stdlib modules (written in Almide, nameable
    // without an `import`) load only when a loaded source reaches them
    // (#4071), and every bundled module keeps only the functions the program
    // reaches (#4328) — the rules `bundled_reach::live_bundled` derives. The
    // user's own sources are roots and stay whole.
    let is_bundled = |name: &str, pkg: &Option<project::PkgId>| pkg.is_none() && stdlib::get_bundled_source(name).is_some();
    let live = {
        let roots = std::iter::once(program)
            .chain(ctx.loaded.iter().filter(|(n, _, pkg, _)| !is_bundled(n, pkg)).map(|(_, p, _, _)| p));
        let explicit: Vec<(&str, &ast::Program)> = ctx.loaded.iter()
            .filter(|(n, _, pkg, _)| is_bundled(n, pkg))
            .map(|(n, p, _, _)| (n.as_str(), p))
            .collect();
        almide_frontend::bundled_reach::live_bundled(roots, &explicit, &almide_wasm::registry_impl_admitted)
    };
    for name in &live.auto_modules {
        if !ctx.loaded_names.contains(*name)
            && let Some(source) = stdlib::get_bundled_source(name)
        {
            load_bundled_module(name, source, &mut ctx)?;
        }
    }
    if !almide_base::env::keep_bundled_fns() {
        for (name, prog, pkg, _) in loaded.iter_mut() {
            if !is_bundled(name, pkg) {
                continue;
            }
            if let Some(keep) = live.live_fns.get(name.as_str()) {
                prog.decls.retain(|d| match d {
                    ast::Decl::Fn { name, .. } => keep.contains(name.as_str()),
                    _ => true,
                });
            }
        }
    }

    Ok(ResolvedModules { modules: loaded, sources, test_modules: HashSet::new() })
}

/// Load a bundled stdlib module from embedded source.
fn load_bundled_module(name: &str, source: &'static str, ctx: &mut ResolveCtx) -> Result<(), String> {
    if ctx.loaded_names.contains(name) {
        return Ok(());
    }
    // A bundled module that imports itself, or a ring of them, is refused
    // here: following the ring again would never end (a stack overflow).
    if ctx.loading.contains(name) {
        return Err(format!("circular import detected in bundled stdlib: {name}"));
    }

    // Bundled stdlib sources are `&'static str` from `include_str!`,
    // so route through the shared AST cache. Subsequent visits to
    // the same module (frontend `bundled_sigs`, codegen
    // `pass_stdlib_lowering`, `pass_licm`, `pass_borrow_inference`)
    // hit the cached parse instead of re-tokenising every call site.
    // Bundled sources are validated as part of CI, so a parse failure
    // here is a compiler bug rather than user input.
    let program = almide_lang::parse_cached(source)
        .ok_or_else(|| format!("parse error in bundled stdlib '{}'", name))?
        .clone();

    // Recursively resolve this module's imports, in resolve_named_import's
    // order: a module with a bundled Almide source is loaded even when its
    // name is also a stdlib module, so a bundled module that calls another's
    // Almide bodies (`http.query_params` → `url.parse_query`, C-404) links it
    // whether or not the program imports it itself.
    ctx.loading.insert(name.to_string());
    for import in &program.imports {
        if let ast::Decl::Import { path, .. } = import {
            let dep_name = &path[0];
            if let Some(dep_source) = stdlib::get_bundled_source(dep_name) {
                load_bundled_module(dep_name, dep_source, ctx)?;
            } else if !stdlib::is_stdlib_module(dep_name) {
                load_module(dep_name, ctx)?;
            }
        }
    }
    ctx.loading.remove(name);

    ctx.loaded_names.insert(name.to_string());
    ctx.loaded.push((name.to_string(), program, None, false));
    Ok(())
}

/// Load the package root (`src/mod.almd`) a project module asked for with a
/// bare `import self` (#4551), unless a root is already loaded. That
/// import was skipped, so a file that imported only
/// `self.<sub>` left the root unloaded; the submodule's import table then
/// bound its `self` alias to the submodule itself, `pkg.f()` resolved to the
/// submodule's own `f`, and a `local fn f() = pkg.f()` forwarder compiled
/// to a call to itself — a silent infinite loop at run time.
///
/// After the load, the root must be there: a bare `import self` that leaves
/// no package root loaded is a diagnostic naming the importing module,
/// never a module whose `self` names itself.
fn load_requested_root(project_root: Option<&PathBuf>, ctx: &mut ResolveCtx) -> Result<(), String> {
    let Some(importer) = ctx.root_requested_by.clone() else { return Ok(()) };
    let root_loaded = |ctx: &ResolveCtx| ctx.loaded.iter().any(|m| m.3);
    if !root_loaded(ctx) {
        resolve_self_import(&[crate::intern::sym("self")], project_root, ctx)
            .map_err(|e| format!("{e}\n  note: '{importer}' imports `self`, the package root"))?;
    }
    if !root_loaded(ctx) {
        return Err(format!(
            "cannot resolve 'import self' in '{importer}': the package root was not loaded\n  hint: `import self` names src/mod.almd; a submodule's `self` never names the submodule itself"
        ));
    }
    Ok(())
}

/// `load_self_module`'s per-import loop body: handles one `import` decl
/// inside a self-loaded module (either a nested `self.xxx` or an external
/// dependency / bundled stdlib module). A bare `import self` asks for the
/// package root, loaded once the entry's imports are done (#4551).
fn load_self_module_import(path: &[crate::intern::Sym], importer: &str, src_dir: &Path, ctx: &mut ResolveCtx) -> Result<(), String> {
    let is_self = path.first().map(|s| s.as_str()) == Some("self");
    if is_self {
        if path.len() == 1 {
            if ctx.root_requested_by.is_none() {
                ctx.root_requested_by = Some(importer.to_string());
            }
        } else {
            let sub_mod_path = &path[1..];
            // Always the canonical name (the whole path under src/), not the
            // alias — aliases are handled by import_table, and module identity
            // must be stable (#2654).
            let sub_mod_name = sub_module_canonical(sub_mod_path, ctx);
            load_self_module(&sub_mod_name, sub_mod_path, src_dir, ctx, false)?;
        }
    } else {
        // The SAME rule the entry program uses: `import pkg` loads the package,
        // `import pkg.sub` loads only that sub-module. This position used to
        // load `path[0]` whole, so a `self.` submodule's `import ceangal.view`
        // dragged in ceangal's root module and every sibling in its `src/`
        // (#884) — while the identical import from the consumer's ROOT module,
        // which goes through `resolve_named_import`, did not. Bundled stdlib
        // handling comes along with it (a submodule's `import fs` must load the
        // embedded source, not be skipped as "stdlib").
        resolve_named_import(path, ctx)?;
    }
    Ok(())
}

/// The canonical module name of the project's own `import self.<path>`: the
/// path under `src/`, dot-joined — `self.util` is `util`, `self.a.util` is
/// `a.util` (#2654). Keying by the LAST segment alone made `src/a/util.almd`
/// and `src/b/util.almd` one module: whichever loaded first answered every
/// later `import self.<dir>.util`, so the second import resolved to the wrong
/// file (E002 on its functions). The leaf is only the default BINDING name in
/// the importing file, which the import table derives from the path itself.
/// A single-segment path keeps its bare name, so flat projects are unchanged.
///
/// A path that IS a stdlib module's name (`src/int.almd`) keeps the `self.`
/// it was written with (`self.int`), so the project's module and the stdlib
/// module never share one key (#2864). Under the bare key the project's `int`
/// replaced the stdlib's, and the stdlib bodies that call `int.*` (the
/// sized-int modules) lost their callees on the native leg.
///
/// A path that is a DEPENDENCY package's name (`src/llm.almd` beside a
/// dependency `llm`, direct or transitive) keeps `self.` the same way
/// (#4270): a dependency's `import llm` loads the package under the bare
/// key, so the project's module under that key made the dependency's import
/// resolve to the project's file — reported as a circular import when that
/// file was still loading.
pub fn self_module_canonical(mod_path: &[crate::intern::Sym], dep_paths: &[(project::PkgId, PathBuf)]) -> String {
    let joined = mod_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".");
    if stdlib::is_stdlib_module(&joined)
        || stdlib::get_bundled_source(&joined).is_some()
        || dep_paths.iter().any(|(pkg, _)| pkg.name == joined)
    {
        format!("self.{joined}")
    } else {
        joined
    }
}

pub fn root_module_canonical(pkg_name: &str, dep_paths: &[(project::PkgId, PathBuf)]) -> String {
    if pkg_name.is_empty() {
        return "self".to_string();
    }
    self_module_canonical(&[crate::intern::sym(pkg_name)], dep_paths)
}

fn sub_module_canonical(mod_path: &[crate::intern::Sym], ctx: &ResolveCtx) -> String {
    let under_package_name = !ctx.root_pkg.is_empty() && mod_path.first().is_some_and(|s| s.as_str() == ctx.root_pkg);
    if under_package_name {
        let joined = mod_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".");
        return format!("{}.{joined}", root_module_canonical(&ctx.root_pkg, ctx.dep_paths));
    }
    self_module_canonical(mod_path, ctx.dep_paths)
}

fn refuse_library_name(name: &str) -> Result<(), String> {
    if stdlib::is_stdlib_module(name) || stdlib::get_bundled_source(name).is_some() {
        return Err(format!("internal error: a module of the project was resolved under the library module name '{name}'"));
    }
    Ok(())
}

/// Load a self-import module (import self.xxx).
fn load_self_module(
    mod_name: &str,
    mod_path: &[crate::intern::Sym],
    src_dir: &Path,
    ctx: &mut ResolveCtx,
    is_package_root: bool,
) -> Result<(), String> {
    if ctx.loaded_names.contains(mod_name) {
        return Ok(());
    }
    if ctx.loading.contains(mod_name) {
        return Err(format!("circular import detected: self.{}", mod_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".")));
    }
    ctx.loading.insert(mod_name.to_string());

    let file_path = find_self_module_file(mod_path, src_dir)?;
    let display_label = format!("self.{}", mod_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."));
    let (program, mod_source) = parse_module_source("module", &display_label, &file_path)?;
    record_module_source(ctx, mod_name, &file_path, mod_source);

    // Recursively resolve this module's imports
    for import in &program.imports {
        if let ast::Decl::Import { path, .. } = import {
            load_self_module_import(path, &display_label, src_dir, ctx)?;
        }
    }

    ctx.loading.remove(mod_name);
    refuse_library_name(mod_name)?;
    ctx.loaded_names.insert(mod_name.to_string());
    ctx.loaded.push((mod_name.to_string(), program, None, is_package_root));
    Ok(())
}

/// Resolve self.xxx path segments to a file under src/.
fn find_self_module_file(mod_path: &[crate::intern::Sym], src_dir: &Path) -> Result<PathBuf, String> {
    // Build path: src/a/b/c.almd or src/a/b/c/mod.almd
    let mut dir = src_dir.to_path_buf();
    for segment in &mod_path[..mod_path.len() - 1] {
        dir = dir.join(segment.as_str());
    }
    let last = &mod_path[mod_path.len() - 1];

    let candidates = [
        dir.join(format!("{}.almd", last)),
        dir.join(last.as_str()).join("mod.almd"),
    ];

    for path in &candidates {
        if path.exists() {
            return Ok(path.clone());
        }
    }

    Err(format!(
        "module 'self.{}' not found\n  searched: {}\n  hint: Create {} in your src/ directory",
        mod_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."),
        candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
        candidates[0].display(),
    ))
}

/// `load_module`'s tail: once the module itself is parsed and recorded,
/// warn about deprecated `lib.almd` entry points and load sibling
/// sub-namespace files if this was a package entry point (`mod.almd` /
/// `lib.almd`). Extracted verbatim.
fn load_module_sub_namespaces(name: &str, file_path: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    let file_name = file_path.file_name().and_then(|f| f.to_str()).unwrap_or("");
    if file_name == "lib.almd" {
        err(&format!("warning: 'lib.almd' is deprecated as package entry point, rename to 'mod.almd'"));
        err(&format!("  --> {}", file_path.display()));
    }
    if file_name == "mod.almd" || file_name == "lib.almd" {
        if let Some(src_dir) = file_path.parent() {
            // A package name has no dots: whatever namespace this entry
            // registers under, its first segment is the package `self` names.
            let root = name.split('.').next().unwrap_or(name);
            load_sub_namespaces(root, name, src_dir, pkg_id, ctx)?;
        }
    }
    Ok(())
}

fn load_module(name: &str, ctx: &mut ResolveCtx) -> Result<(), String> {
    if ctx.loaded_names.contains(name) {
        return Ok(());
    }
    if ctx.loading.contains(name) {
        return Err(format!("circular import detected: {}", name));
    }
    ctx.loading.insert(name.to_string());

    if !ctx.importer_is_dependency {
        refuse_ambiguous_import(name, ctx.base_dir, ctx.dep_paths)?;
    }
    let (file_path, pkg_id) = find_module_file(name, ctx.base_dir, ctx.dep_paths)?;
    let (program, mod_source) = parse_module_source("module", name, &file_path)?;
    record_module_source(ctx, name, &file_path, mod_source);

    // Recursively resolve this module's imports (depth-first -> leaves first)
    as_importer(ctx, &pkg_id, |ctx| load_module_imports(name, &program, ctx))?;
    ctx.loading.remove(name);
    ctx.loaded_names.insert(name.to_string());
    ctx.loaded.push((name.to_string(), program, pkg_id.clone(), false));

    // Module System v2: load sub-namespace files for packages
    // If this module was loaded from mod.almd (or lib.almd), also load sibling .almd files as sub-namespaces
    load_module_sub_namespaces(name, &file_path, &pkg_id, ctx)?;

    Ok(())
}

/// `load_module`'s import loop: each import of the module `name`, in order.
fn load_module_imports(name: &str, program: &ast::Program, ctx: &mut ResolveCtx) -> Result<(), String> {
    for import in &program.imports {
        if let ast::Decl::Import { path, .. } = import {
            let dep_name = &path[0];
            if dep_name.as_str() == "self" {
                // A bare `import self` IS self-referential — skip. But
                // `import self.<X>` names this package's own SIBLING (#884):
                // skipping it left every call through the alias unresolved
                // (`<pkg>.<X>.<fn>` unknown at IR verify) whenever a consumer
                // pulled this module in. Load it under the dotted name this
                // package's modules are registered by.
                if path.len() >= 2 {
                    let sub = &path[1..];
                    let dotted = std::iter::once(name)
                        .chain(sub.iter().map(|s| s.as_str()))
                        .collect::<Vec<_>>()
                        .join(".");
                    if !ctx.loaded_names.contains(&dotted) {
                        load_submodule(name, sub, &dotted, ctx)?;
                    }
                }
                continue;
            }
            resolve_named_import(path, ctx)?;
        }
    }
    Ok(())
}

/// Parse a single .almd file and return its Program.
fn parse_almd_file(file_path: &Path, display_name: &str) -> Result<(ast::Program, String), String> {
    parse_module_source("sub-module", display_name, file_path)
}

/// Resolve imports within a sub-module's program. `import self` / `import
/// self as pkg` is skipped — the root module is already loaded.
fn resolve_submodule_imports(
    program: &ast::Program,
    pkg_name: &str,
    ctx: &mut ResolveCtx,
) -> Result<(), String> {
    for import in &program.imports {
        if let ast::Decl::Import { path, .. } = import {
            let first = path[0].as_str();
            if first == "self" {
                // `import self.<X>` inside a sub-namespace of PKG names PKG's
                // own sibling (#884/#885). Skipped, the sibling never loaded
                // and every call through the alias failed IR verify as
                // `<pkg>.<X>.<fn>` — visible only when the consumer's import
                // graph happened to reach the module. Load it under the same
                // dotted `<pkg>.<X>` name this loader registers everything by.
                if path.len() >= 2 {
                    let sub = &path[1..];
                    let dotted = std::iter::once(pkg_name)
                        .chain(sub.iter().map(|s| s.as_str()))
                        .collect::<Vec<_>>()
                        .join(".");
                    if !ctx.loaded_names.contains(&dotted) {
                        load_submodule(pkg_name, sub, &dotted, ctx)?;
                    }
                }
                continue;
            }
            let _ = first;
            resolve_named_import(path, ctx)?;
        }
    }
    Ok(())
}

/// `load_sub_namespaces`'s per-entry body for a single sibling `.almd` file.
/// Extracted verbatim.
fn load_sub_namespace_file(root: &str, pkg_name: &str, file_path: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    let stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let sub_name = format!("{}.{}", pkg_name, stem);
    if ctx.loaded_names.contains(&sub_name) {
        return Ok(());
    }
    let (program, mod_source) = parse_almd_file(file_path, &sub_name)?;
    record_module_source(ctx, &sub_name, file_path, mod_source);
    as_importer(ctx, pkg_id, |ctx| resolve_submodule_imports(&program, root, ctx))?;
    ctx.loaded_names.insert(sub_name.clone());
    ctx.loaded.push((sub_name, program, pkg_id.clone(), false));
    Ok(())
}

/// `load_sub_namespaces`'s per-entry body for a single sibling subdirectory
/// (its `mod.almd`, then a recursive scan). Extracted verbatim.
fn load_sub_namespace_dir(root: &str, pkg_name: &str, subdir: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    let dir_name = subdir.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let sub_name = format!("{}.{}", pkg_name, dir_name);
    if !ctx.loaded_names.contains(&sub_name) {
        // Check for mod.almd in subdirectory
        let sub_mod = subdir.join("mod.almd");
        if in_tree_file(&sub_mod) {
            let (program, mod_source) = parse_almd_file(&sub_mod, &sub_name)?;
            record_module_source(ctx, &sub_name, &sub_mod, mod_source);
            as_importer(ctx, pkg_id, |ctx| resolve_submodule_imports(&program, root, ctx))?;
            ctx.loaded_names.insert(sub_name.clone());
            ctx.loaded.push((sub_name.clone(), program, pkg_id.clone(), false));
        }
    }
    // Recurse into subdirectory for deeper sub-namespaces
    load_sub_namespaces(root, &sub_name, subdir, pkg_id, ctx)
}

/// One source directory's `.almd` files and subdirectories, each in name
/// order: the enumeration the resolver loads a package's sub-namespaces from
/// and the native / media grant scans walk (#4809). No directory is skipped
/// by name — whatever this lists is loadable, so it is scanned. A symlink is
/// never followed (#4813): one could reach outside the package (a module
/// loaded from anywhere on the disk) or back into it (`/` hung the walk), and
/// the root project's own walk skips them too.
///
/// ADR-0035 D3: this is a view of [`crate::package_tree::dir_entries`], the
/// one primitive every package reader walks with (the tree hash included).
/// A dependency's cache entry has been re-hashed with links refused before
/// the resolver gets here, so skipping a link is the second line, not the
/// first.
pub(crate) fn source_entries(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (files, dirs) = crate::package_tree::dir_entries(dir, crate::package_tree::Links::Skip).unwrap_or_default();
    let files = files.into_iter().filter(|p| p.extension().is_some_and(|ext| ext == "almd")).collect();
    (files, dirs)
}

/// A regular file, not a symlink to one (#4813).
fn in_tree_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

/// No component of `rel` below `base` is a symlink (#4813).
fn no_symlink_below(base: &Path, rel: &Path) -> bool {
    let mut at = base.to_path_buf();
    rel.components().all(|c| {
        at.push(c);
        std::fs::symlink_metadata(&at).is_ok_and(|m| !m.file_type().is_symlink())
    })
}

/// Load all sibling .almd files as sub-namespaces, recursively scanning subdirectories.
///
/// `pkg_name` is the namespace the files in `src_dir` are registered under
/// (`snaidhm.native` for `src/native/`); `root` is the package itself, the one
/// an `import self.<X>` in ANY of them names — `self` is the package, not the
/// directory a module sits in. Resolving it against `pkg_name` looked for a
/// package called `snaidhm.native` and failed the consumer's build.
fn load_sub_namespaces(root: &str, pkg_name: &str, src_dir: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    // Load .almd files in this directory (excluding mod.almd, lib.almd, main.almd)
    if !src_dir.is_dir() {
        return Ok(());
    }
    let (files, subdirs) = source_entries(src_dir);
    let files: Vec<PathBuf> = files
        .into_iter()
        .filter(|p| {
            // `*_test.almd` is a TEST module: its `test` blocks lower to
            // synthesized `__test_almd_*` fns that call the package's own
            // modules. Linking it into a CONSUMER's build pulls in code the
            // consumer never imports and cannot resolve (#884 — 25 IR-verify
            // errors, all inside `<dep>.<x>_test.__test_almd_*`). A package's
            // own `almide test` finds them by walking the tree, not through
            // this sub-namespace loader, so excluding them here costs no
            // coverage.
            let name = p.file_name().map(|f| f.to_string_lossy().to_string()).unwrap_or_default();
            p.extension().map_or(false, |ext| ext == "almd")
                && name != "mod.almd"
                && name != "lib.almd"
                && name != "main.almd"
                && !name.ends_with("_test.almd")
        })
        .collect();

    for file_path in &files {
        load_sub_namespace_file(root, pkg_name, file_path, pkg_id, ctx)?;
    }

    // Scan subdirectories recursively
    for subdir in &subdirs {
        load_sub_namespace_dir(root, pkg_name, subdir, pkg_id, ctx)?;
    }

    Ok(())
}

/// Load a specific sub-module from a package (import pkg.submodule).
fn load_submodule(pkg_name: &str, sub_path: &[crate::intern::Sym], mod_name: &str, ctx: &mut ResolveCtx) -> Result<(), String> {
    if ctx.loaded_names.contains(mod_name) {
        return Ok(());
    }

    // Find the package's source directory
    if !ctx.importer_is_dependency {
        refuse_ambiguous_import(pkg_name, ctx.base_dir, ctx.dep_paths)?;
    }
    let (src_dir, pkg_id) = find_package_src_dir(pkg_name, ctx.base_dir, ctx.dep_paths)?;

    // Build file path from sub_path segments
    let mut dir = src_dir.clone();
    for segment in &sub_path[..sub_path.len() - 1] {
        dir = dir.join(segment.as_str());
    }
    let last = &sub_path[sub_path.len() - 1];
    let candidates = [
        dir.join(format!("{}.almd", last)),
        dir.join(last.as_str()).join("mod.almd"),
    ];

    // #4813: every step from the source dir down is a real directory and the
    // module a real file — a symlink on the way could lead out of the package.
    let file_path = candidates.iter().find(|p| in_tree_file(p) && p.strip_prefix(&src_dir).is_ok_and(|rel| no_symlink_below(&src_dir, rel)))
        .ok_or_else(|| format!(
            "sub-module '{}.{}' not found\n  searched: {}\n  hint: Create {} in the package's src/ directory",
            pkg_name, sub_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."),
            candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
            candidates[0].display(),
        ))?;

    let display_label = format!("{}.{}", pkg_name, sub_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."));
    let (program, mod_source) = parse_module_source("sub-module", &display_label, file_path)?;
    record_module_source(ctx, mod_name, file_path, mod_source);

    // Recursively resolve this sub-module's imports. Without this, bundled
    // stdlib modules (fs, process, math, ...) that the sub-module imports
    // never reach the caller's resolved.modules — their type_decls (e.g.
    // fs.FileStat) fail to emit in codegen, producing invalid Rust that
    // references the missing struct. Mirrors the recursion in load_module /
    // load_self_module / load_bundled_module.
    as_importer(ctx, &pkg_id, |ctx| -> Result<(), String> {
        for import in &program.imports {
            if let ast::Decl::Import { path, .. } = import {
                let dep_name = &path[0];
                if dep_name.as_str() == "self" {
                    // `import self.<X>` INSIDE a dependency names a SIBLING module
                    // of that dependency, not of the consumer (#885). Skipping it
                    // left the sibling unresolved, so the alias reported
                    // `undefined variable '<alias>'` in the dependency's own
                    // source — and WHICH modules happened to be loaded (by the
                    // consumer's unrelated imports) decided how many errors
                    // appeared. Resolve it against the DEPENDENCY's package, under
                    // its canonical bare name, exactly as the package's own build
                    // would.
                    if path.len() >= 2 {
                        let sub = &path[1..];
                        // Registered under the DOTTED package-qualified name, the
                        // convention every other dependency submodule uses
                        // (`ceangal.cell`) — the bare name is what the package's
                        // OWN build uses, and mixing the two left the dependency's
                        // internal calls pointing at a name nothing registered.
                        let dotted = std::iter::once(pkg_name)
                            .chain(sub.iter().map(|s| s.as_str()))
                            .collect::<Vec<_>>()
                            .join(".");
                        if !ctx.loaded_names.contains(&dotted) {
                            load_submodule(pkg_name, sub, &dotted, ctx)?;
                        }
                    }
                    continue;
                }
                let _ = dep_name;
                resolve_named_import(path, ctx)?;
            }
        }
        Ok(())
    })?;

    ctx.loaded_names.insert(mod_name.to_string());
    ctx.loaded.push((mod_name.to_string(), program, pkg_id, false));
    Ok(())
}

/// Find the source directory for a package.
fn find_package_src_dir(
    pkg_name: &str,
    base_dir: &Path,
    dep_paths: &[(project::PkgId, PathBuf)],
) -> Result<(PathBuf, Option<project::PkgId>), String> {
    // Check local — prefer src/ subdirectory
    let local_src = base_dir.join(pkg_name).join("src");
    if local_src.is_dir() {
        return Ok((local_src, None));
    }
    let local_dir = base_dir.join(pkg_name);
    if local_dir.is_dir() {
        return Ok((local_dir, None));
    }

    // Check dependencies
    for (pkg_id, dep_dir) in dep_paths {
        if pkg_id.name == pkg_name {
            return Ok((dep_dir.clone(), Some(pkg_id.clone())));
        }
    }

    Err(format!("package '{}' not found in dependencies", pkg_name))
}

/// E121 (#4865, C-458): an import's first segment that names both a module
/// of the project (`<base>/<name>.almd` or a `<base>/<name>/` directory) and
/// a `[dependencies]` entry is refused, so `import pkg` and `import pkg.sub`
/// cannot load the name from two places. One decision for both lookups.
fn refuse_ambiguous_import(name: &str, base_dir: &Path, dep_paths: &[(project::PkgId, PathBuf)]) -> Result<(), String> {
    let dep_dirs: Vec<&PathBuf> = dep_paths.iter().filter(|(p, _)| p.name == name).map(|(_, d)| d).collect();
    if dep_dirs.is_empty() {
        return Ok(());
    }
    let local = [base_dir.join(format!("{name}.almd")), base_dir.join(name)];
    let Some(found) = local.iter().find(|p| std::fs::symlink_metadata(p).is_ok()) else { return Ok(()) };
    // A path dependency that IS that directory (its root or its `src/`) is
    // one package, not two.
    let canon = |p: &Path| p.canonicalize().ok();
    let here = canon(found);
    if here.is_some() && dep_dirs.iter().any(|d| canon(d) == here || d.parent().and_then(canon) == here) {
        return Ok(());
    }
    Err(format!(
        "error[E121]: `import {name}` names both the local module {} and the dependency `{name}` in almide.toml\n  \
         hint: rename one of them — the local module, or the `[dependencies]` key — so the name means one package",
        found.display()
    ))
}

fn find_module_file(name: &str, base_dir: &Path, dep_paths: &[(project::PkgId, PathBuf)]) -> Result<(PathBuf, Option<project::PkgId>), String> {
    // 1. Check explicit dependency paths FIRST (almide.toml [dependencies])
    // These take priority over local filesystem matches to prevent stale
    // clones or unrelated directories from shadowing cached dependencies.
    for (pkg_id, dep_dir) in dep_paths {
        if pkg_id.name == name {
            let dep_candidates = [
                dep_dir.join("mod.almd"),
                dep_dir.join("lib.almd"),
                dep_dir.join(format!("{}.almd", name)),
            ];
            for path in &dep_candidates {
                if path.exists() {
                    return Ok((path.clone(), Some(pkg_id.clone())));
                }
            }
        }
    }

    // 2. Check local files (same directory, sibling packages)
    let local_candidates = [
        base_dir.join(format!("{}.almd", name)),
        base_dir.join(name).join("mod.almd"),
        base_dir.join(name).join("src").join("mod.almd"),
        base_dir.join(name).join("src").join("lib.almd"),
    ];
    for path in &local_candidates {
        if path.exists() {
            return Ok((path.clone(), None));
        }
    }

    // The time surfaces (compute/duration) are checker built-ins, not modules:
    // there is nothing on disk to find, and telling the user to CREATE the file
    // sends them away from the actual fix (delete the import line).
    if almide_lang::time_units::TIME_MODULES.iter().any(|(m, _)| *m == name) {
        return Err(format!(
            "'{name}' is auto-available — it is a built-in surface, not a module\n  hint: Remove the `import {name}` line; {name}.ms(...) is always in scope",
        ));
    }
    // A stdlib module a dialect epoch removed whole (`mem`): the fix is to
    // delete the import, not to create the file.
    if let Some(hint) = almide_frontend::removed_spellings::removed_module_hint(name) {
        return Err(format!("module '{name}' not found\n  hint: {hint}"));
    }
    // #4109: a near stdlib module, dependency or almide package first. The
    // hint a writer acts on must not point at `almide add <guessed name>`,
    // the first step of installing a typo-squatted package.
    let deps: Vec<&str> = dep_paths.iter().map(|(p, _)| p.name.as_str()).collect();
    let hint = crate::trust::import_hint(name, &deps).unwrap_or_else(|| {
        format!(
            "Create {name}.almd in the same directory. If `{name}` is a package you already trust, add it to [dependencies] in almide.toml; do not add a package whose name you guessed"
        )
    });
    Err(format!(
        "module '{}' not found\n  searched: {}\n  hint: {}",
        name,
        local_candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
        hint,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A bundled module that imports itself is refused, not followed until
    /// the stack overflows (`almide fmt` once wrote `import fs` into
    /// stdlib/fs.almd, after which `almide query interface fs` crashed).
    #[test]
    fn a_bundled_module_that_imports_itself_is_refused() {
        let real = stdlib::get_bundled_source("fs").expect("fs is bundled");
        let own: &'static str = Box::leak(format!("import fs\n{real}").into_boxed_str());
        let (mut loaded, mut loaded_names, mut loading, mut sources) = (Vec::new(), HashSet::new(), HashSet::new(), Default::default());
        let mut ctx = ResolveCtx {
            base_dir: Path::new("."),
            dep_paths: &[],
            loaded: &mut loaded,
            loaded_names: &mut loaded_names,
            loading: &mut loading,
            sources: &mut sources,
            root_requested_by: None,
            importer_is_dependency: false,
            root_pkg: String::new(),
        };
        let refused = load_bundled_module("fs", own, &mut ctx).expect_err("a self-import must be refused");
        assert!(refused.contains("circular import") && refused.contains("fs"), "{refused}");
        // The fs source as shipped loads, and leaves nothing marked loading.
        let (mut loaded_names, mut loading) = (HashSet::new(), HashSet::new());
        let mut ctx = ResolveCtx { loaded_names: &mut loaded_names, loading: &mut loading, ..ctx };
        load_bundled_module("fs", real, &mut ctx).expect("the fs source loads");
        assert!(ctx.loading.is_empty(), "loading is left marked: {:?}", ctx.loading);
    }
}
