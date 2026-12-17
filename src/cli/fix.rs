use crate::{parse_file, project, project_fetch, out, err};
use almide::ast::{self, Expr, ExprKind};
use almide::fmt::{auto_imports_in, format_program};
use almide_base::diagnostic::Diagnostic;
use almide_base::intern::sym;
use serde::Serialize;

const FIX_REPORT_SCHEMA_VERSION: u32 = 1;

const MAX_FIX_ROUNDS: usize = 16;

#[derive(Serialize)]
struct FixReport<'a> {
    schema_version: u32,
    file: &'a str,
    imports_added: Vec<String>,
    letin_removed: usize,
    operator_rewrites: usize,
    range_rewrites: usize,
    return_removed: usize,
    precedence_rewrites: usize,
    applied: Vec<FixItJson>,
    suggestions: Vec<FixItJson>,
    manual_pending: Vec<ManualDiag>,
    changed: bool,
    dry_run: bool,
}

#[derive(Serialize, Clone)]
struct FixItJson {
    code: String,
    line: usize,
    col: usize,
    end_col: usize,
    replacement: String,
    applicability: String,
}

#[derive(Serialize)]
struct ManualDiag {
    code: String,
    line: Option<usize>,
    col: Option<usize>,
    message: String,
    applicability: String,
}

struct FixOutcome<'a> {
    file: &'a str,
    working: &'a str,
    import_messages: &'a [String],
    imports_added: Vec<String>,
    operator_count: usize,
    return_count: usize,
    precedence_count: usize,
    applied: Vec<FixItJson>,
    suggestions: Vec<FixItJson>,
    manual: Vec<ManualDiag>,
    any_change: bool,
}

impl FixOutcome<'_> {
    fn applied_count(&self, code: &str) -> usize {
        self.applied.iter().filter(|f| f.code == code).count()
    }
}

fn print_fix_detail_lines(outcome: &FixOutcome, print: fn(&str)) {
    if outcome.precedence_count > 0 {
        print(&format!(
            "  Parenthesized {} `??` site(s) to keep their pre-dialect-16 grouping (`x ?? 0 - 1` → `(x ?? 0) - 1`)",
            outcome.precedence_count
        ));
    }
    if outcome.operator_count > 0 {
        print(&format!(
            "  Rewrote {} comparison / fallback call(s) to operator form (int.gt/lt/eq/... → > < == ...; option/result.unwrap_or → ??; a regex pattern → regex.new(…))",
            outcome.operator_count
        ));
    }
    let range_count = outcome.applied_count("E031");
    if range_count > 0 {
        print(&format!(
            "  Migrated {} retired range spelling(s) (`..` -> `..<`, `..=` -> `...`)",
            range_count
        ));
    }
    let letin_count = outcome.applied_count("E049");
    if letin_count > 0 {
        print(&format!("  Removed {} OCaml-style `in` keyword(s) (let-in → newline chain)", letin_count));
    }
    if outcome.return_count > 0 {
        print(&format!("  Removed {} `return` keyword(s) (Almide uses trailing expression)", outcome.return_count));
    }
    let other: Vec<&FixItJson> = outcome.applied.iter()
        .filter(|f| f.code != "E031" && f.code != "E049")
        .collect();
    if !other.is_empty() {
        let codes: Vec<String> = other.iter()
            .map(|f| format!("{} at line {}", f.code, f.line))
            .collect();
        print(&format!("  Applied {} machine-applicable fix-it(s) from diagnostics: {}",
            other.len(), codes.join(", ")));
    }
}

fn print_fix_human_summary(outcome: &FixOutcome, dry_run: bool) {
    if dry_run {
        if !outcome.any_change {
            out(&format!("no auto-applicable fixes"));
            return;
        }
        out(&format!("--- would apply ---"));
        for m in outcome.import_messages { out(&format!("  {}", m)); }
        print_fix_detail_lines(outcome, out);
        out(&format!("\n--- new file contents ---"));
        out(&format!("{}", outcome.working));
        return;
    }
    if outcome.any_change {
        err(&format!("{}:", outcome.file));
        for m in outcome.import_messages { err(&format!("  {}", m)); }
        print_fix_detail_lines(outcome, err);
    }
}

