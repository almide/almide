/// Almide code formatter: AST → formatted Almide source code.
///
/// Owns:     indentation, spacing, line breaks, comment preservation
/// Does NOT: parsing, type checking

use std::fmt::Write;
use almide_lang::ast::*;
use almide_base::intern::Sym;

// Escapes a raw string for emission inside a double-quoted literal. `Decl::Test`
// names are stored (post-parse) as the raw, already-unescaped description text —
// unlike `ExprKind::String` (see fmt_expr.rs), which fmt_expr escapes correctly,
// this had no escaping at all, so a test name containing a literal `"` (e.g.
// `test "decide_pick(\"big\") ..."`) round-tripped through fmt into a broken,
// prematurely-closed string literal — not idempotent, and not even valid on
// the first pass. Same rule set as fmt_expr's ExprKind::String double-quote arm.
/// #4948: a name spelled like a keyword reached the AST through backticks
/// (`` fn `let`(…) ``) and must be written back with them, or it re-lexes as
/// the keyword. The set is the lexer's own table (`keyword_token`), never a
/// list of our own. For binding and value positions: every keyword.
pub(crate) fn name(s: &str) -> std::borrow::Cow<'_, str> {
    if almide_lang::lexer::keyword_token(s).is_some() { format!("`{s}`").into() } else { s.into() }
}

/// A name in the parser's "any name" position (a record or type field, a
/// member, a record-pattern field, an assigned field): the soft keywords
/// (`Parser::is_soft_keyword_token`) are accepted bare there, so only the
/// other keywords are backticked.
pub(crate) fn field_name(s: &str) -> std::borrow::Cow<'_, str> {
    match almide_lang::lexer::keyword_token(s) {
        Some(t) if !almide_lang::parser::Parser::is_soft_keyword_token(&t) => format!("`{s}`").into(),
        _ => s.into(),
    }
}

pub(crate) fn escape_dquoted(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            c if push_hidden_escape(&mut out, c) => {}
            _ => out.push(ch),
        }
    }
    out
}

/// #4320: a character E101 refuses raw in a source file
/// (`almide_lang::lexer::is_hidden_source_char` — C0 / DEL / C1 controls,
/// format characters, line / paragraph separators, the Tags block) is
/// written as its `\u{..}` escape, in C-418's spelling (lowercase hex, no
/// leading zeros). Every value-rendering path of a quoted literal calls
/// this, so a re-rendered literal decodes to the same characters and never
/// holds one the next parse refuses. Returns whether it wrote the escape.
pub(crate) fn push_hidden_escape(out: &mut String, c: char) -> bool {
    if !almide_lang::lexer::is_hidden_source_char(c) {
        return false;
    }
    let _ = write!(out, "\\u{{{:x}}}", c as u32);
    true
}

fn join_syms(syms: &[Sym], sep: &str) -> String {
    syms.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(sep)
}

/// Infallible write to String — suppresses unwrap() on write!/writeln!
macro_rules! w {
    ($dst:expr, $($arg:tt)*) => {{ let _ = write!($dst, $($arg)*); }};
}
macro_rules! wln {
    ($dst:expr, $($arg:tt)*) => {{ let _ = writeln!($dst, $($arg)*); }};
    ($dst:expr) => {{ let _ = writeln!($dst); }};
}

const INDENT: &str = "  ";

fn ind(depth: usize) -> String { INDENT.repeat(depth) }

fn is_short(expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int { .. } | ExprKind::Float { .. } | ExprKind::Bool { .. }
        | ExprKind::Unit | ExprKind::None | ExprKind::Hole | ExprKind::Placeholder
        | ExprKind::Ident { .. } | ExprKind::TypeName { .. } => true,
        ExprKind::String { value, .. } => value.len() < 40,
        // #2363: an interpolation gets the SAME budget as a plain String,
        // measured on what will actually be printed. Falling through to
        // `_ => false` made every list literal holding one explode onto
        // separate lines at any width — not the 100-column wrap, and nothing
        // the author had split to preserve, just a missing arm. `raw` is the
        // verbatim source when the literal was not rewritten, so it is the
        // exact printed width; without it the holes are bounded by the
        // recursive `is_short` instead of being measured.
        ExprKind::InterpolatedString { parts, raw } => {
            let holes_short = parts.iter().all(|p| match p {
                StringPart::Lit { .. } => true,
                StringPart::Expr { expr } => is_short(expr),
            });
            let width = raw.as_ref().map_or_else(
                || {
                    parts
                        .iter()
                        .map(|p| match p {
                            StringPart::Lit { value } => value.len(),
                            StringPart::Expr { .. } => 0,
                        })
                        .sum()
                },
                String::len,
            );
            holes_short && width < 40
        }
        ExprKind::Some { expr, .. } | ExprKind::Ok { expr, .. } | ExprKind::Err { expr, .. }
        | ExprKind::Paren { expr, .. } => is_short(expr),
        ExprKind::Tuple { elements, .. } => elements.len() <= 4 && elements.iter().all(is_short),
        ExprKind::Call { args, .. } => args.len() <= 2 && args.iter().all(is_short),
        ExprKind::IndexAccess { object, index, .. } => is_short(object) && is_short(index),
        ExprKind::Binary { left, right, .. } => is_short(left) && is_short(right),
        ExprKind::Unary { operand, .. } => is_short(operand),
        _ => false,
    }
}

fn comma_sep<T>(out: &mut String, items: &[T], f: impl Fn(&mut String, &T)) {
    for (i, item) in items.iter().enumerate() {
        if i > 0 { out.push_str(", "); }
        f(out, item);
    }
}

/// Auto-manage imports: add missing stdlib/dependency imports, remove unused ones.
/// `dep_names`: dependency names from almide.toml (empty if no project file).
/// `dep_submodules`: map of short_name → full dotted path for dependency submodules.
/// Returns messages describing changes made.
/// Token-level module-reference SUPERSET: every identifier immediately
/// followed by `.` in the source. Total by construction — unlike the AST
/// walk below, there is no traversal to grow holes in. Drives REMOVAL
/// decisions only: a false KEEP (a local var that shadows a module name)
/// is harmless, while a false REMOVE silently broke real programs twice
/// (type-position-only imports; a match-subject `json.parse` missed by a
/// wildcard arm). Additions keep using the precise AST walk.
fn token_module_refs(source: &str) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    use almide_lang::lexer::{Lexer, TokenType};
    // Trivia is dropped before windowing: a method chain may break the line
    // before its `.` (#1091), so `json\n  .parse(s)` must still register as a
    // reference to `json` — otherwise the REMOVE side would delete the very
    // import that call needs.
    let tokens: Vec<_> = Lexer::tokenize(source)
        .into_iter()
        .filter(|t| !matches!(t.token_type, TokenType::Newline | TokenType::Comment))
        .collect();
    let mut refs: std::collections::HashMap<String, std::collections::HashSet<String>> = Default::default();
    for w in tokens.windows(3) {
        if matches!(w[0].token_type, TokenType::Ident | TokenType::TypeName)
            && matches!(w[1].token_type, TokenType::Dot)
        {
            let fields = refs.entry(w[0].value.clone()).or_default();
            if matches!(w[2].token_type, TokenType::Ident | TokenType::TypeName) {
                fields.insert(w[2].value.clone());
            }
        }
    }
    refs
}

/// ADD-side precision gate: only auto-import a stdlib module when at least
/// one `name.field` usage names a function that module actually DEFINES —
/// a LOCAL variable that happens to share a stdlib module's name (`let path
/// = ...; path.starts_with(..)`) must not get a spurious `import path`
/// injected over it (which re-routes the call to the module and breaks the
/// build). Verified against the bundled stdlib source; modules without
/// bundled source stay on the old behavior.
fn stdlib_module_defines_any(module: &str, fields: Option<&std::collections::HashSet<String>>) -> bool {
    let Some(fields) = fields else { return false };
    match almide_lang::stdlib_info::bundled_source(module) {
        Some(src) => fields.iter().any(|f| src.contains(&format!("fn {}(", f))),
        None => true,
    }
}

/// The `(display_name, path_segments)` of an import `name` still needs — a
/// Tier-2 stdlib module that actually DEFINES one of the referenced items, a
/// declared dependency, or a dependency SUBMODULE (`python` →
/// `bindgen.bindings.python`). `None` means nothing to add for this name.
fn import_to_add(
    name: &str,
    token_refs: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    dep_set: &std::collections::HashSet<&str>,
    dep_submodules: &std::collections::HashMap<String, String>,
) -> Option<(String, Vec<String>)> {
    if almide_lang::stdlib_info::is_any_stdlib(name) {
        return stdlib_module_defines_any(name, token_refs.get(name))
            .then(|| (name.to_string(), vec![name.to_string()]));
    }
    if dep_set.contains(name) {
        return Some((name.to_string(), vec![name.to_string()]));
    }
    let full_path = dep_submodules.get(name)?;
    Some((full_path.clone(), full_path.split('.').map(String::from).collect()))
}

