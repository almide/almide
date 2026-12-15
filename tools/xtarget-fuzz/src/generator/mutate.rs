use almide::ast::{visit_exprs_mut, Decl, Expr, ExprKind, Program, Stmt};
use almide::fmt::format_program;

use crate::rng::SplitMix64;

use super::denylist::NamedDenylist;
use super::pools;
use super::{Generated, Origin, Signature};

/// A parsed corpus program available for mutation.
pub struct CorpusEntry {
    pub path: String,
    pub program: Program,
}

const CORPUS_SUBDIRS: &[&str] = &[
    "spec/wasm_cross",
    "examples",
    "spec/lang",
    "spec/stdlib",
    "spec/integration",
];

const MAX_CORPUS_FILE_BYTES: u64 = 16 * 1024;

const WASM_SKIP_SCAN_LINES: usize = 3;

const LOG_EXCLUDED_ENV: &str = "FUZZ_LOG_EXCLUDED";

/// Load and parse every eligible corpus file under `root`.
pub fn load_corpus(root: &std::path::Path) -> Vec<CorpusEntry> {
    let resolvable = bundled_module_names(root);

    let mut out = Vec::new();
    for sub in CORPUS_SUBDIRS {
        let dir = root.join(sub);
        collect_almd(&dir, &resolvable, &mut out);
    }
    out.sort_by(|a, b| a.path.cmp(&b.path));
    out
}

fn bundled_module_names(root: &std::path::Path) -> std::collections::HashSet<String> {
    let mut names = std::collections::HashSet::new();
    if let Ok(entries) = std::fs::read_dir(root.join("stdlib")) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().and_then(|x| x.to_str()) == Some("almd") {
                if let Some(stem) = p.file_stem().and_then(|s| s.to_str()) {
                    names.insert(stem.to_string());
                }
            }
        }
    }
    names
}

fn collect_almd(
    dir: &std::path::Path,
    resolvable: &std::collections::HashSet<String>,
    out: &mut Vec<CorpusEntry>,
) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_almd(&path, resolvable, out);
            continue;
        }
        if path.extension().and_then(|e| e.to_str()) != Some("almd") {
            continue;
        }
        if std::fs::metadata(&path)
            .map(|m| m.len())
            .unwrap_or(u64::MAX)
            > MAX_CORPUS_FILE_BYTES
        {
            continue;
        }
        let Ok(src) = std::fs::read_to_string(&path) else {
            continue;
        };
        if src
            .lines()
            .take(WASM_SKIP_SCAN_LINES)
            .any(|l| l.contains("wasm:skip"))
        {
            continue;
        }
        let tokens = almide::lexer::Lexer::tokenize(&src);
        let mut parser = almide::parser::Parser::new(tokens);
        let Ok(mut program) = parser.parse() else {
            continue;
        };
        if !has_main(&program) {
            continue;
        }
        if !resolvable.is_empty() {
            if let Some(pkg) = unresolvable_import(&program, resolvable) {
                if std::env::var_os(LOG_EXCLUDED_ENV).is_some() {
                    eprintln!("EXCLUDED [import:{pkg}] {}", path.display());
                }
                continue;
            }
        }
        if let Some(surface) = NamedDenylist::source_references_denied_surface(&src) {
            if std::env::var_os(LOG_EXCLUDED_ENV).is_some() {
                eprintln!("EXCLUDED [{surface}] {}", path.display());
            }
            continue;
        }
        strip_tests(&mut program);
        out.push(CorpusEntry {
            path: path.to_string_lossy().into_owned(),
            program,
        });
    }
}

fn unresolvable_import(
    program: &Program,
    resolvable: &std::collections::HashSet<String>,
) -> Option<String> {
    for import in &program.imports {
        if let Decl::Import { path, .. } = import {
            if let Some(head) = path.first() {
                let pkg = head.as_str();
                if !resolvable.contains(pkg) {
                    return Some(pkg.to_string());
                }
            }
        }
    }
    None
}

fn has_main(program: &Program) -> bool {
    program
        .decls
        .iter()
        .any(|d| matches!(d, Decl::Fn { name, .. } if name.as_str() == "main"))
}

fn strip_tests(program: &mut Program) {
    program
        .decls
        .retain(|d| !matches!(d, Decl::Test { .. } | Decl::TestWhereDef { .. }));
}

const W_PERTURB_LITERAL: u32 = 6;
const W_SWAP_EQUAL_KIND: u32 = 2;
const W_DUPLICATE_STMT: u32 = 2;

/// Mutate one randomly chosen corpus entry. Returns `None` if the chosen
/// entry has no mutable site for the picked operator (the caller falls
/// back to synthesis).
pub fn mutate_one(
    rng: &mut SplitMix64,
    corpus: &[CorpusEntry],
    _catalogue: &[Signature],
) -> Option<Generated> {
    if corpus.is_empty() {
        return None;
    }
    let entry = &corpus[rng.below(corpus.len() as u32) as usize];
    let mut program = entry.program.clone();

    let op_weights = [W_PERTURB_LITERAL, W_SWAP_EQUAL_KIND, W_DUPLICATE_STMT];
    let mutated = match rng.pick_weighted(&op_weights) {
        0 => perturb_literal(rng, &mut program),
        1 => swap_equal_kind(rng, &mut program),
        _ => duplicate_stmt(rng, &mut program),
    };
    if !mutated {
        return None;
    }

    almide::ast::strip_literal_raw(&mut program);
    let source = format_program(&program);
    Some(Generated::plain(
        source,
        Origin::Mutation {
            corpus_file: entry.path.clone(),
        },
    ))
}