fn print_fix_manual_pending(outcome: &FixOutcome) {
    if !outcome.manual.is_empty() {
        err(&format!("\n{} diagnostic(s) have `try:` snippets that need manual application:", outcome.manual.len()));
        for d in &outcome.manual {
            let loc = match (d.line, d.col) {
                (Some(l), Some(c)) => format!("{}:{}", l, c),
                (Some(l), None) => format!("{}", l),
                _ => "?".into(),
            };
            err(&format!("  [{code}] {file}:{loc}  {} ({app})",
                d.message, code = d.code, file = outcome.file, app = d.applicability));
        }
        err(&format!("\nRun `almide check {}` for the full text of each `try:` snippet.", outcome.file));
    }
}

fn report_fix_result(outcome: FixOutcome, dry_run: bool, json: bool) {
    if json {
        let (letin_removed, range_rewrites) = (outcome.applied_count("E049"), outcome.applied_count("E031"));
        let report = FixReport {
            schema_version: FIX_REPORT_SCHEMA_VERSION,
            file: outcome.file,
            imports_added: outcome.imports_added,
            letin_removed,
            operator_rewrites: outcome.operator_count,
            range_rewrites,
            return_removed: outcome.return_count,
            precedence_rewrites: outcome.precedence_count,
            applied: outcome.applied,
            suggestions: outcome.suggestions,
            manual_pending: outcome.manual,
            changed: outcome.any_change,
            dry_run,
        };
        out(&format!("{}", serde_json::to_string_pretty(&report).unwrap()));
        return;
    }

    print_fix_human_summary(&outcome, dry_run);
    print_fix_manual_pending(&outcome);

    if !dry_run && !outcome.manual.is_empty() {
        std::process::exit(1);
    }
}

fn collect_diagnostics(file: &str, source: &str) -> (Vec<Diagnostic>, usize) {
    let tokens = almide::lexer::Lexer::tokenize(source);
    let mut parser = almide::parser::Parser::new(tokens).with_file(file);
    let Ok(mut prog) = parser.parse() else {
        return (Vec::new(), 1);
    };
    let parse_errors = std::mem::take(&mut parser.errors);
    let parse_error_count = parse_errors.len();
    if parse_error_count > 0 {
        return (parse_errors, parse_error_count);
    }

    let mut diagnostics = infer_entry(file, source, &mut prog);
    if let Some(d) = almide::lint_shebang::split_string_warning(file, source) {
        diagnostics.push(d);
    }
    (diagnostics, 0)
}

