use std::collections::HashMap;
use std::sync::OnceLock;

use almide_base::intern::{sym, Sym};
use almide_lang::ast;

use crate::types::FnSig;

fn cache() -> &'static std::sync::RwLock<HashMap<&'static str, HashMap<Sym, FnSig>>> {
    static CELL: OnceLock<std::sync::RwLock<HashMap<&'static str, HashMap<Sym, FnSig>>>> =
        OnceLock::new();
    CELL.get_or_init(|| std::sync::RwLock::new(HashMap::new()))
}

/// Look up a bundled-stdlib fn signature. Returns `None` if `module`
/// is not a bundled stdlib module or `func` is absent from its
/// bundled source.
pub fn lookup(module: &str, func: &str) -> Option<FnSig> {
    with_module(module, |sigs| sigs.get(&sym(func)).cloned()).flatten()
}

pub fn callback_position(module: &str, func: &str) -> Option<usize> {
    let sig = lookup(module, func).or_else(|| lookup(module, &format!("__fallible_{func}")))?;
    sig.params.iter().position(|(_, ty)| matches!(ty, almide_lang::types::Ty::Fn { .. }))
}

/// The `@deprecated` marker on a bundled-stdlib fn, read from the same
/// cached parse as its signature. `env.deprecations` only holds the markers
/// of modules the resolver registered (the auto-imported set, and whatever
/// the program imports); a Tier-1 module reached without an import
/// (`matrix`, `bytes`) and the `almide fix` engine, which canonicalizes with
/// no stdlib modules at all, resolve through `lookup` above — so they must
/// read the marker here, or a deprecated stdlib fn is silent on that path
/// (#3085).
pub fn lookup_deprecation(module: &str, func: &str) -> Option<crate::deprecation::Deprecation> {
    type DepMap = HashMap<String, HashMap<Sym, crate::deprecation::Deprecation>>;
    static CELL: OnceLock<std::sync::RwLock<DepMap>> = OnceLock::new();
    let cell = CELL.get_or_init(|| std::sync::RwLock::new(HashMap::new()));
    if let Ok(guard) = cell.read() {
        if let Some(map) = guard.get(module) {
            return map.get(&sym(func)).cloned();
        }
    }
    if !almide_lang::stdlib_info::is_bundled_module(module) {
        return None;
    }
    let source = super::stdlib::get_bundled_source(module)?;
    let program = almide_lang::parse_cached(source)?;
    let map: HashMap<Sym, crate::deprecation::Deprecation> = program
        .decls
        .iter()
        .filter_map(|decl| match decl {
            ast::Decl::Fn { name, attrs, .. } => {
                crate::deprecation::parse(attrs).ok().flatten().map(|d| (*name, d))
            }
            _ => None,
        })
        .collect();
    let found = map.get(&sym(func)).cloned();
    if let Ok(mut guard) = cell.write() {
        guard.insert(module.to_string(), map);
    }
    found
}

/// The declared parameter types of every `@input_sink` fn in a bundled
/// module, its type parameters left out: the untrusted-input types the
/// request-decode flow gate (E110 phase 2, #4232) treats as sources —
/// `http.decode_json(req: HttpRequest)` makes `HttpRequest` one. Read from
/// the declarations, so a new sink brings its input type with it.
pub fn input_sink_param_types(module: &str) -> Vec<almide_lang::types::Ty> {
    type SinkMap = HashMap<String, Vec<almide_lang::types::Ty>>;
    static CELL: OnceLock<std::sync::RwLock<SinkMap>> = OnceLock::new();
    let cell = CELL.get_or_init(|| std::sync::RwLock::new(HashMap::new()));
    if let Ok(guard) = cell.read()
        && let Some(tys) = guard.get(module)
    {
        return tys.clone();
    }
    if !almide_lang::stdlib_info::is_bundled_module(module) {
        return Vec::new();
    }
    let Some(source) = super::stdlib::get_bundled_source(module) else { return Vec::new() };
    let Some(program) = almide_lang::parse_cached(source) else { return Vec::new() };
    let builtin_named = builtin_named_types(program);
    let mut out: Vec<almide_lang::types::Ty> = Vec::new();
    for decl in &program.decls {
        if let ast::Decl::Fn { params, return_type, effect, generics, attrs, .. } = decl {
            if !attrs.iter().any(|a| a.name.as_str() == crate::request_flow::INPUT_SINK_ATTR) {
                continue;
            }
            let sig = build_fn_sig(params, return_type, effect, generics, attrs, &builtin_named);
            for (_, t) in sig.params {
                if !matches!(t, almide_lang::types::Ty::TypeVar(_)) && !out.contains(&t) {
                    out.push(t);
                }
            }
        }
    }
    if let Ok(mut guard) = cell.write() {
        guard.insert(module.to_string(), out.clone());
    }
    out
}