/// Should this import declaration survive the unused-import sweep?
///
/// `_`-prefixed and `self` imports are always kept (they are deliberate), and
/// liveness consults the token-level SUPERSET as well as the AST walk: deleting
/// a live import destroys the program, so recall beats precision here.
/// Every stdlib-owned variant case → the module owning its type (`V4` →
/// `net`), read from the bundled declarations of `STDLIB_OWNED_TYPES`.
fn stdlib_owned_ctor_owners() -> &'static std::collections::HashMap<String, &'static str> {
    static OWNERS: std::sync::OnceLock<std::collections::HashMap<String, &'static str>> = std::sync::OnceLock::new();
    OWNERS.get_or_init(|| {
        let mut out = std::collections::HashMap::new();
        for (module, ty) in almide_lang::stdlib_info::stdlib_owned_types().iter().copied() {
            let Some(source) = almide_lang::stdlib_info::bundled_source(module) else { continue };
            let Some(program) = almide_lang::parse_cached(source) else { continue };
            for decl in &program.decls {
                let Decl::Type { name, ty: TypeExpr::Variant { cases, .. }, .. } = decl else { continue };
                if name.as_str() != ty { continue; }
                for case in cases {
                    let (VariantCase::Unit { name } | VariantCase::Tuple { name, .. } | VariantCase::Record { name, .. }) = case;
                    out.entry(name.as_str().to_string()).or_insert(module);
                }
            }
        }
        out
    })
}

/// The stdlib modules a file uses through a BARE spelling, with no `m.` in
/// front: a stdlib-owned type name (`a: IpAddr`) or a case of a stdlib-owned
/// variant (`V4(..)`). The checker's E060 counts these as uses of the owning
/// module's import (#1853), so removal must too — token level, like
/// `token_module_refs`, and a name the file declares itself is its own.
fn bare_stdlib_owned_refs(program: &Program, source: &str) -> std::collections::HashSet<&'static str> {
    use almide_lang::lexer::{Lexer, TokenType};
    let mut declared: std::collections::HashSet<String> = Default::default();
    for decl in &program.decls {
        let Decl::Type { name, ty, .. } = decl else { continue };
        declared.insert(name.as_str().to_string());
        if let TypeExpr::Variant { cases, .. } = ty {
            for case in cases {
                let (VariantCase::Unit { name } | VariantCase::Tuple { name, .. } | VariantCase::Record { name, .. }) = case;
                declared.insert(name.as_str().to_string());
            }
        }
    }
    let tokens: Vec<_> = Lexer::tokenize(source)
        .into_iter()
        .filter(|t| !matches!(t.token_type, TokenType::Newline | TokenType::Comment))
        .collect();
    let mut out = std::collections::HashSet::new();
    for (i, t) in tokens.iter().enumerate() {
        if !matches!(t.token_type, TokenType::TypeName) || declared.contains(&t.value) {
            continue;
        }
        if i > 0 && matches!(tokens[i - 1].token_type, TokenType::Dot) {
            continue;
        }
        let owner = almide_lang::stdlib_info::stdlib_owned_type_owner(&t.value)
            .or_else(|| stdlib_owned_ctor_owners().get(&t.value).copied());
        if let Some(m) = owner {
            out.insert(m);
        }
    }
    out
}

fn import_is_live(
    d: &Decl,
    used: &std::collections::HashSet<String>,
    token_refs: &std::collections::HashMap<String, std::collections::HashSet<String>>,
    bare_owned: &std::collections::HashSet<&'static str>,
) -> bool {
    let Decl::Import { path, alias, .. } = d else { return true };
    let name = alias
        .as_ref()
        .map(|a| a.to_string())
        .unwrap_or_else(|| path.last().map(|s| s.to_string()).unwrap_or_default());
    if name.starts_with('_') || path.first().map(|s| s.as_str()) == Some("self") {
        return true;
    }
    // A bare stdlib-owned type or case (`IpAddr`, `V4`) uses the import of
    // the module that owns it, whatever alias the import carries.
    if path.len() == 1 && bare_owned.contains(path[0].as_str()) {
        return true;
    }
    // #4043: `import ffi` is the opt-in a `@memory_unsafe` call needs (E100
    // without it), so a file that calls one — a deprecated `bytes` raw-pointer
    // spelling, say — uses the import even when it never writes `ffi.`.
    let opt_in = path.len() == 1 && path[0].as_str() == almide_lang::stdlib_info::MEMORY_UNSAFE_OPT_IN;
    if opt_in
        && token_refs.iter().any(|(m, fields)| {
            fields.iter().any(|f| almide_lang::stdlib_info::is_memory_unsafe_stdlib_fn(m, f))
        })
    {
        return true;
    }
    used.contains(&name) || token_refs.contains_key(&name)
}

/// #1129: `comment_map` is walked POSITIONALLY (module?, imports…, decls…), so
/// dropping an import must drop its comment slot too — otherwise every later
/// declaration reads its PREDECESSOR's comments and the labels silently attach
/// to the wrong fn (the one artifact the compiler cannot reconstruct, #1090's
/// principle). The dropped import's OWN leading comments belong to whatever now
/// occupies that position — prepend them, never discard.
fn carry_dropped_comment_slots(comment_map: &mut Vec<Vec<String>>, dropped_slots: Vec<usize>) {
    for slot in dropped_slots.into_iter().rev() {
        if slot >= comment_map.len() {
            continue;
        }
        let carried = comment_map.remove(slot);
        if carried.is_empty() {
            continue;
        }
        match comment_map.get_mut(slot) {
            Some(next) => {
                let mut merged = carried;
                merged.extend(std::mem::take(next));
                *next = merged;
            }
            None => comment_map.push(carried),
        }
    }
}

/// The stdlib module a file is the source of: `stdlib/<name>.almd` whose
/// `<name>` is a bundled module. Such a file calls its own functions as
/// `<name>.f`, and that use names the file itself, never a module to import.
pub fn stdlib_source_module(file: &str) -> Option<String> {
    let path = std::path::Path::new(file);
    if path.extension()? != "almd" || path.parent()?.file_name()? != "stdlib" {
        return None;
    }
    let name = path.file_stem()?.to_str()?;
    almide_lang::stdlib_info::is_bundled_module(name).then(|| name.to_string())
}

pub fn auto_imports(program: &mut Program, source: &str, dep_names: &[String], dep_submodules: &std::collections::HashMap<String, String>) -> Vec<String> {
    auto_imports_in(program, source, dep_names, dep_submodules, None)
}