fn infer_entry(file: &str, source: &str, prog: &mut almide::ast::Program) -> Vec<Diagnostic> {
    use almide::check::Checker;
    use almide::canonicalize;

    type Deps = Vec<(almide::project::PkgId, std::path::PathBuf)>;
    static DEP_PATHS: std::sync::OnceLock<std::sync::Mutex<std::collections::HashMap<Option<std::path::PathBuf>, Deps>>> = std::sync::OnceLock::new();
    let manifest = almide::project::manifest_for_entry(file);
    let dep_paths = DEP_PATHS
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .entry(manifest)
        .or_insert_with(|| super::dep_paths_for(file))
        .clone();
    let resolved = almide::resolve::resolve_imports_with_deps(file, prog, &dep_paths);
    let imports_unresolved = resolved.is_err();
    let modules = resolved.map(|r| r.modules).unwrap_or_default();
    let canon = canonicalize::canonicalize_program(prog, modules.iter().map(|(n, p, _, s)| (n.as_str(), p, *s)));
    let mut checker = Checker::from_env(canon.env);
    checker.imports_unresolved = imports_unresolved;
    checker.set_source(file, source);
    checker.diagnostics = canon.diagnostics;
    almide::resolve::refresh_module_toplets(&mut checker, &modules);
    checker.infer_program(prog)
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
struct Brokenness {
    parse_errors: usize,
    check_errors: usize,
}

fn brokenness(diagnostics: &[Diagnostic], parse_errors: usize) -> Brokenness {
    let check_errors = if parse_errors > 0 {
        0
    } else {
        diagnostics.iter().filter(|d| d.level == almide_base::diagnostic::Level::Error).count()
    };
    Brokenness { parse_errors, check_errors }
}

fn brokenness_of(file: &str, source: &str) -> Brokenness {
    let (diagnostics, parse_errors) = collect_diagnostics(file, source);
    brokenness(&diagnostics, parse_errors)
}

fn string_literal_values(file: &str, source: &str) -> Option<Vec<String>> {
    let tokens = almide::lexer::Lexer::tokenize(source);
    let mut parser = almide::parser::Parser::new(tokens).with_file(file);
    let mut program = parser.parse().ok()?;
    if !parser.errors.is_empty() {
        return None;
    }
    let mut values = Vec::new();
    ast::visit_exprs_mut(&mut program, &mut |e: &mut Expr| match &e.kind {
        ExprKind::String { value, .. } => values.push(value.clone()),
        ExprKind::InterpolatedString { parts, .. } => {
            for p in parts {
                if let ast::StringPart::Lit { value } = p {
                    values.push(value.clone());
                }
            }
        }
        _ => {}
    });
    values.sort();
    Some(values)
}

fn stage_preserves_meaning(file: &str, before: &str, after: &str) -> bool {
    if before == after {
        return true;
    }
    if brokenness_of(file, after) > brokenness_of(file, before) {
        return false;
    }
    match (string_literal_values(file, before), string_literal_values(file, after)) {
        (Some(b), Some(a)) => a == b,
        (None, _) => true,
        (Some(_), None) => false,
    }
}

fn spans_overlap(a: (usize, usize, usize), b: (usize, usize, usize)) -> bool {
    if a.0 != b.0 { return false; }
    let ((a_s, a_e), (b_s, b_e)) = ((a.1, a.2), (b.1, b.2));
    match (a_s == a_e, b_s == b_e) {
        (true, true) => a_s == b_s,
        (true, false) => a_s >= b_s && a_s < b_e,
        (false, true) => b_s >= a_s && b_s < a_e,
        (false, false) => a_s < b_e && b_s < a_e,
    }
}

fn select_batch(diagnostics: &[Diagnostic]) -> Vec<(&Diagnostic, (usize, usize, usize), String)> {
    let mut candidates: Vec<(&Diagnostic, (usize, usize, usize), String)> = diagnostics.iter()
        .filter_map(|d| {
            let (line, col, end_col, replacement) = d.machine_fix()?;
            Some((d, (line, col, end_col), replacement.to_string()))
        })
        .collect();
    candidates.sort_by_key(|(_, span, _)| std::cmp::Reverse(*span));
    let mut chosen: Vec<(&Diagnostic, (usize, usize, usize), String)> = Vec::new();
    for cand in candidates {
        if chosen.iter().any(|(_, span, _)| spans_overlap(*span, cand.1)) { continue; }
        chosen.push(cand);
    }
    chosen
}

fn apply_batch(source: &str, diagnostics: &[Diagnostic]) -> (String, Vec<FixItJson>) {
    let mut working = source.to_string();
    let mut applied = Vec::new();
    for (d, (line, col, end_col), replacement) in select_batch(diagnostics) {
        let Some(rewritten) = d.apply_try_to(&working) else { continue };
        working = if replacement.is_empty() { drop_emptied_line(&working, rewritten, line) } else { rewritten };
        applied.push(FixItJson {
            code: d.code.unwrap_or("E???").to_string(),
            line, col, end_col,
            replacement,
            applicability: almide_base::diagnostic::Applicability::MachineApplicable.as_str().to_string(),
        });
    }
    (working, applied)
}

fn drop_emptied_line(before: &str, after: String, line: usize) -> String {
    let blank = |text: &str| text.split('\n').nth(line.wrapping_sub(1)).map(|l| l.trim().is_empty());
    if blank(before) != Some(false) || blank(&after) != Some(true) {
        return after;
    }
    let mut lines: Vec<&str> = after.split_inclusive('\n').collect();
    if after.is_empty() || after.ends_with('\n') {
        lines.push("");
    }
    let removed = lines.remove(line - 1);
    let is_blank = |l: &str| l.trim().is_empty();
    let orphaned = lines.get(line - 1).is_some_and(|l| is_blank(l) && l.ends_with('\n'))
        && (line == 1 || lines.get(line - 2).is_some_and(|l| is_blank(l)));
    if orphaned {
        lines.remove(line - 1);
    }
    let mut out: String = lines.concat();
    if !removed.ends_with('\n') && out.ends_with('\n') {
        out.pop();
        if out.ends_with('\r') {
            out.pop();
        }
    }
    out
}

fn run_fix_engine(file: &str, source: &str) -> (String, Vec<FixItJson>) {
    let mut working = source.to_string();
    let mut applied: Vec<FixItJson> = Vec::new();
    let (mut diagnostics, parse_errors) = collect_diagnostics(file, &working);
    let mut broken = brokenness(&diagnostics, parse_errors);
    // A round may leave more errors than it removed when no error it leaves
    // lacks a rewrite that was not lacking one before: a migration that turns
    // a variable into a `Buf` moves the error to the callers that pass it
    // (#5509). Such a round is taken; the result is the least broken state any
    // round reached.
    let mut best = (broken, working.clone(), applied.len());
    for _ in 0..MAX_FIX_ROUNDS {
        let (candidate, round) = apply_batch(&working, &diagnostics);
        if round.is_empty() { break; }
        let (next_diagnostics, next_parse_errors) = collect_diagnostics(file, &candidate);
        let next_broken = brokenness(&next_diagnostics, next_parse_errors);
        let stuck = |ds: &[Diagnostic]| ds.iter()
            .filter(|d| d.level == almide_base::diagnostic::Level::Error && d.machine_fix().is_none())
            .count();
        let progressing = next_parse_errors == 0 && stuck(&next_diagnostics) <= stuck(&diagnostics);
        if next_broken > broken && !progressing { break; }
        working = candidate;
        applied.extend(round);
        diagnostics = next_diagnostics;
        broken = next_broken;
        if broken <= best.0 {
            best = (broken, working.clone(), applied.len());
        }
    }
    let (_, best_working, kept) = best;
    applied.truncate(kept);
    (best_working, applied)
}

fn dependency_names() -> (Vec<String>, std::collections::HashMap<String, String>) {
    if !std::path::Path::new("almide.toml").exists() {
        return (vec![], std::collections::HashMap::new());
    }
    match project::parse_toml(std::path::Path::new("almide.toml")) {
        Ok(proj) => {
            let fetched = project_fetch::fetch_all_deps(&proj).unwrap_or_default();
            let names: Vec<String> = fetched.iter().map(|fd| fd.pkg_id.name.clone()).collect();
            (names, std::collections::HashMap::new())
        }
        Err(_) => (vec![], std::collections::HashMap::new()),
    }
}

fn apply_ast_family(file: &str, source: &str) -> (String, Vec<String>, usize) {
    let tokens = almide::lexer::Lexer::tokenize(source);
    let mut parser = almide::parser::Parser::new(tokens).with_file(file);
    let Ok(mut program) = parser.parse() else { return (source.to_string(), Vec::new(), 0) };
    if !parser.errors.is_empty() { return (source.to_string(), Vec::new(), 0); }

    let (dep_names, dep_submodules) = dependency_names();
    let own = almide::fmt::stdlib_source_module(file);
    let import_messages = auto_imports_in(&mut program, source, &dep_names, &dep_submodules, own.as_deref());
    let mut built = std::collections::HashSet::new();
    let operator_count = rewrite_comparison_calls(&mut program, &mut built)
        + rewrite_unwrap_or_calls(&mut program, &mut built)
        + rewrite_regex_pattern_calls(&mut program);
    group_built_operators(&mut program, &built);
    if operator_count > 0 {
        ast::visit_exprs_mut(&mut program, &mut |e: &mut Expr| {
            if let ExprKind::InterpolatedString { raw, .. } = &mut e.kind {
                *raw = None;
            }
        });
    }
    if import_messages.is_empty() && operator_count == 0 {
        return (source.to_string(), import_messages, operator_count);
    }
    let formatted = format_program(&program);
    if formatted != source && almide::fmt::verify_format(source, &program, &formatted).is_err() {
        return (source.to_string(), Vec::new(), 0);
    }
    (formatted, import_messages, operator_count)
}

pub fn cmd_fix(file: &str, dry_run: bool, json: bool) {
    let (_, disk_source, _) = parse_file(file);

    let (disk_source, precedence_count) = match almide::regroup::migrate_precedence(&disk_source) {
        almide::regroup::Migration::Rewritten { source, sites, .. } => (source, sites),
        almide::regroup::Migration::Refused { reason, sites } => {
            err(&format!(
                "{file}: {sites} `??` site(s) group differently since dialect 16 and were NOT rewritten: {reason}"
            ));
            (disk_source, 0)
        }
        almide::regroup::Migration::Unchanged => (disk_source, 0),
    };

    let (source_text, applied) = run_fix_engine(file, &disk_source);

    let (mut working, mut import_messages, mut operator_count) = apply_ast_family(file, &source_text);
    if !stage_preserves_meaning(file, &source_text, &working) {
        working = source_text.clone();
        import_messages = Vec::new();
        operator_count = 0;
    }

    let before_return = working.clone();
    let mut return_count = RETURN_REMOVAL.apply(&mut working);
    if return_count > 0 && !stage_preserves_meaning(file, &before_return, &working) {
        working = before_return;
        return_count = 0;
    }

    let any_change = precedence_count > 0
        || !applied.is_empty()
        || !import_messages.is_empty()
        || operator_count > 0
        || return_count > 0;

    let imports_added: Vec<String> = import_messages.iter()
        .filter_map(|m| m.strip_prefix("Added `import ").and_then(|s| s.strip_suffix('`')))
        .map(String::from)
        .collect();

    let (manual, suggestions) = collect_residual_fixes(file, &working);

    if !dry_run && any_change {
        if let Err(e) = std::fs::write(file, &working) {
            err(&format!("error: failed to write {}: {}", file, e));
            std::process::exit(1);
        }
    }

    report_fix_result(FixOutcome {
        file, working: &working, import_messages: &import_messages, imports_added,
        operator_count, return_count, precedence_count, applied, suggestions, manual, any_change,
    }, dry_run, json);
}

fn comparison_fn_to_operator(module: &str, func: &str) -> Option<&'static str> {
    almide::stdlib::comparison_operator_of(module, func)
}

