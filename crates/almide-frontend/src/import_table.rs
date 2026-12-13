//! ImportTable: Single source of truth for import resolution.
//!
//! Built once per file (main or module) after parsing and module discovery.
//! Consumed by checker, lowering, and codegen — none of which contain resolution logic.

use std::collections::{HashMap, HashSet};
use almide_lang::ast;
use almide_base::intern::{Sym, sym};
use almide_base::diagnostic::Diagnostic;

/// Resolved import table for one compilation unit (main file or dependency module).
#[derive(Debug, Clone)]
pub struct ImportTable {
    /// Short name → canonical module name (fully resolved).
    /// Examples:
    ///   "python" → "bindgen.bindings.python"  (implicit alias from last segment)
    ///   "lander" → "lander"                    (self → package name, resolved)
    ///   "json"   → "json"                      (stdlib, identity)
    ///   "py"     → "bindgen.bindings.python"   (explicit `as py`)
    pub aliases: HashMap<Sym, Sym>,

    /// Modules directly accessible from this file (canonical names).
    /// Only these can be used in qualified calls. Enforces Go-style: no transitive access.
    pub accessible: HashSet<Sym>,

    /// Stdlib modules in scope (Tier 1 auto-import + explicitly imported).
    pub stdlib: HashSet<Sym>,

    /// Modules actually referenced in code. Written by checker for unused-import detection.
    pub used: HashSet<Sym>,

    /// Selective imports: bare name → canonical module name.
    /// `import json.{from_string, stringify}` produces:
    ///   "from_string" → "json", "stringify" → "json"
    /// Consumers (checker, lowering) rewrite a bare call `from_string(x)` to
    /// the qualified form `json.from_string(x)`.
    pub direct: HashMap<Sym, Sym>,

    /// Bare names of the types THIS file declares (`type Stop = { .. }`).
    /// A bare name the file declares as a type is the file's own: another
    /// module's variant case of the same spelling never overrides it
    /// (#2636). Read by `TypeEnv::lookup_ctor_in`, which the checker and
    /// lowering share, so both resolve the name the same way.
    pub declared_types: HashSet<Sym>,

    /// The name a plain `import self` brings into scope: the package's own
    /// (`pkgx.hello()`), which the written path does not say (#5256).
    pub self_root: Option<Sym>,
}

/// Tier-1 modules every file can reach without writing an `import`, held as a
/// named const rather than a literal inside `ImportTable::new` so the
/// diagnostics side can ask the same question the resolver answers. Together
/// with `AUTO_IMPORT_BUNDLED` this is the whole auto-import surface, and
/// `stdlib::is_import_suggestable` derives its complement from the two. The
/// list itself lives in `stdlib_info` so `almide fmt` reads the same one.
pub use almide_lang::stdlib_info::TIER1_ALWAYS_ACCESSIBLE;

impl ImportTable {
    /// Create with Tier 1 auto-imported stdlib modules.
    pub fn new() -> Self {
        let mut stdlib = HashSet::new();
        for m in TIER1_ALWAYS_ACCESSIBLE {
            stdlib.insert(sym(m));
        }
        ImportTable {
            aliases: HashMap::new(),
            accessible: HashSet::new(),
            stdlib,
            used: HashSet::new(),
            direct: HashMap::new(),
            declared_types: HashSet::new(),
            self_root: None,
        }
    }

    /// Resolve a bare name (e.g. `from_string`) to its qualified form (`json.from_string`)
    /// if it was selectively imported. Returns `None` otherwise.
    pub fn resolve_direct(&self, name: &str) -> Option<String> {
        self.direct.get(&sym(name)).map(|m| format!("{}.{}", m.as_str(), name))
    }

    /// Check if a name resolves to a known module (stdlib, accessible, or aliased).
    pub fn is_module(&self, name: &str) -> bool {
        self.stdlib.contains(&sym(name))
            || self.accessible.contains(&sym(name))
            || self.aliases.contains_key(&sym(name))
    }

    /// Resolve a short name to its canonical module name.
    /// Returns the canonical name, or the input name if it's a direct stdlib/accessible module.
    pub fn resolve(&self, name: &str) -> Option<Sym> {
        let s = sym(name);
        if let Some(&canonical) = self.aliases.get(&s) {
            Some(canonical)
        } else if self.stdlib.contains(&s) || self.accessible.contains(&s) {
            Some(s)
        } else {
            None
        }
    }

    /// Whether the written name `name` resolves to the STDLIB module
    /// `stdlib_module` through this file's imports (`json`, or `j` under
    /// `import json as j`). A user module or a `self.` import of the same
    /// spelling does not: the decision is the import table's, not the
    /// spelling's (#3493).
    pub fn resolves_to_stdlib(&self, name: &str, stdlib_module: &str) -> bool {
        let target = sym(stdlib_module);
        self.resolve(name) == Some(target) && self.stdlib.contains(&target)
    }