/// Return every fn name declared in a bundled stdlib module. Used by
/// reflection paths (outline, docs-gen, ...) that need the full
/// declared surface regardless of whether it originated in TOML or
/// bundled source. Names are interned `&'static str` so downstream
/// callers that expect the TOML contract (static lifetime) keep
/// working; the source string itself is `&'static` via `include_str!`.
///
/// Sorted by name. The backing store is a `HashMap`, so the raw key
/// order varies run to run; every consumer here feeds a user-visible
/// surface (diagnostics, outline, docs-gen), and an unstable order made
/// them differ between two runs on the same input. Sorting is the
/// cheapest way to make those outputs a function of the source alone.
pub fn module_fn_names(module: &str) -> Vec<&'static str> {
    let mut names = with_module(module, |sigs| {
        sigs.keys()
            .map(|k| intern_static(k.as_str()))
            .collect::<Vec<_>>()
    })
    .unwrap_or_default();
    names.sort_unstable();
    names
}

fn with_module<T>(module: &str, f: impl FnOnce(&HashMap<Sym, FnSig>) -> T) -> Option<T> {
    if let Ok(guard) = cache().read() {
        if let Some(map) = guard.get(module) {
            return Some(f(map));
        }
    }
    let sigs = build_module_sigs(module)?;
    let result = f(&sigs);
    store_module(module, sigs);
    Some(result)
}

fn intern_static(s: &str) -> &'static str {
    use std::sync::{Mutex, OnceLock};
    static INTERNED: OnceLock<Mutex<std::collections::HashSet<&'static str>>> = OnceLock::new();
    let set = INTERNED.get_or_init(|| Mutex::new(std::collections::HashSet::new()));
    let mut guard = set.lock().expect("bundled_sigs interner poisoned");
    if let Some(existing) = guard.get(s) {
        return *existing;
    }
    let leaked: &'static str = Box::leak(s.to_string().into_boxed_str());
    guard.insert(leaked);
    leaked
}

fn store_module(module: &str, sigs: HashMap<Sym, FnSig>) {
    if let Ok(mut guard) = cache().write() {
        let leaked: &'static str = Box::leak(module.to_string().into_boxed_str());
        guard.insert(leaked, sigs);
    }
}

/// Whether the bundled fn `module.func` is an `effect fn` the backends LIFT
/// to `Result[T, String]`: one with an Almide body, not dispatched through a
/// runtime template (`@intrinsic`, `@inline_rust`, `@wasm_intrinsic`) or an
/// `@extern`. The predicate mirrors codegen's `should_lift_effect_fn_ret`
/// (pass_result_propagation.rs), so the checker types a call the way the
/// backends compile it.
pub fn bundled_effect_fn_has_body(module: &str, func: &str) -> bool {
    let Some(source) = super::stdlib::get_bundled_source(module) else { return false };
    let Some(program) = almide_lang::parse_cached(source) else { return false };
    program.decls.iter().any(|d| matches!(d,
        ast::Decl::Fn { name, effect: Some(true), extern_attrs, attrs, .. }
            if name.as_str() == func
                && extern_attrs.is_empty()
                && !attrs.iter().any(|a| matches!(a.name.as_str(), "intrinsic" | "inline_rust" | "wasm_intrinsic"))))
}

/// The complement within effect fns: `func` is an effect fn of bundled
/// `module` dispatched to a runtime template (`@intrinsic`, `@inline_rust`,
/// `@wasm_intrinsic`, `@extern`), whose call returns its declared value.
pub fn bundled_effect_fn_is_template(module: &str, func: &str) -> bool {
    let Some(source) = super::stdlib::get_bundled_source(module) else { return false };
    let Some(program) = almide_lang::parse_cached(source) else { return false };
    program.decls.iter().any(|d| matches!(d,
        ast::Decl::Fn { name, effect: Some(true), extern_attrs, attrs, .. }
            if name.as_str() == func
                && (!extern_attrs.is_empty()
                    || attrs.iter().any(|a| matches!(a.name.as_str(), "intrinsic" | "inline_rust" | "wasm_intrinsic")))))
}

fn build_module_sigs(module: &str) -> Option<HashMap<Sym, FnSig>> {
    if !almide_lang::stdlib_info::is_bundled_module(module) {
        return None;
    }
    let source = super::stdlib::get_bundled_source(module)?;
    let program = almide_lang::parse_cached(source)?;

    let builtin_named = builtin_named_types(program);
    let mut out = HashMap::new();
    for decl in &program.decls {
        if let ast::Decl::Fn { name, params, return_type, effect, generics, attrs, .. } = decl {
            let sig = build_fn_sig(params, return_type, effect, generics, attrs, &builtin_named);
            out.insert(*name, sig);
        }
    }
    Some(out)
}

