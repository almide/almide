use std::fmt::Write;
use almide_lang::ast::*;
use almide_base::intern::Sym;

pub(crate) fn name(s: &str) -> std::borrow::Cow<'_, str> {
    if almide_lang::lexer::keyword_token(s).is_some() { format!("`{s}`").into() } else { s.into() }
}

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

fn token_module_refs(source: &str) -> std::collections::HashMap<String, std::collections::HashSet<String>> {
    use almide_lang::lexer::{Lexer, TokenType};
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

fn stdlib_module_defines_any(module: &str, fields: Option<&std::collections::HashSet<String>>) -> bool {
    let Some(fields) = fields else { return false };
    match almide_lang::stdlib_info::bundled_source(module) {
        Some(src) => fields.iter().any(|f| src.contains(&format!("fn {}(", f))),
        None => true,
    }
}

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
    if path.len() == 1 && bare_owned.contains(path[0].as_str()) {
        return true;
    }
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

    let existing: HashSet<String> = program.imports.iter()
        .filter_map(|d| match d {
            Decl::Import { path, .. } =>
                Some(path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join(".")),
            _ => None,
        })
        .collect();
    let bound: HashSet<String> = program.imports.iter()
        .filter_map(|d| match d {
            Decl::Import { path, names: None, alias, .. } =>
                alias.as_ref().or(path.last()).map(|s| s.as_str().to_string()),
            _ => None,
        })
        .collect();

    let mut used = HashSet::new();
    for decl in &program.decls {
        collect_module_refs_decl(decl, &mut used);
    }
    let token_refs = token_module_refs(source);
    let bare_owned = bare_stdlib_owned_refs(program, source);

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

    let before_len = program.imports.len();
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

fn collect_module_refs_params(params: &[Param], used: &mut std::collections::HashSet<String>) {
    for p in params {
        collect_module_refs_type(&p.ty, used);
        if let Some(d) = &p.default { collect_module_refs_expr(d, used); }
    }
}

fn collect_module_refs_generics(
    generics: &Option<Vec<GenericParam>>,
    used: &mut std::collections::HashSet<String>,
) {
    for g in generics.iter().flatten() {
        collect_module_refs_protocol_refs(g.bound_refs.as_deref(), used);
        if let Some(sb) = &g.structural_bound { collect_module_refs_type(sb, used); }
    }
}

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

fn collect_module_refs_type(te: &TypeExpr, used: &mut std::collections::HashSet<String>) {
    match te {
        TypeExpr::Simple { name } => insert_type_name_prefix(name.as_str(), used),
        TypeExpr::Generic { name, args } => {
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

fn collect_module_refs_types(tes: &[TypeExpr], used: &mut std::collections::HashSet<String>) {
    for te in tes {
        collect_module_refs_type(te, used);
    }
}

fn collect_module_refs_field_types(
    fields: &[FieldType],
    used: &mut std::collections::HashSet<String>,
) {
    for f in fields {
        collect_module_refs_type(&f.ty, used);
        if let Some(d) = &f.default { collect_module_refs_expr(d, used); }
    }
}

fn insert_type_name_prefix(name: &str, used: &mut std::collections::HashSet<String>) {
    if let Some((prefix, _)) = name.rsplit_once('.') {
        used.insert(prefix.to_string());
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

fn collect_module_refs_expr(expr: &Expr, used: &mut std::collections::HashSet<String>) {
    visit_expr(expr, &mut |e: &Expr| collect_module_refs_node(e, used));
}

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
    with_expr_comments(&program.expr_comments, || format_program_inner(program))
}

fn format_program_inner(program: &Program) -> String {
    let mut out = String::new();
    let cm = &program.comment_map;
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
    if let Some(stamp) = program.dialect {
        wln!(out, "@dialect({})", stamp.epoch);
    }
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
        if !out.is_empty() && ci == header { out.push('\n'); }
        emit_comments(&mut out, &mut ci);
        fmt_decl(&mut out, imp, 0);
        out.push('\n');
    }
    for decl in program.decls.iter().skip(header) {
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
    normalize_option_sugar(&mut before);
    normalize_option_sugar(&mut after);
    normalize_marker_sugar(&mut before);
    normalize_marker_sugar(&mut after);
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

pub(crate) fn normalize_type_sugar(v: &mut serde_json::Value) {
    normalize_option_sugar(v);
    normalize_marker_sugar(v);
}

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

fn normalize_marker_sugar(v: &mut serde_json::Value) {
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

fn is_bare_self_param(p: &Param) -> bool {
    p.name.as_str() == "self" && matches!(&p.ty, TypeExpr::Simple { name } if name.as_str() == "Self")
}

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
        let multiline = variant_is_multiline(ty, current_col(out) + " = ".len(), depth);
        out.push_str(if multiline { " =" } else { " = " });
        fmt_variant_cases(out, ty, depth, multiline);
        return;
    }
    out.push_str(" = ");
    fmt_type(out, ty, depth);
}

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
        Decl::TestWhereDef { .. } => {}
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
    if *scoped { out.push_str("scoped "); }
    if matches!(effect, Some(true)) { out.push_str("effect "); }
    w!(out, "fn {}", self::name(name));
    maybe_generics(out, generics);
    out.push('(');
    comma_sep(out, params, |out, p| {
        if p.is_mut { out.push_str("mut "); }
        if p.is_own { out.push_str("own "); }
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
    let mut head = String::new();
    maybe_generics(&mut head, generics);
    wln!(out, "{i}protocol {name}{head} {{");
    let inner = "  ".repeat(depth + 1);
    for m in methods {
        let effect = if m.effect { "effect " } else { "" };
        let mut params_str = String::new();
        for (j, p) in m.params.iter().enumerate() {
            if j > 0 { params_str.push_str(", "); }
            if p.is_mut { params_str.push_str("mut "); }
            if p.is_own { params_str.push_str("own "); }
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

fn fields_carry_comments(fields: &[FieldType]) -> bool {
    fields.iter().any(|f| !f.comments.is_empty() || !f.trailing_comments.is_empty())
}

fn fmt_union_members(out: &mut String, members: &[TypeExpr], depth: usize) {
    for (i, m) in members.iter().enumerate() {
        if i > 0 {
            out.push_str(" | ");
        }
        fmt_type(out, m, depth);
    }
}

fn variant_cases_one_line(cases: &[VariantCase], depth: usize) -> String {
    let mut one = String::new();
    for (i, case) in cases.iter().enumerate() {
        one.push_str(if i > 0 { " | " } else { "| " });
        fmt_variant_case(&mut one, case, depth);
    }
    one
}

fn variant_is_multiline(ty: &TypeExpr, col: usize, depth: usize) -> bool {
    let TypeExpr::Variant { cases, comments, multiline } = ty else { return false };
    *multiline
        || comments.iter().any(|c| !c.leading.is_empty() || !c.line_trailing.is_empty())
        || col + variant_cases_one_line(cases, depth).chars().count() > MAX_WIDTH
}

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
        TypeExpr::Generic { name, args } if name.as_str() == "!" && args.len() == 1 => {
            fmt_type(out, &args[0], depth);
            out.push('!');
        }
        TypeExpr::Generic { name, args } if name.as_str() == "!" && args.len() == 2 => {
            fmt_type(out, &args[0], depth);
            out.push('!');
            fmt_type(out, &args[1], depth);
        }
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