fn take_two_args(args: &mut Vec<Expr>) -> Option<(Expr, Expr)> {
    if args.len() != 2 {
        return None;
    }
    let mut drained = std::mem::take(args).into_iter();
    drained.next().zip(drained.next())
}

fn rewrite_comparison_calls(program: &mut ast::Program, built: &mut std::collections::HashSet<ast::ExprId>) -> usize {
    let mut count = 0;
    ast::visit_exprs_mut(program, &mut |expr: &mut Expr| {
        let (op_sym, left_box, right_box) = match &mut expr.kind {
            ExprKind::Call { callee, args, named_args, type_args } => {
                if !named_args.is_empty() || type_args.is_some() || args.len() != 2 {
                    return;
                }
                let Some((module, func)) = extract_module_call(callee) else { return };
                let Some(op) = comparison_fn_to_operator(&module, &func) else { return };
                let Some((left, right)) = take_two_args(args) else { return };
                (op, Box::new(left), Box::new(right))
            }
            _ => return,
        };
        expr.kind = ExprKind::Binary {
            op: sym(op_sym),
            left: left_box,
            right: right_box,
        };
        built.insert(expr.id);
        count += 1;
    });
    count
}

fn rewrite_unwrap_or_calls(program: &mut ast::Program, built: &mut std::collections::HashSet<ast::ExprId>) -> usize {
    fn is_unwrap_or(callee: &Expr) -> bool {
        matches!(extract_module_call(callee), Some((m, f)) if (m == "option" || m == "result") && f == "unwrap_or")
    }
    let mut count = 0;
    ast::visit_exprs_mut(program, &mut |expr: &mut Expr| {
        let (value, fallback) = match &mut expr.kind {
            ExprKind::Call { callee, args, named_args, type_args } => {
                if !named_args.is_empty() || type_args.is_some() || args.len() != 2 || !is_unwrap_or(callee) {
                    return;
                }
                let Some((value, fallback)) = take_two_args(args) else { return };
                (value, fallback)
            }
            ExprKind::Pipe { left, right } => {
                let ExprKind::Call { callee, args, named_args, type_args } = &mut right.kind else { return };
                if !named_args.is_empty() || type_args.is_some() || args.len() != 1 || !is_unwrap_or(callee) {
                    return;
                }
                let Some(fallback) = std::mem::take(args).pop() else { return };
                let value = (**left).clone();
                (value, fallback)
            }
            _ => return,
        };
        expr.kind = ExprKind::UnwrapOr { expr: Box::new(value), fallback: Box::new(fallback) };
        built.insert(expr.id);
        count += 1;
    });
    count
}