/// [`auto_imports`] for a file that is itself the module `own` (a stdlib
/// source, [`stdlib_source_module`]): `own` is never imported, since a module
/// that imports itself has no end to its loading.
pub fn auto_imports_in(
    program: &mut Program,
    source: &str,
    dep_names: &[String],
    dep_submodules: &std::collections::HashMap<String, String>,
    own: Option<&str>,
) -> Vec<String> {
    use std::collections::HashSet;
    let mut messages = Vec::new();

    // Collect existing import names (canonical paths)
    let existing: HashSet<String> = program.imports.iter()
        .filter_map(|d| match d {
            Decl::Import { path, .. } =>
                Some(path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".")),
            _ => None,
        })
        .collect();
    // #4192: the names the existing imports already BIND — `import self.lexer`
    // binds `lexer`, `import a.b as c` binds `c`. A use of a bound name is
    // already resolved; adding a dependency's same-named module would make it
    // ambiguous.
    let bound: HashSet<String> = program.imports.iter()
        .filter_map(|d| match d {
            Decl::Import { path, names: None, alias, .. } =>
                alias.as_ref().or(path.last()).map(|s| s.as_str().to_string()),
            _ => None,
        })
        .collect();

    // Collect module identifiers used in member access patterns (module.func)
    let mut used = HashSet::new();
    for decl in &program.decls {
        collect_module_refs_decl(decl, &mut used);
    }
    let token_refs = token_module_refs(source);
    let bare_owned = bare_stdlib_owned_refs(program, source);

    // Also check auto-imported stdlib (Tier 1) — these don't need explicit import.
    // Both lists come from the registry: the resolver seeds `ImportTable::new`
    // from the same `TIER1_ALWAYS_ACCESSIBLE`, so fmt cannot add an import the
    // checker would report as redundant.
    let auto_imported: HashSet<&str> = almide_lang::stdlib_info::AUTO_IMPORT_BUNDLED.iter().copied().collect();
    let tier1: HashSet<&str> = almide_lang::stdlib_info::TIER1_ALWAYS_ACCESSIBLE.iter().copied().collect();

    let dep_set: HashSet<&str> = dep_names.iter().map(|s| s.as_str()).collect();

    let mut to_add: Vec<(String, Vec<String>)> = used
        .iter()
        .filter(|name| {
            !existing.contains(name.as_str())
                && own != Some(name.as_str())
                && !bound.contains(name.as_str())
                && !auto_imported.contains(name.as_str())
                && !tier1.contains(name.as_str())
        })
        .filter_map(|name| {
            import_to_add(name, &token_refs, &dep_set, dep_submodules)
        })
        .collect();
    to_add.sort_by(|a, b| a.0.cmp(&b.0));
    // #4192: `comment_map` is positional (module?, imports…, decls…), so an
    // appended import takes an EMPTY comment slot of its own — otherwise it
    // inherits the first declaration's comments and they print above it.
    let module_slots = usize::from(matches!(program.decls.first(), Some(Decl::Module { .. })));
    for (display, segments) in to_add {
        let path: Vec<Sym> = segments.iter().map(|s| almide_base::intern::sym(s)).collect();
        let slot = module_slots + program.imports.len();
        if slot <= program.comment_map.len() {
            program.comment_map.insert(slot, Vec::new());
        }
        program.imports.push(Decl::Import { path, names: None, alias: None, span: None });
        messages.push(format!("Added `import {}`", display));
    }

    // Remove unused imports (keep _ prefixed, self imports, and auto-imported).
    // Removal consults the token-level SUPERSET, not the AST walk: deleting a
    // live import destroys the program, so recall beats precision here.
    let before_len = program.imports.len();
    // #1129: `comment_map` is walked POSITIONALLY (module?, imports…, decls…),
    // so dropping an import must drop its comment slot too — otherwise every
    // later declaration reads its PREDECESSOR's comments and the labels
    // silently attach to the wrong fn (the one artifact the compiler cannot
    // reconstruct, #1090's principle).
    let module_slots = usize::from(matches!(program.decls.first(), Some(Decl::Module { .. })));
    let mut import_idx = 0usize;
    let mut dropped_slots: Vec<usize> = Vec::new();
    program.imports.retain(|d| {
        let slot = module_slots + import_idx;
        import_idx += 1;
        let keep = import_is_live(d, &used, &token_refs, &bare_owned);
        if !keep {
            dropped_slots.push(slot);
        }
        keep
    });
    carry_dropped_comment_slots(&mut program.comment_map, dropped_slots);
    let removed = before_len - program.imports.len();
    if removed > 0 {
        messages.push(format!("Removed {} unused import(s)", removed));
    }

    messages
}

/// Every module name a declaration references, in EVERY position the parser
/// keeps one: signatures, parameter DEFAULTS, generic bounds, `deriving`
/// conformances, protocol method signatures, test `where` clauses, record
/// field defaults — and every expression, through the shared AST visitor.
///
/// Exhaustive over `Decl` with no wildcard, so a new declaration form fails to
/// compile here until its references are declared. A position missed here is a
/// deleted import (#3168: a block's TAIL expression was never walked, so an
/// import used only in `"${consts.LIMIT}"` on the last line of a fn was
/// removed and the formatted file no longer checked).
fn collect_module_refs_decl(decl: &Decl, used: &mut std::collections::HashSet<String>) {
    match decl {
        Decl::Fn { generics, params, return_type, body, .. } => {
            collect_module_refs_generics(generics, used);
            collect_module_refs_params(params, used);
            collect_module_refs_type(return_type, used);
            if let Some(body) = body { collect_module_refs_expr(body, used); }
        }
        Decl::Test { body, where_clauses, .. } => {
            collect_module_refs_test_wheres(where_clauses, used);
            collect_module_refs_expr(body, used);
        }
        Decl::TestWhereDef { clauses, .. } => collect_module_refs_test_wheres(clauses, used),
        Decl::TopLet { ty, value, .. } => {
            if let Some(te) = ty { collect_module_refs_type(te, used); }
            collect_module_refs_expr(value, used);
        }
        Decl::Type { ty, deriving_refs, generics, .. } => {
            collect_module_refs_type(ty, used);
            collect_module_refs_protocol_refs(deriving_refs.as_deref(), used);
            collect_module_refs_generics(generics, used);
        }
        Decl::Protocol { generics, methods, .. } => {
            collect_module_refs_generics(generics, used);
            for m in methods {
                collect_module_refs_params(&m.params, used);
                collect_module_refs_type(&m.return_type, used);
            }
        }
        Decl::Module { .. } | Decl::Import { .. } => {}
    }
}

/// Parameter types AND default values (`s: String = "${consts.LIMIT}"`).
fn collect_module_refs_params(params: &[Param], used: &mut std::collections::HashSet<String>) {
    for p in params {
        collect_module_refs_type(&p.ty, used);
        if let Some(d) = &p.default { collect_module_refs_expr(d, used); }
    }
}

/// Generic parameters: a qualified bound (`[R: ports.Repository[K, V]]`) and a
/// structural bound's types.
fn collect_module_refs_generics(
    generics: &Option<Vec<GenericParam>>,
    used: &mut std::collections::HashSet<String>,
) {
    for g in generics.iter().flatten() {
        collect_module_refs_protocol_refs(g.bound_refs.as_deref(), used);
        if let Some(sb) = &g.structural_bound { collect_module_refs_type(sb, used); }
    }
}

/// A protocol reference's module qualifier and type arguments.
fn collect_module_refs_protocol_refs(
    refs: Option<&[ProtocolRef]>,
    used: &mut std::collections::HashSet<String>,
) {
    for r in refs.into_iter().flatten() {
        if let Some(m) = &r.module { used.insert(m.to_string()); }
        collect_module_refs_types(&r.args, used);
    }
}

fn collect_module_refs_test_wheres(wheres: &[TestWhere], used: &mut std::collections::HashSet<String>) {
    for w in wheres {
        match w {
            TestWhere::Bind { value, .. } => collect_module_refs_expr(value, used),
            TestWhere::Override { path, value } => {
                if path.len() > 1 { used.insert(path[0].to_string()); }
                collect_module_refs_expr(value, used);
            }
            TestWhere::CallResponse { target, params, response } => {
                if target.len() > 1 { used.insert(target[0].to_string()); }
                for p in params { collect_module_refs_pattern(p, used); }
                collect_module_refs_expr(response, used);
            }
            TestWhere::Case { bindings, .. } => collect_module_refs_test_wheres(bindings, used),
        }
    }
}

/// Type-position module references (`varlib.Policy` in a signature, variant
/// payload, record field, alias target, or annotation) count as usages too —
/// without this walk, an import used ONLY in type position was deleted as
/// "unused", silently breaking the file.
fn collect_module_refs_type(te: &TypeExpr, used: &mut std::collections::HashSet<String>) {
    match te {
        TypeExpr::Simple { name } => insert_type_name_prefix(name.as_str(), used),
        TypeExpr::Generic { name, args } => {
            // `!` and `?` are the pseudo-generic effect/Option spellings, not
            // module-qualified names.
            if name.as_str() != "!" && name.as_str() != "?" {
                insert_type_name_prefix(name.as_str(), used);
            }
            collect_module_refs_types(args, used);
        }
        TypeExpr::Record { fields } | TypeExpr::OpenRecord { fields } => {
            collect_module_refs_field_types(fields, used)
        }
        TypeExpr::Fn { params, ret, is_effect: _ } => {
            collect_module_refs_types(params, used);
            collect_module_refs_type(ret, used);
        }
        TypeExpr::Tuple { elements } | TypeExpr::Union { members: elements } => {
            collect_module_refs_types(elements, used)
        }
        TypeExpr::Variant { cases, .. } => {
            for c in cases {
                collect_module_refs_variant_case(c, used);
            }
        }
        TypeExpr::ConstLit { .. } => {}
    }
}

/// [`collect_module_refs_type`] over a sequence of types.
fn collect_module_refs_types(tes: &[TypeExpr], used: &mut std::collections::HashSet<String>) {
    for te in tes {
        collect_module_refs_type(te, used);
    }
}

/// [`collect_module_refs_type`] over a record's field types.
fn collect_module_refs_field_types(
    fields: &[FieldType],
    used: &mut std::collections::HashSet<String>,
) {
    for f in fields {
        collect_module_refs_type(&f.ty, used);
        // A field DEFAULT is an expression (`label: String = "${consts.X}"`).
        if let Some(d) = &f.default { collect_module_refs_expr(d, used); }
    }
}