fn builtin_named_types(program: &ast::Program) -> Vec<Sym> {
    program.decls.iter().filter_map(|d| match d {
        ast::Decl::Type { name, .. }
            if crate::canonicalize::resolve::builtin_type_head(
                name.as_str(), crate::canonicalize::resolve::TypeSpelling::Bare,
            ).is_some() => Some(*name),
        _ => None,
    }).collect()
}

fn build_fn_sig(
    params: &[ast::Param],
    return_type: &ast::TypeExpr,
    effect: &Option<bool>,
    generics: &Option<Vec<ast::GenericParam>>,
    attrs: &[ast::Attribute],
    builtin_named: &[Sym],
) -> FnSig {
    let gnames: Vec<Sym> = generics
        .as_ref()
        .map(|gs| gs.iter().map(|g| g.name).collect())
        .unwrap_or_default();
    let mut known_types: HashMap<Sym, almide_lang::types::Ty> = HashMap::new();
    for g in &gnames {
        known_types.insert(*g, almide_lang::types::Ty::TypeVar(*g));
    }
    for n in builtin_named {
        known_types.insert(
            crate::canonicalize::resolve::builtin_named_type_key(None, n.as_str()),
            almide_lang::types::Ty::Named(*n, Default::default()),
        );
    }
    let resolver_ctx = if known_types.is_empty() { None } else { Some(&known_types) };
    let ptys: Vec<(Sym, almide_lang::types::Ty)> = params
        .iter()
        .map(|p| (p.name, crate::canonicalize::resolve::resolve_type_expr(&p.ty, resolver_ctx)))
        .collect();
    let ret = crate::canonicalize::resolve::resolve_type_expr(return_type, resolver_ctx);
    let is_effect = effect.unwrap_or(false);
    let mut_params = almide_ir::mut_args::declared_mut_positions(params, attrs);
    let own_params = params.iter().enumerate().filter(|(_, p)| p.is_own).map(|(i, _)| i).collect();
    FnSig {
        generics: gnames,
        params: ptys,
        ret,
        is_effect,
        structural_bounds: HashMap::new(),
        protocol_bounds: HashMap::new(),
        protocol_bound_args: HashMap::new(),
        mut_params,
        own_params,
        native_body: attrs.iter().any(|a| matches!(a.name.as_str(), "intrinsic" | "wasm_intrinsic")),
    }
}

pub(crate) fn register_bundled_types(module: &str, env: &mut crate::types::TypeEnv) {
    if !almide_lang::stdlib_info::is_bundled_module(module) {
        return;
    }
    let Some(source) = almide_lang::decl_index::types_source(module) else { return };
    let Some(program) = almide_lang::parse_cached(source) else { return };

    let mut diags = Vec::new();
    for decl in &program.decls {
        if let ast::Decl::Type { name, ty, deriving, visibility, generics, .. } = decl {
            crate::canonicalize::registration::register_type_decl(
                env, &mut diags,
                &crate::canonicalize::registration::TypeDeclToRegister {
                    name, ty, deriving, generics, prefix: Some(module), visibility: *visibility,
                },
            );
            env.stdlib_preregistered_types.insert(sym(&crate::canonicalize::registration::prefixed_key(Some(module), name)));
        }
    }
}

/// #1839: the bundled module that DECLARES the nominal type `name` (bare
/// spelling — `IpAddr` → `net`, `FileStat` → `fs`), `None` for every other
/// name. Enumerated from the bundled sources themselves, so a new `type` in
/// any bundled module joins `ir_link`'s type-owner pull with no table to
/// maintain; `bundled_type_decls_are_unique_by_name` (tests/) pins that no
/// two bundled modules declare one bare name — the pull could not choose.
pub fn bundled_type_owner(name: &str) -> Option<&'static str> {
    bundled_type_owners().get(name).copied()
}

/// Every `bare type name → owning bundled module`, built once per process
/// from the parse-cached bundled sources.
pub fn bundled_type_owners() -> &'static HashMap<String, &'static str> {
    static OWNERS: std::sync::OnceLock<HashMap<String, &'static str>> = std::sync::OnceLock::new();
    OWNERS.get_or_init(|| {
        let mut out = HashMap::new();
        for module in almide_lang::stdlib_info::BUNDLED_MODULES.iter().copied() {
            let Some(source) = almide_lang::decl_index::types_source(module) else { continue };
            let Some(program) = almide_lang::parse_cached(source) else { continue };
            for decl in &program.decls {
                if let ast::Decl::Type { name, .. } = decl {
                    out.entry(name.as_str().to_string()).or_insert(module);
                }
            }
        }
        out
    })
}