fn group_built_operators(program: &mut ast::Program, built: &std::collections::HashSet<ast::ExprId>) {
    use almide::parser::grouping::{needs_parens_in_every_dialect as needs_parens, operand_slots_mut};
    if built.is_empty() {
        return;
    }
    let mut fresh = u32::MAX;
    ast::visit_exprs_mut(program, &mut |expr: &mut Expr| {
        let parent_built = built.contains(&expr.id);
        for (child, slot) in operand_slots_mut(expr) {
            if (parent_built || built.contains(&child.id)) && needs_parens(child, slot) {
                fresh -= 1;
                let inner = std::mem::replace(child, Expr::new(ast::ExprId(fresh), child.span, ExprKind::Unit));
                child.kind = ExprKind::Paren { expr: Box::new(inner) };
            }
        }
    });
}

fn regex_first_ops() -> std::collections::HashSet<String> {
    let Some(src) = almide_types::stdlib_info::bundled_source("regex") else { return Default::default() };
    let mut parser = almide::parser::Parser::new(almide::lexer::Lexer::tokenize(src));
    let Ok(prog) = parser.parse() else { return Default::default() };
    prog.decls
        .iter()
        .filter_map(|d| match d {
            ast::Decl::Fn { name, params, .. } => match params.first().map(|p| &p.ty) {
                Some(ast::TypeExpr::Simple { name: ty }) if ty.as_str() == "Regex" => Some(name.as_str().to_string()),
                _ => None,
            },
            _ => None,
        })
        .collect()
}