fn insert_type_name_prefix(name: &str, used: &mut std::collections::HashSet<String>) {
    if let Some((prefix, _)) = name.rsplit_once('.') {
        used.insert(prefix.to_string());
        // Submodule path (`a.b.Type`): the import binds the LAST segment.
        if let Some((_, last)) = prefix.rsplit_once('.') {
            used.insert(last.to_string());
        }
    }
}

fn collect_module_refs_variant_case(c: &VariantCase, used: &mut std::collections::HashSet<String>) {
    match c {
        VariantCase::Unit { .. } => {}
        VariantCase::Tuple { fields, .. } => {
            for f in fields { collect_module_refs_type(f, used); }
        }
        VariantCase::Record { fields, .. } => collect_module_refs_field_types(fields, used),
    }
}

/// Collect the module names an expression references, for `auto_imports`.
///
/// The traversal is NOT this file's: it is `ast::visit_expr`, the exhaustive
/// read-only visitor every other observer of the tree uses (no wildcard arm —
/// a new `ExprKind` fails to compile there until its children are declared).
/// The hand-written walk it replaces had its own child list, and that list had
/// holes: a block's tail expression, call named arguments, `if let`, ranges,
/// spreads, maps, `?.`, and every `${}` hole that sat in one of them (#3168).
/// What remains here is only what the visitor does not do — read the NAMES
/// and TYPES a node carries — in [`collect_module_refs_node`].
fn collect_module_refs_expr(expr: &Expr, used: &mut std::collections::HashSet<String>) {
    visit_expr(expr, &mut |e: &Expr| collect_module_refs_node(e, used));
}

/// The module names ONE node spells itself (its children are the visitor's).
fn collect_module_refs_node(e: &Expr, used: &mut std::collections::HashSet<String>) {
    match &e.kind {
        ExprKind::Member { object, .. } => {
            if let ExprKind::Ident { name, .. } = &object.kind {
                used.insert(name.to_string());
            }
        }
        ExprKind::TypeName { name } => insert_type_name_prefix(name.as_str(), used),
        ExprKind::Record { name: Some(name), .. } => insert_type_name_prefix(name.as_str(), used),
        ExprKind::Call { type_args: Some(tas), .. } => collect_module_refs_types(tas, used),
        ExprKind::TypeAscription { ty, .. } => collect_module_refs_type(ty, used),
        ExprKind::Lambda { params, .. } => {
            for p in params {
                if let Some(t) = &p.ty { collect_module_refs_type(t, used); }
            }
        }
        ExprKind::Match { arms, .. } => {
            for arm in arms { collect_module_refs_pattern(&arm.pattern, used); }
        }
        ExprKind::Block { stmts, .. } | ExprKind::ForIn { body: stmts, .. }
        | ExprKind::While { body: stmts, .. } => collect_module_refs_stmt_types(stmts, used),
        // The fan family is visited SHALLOWLY by contract (the visitor applies
        // `f` to the budget/body without descending): walk those subtrees here.
        ExprKind::FanBounded { budget: a, body: b } | ExprKind::FanTimeout { deadline: a, body: b } => {
            collect_module_refs_expr(a, used);
            collect_module_refs_expr(b, used);
        }
        ExprKind::FanRace { budget, .. } => {
            if let Some(b) = budget { collect_module_refs_expr(b, used); }
        }
        ExprKind::FanRaceMap { budget, list, mapper } => {
            if let Some(b) = budget { collect_module_refs_expr(b, used); }
            collect_module_refs_expr(list, used);
            collect_module_refs_expr(mapper, used);
        }
        _ => {}
    }
}

/// The TYPE annotations and patterns a statement list carries (the visitor
/// walks their expressions).
fn collect_module_refs_stmt_types(stmts: &[Stmt], used: &mut std::collections::HashSet<String>) {
    for s in stmts {
        match s {
            Stmt::Let { ty: Some(te), .. } | Stmt::Var { ty: Some(te), .. } => {
                collect_module_refs_type(te, used)
            }
            Stmt::LetDestructure { pattern, .. } => collect_module_refs_pattern(pattern, used),
            _ => {}
        }
    }
}

/// A pattern's qualified constructor names (`consts.Red`, `shapes.Rect { .. }`).
/// Literal sub-expressions are the visitor's.
fn collect_module_refs_pattern(p: &Pattern, used: &mut std::collections::HashSet<String>) {
    match p {
        Pattern::Constructor { name, args } => {
            insert_type_name_prefix(name.as_str(), used);
            for a in args { collect_module_refs_pattern(a, used); }
        }
        Pattern::RecordPattern { name, fields, .. } => {
            insert_type_name_prefix(name.as_str(), used);
            for f in fields.iter().filter_map(|f| f.pattern.as_ref()) {
                collect_module_refs_pattern(f, used);
            }
        }
        Pattern::Tuple { elements } | Pattern::List { elements, .. } | Pattern::Or { alts: elements } => {
            for x in elements { collect_module_refs_pattern(x, used); }
        }
        Pattern::Some { inner } | Pattern::Ok { inner } | Pattern::Err { inner }
        | Pattern::As { inner, .. } => collect_module_refs_pattern(inner, used),
        Pattern::Literal { value } => collect_module_refs_expr(value, used),
        Pattern::Wildcard | Pattern::Ident { .. } | Pattern::None => {}
    }
}

pub fn format_program(program: &Program) -> String {
    // #1404: install this program's expression-comment bindings for the whole
    // render, so every nested `fmt_expr` can bracket its node.
    with_expr_comments(&program.expr_comments, || format_program_inner(program))
}

fn format_program_inner(program: &Program) -> String {
    let mut out = String::new();
    let cm = &program.comment_map;
    // Auto-imports can move comment slots; the executable header must precede
    // imports and even the dialect stamp, wherever its slot currently lives.
    if let Some(shebang) = cm.iter().flatten().find(|c| c.starts_with("#!")) {
        wln!(out, "{shebang}");
    }
    let mut ci = 0;
    let emit_comments = |out: &mut String, idx: &mut usize| {
        if let Some(comments) = cm.get(*idx) {
            for c in comments.iter().filter(|c| !c.starts_with("#!")) { wln!(out, "{c}"); }
        }
        *idx += 1;
    };
    // The dialect stamp sits above everything, which is also where the parser
    // demands it. Emitted before the module header and before any comment
    // slot is consumed: the stamp is not a declaration and owns no
    // comment_map index, so printing it here leaves the parser's positional
    // comment order (module?, imports…, decls…) exactly as it was.
    if let Some(stamp) = program.dialect {
        wln!(out, "@dialect({})", stamp.epoch);
    }
    // #1323: a legacy `module` header parses into `decls[0]`, but the grammar
    // requires it to PRECEDE every import — so emitting `decls` after `imports`
    // sank it below them and the output no longer parsed. It also owns
    // comment_map slot 0 (the parser's positional order is module?, imports…,
    // decls…), so the module must consume that slot here; otherwise the first
    // import reprints the file header and the module is left bare.
    let module_header = match program.decls.first() {
        Some(d @ Decl::Module { .. }) => Some(d),
        _ => None,
    };
    let header = usize::from(module_header.is_some());
    if let Some(module) = module_header {
        emit_comments(&mut out, &mut ci);
        fmt_decl(&mut out, module, 0);
        out.push('\n');
    }
    for imp in &program.imports {
        // Blank line before the FIRST import only — separating it from the
        // module header above it, when there is one.
        if !out.is_empty() && ci == header { out.push('\n'); }
        emit_comments(&mut out, &mut ci);
        fmt_decl(&mut out, imp, 0);
        out.push('\n');
    }
    for decl in program.decls.iter().skip(header) {
        // The blank line SEPARATES declarations — so it belongs before every one except the
        // first thing in the file. Emitting it unconditionally opened every import-less file
        // with a blank line (#919: the leading-blank diff on every such spec fixture), which
        // is also not idempotent-looking output for a file that starts with a doc comment.
        if !out.is_empty() {
            out.push('\n');
        }
        emit_comments(&mut out, &mut ci);
        fmt_decl(&mut out, decl, 0);
        out.push('\n');
    }
    if let Some(comments) = cm.get(ci) {
        if !comments.is_empty() {
            out.push('\n');
            for c in comments.iter().filter(|c| !c.starts_with("#!")) { wln!(out, "{c}"); }
        }
    }
    out
}

// ── Post-format safety verifier (#1309, Black's `--safe` model) ──────────

