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

struct ResolveCtx<'a> {
    base_dir: &'a Path,
    dep_paths: &'a [project::DepSource],
    loaded: &'a mut Vec<(String, ast::Program, Option<project::PkgId>, bool)>,
    loaded_names: &'a mut HashSet<String>,
    loading: &'a mut HashSet<String>,
    sources: &'a mut std::collections::HashMap<String, (String, String)>,
    root_requested_by: Option<String>,
    importer: Option<project::PkgId>,
    root_pkg: String,
}

fn root_package_name(project_root: Option<&PathBuf>) -> String {
    project_root
        .and_then(|root| project::parse_toml(&root.join("almide.toml")).ok())
        .map(|p| p.package.name)
        .unwrap_or_default()
}

fn as_importer<T>(ctx: &mut ResolveCtx, pkg_id: &Option<project::PkgId>, f: impl FnOnce(&mut ResolveCtx) -> T) -> T {
    let outer = std::mem::replace(&mut ctx.importer, pkg_id.clone());
    let out = f(ctx);
    ctx.importer = outer;
    out
}

fn imported_module(name: &str, ctx: &ResolveCtx) -> Result<String, String> {
    let same_name: Vec<&project::DepSource> = ctx.dep_paths.iter().filter(|d| d.pkg_id.name == name).collect();
    if same_name.is_empty() && ctx.dep_paths.iter().any(|d| d.module == name) {
        return Err(format!("module '{name}' not found\n  note: `{name}` is how almide tells one version of a package from another; it is not a name to import"));
    }
    if same_name.len() < 2 {
        return Ok(name.to_string());
    }
    let asked: Vec<&project::DepSource> = match &ctx.importer {
        Some(own) if own.name == name => same_name.iter().copied().filter(|d| d.pkg_id == *own).collect(),
        Some(own) => {
            let requires = ctx.dep_paths.iter().find(|d| d.pkg_id == *own).map(|d| d.requires.as_slice()).unwrap_or_default();
            same_name.iter().copied().filter(|d| requires.contains(&d.pkg_id)).collect()
        }
        None => same_name.iter().copied().filter(|d| d.direct).collect(),
    };
    if let [one] = asked.as_slice() {
        return Ok(one.module.clone());
    }
    let importer = ctx.importer.as_ref().map_or("this project".to_string(), |own| format!("`{}`", own.name));
    let versions: Vec<String> = same_name.iter().map(|d| d.pkg_id.to_string()).collect();
    let why = if asked.is_empty() { "asks for none of them" } else { "asks for more than one of them" };
    Err(format!(
        "error: `import {name}` is ambiguous: the build holds {} versions of `{name}` ({}), and the almide.toml of {importer} {why}\n  \
         hint: name exactly one version of `{name}` in the [dependencies] of {importer}",
        versions.len(),
        versions.join(", ")
    ))
}

fn pin_imports(program: &mut ast::Program, ctx: &ResolveCtx) -> Result<(), String> {
    for import in &mut program.imports {
        let ast::Decl::Import { path, alias, .. } = import else { continue };
        let Some(written) = path.first().copied() else { continue };
        if written.as_str() == "self" || stdlib::is_stdlib_module(&written) || stdlib::get_bundled_source(&written).is_some() {
            continue;
        }
        let module = imported_module(&written, ctx)?;
        if module != written.as_str() {
            path[0] = crate::intern::sym(&module);
            if path.len() == 1 && alias.is_none() {
                *alias = Some(written);
            }
        }
    }
    Ok(())
}

fn record_module_source(ctx: &mut ResolveCtx, name: &str, file_path: &Path, source: String) {
    ctx.sources.insert(name.to_string(), (file_path.display().to_string(), source));
}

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
    checker.env.package_of_split_module = modules
        .iter()
        .filter_map(|(name, _, pkg_id, _)| pkg_id.as_ref().map(|own| (name, own)))
        .filter(|(_, own)| modules.iter().any(|(_, _, other, _)| other.as_ref().is_some_and(|other| other.name == own.name && other != *own)))
        .map(|(name, own)| (crate::intern::sym(project::package_module(name)), crate::intern::sym(&own.name)))
        .collect();
    for (name, mod_prog, pkg_id, _) in modules {
        if crate::stdlib::is_stdlib_module(name) && !crate::stdlib::is_bundled_module(name) {
            continue;
        }
        let saved_self = checker.env.self_module_name;
        if pkg_id.is_some() {
            checker.env.self_module_name = Some(crate::intern::sym(project::package_module(name)));
        }
        checker.refresh_module_top_lets(mod_prog, name);
        checker.env.self_module_name = saved_self;
    }
}