    /// The name this file writes for the canonical module `canonical`: its
    /// import alias (`import self.finish as fin` → `fin`), else the canonical
    /// name itself. For a diagnostic that tells the writer what to type.
    pub fn written_name_of(&self, canonical: Sym) -> Sym {
        let mut aliases: Vec<Sym> = self.aliases.iter()
            .filter(|(alias, c)| **c == canonical && **alias != canonical)
            .map(|(alias, _)| *alias)
            .collect();
        aliases.sort_by(|a, b| a.as_str().cmp(b.as_str()));
        aliases.first().copied().unwrap_or(canonical)
    }

    /// Mark a module as used (by its short/display name as written in code).
    pub fn mark_used(&mut self, name: &str) {
        self.used.insert(sym(name));
    }

    /// Resolve a dotted module path like `a.b.c` from a Member chain expression.
    /// Works for both `accessible` modules (user packages) and `aliases` (imports).
    /// Used by both checker (infer_pipe) and lowering (lower_call_target) to
    /// eliminate duplicated module resolution logic.
    pub fn resolve_dotted_path(&self, kind: &ast::ExprKind) -> Option<String> {
        match kind {
            ast::ExprKind::Member { object, field, .. } => {
                // Direct root: `root.field`
                if let ast::ExprKind::Ident { name: root, .. } = &object.kind {
                    let resolved_root = self.resolve(root)
                        .map(|s| s.to_string())
                        .unwrap_or_else(|| root.to_string());
                    let candidate = format!("{}.{}", resolved_root, field);
                    if self.accessible.contains(&sym(&candidate)) {
                        return Some(candidate);
                    }
                    let prefix = format!("{}.", candidate);
                    if self.accessible.iter().any(|m| m.as_str().starts_with(&prefix)) {
                        return Some(candidate);
                    }
                }
                // Recursive: `parent.field`
                if let Some(parent) = self.resolve_dotted_path(&object.kind) {
                    let candidate = format!("{}.{}", parent, field);
                    if self.accessible.contains(&sym(&candidate)) {
                        return Some(candidate);
                    }
                    let prefix = format!("{}.", candidate);
                    if self.accessible.iter().any(|m| m.as_str().starts_with(&prefix)) {
                        return Some(candidate);
                    }
                }
                None
            }
            _ => None,
        }
    }
}

/// Build an ImportTable from a program's imports.
///
/// `module_name`: The name of the current module (None for main file).
///                Used to resolve `import self` → actual package name.
/// `user_modules`: Set of all known user module canonical names (from resolver).
///
/// Returns (ImportTable, diagnostics).
pub fn build_import_table(
    prog: &ast::Program,
    module_name: Option<&str>,
    user_modules: &HashSet<Sym>,
) -> (ImportTable, Vec<Diagnostic>) {
    let mut table = ImportTable::new();
    let mut diagnostics = Vec::new();

    // Track for collision/duplicate detection
    let mut alias_to_canonical: HashMap<String, String> = HashMap::new();
    let mut canonical_to_alias: HashMap<String, String> = HashMap::new();

    for imp in &prog.imports {
        build_import_table_process_import(imp, module_name, user_modules, &mut ImportBuild {
            table: &mut table,
            diagnostics: &mut diagnostics,
            alias_to_canonical: &mut alias_to_canonical,
            canonical_to_alias: &mut canonical_to_alias,
        });
    }

    // Also register Tier 1 auto-imports from bundled modules
    for m in crate::stdlib::AUTO_IMPORT_BUNDLED {
        table.accessible.insert(sym(m));
    }

    for decl in &prog.decls {
        if let ast::Decl::Type { name, .. } = decl {
            table.declared_types.insert(*name);
        }
    }

    // E050: a selectively-imported name (`import json.{parse}`) and a local
    // top-level `fn parse` are one bare name with two resolutions — the
    // checker preferred the local fn while lowering preferred the import, so
    // a call type-checked against one function and executed the other
    // (almide#1425). The collision is a hard error at table-build time, so
    // neither resolver can ever see the split.
    check_selective_import_fn_collisions(prog, &table, &mut diagnostics);

    (table, diagnostics)
}