/// Verify that formatting preserved the program: the output must (1) still
/// parse, (2) carry the same AST (`Program`'s `Serialize` skips comments and
/// positions, so the comparison is pure structure), and (3) keep every
/// comment — `//` and `/* */` both lex as Comment tokens since #1318.
/// `program` is the exact value `format_program` rendered — after any
/// `auto_imports` mutation — so intentional import edits verify clean.
///
/// A comment the parser has no slot for (an inline `/* */` between two
/// comments, a `//` after a trailing `.` or after `then`) is legal to parse
/// but not attachable by fmt — this check makes fmt REFUSE such files loudly
/// instead of deleting the comment. The attachable positions are the
/// `ExprComments` slots (#1404 inline, #1714 own-line element introducers,
/// #1326 line-end and between-line continuation comments).
pub fn verify_format(original_src: &str, program: &Program, formatted: &str) -> Result<(), String> {
    use almide_lang::lexer::{Lexer, TokenType};
    use almide_lang::parser::Parser;

    let tokens = Lexer::tokenize(formatted);
    let mut parser = Parser::new(tokens);
    let reparsed = match parser.parse() {
        Ok(p) if parser.errors.is_empty() => p,
        Ok(_) => {
            return Err(format!(
                "formatted output has {} parse error(s), first: {}",
                parser.errors.len(),
                parser.errors[0].display()
            ))
        }
        Err(e) => return Err(format!("formatted output no longer parses: {e}")),
    };

    let mut before = serde_json::to_value(program).map_err(|e| e.to_string())?;
    let mut after = serde_json::to_value(&reparsed).map_err(|e| e.to_string())?;
    // `Option[T]` and `T?` are the SAME type by definition — the formatter
    // canonicalizes to the sugar, and that rename must count as conserving
    // (#1511: a legal `Option[Int?]` source could neither format nor pass
    // the fmt gate, because the reparse carried name "?" where the source
    // AST said "Option"). Both sides are normalized identically, so only
    // the spelling is forgiven — arity or argument drift still diverges.
    normalize_option_sugar(&mut before);
    normalize_option_sugar(&mut after);
    // ADR-0012 D3 (#1194): `Result[T, E]`, `T!E`, and (for E = String) `T!`
    // are the SAME type by definition — return position canonicalizes to the
    // marker, so the rename and the elided String must count as conserving.
    // Both sides are normalized identically; arity or argument drift beyond
    // the defined String elision still diverges.
    normalize_marker_sugar(&mut before);
    normalize_marker_sugar(&mut after);
    // #4543: `else none => e` and `else e` are the SAME guard by definition —
    // fmt writes the plain form, so the dropped `none` arm conserves.
    normalize_guard_none_arm(&mut before);
    normalize_guard_none_arm(&mut after);
    if before != after {
        return Err(format!(
            "AST changed by formatting at {}",
            first_divergence(&before, &after, String::from("$"))
        ));
    }

    let count_comments = |s: &str| {
        Lexer::tokenize(s)
            .iter()
            .filter(|t| t.token_type == TokenType::Comment)
            .count()
    };
    let b = count_comments(original_src);
    let a = count_comments(formatted);
    if a < b {
        return Err(format!("{} comment(s) would be lost ({b} → {a})", b - a));
    }
    Ok(())
}

/// Both of `verify_format`'s type-spelling normalizations, for other tools
/// that compare a program with its reprint (`regroup`, #4531).
pub(crate) fn normalize_type_sugar(v: &mut serde_json::Value) {
    normalize_option_sugar(v);
    normalize_marker_sugar(v);
}

/// Rewrite every type node spelled `Option[T]` to its `?`-sugar identity so
/// the AST comparison treats the two spellings as one type (#1511). A node
/// qualifies only with name "Option" AND exactly one type argument — the
/// exact shape `T?` parses to (`TypeExpr::Generic { name: "?", args: [T] }`).
/// A `guard let`'s `fail: none` arm is the plain else (#4543): drop it.
fn normalize_guard_none_arm(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(map) => {
            let is_guard_let = map.get("kind").and_then(|k| k.as_str()) == Some("guard_let");
            let none_arm = map.get("fail").and_then(|f| f.get("kind")).and_then(|k| k.as_str()) == Some("none");
            if is_guard_let && none_arm {
                map.remove("fail");
            }
            for (_, child) in map.iter_mut() {
                normalize_guard_none_arm(child);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items.iter_mut() {
                normalize_guard_none_arm(child);
            }
        }
        _ => {}
    }
}