fn rewrite_regex_pattern_calls(program: &mut ast::Program) -> usize {
    let ops = regex_first_ops();
    let mut count = 0;
    let mut fresh = u32::MAX - (1 << 20);
    ast::visit_exprs_mut(program, &mut |expr: &mut Expr| {
        let ExprKind::Call { callee, args, named_args, type_args } = &mut expr.kind else { return };
        if !named_args.is_empty() || type_args.is_some() || args.len() < 2 {
            return;
        }
        let Some((module, func)) = extract_module_call(callee) else { return };
        if module != "regex" || !ops.contains(func.as_str()) {
            return;
        }
        if func == "full_match" {
            if let ExprKind::Member { field, .. } = &mut callee.kind {
                *field = sym("is_full_match");
                count += 1;
            }
        }
        if !matches!(args[0].kind, ExprKind::String { .. }) {
            return;
        }
        let span = args[0].span;
        let mut next = || {
            fresh -= 1;
            ast::ExprId(fresh)
        };
        let lit = std::mem::replace(&mut args[0], Expr::new(next(), span, ExprKind::Unit));
        let object = Expr::new(next(), span, ExprKind::Ident { name: sym("regex") });
        let new_callee = Expr::new(next(), span, ExprKind::Member { object: Box::new(object), field: sym("new") });
        args[0] = Expr::new(
            next(),
            span,
            ExprKind::Call { callee: Box::new(new_callee), args: vec![lit], named_args: Vec::new(), type_args: None },
        );
        count += 1;
    });
    count
}

fn extract_module_call(callee: &Expr) -> Option<(String, String)> {
    let ExprKind::Member { object, field } = &callee.kind else { return None };
    let ExprKind::Ident { name } = &object.kind else { return None };
    Some((name.to_string(), field.to_string()))
}

struct KeywordRemoval {
    keyword: &'static str,
    diag_matches: fn(&str) -> bool,
    max_iter: usize,
}

const RETURN_REMOVAL: KeywordRemoval = KeywordRemoval {
    keyword: "return",
    diag_matches: |m| m.starts_with("'return' is not needed in Almide"),
    max_iter: 8,
};

impl KeywordRemoval {
    fn apply(&self, source: &mut String) -> usize {
        let mut total = 0;
        for _ in 0..self.max_iter {
            let positions = self.collect_positions(source);
            if positions.is_empty() { break; }
            total += positions.len();
            *source = self.delete_at(source, &positions);
        }
        total
    }

    fn collect_positions(&self, source: &str) -> Vec<(usize, usize)> {
        let tokens = almide::lexer::Lexer::tokenize(source);
        let mut parser = almide::parser::Parser::new(tokens);
        let _ = parser.parse();
        parser.errors.iter()
            .filter(|d| (self.diag_matches)(&d.message))
            .filter_map(|d| Some((d.line?, d.col?)))
            .collect()
    }