/// E050: reject a top-level `fn` or `let` whose bare name is also
/// selectively imported. `@extern` re-exports keep E012's exemption — the
/// name appearing twice is their design. A top-level `let` is the same split
/// since selective imports bind lets (#3388): the checker read the imported
/// let while the lowering found the file's own.
fn check_selective_import_fn_collisions(
    prog: &ast::Program,
    table: &ImportTable,
    diagnostics: &mut Vec<Diagnostic>,
) {
    for decl in &prog.decls {
        let (kind, name, span) = match decl {
            ast::Decl::Fn { name, span, extern_attrs, .. } if extern_attrs.is_empty() => ("fn", name, span),
            ast::Decl::TopLet { name, span, .. } => ("let", name, span),
            _ => continue,
        };
        let Some(module) = table.direct.get(&sym(name)) else { continue };
        let mut diag = Diagnostic::error(
            format!("local {} '{}' collides with selective import '{}.{{{}}}'", kind, name, module, name),
            match kind {
                "fn" => format!(
                    "Rename the local fn, or drop '{}' from the import list and call '{}.{}' qualified. A bare call must have exactly one meaning.",
                    name, module, name
                ),
                _ => format!(
                    "Rename the local let, or drop '{}' from the import list and read '{}.{}' qualified. A bare name must have exactly one meaning.",
                    name, module, name
                ),
            },
            format!("{} {}", kind, name),
        ).with_code("E050");
        if let Some(s) = span {
            diag.line = Some(s.line);
            diag.col = Some(s.col);
        }
        diagnostics.push(diag);
    }
}

/// Process one `import` declaration into `table`/`diagnostics`: canonical-name
/// resolution (with `import self` special-casing), used-name derivation,
/// ambiguous/duplicate-import diagnostics, and stdlib/selective-import
/// registration. Verbatim text move of the loop body out of
/// [`build_import_table`]; a `continue` in the original loop becomes an
/// early `return` here (both simply skip the rest of this import and move
/// on to the next one).
/// The import table under construction.
///
/// The table and the two alias maps are one piece of state: a name is only
/// registered after both maps agree it does not collide, and every registration
/// writes all three. Passing them separately let a caller update the table
/// without the maps, which is exactly the shape of a missed collision.
struct ImportBuild<'a> {
    table: &'a mut ImportTable,
    diagnostics: &'a mut Vec<Diagnostic>,
    alias_to_canonical: &'a mut HashMap<String, String>,
    canonical_to_alias: &'a mut HashMap<String, String>,
}

fn build_import_table_process_import(
    imp: &ast::Decl,
    module_name: Option<&str>,
    user_modules: &HashSet<Sym>,
    build: &mut ImportBuild<'_>,
) {
    let ImportBuild { table, diagnostics, alias_to_canonical, canonical_to_alias } = build;
    let (path, alias, names, span) = match imp {
        ast::Decl::Import { path, alias, names, span } => (path, alias, names, span),
        _ => return,
    };

    let (canonical, is_self) = resolve_import_canonical(path, module_name, user_modules);
    let used_name = resolve_import_used_name(path, alias, is_self, &canonical);
    if is_self && path.len() == 1 && alias.is_none() {
        table.self_root = Some(sym(&used_name));
    }

    let import_spelling = path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".");
    if !check_import_collision(&used_name, &canonical, &import_spelling, alias_to_canonical, diagnostics, span) {
        return;
    }
    check_import_duplicate(&used_name, &canonical, canonical_to_alias, diagnostics, span);
    register_import(&used_name, &canonical, alias_to_canonical, canonical_to_alias, table);
    register_import_stdlib(&used_name, path, is_self, table);
    register_import_selective(names, &canonical, table);
}

/// The last segment of an import path — the name the path introduces into
/// scope.
///
/// An empty path yields an empty name rather than panicking. The parser does
/// not produce one, but error recovery can, and an empty used-name is already a
/// value the table handles: the unused-import lint skips it, so recovery stays
/// quiet instead of aborting the whole check.
fn import_leaf_name(path: &[Sym]) -> String {
    path.last().map(|s| s.to_string()).unwrap_or_default()
}

/// Steps 1-2 of [`build_import_table_process_import`]: build the canonical
/// module name from the import path, resolving `import self` (and
/// `import self.a.b`) — the resolver's registration is asymmetric (the
/// project's own self-loaded modules use the path under `src/`, `a.b`
/// (#2654); a dependency package's submodules use the FQN `<pkg>.a.b`);
/// prefer the FQN when registered, then the path, then the bare leaf.
fn resolve_import_canonical(path: &[Sym], module_name: Option<&str>, user_modules: &HashSet<Sym>) -> (String, bool) {
    let mut canonical = path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".");
    let is_self = path.first().map(|s| s.as_str()) == Some("self");
    if is_self {
        if path.len() == 1 {
            // import self → package root name
            if let Some(mod_name) = module_name {
                canonical = mod_name.to_string();
            }
        } else {
            // import self.a.b → prefer "<module>.a.b" (a dependency's own
            // submodule) if registered, else "a.b" (the project's module at
            // src/a/b.almd, #2654), else the bare leaf "b".
            let leaf = import_leaf_name(path);
            let suffix = path[1..].iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".");
            let fqn = module_name.map(|mod_name| format!("{}.{}", mod_name, suffix));
            // A project module whose path is a stdlib module's name keeps
            // its written `self.` key (#2864, `self_module_canonical`).
            let spelled = format!("self.{}", suffix);
            let first = path[1].as_str();
            let under_package_name = [format!("{first}.{suffix}"), format!("self.{first}.{suffix}")];
            canonical = match fqn {
                Some(fqn) if user_modules.contains(&sym(&fqn)) => fqn,
                _ if user_modules.contains(&sym(&spelled)) => spelled,
                _ if user_modules.contains(&sym(&suffix)) => suffix,
                _ => under_package_name.into_iter().find(|name| user_modules.contains(&sym(name))).unwrap_or(leaf),
            };
        }
    }
    (canonical, is_self)
}