fn perturb_literal(rng: &mut SplitMix64, program: &mut Program) -> bool {
    let mut count = 0u32;
    visit_exprs_mut(program, &mut |e| {
        if is_perturbable_literal(&e.kind) {
            count += 1;
        }
    });
    if count == 0 {
        return false;
    }
    let target = rng.below(count);

    let mut seen = 0u32;
    let mut done = false;
    let new_int = *rng.pick(pools::INT_POOL);
    let new_float = *rng.pick(pools::FLOAT_POOL);
    let new_string = (*rng.pick(pools::STRING_POOL)).to_string();
    let new_bool = *rng.pick(pools::BOOL_POOL);

    visit_exprs_mut(program, &mut |e| {
        if done || !is_perturbable_literal(&e.kind) {
            return;
        }
        if seen == target {
            apply_literal(&mut e.kind, new_int, new_float, &new_string, new_bool);
            done = true;
        }
        seen += 1;
    });
    done
}

fn is_perturbable_literal(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Int { .. }
            | ExprKind::Float { .. }
            | ExprKind::String { .. }
            | ExprKind::Bool { .. }
    )
}

fn apply_literal(kind: &mut ExprKind, i: i64, f: f64, s: &str, b: bool) {
    match kind {
        ExprKind::Int { value, raw } => {
            *value = serde_json::Value::from(i);
            *raw = i.to_string();
        }
        ExprKind::Float { value, raw } => {
            *value = f;
            *raw = None;
        }
        ExprKind::String { value, raw } => {
            *value = s.to_string();
            *raw = None;
        }
        ExprKind::Bool { value } => *value = b,
        _ => {}
    }
}

fn swap_equal_kind(rng: &mut SplitMix64, program: &mut Program) -> bool {
    let mut leaves: Vec<(u32, u8)> = Vec::new();
    let mut idx = 0u32;
    visit_exprs_mut(program, &mut |e| {
        if let Some(d) = leaf_discriminant(&e.kind) {
            leaves.push((idx, d));
        }
        idx += 1;
    });
    if leaves.len() < 2 {
        return false;
    }
    let first = leaves[rng.below(leaves.len() as u32) as usize];
    let partners: Vec<u32> = leaves
        .iter()
        .filter(|(i, d)| *d == first.1 && *i != first.0)
        .map(|(i, _)| *i)
        .collect();
    if partners.is_empty() {
        return false;
    }
    let second = partners[rng.below(partners.len() as u32) as usize];

    let mut kinds: Vec<ExprKind> = Vec::new();
    let mut grab_idx = 0u32;
    visit_exprs_mut(program, &mut |e| {
        if grab_idx == first.0 || grab_idx == second {
            kinds.push(e.kind.clone());
        }
        grab_idx += 1;
    });
    if kinds.len() != 2 {
        return false;
    }
    let (a_kind, b_kind) = (kinds[0].clone(), kinds[1].clone());
    let mut set_idx = 0u32;
    visit_exprs_mut(program, &mut |e| {
        if set_idx == first.0 {
            e.kind = b_kind.clone();
        } else if set_idx == second {
            e.kind = a_kind.clone();
        }
        set_idx += 1;
    });
    true
}

fn leaf_discriminant(kind: &ExprKind) -> Option<u8> {
    match kind {
        ExprKind::Int { .. } => Some(1),
        ExprKind::Float { .. } => Some(2),
        ExprKind::String { .. } => Some(3),
        ExprKind::Bool { .. } => Some(4),
        _ => None,
    }
}

fn duplicate_stmt(rng: &mut SplitMix64, program: &mut Program) -> bool {
    let mut block_count = 0u32;
    for decl in program.decls.iter() {
        if let Decl::Fn {
            body: Some(expr), ..
        } = decl
        {
            count_blocks(expr, &mut block_count);
        }
    }
    if block_count == 0 {
        return false;
    }
    let target_block = rng.below(block_count);
    let dup_choice = rng.next_u64();

    let mut ordinal = 0u32;
    let mut done = false;
    for decl in program.decls.iter_mut() {
        if done {
            break;
        }
        if let Decl::Fn {
            body: Some(expr), ..
        } = decl
        {
            mutate_block(expr, target_block, dup_choice, &mut ordinal, &mut done);
        }
    }
    done
}

fn count_blocks(expr: &Expr, count: &mut u32) {
    if let ExprKind::Block { expr: tail, .. } = &expr.kind {
        *count += 1;
        if let Some(t) = tail {
            count_blocks(t, count);
        }
    }
}

fn mutate_block(expr: &mut Expr, target: u32, dup_choice: u64, ordinal: &mut u32, done: &mut bool) {
    if *done {
        return;
    }
    if let ExprKind::Block { stmts, expr: tail } = &mut expr.kind {
        if *ordinal == target {
            if !stmts.is_empty() {
                let dup_at = (dup_choice % stmts.len() as u64) as usize;
                if matches!(stmts[dup_at], Stmt::Let { .. } | Stmt::Expr { .. }) {
                    let cloned = stmts[dup_at].clone();
                    stmts.insert(dup_at, cloned);
                    *done = true;
                }
            }
            *ordinal += 1;
            return;
        }
        *ordinal += 1;
        if let Some(t) = tail {
            mutate_block(t, target, dup_choice, ordinal, done);
        }
    }
}