    fn delete_at(&self, source: &str, positions: &[(usize, usize)]) -> String {
        let klen = self.keyword.len();
        let mut lines: Vec<String> = source.split('\n').map(String::from).collect();
        let mut sorted: Vec<_> = positions.iter().copied().collect();
        sorted.sort_by(|a, b| b.cmp(a));
        for (line, col) in sorted {
            let li = line.saturating_sub(1);
            let Some(l) = lines.get_mut(li) else { continue };
            let ci = col.saturating_sub(1);
            if l.get(ci..ci + klen) != Some(self.keyword) { continue; }
            if !word_boundary_ok(l.as_bytes(), ci, ci + klen) { continue; }
            let mut end = ci + klen;
            if l.as_bytes().get(end) == Some(&b' ') { end += 1; }
            let new_line = format!("{}{}", &l[..ci], &l[end..]);
            *l = if new_line.trim().is_empty() {
                String::new()
            } else {
                new_line
            };
        }
        lines.join("\n")
    }
}

fn word_boundary_ok(bytes: &[u8], start: usize, end: usize) -> bool {
    let before_ok = start == 0
        || (!bytes[start - 1].is_ascii_alphanumeric() && bytes[start - 1] != b'_');
    let after_ok = match bytes.get(end).copied() {
        None => true,
        Some(b) => !b.is_ascii_alphanumeric() && b != b'_',
    };
    before_ok && after_ok
}

fn collect_residual_fixes(file: &str, source: &str) -> (Vec<ManualDiag>, Vec<FixItJson>) {
    use almide::diagnostic;

    let tokens = almide::lexer::Lexer::tokenize(source);
    let mut parser = almide::parser::Parser::new(tokens).with_file(file);
    let mut prog = match parser.parse() {
        Ok(p) => p,
        Err(_) => return (Vec::new(), Vec::new()),
    };
    let diagnostics = infer_entry(file, source, &mut prog);

    let residual: Vec<&Diagnostic> = diagnostics.iter()
        .chain(parser.errors.iter())
        .filter(|d| d.level == diagnostic::Level::Error && d.repair.is_some())
        .filter(|d| d.machine_fix().is_none())
        .collect();

    let manual = residual.iter().map(|d| ManualDiag {
        code: d.code.unwrap_or("E???").to_string(),
        line: d.line,
        col: d.col,
        message: d.message.clone(),
        applicability: d.primary_edit()
            .map_or(diagnostic::Applicability::Unspecified, |e| e.applicability)
            .as_str().to_string(),
    }).collect();

    let suggestions = residual.iter().flat_map(|d| {
        let r = d.repair.as_ref().expect("filtered on repair above");
        r.primary.iter().chain(r.alternatives.iter()).map(|e| FixItJson {
            code: d.code.unwrap_or("E???").to_string(),
            line: e.line, col: e.col, end_col: e.end_col,
            replacement: e.replacement.clone(),
            applicability: e.applicability.as_str().to_string(),
        })
    }).collect();

    (manual, suggestions)
}

#[cfg(test)]
mod batching_tests {
    use super::*;

    #[test]
    fn overlapping_ranges_conflict_disjoint_ones_do_not() {
        assert!(spans_overlap((3, 5, 9), (3, 7, 12)));
        assert!(!spans_overlap((3, 5, 7), (3, 7, 9)));
        assert!(!spans_overlap((3, 5, 9), (4, 5, 9)));
    }

    #[test]
    fn insertions_conflict_only_where_they_land() {
        assert!(spans_overlap((1, 7, 7), (1, 5, 9)));
        assert!(spans_overlap((1, 5, 9), (1, 7, 7)));
        assert!(spans_overlap((1, 7, 7), (1, 7, 7)));
        assert!(!spans_overlap((1, 9, 9), (1, 5, 9)));
    }

    fn drop_import(line: usize, text: &str) -> Diagnostic {
        Diagnostic::warning("unused import", "", "").with_code("E060").with_machine_fix(line, 1, text.chars().count() + 1, "")
    }