fn normalize_option_sugar(v: &mut serde_json::Value) {
    match v {
        serde_json::Value::Object(map) => {
            let is_option_1 = map.get("name").and_then(|n| n.as_str()) == Some("Option")
                && map.get("args").and_then(|a| a.as_array()).map(|a| a.len()) == Some(1);
            if is_option_1 {
                map.insert("name".into(), serde_json::Value::String("?".into()));
            }
            for (_, child) in map.iter_mut() {
                normalize_option_sugar(child);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items.iter_mut() {
                normalize_option_sugar(child);
            }
        }
        _ => {}
    }
}

/// Drop a marker's trailing `String` (`T!String` ≡ `T!` — one marker, two
/// spellings) so the AST comparison treats the collapse as conserving
/// (#1194, the marker mirror of [`normalize_option_sugar`]). Deliberately
/// NOT extended to `Result[T, E]` ↔ marker: the two spellings are not
/// behaviorally equivalent (see `fmt_return_type`), so a formatter bug that
/// crossed that line must DIVERGE here, not be forgiven.
fn normalize_marker_sugar(v: &mut serde_json::Value) {
    // TypeExpr is internally tagged (`#[serde(tag = "kind", rename_all =
    // "snake_case")]`): a String atom is `{"kind": "simple", "name": "String"}`.
    fn is_string_simple(v: &serde_json::Value) -> bool {
        v.get("kind").and_then(|k| k.as_str()) == Some("simple")
            && v.get("name").and_then(|n| n.as_str()) == Some("String")
    }
    match v {
        serde_json::Value::Object(map) => {
            let marker_string_tail = map.get("name").and_then(|n| n.as_str()) == Some("!")
                && map
                    .get("args")
                    .and_then(|a| a.as_array())
                    .map(|a| a.len() == 2 && is_string_simple(&a[1]))
                    .unwrap_or(false);
            if marker_string_tail {
                if let Some(args) = map.get_mut("args").and_then(|a| a.as_array_mut()) {
                    args.pop();
                }
            }
            for (_, child) in map.iter_mut() {
                normalize_marker_sugar(child);
            }
        }
        serde_json::Value::Array(items) => {
            for child in items.iter_mut() {
                normalize_marker_sugar(child);
            }
        }
        _ => {}
    }
}

/// The E054 form of a `verify_format` failure (#1464): the same reason,
/// carried as a CODED diagnostic so the formatter's best safety net is
/// visible to the diagnostics machinery — `almide explain E054`, the JSON
/// consumers, the coverage gates — instead of an anonymous string that only
/// a human scrolling stderr ever sees.
pub fn verify_format_diagnostic(file: &str, why: &str) -> almide_base::diagnostic::Diagnostic {
    let mut d = almide_base::diagnostic::Diagnostic::error(
        format!("fmt verification failed — {}", why),
        "Formatting this file would not conserve the program (parse, AST, or \
         comments), so it was left untouched. This is a FORMATTER bug, not a \
         source problem — please report it with the file at \
         https://github.com/almide/almide/issues. Until it is fixed, format \
         the surrounding files and leave this one as it is.",
        "fmt --safe verifier",
    )
    .with_code("E054");
    d.file = Some(file.to_string());
    d
}

/// The first JSON path where the two ASTs diverge — makes a verifier failure
/// report point at the construct instead of dumping two trees.
fn first_divergence(a: &serde_json::Value, b: &serde_json::Value, path: String) -> String {
    use serde_json::Value::{Array, Object};
    let show = |v: &serde_json::Value| {
        let s = v.to_string();
        if s.chars().count() > 80 {
            format!("{}…", s.chars().take(80).collect::<String>())
        } else {
            s
        }
    };
    match (a, b) {
        (Object(ma), Object(mb)) => {
            for (k, va) in ma {
                match mb.get(k) {
                    Some(vb) if va != vb => return first_divergence(va, vb, format!("{path}.{k}")),
                    Option::None => return format!("{path}.{k} (removed)"),
                    _ => {}
                }
            }
            for k in mb.keys() {
                if !ma.contains_key(k) {
                    return format!("{path}.{k} (added)");
                }
            }
            path
        }
        (Array(va), Array(vb)) => {
            for (i, (x, y)) in va.iter().zip(vb).enumerate() {
                if x != y {
                    return first_divergence(x, y, format!("{path}[{i}]"));
                }
            }
            if va.len() != vb.len() {
                return format!("{path} (length {} → {})", va.len(), vb.len());
            }
            path
        }
        _ => format!("{path}: {} → {}", show(a), show(b)),
    }
}

/// Render a generic `@name(args)` attribute back to source. Mirrors
/// the parser's accepted shapes: bare `@name`, positional args, and
/// `name=value` named args. String values are re-quoted with `"`;
/// the parser never records the raw source quote style.
fn format_attribute(attr: &Attribute) -> String {
    let mut out = String::new();
    out.push('@');
    out.push_str(&attr.name);
    if attr.args.is_empty() {
        return out;
    }
    out.push('(');
    for (i, arg) in attr.args.iter().enumerate() {
        if i > 0 { out.push_str(", "); }
        if let Some(n) = &arg.name {
            out.push_str(n);
            out.push('=');
        }
        push_attr_value(&mut out, &arg.value);
    }
    out.push(')');
    out
}

/// One attribute argument value. Extracted from `format_attribute` — the string
/// case's escape table nested inside the argument loop was the whole cost.
fn push_attr_value(out: &mut String, value: &AttrValue) {
    match value {
        AttrValue::String { value } => {
            out.push('"');
            for ch in value.chars() {
                match ch {
                    '\\' => out.push_str("\\\\"),
                    '"' => out.push_str("\\\""),
                    '\n' => out.push_str("\\n"),
                    '\r' => out.push_str("\\r"),
                    '\t' => out.push_str("\\t"),
                    c => out.push(c),
                }
            }
            out.push('"');
        }
        AttrValue::Int { value } => out.push_str(&value.to_string()),
        AttrValue::Bool { value } => out.push_str(if *value { "true" } else { "false" }),
        AttrValue::Ident { name } => out.push_str(name),
    }
}

fn fmt_vis(out: &mut String, vis: &Visibility) {
    match vis {
        Visibility::Local => out.push_str("local "),
        Visibility::Mod => out.push_str("mod "),
        Visibility::Public => {}
    }
}

fn fmt_generics(out: &mut String, params: &[GenericParam]) {
    out.push('[');
    comma_sep(out, params, |out, gp| {
        out.push_str(&self::name(&gp.name));
        if let Some(ref sb) = gp.structural_bound {
            out.push_str(": "); fmt_type(out, sb, 0);
        } else if let Some(ref bounds) = gp.bounds {
            if !bounds.is_empty() {
                out.push_str(": ");
                fmt_protocol_refs(out, bounds, &gp.bound_refs, " + ");
            }
        }
    });
    out.push(']');
}

/// A bound / conformance list, each entry with the qualifier and type
/// arguments its `ProtocolRef` carries (#1589).
fn fmt_protocol_refs(out: &mut String, names: &[Sym], refs: &Option<Vec<ProtocolRef>>, sep: &str) {
    for (i, n) in names.iter().enumerate() {
        if i > 0 { out.push_str(sep); }
        let r = protocol_ref_at(refs, i);
        if let Some(m) = r.and_then(|r| r.module) { w!(out, "{m}."); }
        out.push_str(n);
        if let Some(r) = r.filter(|r| !r.args.is_empty()) {
            out.push('[');
            comma_sep(out, &r.args, |out, a| fmt_type(out, a, 0));
            out.push(']');
        }
    }
}

fn maybe_generics(out: &mut String, generics: &Option<Vec<GenericParam>>) {
    if let Some(gps) = generics { if !gps.is_empty() { fmt_generics(out, gps); } }
}

/// A `self` param typed `Self` is the parser's sugar for bare `self` — the
/// parser can never actually produce a *written-out* `self: Self` (that's a
/// syntax error, `self` always consumes the whole param). Printing `p.name: p.ty`
/// unconditionally here would emit exactly that unparseable text and break
/// `fmt`'s idempotence the moment a source file uses the sugar.
fn is_bare_self_param(p: &Param) -> bool {
    p.name.as_str() == "self" && matches!(&p.ty, TypeExpr::Simple { name } if name.as_str() == "Self")
}

/// `[vis] type Name[generics][: deriving] = Ty`.
fn fmt_decl_type(out: &mut String, decl: &Decl, depth: usize) {
    let Decl::Type { name, ty, deriving, deriving_refs, visibility, generics, .. } = decl else { unreachable!() };
    out.push_str(&ind(depth));
    fmt_vis(out, visibility);
    w!(out, "type {}", self::name(name));
    maybe_generics(out, generics);
    if let Some(d) = deriving {
        if !d.is_empty() {
            out.push_str(": ");
            fmt_protocol_refs(out, d, deriving_refs, ", ");
        }
    }
    if matches!(ty, TypeExpr::Variant { .. }) {
        // Decided once, here: a one-case-per-line variant starts on the next
        // line, so no space follows `=` (the old output ended `type C = `).
        let multiline = variant_is_multiline(ty, current_col(out) + " = ".len(), depth);
        out.push_str(if multiline { " =" } else { " = " });
        fmt_variant_cases(out, ty, depth, multiline);
        return;
    }
    out.push_str(" = ");
    fmt_type(out, ty, depth);
}

/// `[vis] let|var name[: Ty] = expr`.
fn fmt_decl_top_let(out: &mut String, decl: &Decl, depth: usize) {
    let Decl::TopLet { name, ty, value, visibility, mutable, .. } = decl else { unreachable!() };
    out.push_str(&ind(depth));
    fmt_vis(out, visibility);
    w!(out, "{} {}", if *mutable { "var" } else { "let" }, field_name(name));
    if let Some(te) = ty {
        out.push_str(": ");
        fmt_type(out, te, depth);
    }
    out.push_str(" = ");
    fmt_expr(out, value, depth);
}

fn fmt_decl(out: &mut String, decl: &Decl, depth: usize) {
    let i = ind(depth);
    match decl {
        Decl::Module { path, .. } => { w!(out, "{i}module {}", join_syms(path, ".")); }
        Decl::Import { path, names, alias, .. } => {
            w!(out, "{i}import {}", join_syms(path, "."));
            if let Some(n) = names { w!(out, ".{{{}}}", join_syms(n, ", ")); }
            if let Some(a) = alias { w!(out, " as {a}"); }
        }
        Decl::Type { .. } => fmt_decl_type(out, decl, depth),
        Decl::TopLet { .. } => fmt_decl_top_let(out, decl, depth),
        Decl::Fn { .. } => fmt_decl_fn(out, decl, depth),
        Decl::Test { .. } => fmt_decl_test(out, decl, depth),
        Decl::TestWhereDef { .. } => {} // test where defs don't need formatting (internal)
        Decl::Protocol { .. } => fmt_decl_protocol(out, decl, depth),
    }
}

fn fmt_decl_fn(out: &mut String, decl: &Decl, depth: usize) {
    let Decl::Fn { name, effect, scoped, visibility, params, return_type, body, extern_attrs, export_attrs, attrs, generics, span, .. } = decl else { unreachable!() };
    let i = ind(depth);
    for a in extern_attrs {
        let promise = if a.returns_promise { ", returns: promise" } else { "" };
        wln!(out, "{i}@extern({}, \"{}\", \"{}\"{promise})", a.target, escape_dquoted(a.module.as_str()), escape_dquoted(a.function.as_str()));
    }
    for a in export_attrs {
        let address = if a.returns_address { ", returns: address" } else { "" };
        wln!(out, "{i}@export({}, \"{}\"{address})", a.target, escape_dquoted(a.symbol.as_str()));
    }
    for a in attrs { wln!(out, "{i}{}", format_attribute(a)); }
    out.push_str(&i); fmt_vis(out, visibility);
    // `[vis] scoped effect fn` — the qualifier order the grammar fixes (#1997).
    if *scoped { out.push_str("scoped "); }
    if matches!(effect, Some(true)) { out.push_str("effect "); }
    w!(out, "fn {}", self::name(name));
    maybe_generics(out, generics);
    out.push('(');
    comma_sep(out, params, |out, p| {
        // `mut` is semantic (mutable-borrow param) — dropping it
        // turned every in-place mutator call into E032.
        if p.is_mut { out.push_str("mut "); }
        if is_bare_self_param(p) {
            out.push_str("self");
        } else {
            w!(out, "{}: ", self::name(&p.name)); fmt_type(out, &p.ty, depth);
        }
        if let Some(ref d) = p.default { out.push_str(" = "); fmt_expr(out, d, depth); }
    });
    out.push_str(") -> "); fmt_return_type(out, return_type, depth);
    let Some(b) = body else { return };
    if if_body_breaks_before(out, b, *span, depth) {
        w!(out, " =\n{}", ind(depth + 1));
        fmt_expr(out, b, depth + 1);
    } else {
        out.push_str(" = ");
        fmt_expr(out, b, depth);
    }
}

/// #3393: an `if` body goes on the line below the signature — the
/// `=\n  if … then …\n  else …` shape of the cheatsheet's recursion idiom —
/// when the author put it there (idempotent: the output re-parses that way),
/// or when its head `if <cond> then <then>` would not fit on the signature
/// line. The old layout always hoisted it onto the signature line, where the
/// width rule then exploded a two-argument call in the `then` arm to make
/// room. The head is measured UNEXPLODED (each part rendered on its own, its
/// first line taken — a braced `then` counts as `{`), so the decision cannot
/// depend on the explosion it exists to prevent; a fitting `= if c then a`
/// followed by `else` on the next line stays as fmt has always printed it.
fn if_body_breaks_before(out: &str, body: &Expr, decl: Option<Span>, depth: usize) -> bool {
    let ExprKind::If { cond, then, .. } = &body.kind else { return false };
    if let (Some(d), Some(b)) = (decl, body.span) {
        if b.line > d.line {
            return true;
        }
    }
    let first_line_width = |e: &Expr| {
        let mut s = String::new();
        fmt_expr(&mut s, e, depth);
        s.lines().next().unwrap_or("").chars().count()
    };
    let head = "if ".len() + first_line_width(cond) + " then ".len() + first_line_width(then);
    current_col(out) + " = ".len() + head > MAX_WIDTH
}

fn fmt_decl_test(out: &mut String, decl: &Decl, depth: usize) {
    let Decl::Test { name, body, where_clauses, .. } = decl else { unreachable!() };
    let i = ind(depth);
    // `where` clauses are the test's data — dropping them deleted
    // the bindings the body reads (E003 after formatting).
    w!(out, "{i}test \"{}\"", escape_dquoted(name));
    let cases: Vec<&TestWhere> = where_clauses.iter()
        .filter(|wc| matches!(wc, TestWhere::Case { .. })).collect();
    let binds: Vec<&TestWhere> = where_clauses.iter()
        .filter(|wc| !matches!(wc, TestWhere::Case { .. })).collect();
    for wc in &binds {
        out.push('\n');
        w!(out, "{i}  ");
        fmt_test_where(out, wc, depth);
    }
    if !cases.is_empty() {
        out.push_str(" where [\n");
        for c in &cases {
            w!(out, "{i}  ");
            fmt_test_where(out, c, depth);
            out.push_str(",\n");
        }
        w!(out, "{i}]");
    }
    if !binds.is_empty() { out.push('\n'); w!(out, "{i}"); } else { out.push(' '); }
    fmt_expr(out, body, depth);
}

fn fmt_decl_protocol(out: &mut String, decl: &Decl, depth: usize) {
    let Decl::Protocol { name, generics, methods, .. } = decl else { unreachable!() };
    let i = ind(depth);
    // The protocol's own parameters (`protocol Repository[K, V]`) are part
    // of its declaration; dropping them turned every `K` in a method into an
    // unknown type on the next parse.
    let mut head = String::new();
    maybe_generics(&mut head, generics);
    wln!(out, "{i}protocol {name}{head} {{");
    let inner = "  ".repeat(depth + 1);
    for m in methods {
        let effect = if m.effect { "effect " } else { "" };
        let mut params_str = String::new();
        for (j, p) in m.params.iter().enumerate() {
            if j > 0 { params_str.push_str(", "); }
            // `mut` is semantic here exactly as in fmt_decl_fn (a mutable-borrow
            // receiver/param — `fn bump(mut self: Self, by: Int)`); dropping it
            // failed the AST-conservation verifier on every protocol spelling a
            // mut method (#1559). A MUT self keeps the TYPED spelling it has
            // always printed as: `mut self` parses too since #1589, but
            // switching the printed form would re-format every protocol that
            // already declares a mut receiver.
            if p.is_mut { params_str.push_str("mut "); }
            if is_bare_self_param(p) && !p.is_mut {
                params_str.push_str("self");
            } else {
                params_str.push_str(&self::name(&p.name));
                params_str.push_str(": ");
                fmt_type(&mut params_str, &p.ty, 0);
            }
        }
        let mut ret_str = String::new();
        fmt_type(&mut ret_str, &m.return_type, 0);
        wln!(out, "{inner}{effect}fn {name}({params_str}) -> {ret_str}", name = self::name(&m.name));
    }
    w!(out, "{i}}}");
}

/// ADR-0010 D3: `T?` is the canonical Option spelling — the pseudo-generic `?`
/// prints back as written, and a written `Option[T]` NORMALIZES to the same
/// shorthand. The inner takes parens whenever the bare rendering would not
/// re-parse under the atom-binding rule: fn types (`((A) -> B)?`), nested Option
/// (`(Int?)?` — `T??` would lex as the `??` operator), records/variants. A tuple
/// already renders parenthesized.
fn fmt_option_shorthand(out: &mut String, inner: &TypeExpr, depth: usize) {
    let bare_atom = match inner {
        TypeExpr::Simple { .. } | TypeExpr::Tuple { .. } => true,
        TypeExpr::Generic { name, args } => {
            !((name.as_str() == "?" || name.as_str() == "Option") && args.len() == 1)
                && name.as_str() != "!"
        }
        _ => false,
    };
    if bare_atom {
        fmt_type(out, inner, depth);
    } else {
        out.push('(');
        fmt_type(out, inner, depth);
        out.push(')');
    }
    out.push('?');
}

/// A record (or `..`-open record) type.
///
/// A field comment has nowhere to go on one line, so a record that carries one
/// is emitted multi-line. Records without comments keep the single-line shape,
/// so existing sources do not churn (#1090).
fn fmt_record_type(out: &mut String, fields: &[FieldType], open: bool, depth: usize) {
    if fields_carry_comments(fields) {
        fmt_record_type_multiline(out, fields, open, depth);
        return;
    }
    out.push_str("{ ");
    comma_sep(out, fields, |out, f| fmt_field_type(out, f, depth));
    match (open, fields.is_empty()) {
        (true, false) => out.push_str(", .. "),
        (true, true) => out.push_str(".. "),
        (false, _) => out.push(' '),
    }
    out.push('}');
}

/// Does any field carry a comment (above it, or ending its line)? Such a
/// record has to be laid out one field per line.
fn fields_carry_comments(fields: &[FieldType]) -> bool {
    fields.iter().any(|f| !f.comments.is_empty() || !f.trailing_comments.is_empty())
}

/// A union type's members, `A | B | C`.
fn fmt_union_members(out: &mut String, members: &[TypeExpr], depth: usize) {
    for (i, m) in members.iter().enumerate() {
        if i > 0 {
            out.push_str(" | ");
        }
        fmt_type(out, m, depth);
    }
}

/// The one-line rendering of a variant's cases: `| A | B(Int)`.
fn variant_cases_one_line(cases: &[VariantCase], depth: usize) -> String {
    let mut one = String::new();
    for (i, case) in cases.iter().enumerate() {
        one.push_str(if i > 0 { " | " } else { "| " });
        fmt_variant_case(&mut one, case, depth);
    }
    one
}

/// Is this variant laid out one case per line? When its cases carry
/// comments (they have nowhere else to go), when the author wrote it that
/// way, or when the one-line form would run past `MAX_WIDTH` from `col`
/// (#3393: a 9-case declaration had become a 230-column line). The second
/// rule makes the third idempotent: the broken form re-parses as multiline.
fn variant_is_multiline(ty: &TypeExpr, col: usize, depth: usize) -> bool {
    let TypeExpr::Variant { cases, comments, multiline } = ty else { return false };
    *multiline
        || comments.iter().any(|c| !c.leading.is_empty() || !c.line_trailing.is_empty())
        || col + variant_cases_one_line(cases, depth).chars().count() > MAX_WIDTH
}

/// A variant type's cases, with a LEADING `|` on the first case too — the
/// declaration style `type T =\n  | A\n  | B` round-trips only if it is emitted.
fn fmt_variant_cases(out: &mut String, ty: &TypeExpr, depth: usize, multiline: bool) {
    let TypeExpr::Variant { cases, comments, .. } = ty else { unreachable!() };
    if multiline {
        for (index, case) in cases.iter().enumerate() {
            out.push('\n');
            if let Some(c) = comments.get(index) {
                for line in &c.leading { wln!(out, "{}{}", ind(depth + 1), line); }
            }
            w!(out, "{}| ", ind(depth + 1));
            fmt_variant_case(out, case, depth + 1);
            if let Some(c) = comments.get(index) {
                for line in &c.line_trailing { w!(out, " {line}"); }
            }
        }
        return;
    }
    out.push_str(&variant_cases_one_line(cases, depth));
}

/// ADR-0012 D3 (#1194): RETURN POSITION normalizes to the fallibility marker
/// — `-> Result[T, E]` prints as `-> T!E`, `-> Result[T, String]` and a
/// written `-> T!String` both collapse to `-> T!`. Everywhere else `Result`
/// prints as written (`!` is an attribute of the arrow, not of the value), so
/// only the two return printers call this: the fn-decl printer and the
/// fn-TYPE arm's ret. Protocol-method returns deliberately do NOT (their
/// parse site takes no `!` suffix, so the marker spelling would not re-parse
/// there).
///
/// Gated to shapes the marker grammar can respell (idempotence is this
/// crate's hard rule, so anything outside the gates stays the explicit
/// Result):
/// - T must re-parse with a trailing `!` binding to the WHOLE type
///   ([`marker_ok_respellable`] — a bare fn-type T would rebind the `!` to
///   its own return);
/// - E must re-parse under #1193's `parse_marker_error_type` — a NAMED atom
///   with optional args — AND print back as that shape
///   ([`marker_err_respellable`] — an `Option[X]` E would PRINT as `X?`,
///   which the marker's E slot refuses).
/// ADR-0012 D3 as AMENDED (#1194): return position normalizes ONLY within
/// the marker itself — a written `T!String` collapses to the canonical `T!`.
/// The originally-specified `Result[T, E] → T!E` respelling is NOT performed:
/// three falsifications showed the two spellings are not behaviorally
/// equivalent today (ADR-0006 keys HOF first-err routing on the callee
/// DECL's marker spelling; an explicit-Result fn-type slot does not admit
/// marker callbacks; a fan-context effect fn walled on v1 under the marker
/// where the explicit spelling rendered). Until marker/explicit equivalence
/// is established compiler-wide, a formatter respelling across that line is
/// a behavior change — the collapse below stays strictly marker-to-marker.
fn fmt_return_type(out: &mut String, ty: &TypeExpr, depth: usize) {
    if let TypeExpr::Generic { name, args } = ty {
        if name.as_str() == "!" && args.len() == 2 && type_is_string_simple(&args[1]) {
            fmt_type(out, &args[0], depth);
            out.push('!');
            return;
        }
    }
    fmt_type(out, ty, depth)
}

fn type_is_string_simple(ty: &TypeExpr) -> bool {
    matches!(ty, TypeExpr::Simple { name } if name.as_str() == "String")
}

fn fmt_type(out: &mut String, ty: &TypeExpr, depth: usize) {
    match ty {
        TypeExpr::Simple { name } => out.push_str(&self::name(name)),
        // ADR-0002 Phase 1: the pseudo-generic `!` prints back as the surface
        // spelling `T!` (never `![T]`) — the fmt roundtrip for `-> Int!`.
        TypeExpr::Generic { name, args } if name.as_str() == "!" && args.len() == 1 => {
            fmt_type(out, &args[0], depth);
            out.push('!');
        }
        // ADR-0012 D2 (#1193): the 2-arg marker prints back as `T!E` (never
        // `![T, E]`) — the fmt roundtrip for `-> Config!ConfigError`. E is a
        // named atom by the grammar, so it renders bare.
        TypeExpr::Generic { name, args } if name.as_str() == "!" && args.len() == 2 => {
            fmt_type(out, &args[0], depth);
            out.push('!');
            fmt_type(out, &args[1], depth);
        }
        // ADR-0010 D3: `T?` is the canonical Option spelling — the pseudo-
        // generic `?` prints back as written, and a written `Option[T]`
        // NORMALIZES to the same shorthand. The inner takes parens whenever
        // the bare rendering would not re-parse under the atom-binding rule:
        // fn types (`((A) -> B)?`), nested Option (`(Int?)?` — `T??` would
        // lex as the `??` operator), records/variants. A tuple already
        // renders parenthesized.
        TypeExpr::Generic { name, args }
            if (name.as_str() == "?" || name.as_str() == "Option") && args.len() == 1 =>
        {
            fmt_option_shorthand(out, &args[0], depth)
        }
        TypeExpr::Generic { name, args } => {
            out.push_str(&self::name(name)); out.push('[');
            comma_sep(out, args, |out, a| fmt_type(out, a, depth));
            out.push(']');
        }
        TypeExpr::Record { fields } => fmt_record_type(out, fields, false, depth),
        TypeExpr::OpenRecord { fields } => fmt_record_type(out, fields, true, depth),
        TypeExpr::Fn { params, ret, is_effect } => {
            // The MODERN fn-type spelling is the bare arrow form `(A) -> B`
            // (`effect (A) -> B` for effect slots); the parser still accepts
            // the legacy `fn(A) -> B` / `Fn(A) -> B`, and this normalizes
            // them away (#1055 review).
            if *is_effect { out.push_str("effect "); }
            out.push('(');
            comma_sep(out, params, |out, p| fmt_type(out, p, depth));
            out.push_str(") -> "); fmt_return_type(out, ret, depth);
        }
        TypeExpr::Tuple { elements } => {
            out.push('('); comma_sep(out, elements, |out, e| fmt_type(out, e, depth)); out.push(')');
        }
        TypeExpr::Union { members } => fmt_union_members(out, members, depth),
        TypeExpr::ConstLit { value } => {
            out.push_str(&value.to_string());
        }
        TypeExpr::Variant { .. } => {
            let multiline = variant_is_multiline(ty, current_col(out), depth);
            fmt_variant_cases(out, ty, depth, multiline)
        }
    }
}

/// One variant case: `Unit`, `Tuple(Ty, …)`, or `Record { f: Ty, … }`.
/// Extracted from `fmt_type` — the case shapes are a peer set, and nesting them
/// inside the enumerate loop is what pushed that function over the threshold.
fn fmt_variant_case(out: &mut String, case: &VariantCase, depth: usize) {
    match case {
        VariantCase::Unit { name } => out.push_str(&self::name(name)),
        VariantCase::Tuple { name, fields } => {
            out.push_str(&self::name(name));
            out.push('(');
            comma_sep(out, fields, |out, f| fmt_type(out, f, depth));
            out.push(')');
        }
        VariantCase::Record { name, fields } if fields_carry_comments(fields) => {
            w!(out, "{} ", self::name(name));
            fmt_record_type_multiline(out, fields, false, depth);
        }
        VariantCase::Record { name, fields } => {
            w!(out, "{} {{ ", self::name(name));
            comma_sep(out, fields, |out, f| fmt_field_type(out, f, depth));
            out.push_str(" }");
        }
    }
}


/// A record type whose fields carry comments: one field per line, so each
/// comment can sit above the field it documents.
fn fmt_record_type_multiline(out: &mut String, fields: &[FieldType], open: bool, depth: usize) {
    let inner = ind(depth + 1);
    out.push_str("{\n");
    for f in fields {
        for c in &f.comments {
            wln!(out, "{inner}{c}");
        }
        w!(out, "{inner}");
        fmt_field_type(out, f, depth + 1);
        out.push(',');
        // #3393: a comment that ended the field's line goes back there — above
        // the NEXT field it would read as that field's doc.
        for c in &f.trailing_comments {
            w!(out, " {c}");
        }
        out.push('\n');
    }
    if open {
        wln!(out, "{inner}..");
    }
    w!(out, "{}}}", ind(depth));
}

/// One record-field declaration: `[@attr…] name [as "alias"]: Ty [= default]`.
/// The formatter must NOT drop the default, the serialization alias, or the
/// attributes — all three are semantic (defaults make fields omissible,
/// aliases name the wire key, attributes drive layout), and silently deleting
/// them broke round-tripped sources.
fn fmt_field_type(out: &mut String, f: &FieldType, depth: usize) {
    for a in &f.attrs {
        w!(out, "{} ", format_attribute(a));
    }
    w!(out, "{}", field_name(&f.name));
    if let Some(alias) = &f.alias { w!(out, " as \"{}\"", escape_dquoted(alias.as_str())); }
    out.push_str(": ");
    fmt_type(out, &f.ty, depth);
    if let Some(d) = &f.default { out.push_str(" = "); fmt_expr(out, d, depth); }
}

include!("fmt_expr.rs");
include!("fmt_delimited.rs");
include!("fmt_tests.rs");