/// Step 3 of [`build_import_table_process_import`]: determine the used
/// name (what the programmer writes to call functions). Verbatim text move.
fn resolve_import_used_name(path: &[Sym], alias: &Option<Sym>, is_self: bool, canonical: &str) -> String {
    if let Some(a) = alias {
        a.to_string()
    } else if path.len() > 1 {
        // Go-style: last segment is the namespace
        import_leaf_name(path)
    } else if is_self {
        // import self → use the resolved package name
        canonical.split('.').last().unwrap_or(canonical).to_string()
    } else {
        import_leaf_name(path)
    }
}

/// Step 4 of [`build_import_table_process_import`]: collision detection —
/// same `used_name` for different canonicals is an error. Returns `false`
/// when the caller should stop processing this import (mirrors the
/// original loop's `continue`). Verbatim text move.
fn check_import_collision(
    used_name: &str, canonical: &str, import_spelling: &str, alias_to_canonical: &HashMap<String, String>,
    diagnostics: &mut Vec<Diagnostic>, span: &Option<ast::Span>,
) -> bool {
    if let Some(existing) = alias_to_canonical.get(used_name) {
        if existing != canonical {
            diagnostics.push(Diagnostic::error(
                format!("ambiguous import: '{}' could refer to '{}' or '{}'", used_name, existing, canonical),
                format!("Give one of them its own name: `import {} as <alias>`", import_spelling),
                format!("import at line {}", span.as_ref().map(|s| s.line).unwrap_or(0)),
            ));
            return false;
        }
    }
    true
}

/// Step 5 of [`build_import_table_process_import`]: duplicate detection —
/// same canonical imported twice is a warning. Verbatim text move.
fn check_import_duplicate(
    used_name: &str, canonical: &str, canonical_to_alias: &HashMap<String, String>,
    diagnostics: &mut Vec<Diagnostic>, span: &Option<ast::Span>,
) {
    if let Some(existing_alias) = canonical_to_alias.get(canonical) {
        if existing_alias != used_name {
            diagnostics.push(Diagnostic::warning(
                format!("module '{}' is already imported as '{}'", canonical, existing_alias),
                "Remove the duplicate import".to_string(),
                format!("import at line {}", span.as_ref().map(|s| s.line).unwrap_or(0)),
            ).with_code("E060"));
        }
    }
}

/// Step 6 of [`build_import_table_process_import`]: register the resolved
/// alias/canonical pair. Verbatim text move.
fn register_import(
    used_name: &str, canonical: &str,
    alias_to_canonical: &mut HashMap<String, String>, canonical_to_alias: &mut HashMap<String, String>,
    table: &mut ImportTable,
) {
    alias_to_canonical.insert(used_name.to_string(), canonical.to_string());
    canonical_to_alias.entry(canonical.to_string()).or_insert_with(|| used_name.to_string());
    table.aliases.insert(sym(used_name), sym(canonical));
    table.accessible.insert(sym(canonical));
}

/// Step 7 of [`build_import_table_process_import`]: stdlib detection.
/// Verbatim text move.
fn register_import_stdlib(used_name: &str, path: &[Sym], is_self: bool, table: &mut ImportTable) {
    // `import self.net` brings the USER's `net` into scope, not the stdlib's
    // (#2223): a self import never marks its leaf as a stdlib module, however
    // the leaf is spelled.
    if crate::stdlib::is_any_stdlib(used_name) && !is_self {
        table.stdlib.insert(sym(used_name));
    }
    // Also check canonical for multi-segment stdlib (unlikely but safe)
    let first_segment = path.first().map(|s| s.as_str()).unwrap_or("");
    if crate::stdlib::is_any_stdlib(first_segment) && !is_self {
        table.stdlib.insert(sym(first_segment));
    }
}

/// Step 8 of [`build_import_table_process_import`]: selective import —
/// register each name → canonical module mapping so a bare call
/// `from_string(x)` resolves to `json.from_string(x)`. Verbatim text move.
fn register_import_selective(names: &Option<Vec<Sym>>, canonical: &str, table: &mut ImportTable) {
    if let Some(name_list) = names {
        for n in name_list {
            table.direct.insert(*n, sym(canonical));
        }
    }
}