    #[test]
    fn deleting_adjacent_imports_deletes_their_lines() {
        let src = "import json\nimport int\nimport float\n\nfn main() -> Unit = println(\"hi\")\n";
        let diags = vec![drop_import(2, "import int"), drop_import(3, "import float")];
        let (out, applied) = apply_batch(src, &diags);
        assert_eq!(applied.len(), 2);
        assert_eq!(out, "import json\n\nfn main() -> Unit = println(\"hi\")\n");
    }

    #[test]
    fn removing_every_import_leaves_no_orphaned_blank_line() {
        let src = "import json\nimport int\n\nfn main() -> Unit = println(\"hi\")\n";
        let (out, _) = apply_batch(src, &[drop_import(1, "import json"), drop_import(2, "import int")]);
        assert_eq!(out, "fn main() -> Unit = println(\"hi\")\n");
        let headed = "// head\n\nimport int\n\nfn main() -> Unit = ()\n";
        let (out, _) = apply_batch(headed, &[drop_import(3, "import int")]);
        assert_eq!(out, "// head\n\nfn main() -> Unit = ()\n");
    }

    #[test]
    fn a_kept_import_keeps_the_blank_line_beside_it() {
        let src = "import json\n\nimport int\nfn main() -> Unit = println(\"hi\")\n";
        let (out, _) = apply_batch(src, &[drop_import(3, "import int")]);
        assert_eq!(out, "import json\n\nfn main() -> Unit = println(\"hi\")\n");
        let (last, _) = apply_batch("import json\nimport int", &[drop_import(2, "import int")]);
        assert_eq!(last, "import json");
        let (crlf, _) = apply_batch("import json\r\nimport int", &[drop_import(2, "import int")]);
        assert_eq!(crlf, "import json", "remove the complete CRLF before the last line");
        let (only, _) = apply_batch("import int", &[drop_import(1, "import int")]);
        assert_eq!(only, "", "an unterminated sole import leaves no line");
        let (crlf_line, _) = apply_batch("import int\r\nfn main() -> Unit = ()\r\n", &[drop_import(1, "import int")]);
        assert_eq!(crlf_line, "fn main() -> Unit = ()\r\n");
        let partial = Diagnostic::warning("x", "", "").with_machine_fix(1, 1, 4, "");
        let (kept, _) = apply_batch("abcdef\nnext\n", &[partial]);
        assert_eq!(kept, "def\nnext\n");
    }

    #[test]
    fn a_batch_keeps_one_fix_per_conflicting_region_in_descending_order() {
        let diags = vec![
            Diagnostic::error("a", "", "").with_machine_fix(2, 5, 9, "AAA"),
            Diagnostic::error("b", "", "").with_machine_fix(2, 7, 12, "BBB"),
            Diagnostic::error("c", "", "").with_machine_fix(5, 1, 3, "CCC"),
        ];
        let batch = select_batch(&diags);
        let spans: Vec<(usize, usize, usize)> = batch.iter().map(|(_, s, _)| *s).collect();
        assert_eq!(spans, vec![(5, 1, 3), (2, 7, 12)]);
    }

    #[test]
    fn brokenness_orders_parse_errors_before_checker_errors() {
        let file = "fix_brokenness_unit.almd";
        let clean = "fn f() -> Int = 1\nfn g() -> Int = f()\n";
        let stranded = "fn g() -> Int = f()\n";
        assert!(brokenness_of(file, stranded) > brokenness_of(file, clean));
        assert!(!stage_preserves_meaning(file, clean, stranded));
        assert!(stage_preserves_meaning(file, clean, clean));
        let a = Brokenness { parse_errors: 1, check_errors: 0 };
        let b = Brokenness { parse_errors: 0, check_errors: 5 };
        assert!(b < a, "clearing a parse error is progress");
    }

    #[test]
    fn a_stage_that_writes_a_raw_hidden_character_is_refused() {
        let file = "fix_hidden_unit.almd";
        let escaped = "effect fn main() -> Unit = println(\"\\x1b[1mbold\")\n";
        let c418 = "effect fn main() -> Unit = println(\"\\u{1b}[1mbold\")\n";
        let raw = "effect fn main() -> Unit = println(\"\u{1b}[1mbold\")\n";
        let changed = "effect fn main() -> Unit = println(\"[1mbold\")\n";
        assert!(stage_preserves_meaning(file, escaped, c418));
        assert!(!stage_preserves_meaning(file, escaped, raw));
        assert!(!stage_preserves_meaning(file, escaped, changed));
    }
}