fn resolve_self_import(
    path: &[crate::intern::Sym],
    project_root: Option<&PathBuf>,
    ctx: &mut ResolveCtx,
) -> Result<(), String> {
    if path.len() == 1 {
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
        let mod_path = &path[1..];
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

fn resolve_named_import(path: &[crate::intern::Sym], ctx: &mut ResolveCtx) -> Result<(), String> {
    if path.len() == 1 {
        let name = &path[0];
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
        let pkg_name = &path[0];
        if stdlib::is_stdlib_module(pkg_name) {
            return Ok(());
        }
        let sub_path = &path[1..];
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
    dep_paths: &[project::DepSource],
) -> Result<ResolvedModules, String> {
    let base_dir = Path::new(source_file).parent().unwrap_or(Path::new("."));
    let project_root = find_project_root(base_dir);
    let mut loaded: Vec<(String, ast::Program, Option<project::PkgId>, bool)> = Vec::new();
    let mut loaded_names: HashSet<String> = HashSet::new();
    let mut loading: HashSet<String> = HashSet::new();
    let mut sources: std::collections::HashMap<String, (String, String)> = std::collections::HashMap::new();
    let mut ctx = ResolveCtx { base_dir, dep_paths, loaded: &mut loaded, loaded_names: &mut loaded_names, loading: &mut loading, sources: &mut sources, root_requested_by: None, importer: None, root_pkg: root_package_name(project_root.as_ref()) };

    pin_imports(&mut program.clone(), &ctx)?;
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

fn load_bundled_module(name: &str, source: &'static str, ctx: &mut ResolveCtx) -> Result<(), String> {
    if ctx.loaded_names.contains(name) {
        return Ok(());
    }
    if ctx.loading.contains(name) {
        return Err(format!("circular import detected in bundled stdlib: {name}"));
    }

    let program = almide_lang::parse_cached(source)
        .ok_or_else(|| format!("parse error in bundled stdlib '{}'", name))?
        .clone();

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

fn load_self_module_import(path: &[crate::intern::Sym], importer: &str, src_dir: &Path, ctx: &mut ResolveCtx) -> Result<(), String> {
    let is_self = path.first().map(|s| s.as_str()) == Some("self");
    if is_self {
        if path.len() == 1 {
            if ctx.root_requested_by.is_none() {
                ctx.root_requested_by = Some(importer.to_string());
            }
        } else {
            let sub_mod_path = &path[1..];
            let sub_mod_name = sub_module_canonical(sub_mod_path, ctx);
            load_self_module(&sub_mod_name, sub_mod_path, src_dir, ctx, false)?;
        }
    } else {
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
pub fn self_module_canonical(mod_path: &[crate::intern::Sym], dep_paths: &[project::DepSource]) -> String {
    let joined = mod_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".");
    if stdlib::is_stdlib_module(&joined)
        || stdlib::get_bundled_source(&joined).is_some()
        || dep_paths.iter().any(|dep| dep.pkg_id.name == joined || dep.module == joined)
    {
        format!("self.{joined}")
    } else {
        joined
    }
}

pub fn root_module_canonical(pkg_name: &str, dep_paths: &[project::DepSource]) -> String {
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
    let (mut program, mod_source) = parse_module_source("module", &display_label, &file_path)?;
    record_module_source(ctx, mod_name, &file_path, mod_source);
    pin_imports(&mut program, ctx)?;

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

fn find_self_module_file(mod_path: &[crate::intern::Sym], src_dir: &Path) -> Result<PathBuf, String> {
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

fn load_module_sub_namespaces(name: &str, file_path: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    let file_name = file_path.file_name().and_then(|f| f.to_str()).unwrap_or("");
    if file_name == "lib.almd" {
        err(&format!("warning: 'lib.almd' is deprecated as package entry point, rename to 'mod.almd'"));
        err(&format!("  --> {}", file_path.display()));
    }
    if file_name == "mod.almd" || file_name == "lib.almd" {
        if let Some(src_dir) = file_path.parent() {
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

    if ctx.importer.is_none() {
        refuse_ambiguous_import(name, ctx.base_dir, ctx.dep_paths)?;
    }
    let (file_path, pkg_id) = find_module_file(name, ctx.base_dir, ctx.dep_paths)?;
    let (mut program, mod_source) = parse_module_source("module", name, &file_path)?;
    record_module_source(ctx, name, &file_path, mod_source);

    as_importer(ctx, &pkg_id, |ctx| {
        pin_imports(&mut program, ctx)?;
        load_module_imports(name, &program, ctx)
    })?;
    ctx.loading.remove(name);
    ctx.loaded_names.insert(name.to_string());
    ctx.loaded.push((name.to_string(), program, pkg_id.clone(), false));

    load_module_sub_namespaces(name, &file_path, &pkg_id, ctx)?;

    Ok(())
}

fn load_module_imports(name: &str, program: &ast::Program, ctx: &mut ResolveCtx) -> Result<(), String> {
    for import in &program.imports {
        if let ast::Decl::Import { path, .. } = import {
            let dep_name = &path[0];
            if dep_name.as_str() == "self" {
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

fn parse_almd_file(file_path: &Path, display_name: &str) -> Result<(ast::Program, String), String> {
    parse_module_source("sub-module", display_name, file_path)
}

fn resolve_submodule_imports(
    program: &ast::Program,
    pkg_name: &str,
    ctx: &mut ResolveCtx,
) -> Result<(), String> {
    for import in &program.imports {
        if let ast::Decl::Import { path, .. } = import {
            let first = path[0].as_str();
            if first == "self" {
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

fn load_sub_namespace_file(root: &str, pkg_name: &str, file_path: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    let stem = file_path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
    let sub_name = format!("{}.{}", pkg_name, stem);
    if ctx.loaded_names.contains(&sub_name) {
        return Ok(());
    }
    let (mut program, mod_source) = parse_almd_file(file_path, &sub_name)?;
    record_module_source(ctx, &sub_name, file_path, mod_source);
    as_importer(ctx, pkg_id, |ctx| {
        pin_imports(&mut program, ctx)?;
        resolve_submodule_imports(&program, root, ctx)
    })?;
    ctx.loaded_names.insert(sub_name.clone());
    ctx.loaded.push((sub_name, program, pkg_id.clone(), false));
    Ok(())
}

fn load_sub_namespace_dir(root: &str, pkg_name: &str, subdir: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    let dir_name = subdir.file_name().and_then(|s| s.to_str()).unwrap_or("");
    let sub_name = format!("{}.{}", pkg_name, dir_name);
    if !ctx.loaded_names.contains(&sub_name) {
        let sub_mod = subdir.join("mod.almd");
        if in_tree_file(&sub_mod) {
            let (mut program, mod_source) = parse_almd_file(&sub_mod, &sub_name)?;
            record_module_source(ctx, &sub_name, &sub_mod, mod_source);
            as_importer(ctx, pkg_id, |ctx| {
        pin_imports(&mut program, ctx)?;
        resolve_submodule_imports(&program, root, ctx)
    })?;
            ctx.loaded_names.insert(sub_name.clone());
            ctx.loaded.push((sub_name.clone(), program, pkg_id.clone(), false));
        }
    }
    load_sub_namespaces(root, &sub_name, subdir, pkg_id, ctx)
}

pub(crate) fn source_entries(dir: &Path) -> (Vec<PathBuf>, Vec<PathBuf>) {
    let (files, dirs) = crate::package_tree::dir_entries(dir, crate::package_tree::Links::Skip).unwrap_or_default();
    let files = files.into_iter().filter(|p| p.extension().is_some_and(|ext| ext == "almd")).collect();
    (files, dirs)
}

fn in_tree_file(p: &Path) -> bool {
    std::fs::symlink_metadata(p).is_ok_and(|m| m.is_file())
}

fn no_symlink_below(base: &Path, rel: &Path) -> bool {
    let mut at = base.to_path_buf();
    rel.components().all(|c| {
        at.push(c);
        std::fs::symlink_metadata(&at).is_ok_and(|m| !m.file_type().is_symlink())
    })
}

fn load_sub_namespaces(root: &str, pkg_name: &str, src_dir: &Path, pkg_id: &Option<project::PkgId>, ctx: &mut ResolveCtx) -> Result<(), String> {
    if !src_dir.is_dir() {
        return Ok(());
    }
    let (files, subdirs) = source_entries(src_dir);
    let files: Vec<PathBuf> = files
        .into_iter()
        .filter(|p| {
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

    for subdir in &subdirs {
        load_sub_namespace_dir(root, pkg_name, subdir, pkg_id, ctx)?;
    }

    Ok(())
}

fn load_submodule(pkg_name: &str, sub_path: &[crate::intern::Sym], mod_name: &str, ctx: &mut ResolveCtx) -> Result<(), String> {
    if ctx.loaded_names.contains(mod_name) {
        return Ok(());
    }

    if ctx.importer.is_none() {
        refuse_ambiguous_import(pkg_name, ctx.base_dir, ctx.dep_paths)?;
    }
    let (src_dir, pkg_id) = find_package_src_dir(pkg_name, ctx.base_dir, ctx.dep_paths)?;

    let mut dir = src_dir.clone();
    for segment in &sub_path[..sub_path.len() - 1] {
        dir = dir.join(segment.as_str());
    }
    let last = &sub_path[sub_path.len() - 1];
    let candidates = [
        dir.join(format!("{}.almd", last)),
        dir.join(last.as_str()).join("mod.almd"),
    ];

    let file_path = candidates.iter().find(|p| in_tree_file(p) && p.strip_prefix(&src_dir).is_ok_and(|rel| no_symlink_below(&src_dir, rel)))
        .ok_or_else(|| format!(
            "sub-module '{}.{}' not found\n  searched: {}\n  hint: Create {} in the package's src/ directory",
            pkg_name, sub_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."),
            candidates.iter().map(|p| p.display().to_string()).collect::<Vec<_>>().join(", "),
            candidates[0].display(),
        ))?;

    let display_label = format!("{}.{}", pkg_name, sub_path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."));
    let (mut program, mod_source) = parse_module_source("sub-module", &display_label, file_path)?;
    record_module_source(ctx, mod_name, file_path, mod_source);

    as_importer(ctx, &pkg_id, |ctx| -> Result<(), String> {
        pin_imports(&mut program, ctx)?;
        for import in &program.imports {
            if let ast::Decl::Import { path, .. } = import {
                let dep_name = &path[0];
                if dep_name.as_str() == "self" {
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

fn find_package_src_dir(
    pkg_name: &str,
    base_dir: &Path,
    dep_paths: &[project::DepSource],
) -> Result<(PathBuf, Option<project::PkgId>), String> {
    let local_src = base_dir.join(pkg_name).join("src");
    if local_src.is_dir() {
        return Ok((local_src, None));
    }
    let local_dir = base_dir.join(pkg_name);
    if local_dir.is_dir() {
        return Ok((local_dir, None));
    }

    for dep in dep_paths {
        if dep.module == pkg_name {
            return Ok((dep.source_dir.clone(), Some(dep.pkg_id.clone())));
        }
    }

    Err(format!("package '{}' not found in dependencies", pkg_name))
}

fn refuse_ambiguous_import(name: &str, base_dir: &Path, dep_paths: &[project::DepSource]) -> Result<(), String> {
    let dep_dirs: Vec<&PathBuf> = dep_paths.iter().filter(|d| d.module == name).map(|d| &d.source_dir).collect();
    if dep_dirs.is_empty() {
        return Ok(());
    }
    let local = [base_dir.join(format!("{name}.almd")), base_dir.join(name)];
    let Some(found) = local.iter().find(|p| std::fs::symlink_metadata(p).is_ok()) else { return Ok(()) };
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

fn find_module_file(name: &str, base_dir: &Path, dep_paths: &[project::DepSource]) -> Result<(PathBuf, Option<project::PkgId>), String> {
    for project::DepSource { module, pkg_id, source_dir: dep_dir, .. } in dep_paths {
        if module == name {
            let dep_candidates = [
                dep_dir.join("mod.almd"),
                dep_dir.join("lib.almd"),
                dep_dir.join(format!("{}.almd", pkg_id.name)),
            ];
            for path in &dep_candidates {
                if path.exists() {
                    return Ok((path.clone(), Some(pkg_id.clone())));
                }
            }
        }
    }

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

    if almide_lang::time_units::TIME_MODULES.iter().any(|(m, _)| *m == name) {
        return Err(format!(
            "'{name}' is auto-available — it is a built-in surface, not a module\n  hint: Remove the `import {name}` line; {name}.ms(...) is always in scope",
        ));
    }
    if let Some(hint) = almide_frontend::removed_spellings::removed_module_hint(name) {
        return Err(format!("module '{name}' not found\n  hint: {hint}"));
    }
    let deps: Vec<&str> = dep_paths.iter().map(|d| d.pkg_id.name.as_str()).collect();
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
            importer: None,
            root_pkg: String::new(),
        };
        let refused = load_bundled_module("fs", own, &mut ctx).expect_err("a self-import must be refused");
        assert!(refused.contains("circular import") && refused.contains("fs"), "{refused}");
        let (mut loaded_names, mut loading) = (HashSet::new(), HashSet::new());
        let mut ctx = ResolveCtx { loaded_names: &mut loaded_names, loading: &mut loading, ..ctx };
        load_bundled_module("fs", real, &mut ctx).expect("the fs source loads");
        assert!(ctx.loading.is_empty(), "loading is left marked: {:?}", ctx.loading);
    }
}
