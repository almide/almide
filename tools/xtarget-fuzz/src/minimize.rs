use std::path::Path;

use almide::ast::{Decl, Expr, ExprKind, Program};
use almide::fmt::format_program;

use crate::oracle::{run_ladder, Finding, FindingKind, Outcome, ReferenceOracle, Toolchain};

const MAX_ROUNDS: u32 = 8;

/// The minimized program AND the evidence *it* produced.
///
/// The two must travel together. The artifact writer used to pair the
/// minimized `repro.almd` with the evidence of the PRE-minimization
/// program, so `native.out` / `wasm.out` described a program the triager
/// could not see — the six-line output of an original next to a two-line
/// repro. Reading it top-to-bottom leads to conclusions about the repro
/// that its own run does not support. Minimization re-runs the ladder on
/// every accepted candidate anyway; keeping the last one costs nothing
/// and makes the three files one consistent observation.
pub struct Minimized {
    pub source: String,
    /// `None` only when nothing shrank — then the caller's own finding
    /// already describes this exact source.
    pub finding: Option<Finding>,
}

/// Minimize `source` (which triggers `target_kind`) to a smaller program
/// that still triggers the same kind. If nothing shrinks, returns the
/// original with no evidence (the caller's is already correct for it).
pub fn minimize(
    tc: &Toolchain,
    source: &str,
    target_kind: FindingKind,
    work_dir: &Path,
    reference: Option<&dyn ReferenceOracle>,
) -> Minimized {
    let Some(mut program) = parse(source) else {
        return Minimized {
            source: source.to_string(),
            finding: None,
        };
    };

    almide::ast::strip_literal_raw(&mut program);

    let mut best = format_program(&program);
    let mut best_finding = None;

    for _ in 0..MAX_ROUNDS {
        let before = best.clone();

        program = shrink_statements(
            tc,
            program,
            target_kind,
            work_dir,
            reference,
            &mut best,
            &mut best_finding,
        );

        program = shrink_expressions(
            tc,
            program,
            target_kind,
            work_dir,
            reference,
            &mut best,
            &mut best_finding,
        );

        if best == before {
            break;
        }
    }

    Minimized {
        source: best,
        finding: best_finding,
    }
}

fn shrink_statements(
    tc: &Toolchain,
    mut program: Program,
    target_kind: FindingKind,
    work_dir: &Path,
    reference: Option<&dyn ReferenceOracle>,
    best: &mut String,
    best_finding: &mut Option<Finding>,
) -> Program {
    loop {
        let positions = top_level_stmt_positions(&program);
        let mut removed_any = false;

        for (fn_idx, stmt_idx) in positions {
            let mut candidate = program.clone();
            if !remove_stmt(&mut candidate, fn_idx, stmt_idx) {
                continue;
            }
            let src = format_program(&candidate);
            if let Some(f) = reproduces(tc, &src, target_kind, work_dir, reference) {
                program = candidate;
                *best = src;
                *best_finding = Some(f);
                removed_any = true;
                break;
            }
        }

        if !removed_any {
            break;
        }
    }
    program
}

fn shrink_expressions(
    tc: &Toolchain,
    mut program: Program,
    target_kind: FindingKind,
    work_dir: &Path,
    reference: Option<&dyn ReferenceOracle>,
    best: &mut String,
    best_finding: &mut Option<Finding>,
) -> Program {
    loop {
        let count = count_simplifiable(&program);
        let mut simplified_any = false;

        for target in 0..count {
            let mut candidate = program.clone();
            if !simplify_nth(&mut candidate, target) {
                continue;
            }
            let src = format_program(&candidate);
            if let Some(f) = reproduces(tc, &src, target_kind, work_dir, reference) {
                program = candidate;
                *best = src;
                *best_finding = Some(f);
                simplified_any = true;
                break;
            }
        }

        if !simplified_any {
            break;
        }
    }
    program
}

fn reproduces(
    tc: &Toolchain,
    src: &str,
    target_kind: FindingKind,
    work_dir: &Path,
    reference: Option<&dyn ReferenceOracle>,
) -> Option<Finding> {
    let file = work_dir.join("min_candidate.almd");
    let wasm = work_dir.join("min_candidate.wasm");
    std::fs::write(&file, src).ok()?;
    let expected = crate::generator::identity::expected_from_source(src);
    match run_ladder(tc, src, &file, &wasm, reference, expected.as_deref()) {
        Outcome::Finding(f) if f.kind == target_kind => Some(f),
        _ => None,
    }
}

/// Minimize an IDENTITY-family finding (#1332) by shrinking its **plan**,
/// not its text.
///
/// Text-level delta debugging is unsound here: almost every line of an
/// identity program is one half of an inverse pair, so deleting a line
/// changes the value the program is supposed to print. The candidate would
/// then "still reproduce" for a reason that has nothing to do with the
/// bug, and the minimizer would happily shrink a real miscompile into a
/// generator artifact. Shrinking the plan instead means every candidate is
/// re-rendered by the same construction as the original and re-derives its
/// own expected output, so the oracle survives minimization.
pub fn minimize_plan(
    tc: &Toolchain,
    plan: &crate::generator::FamilyPlan,
    target_kind: FindingKind,
    work_dir: &Path,
    reference: Option<&dyn ReferenceOracle>,
) -> Minimized {
    use crate::generator::{composition, identity, FamilyPlan};

    let (render, shrink): (
        Box<dyn Fn(&FamilyPlan) -> String>,
        Box<dyn Fn(&FamilyPlan) -> Vec<FamilyPlan>>,
    ) = match plan {
        FamilyPlan::Identity(_) => (
            Box::new(|p| match p {
                FamilyPlan::Identity(p) => identity::render(p).0,
                _ => unreachable!(),
            }),
            Box::new(|p| match p {
                FamilyPlan::Identity(p) => identity::shrink(p)
                    .into_iter()
                    .map(FamilyPlan::Identity)
                    .collect(),
                _ => unreachable!(),
            }),
        ),
        FamilyPlan::Composition(_) => (
            Box::new(|p| match p {
                FamilyPlan::Composition(p) => composition::render(p).0,
                _ => unreachable!(),
            }),
            Box::new(|p| match p {
                FamilyPlan::Composition(p) => composition::shrink(p)
                    .into_iter()
                    .map(FamilyPlan::Composition)
                    .collect(),
                _ => unreachable!(),
            }),
        ),
    };

    let mut current = plan.clone();
    let mut best = render(&current);
    let mut best_finding = None;

    for _ in 0..MAX_ROUNDS {
        let mut shrank = false;
        for candidate in shrink(&current) {
            let src = render(&candidate);
            if let Some(f) = reproduces(tc, &src, target_kind, work_dir, reference) {
                current = candidate;
                best = src;
                best_finding = Some(f);
                shrank = true;
                break;
            }
        }
        if !shrank {
            break;
        }
    }

    Minimized {
        source: best,
        finding: best_finding,
    }
}

fn parse(src: &str) -> Option<Program> {
    let tokens = almide::lexer::Lexer::tokenize(src);
    let mut parser = almide::parser::Parser::new(tokens);
    parser.parse().ok()
}

fn top_level_stmt_positions(program: &Program) -> Vec<(usize, usize)> {
    let mut out = Vec::new();
    for (di, decl) in program.decls.iter().enumerate() {
        if let Decl::Fn {
            body: Some(expr), ..
        } = decl
        {
            if let ExprKind::Block { stmts, .. } = &expr.kind {
                for si in 0..stmts.len() {
                    out.push((di, si));
                }
            }
        }
    }
    out
}

fn remove_stmt(program: &mut Program, fn_idx: usize, stmt_idx: usize) -> bool {
    let Some(Decl::Fn {
        body: Some(expr), ..
    }) = program.decls.get_mut(fn_idx)
    else {
        return false;
    };
    let ExprKind::Block { stmts, .. } = &mut expr.kind else {
        return false;
    };
    if stmt_idx >= stmts.len() {
        return false;
    }
    stmts.remove(stmt_idx);
    true
}

fn count_simplifiable(program: &Program) -> usize {
    let mut n = 0;
    for decl in &program.decls {
        if let Decl::Fn {
            body: Some(expr), ..
        } = decl
        {
            count_simplifiable_expr(expr, &mut n);
        }
    }
    n
}

fn count_simplifiable_expr(expr: &Expr, n: &mut usize) {
    if is_simplifiable(&expr.kind) {
        *n += 1;
    }
    for child in child_exprs(expr) {
        count_simplifiable_expr(child, n);
    }
}

fn simplify_nth(program: &mut Program, target: usize) -> bool {
    let mut counter = 0usize;
    let mut done = false;
    for decl in program.decls.iter_mut() {
        if done {
            break;
        }
        if let Decl::Fn {
            body: Some(expr), ..
        } = decl
        {
            simplify_expr(expr, target, &mut counter, &mut done);
        }
    }
    done
}

fn simplify_expr(expr: &mut Expr, target: usize, counter: &mut usize, done: &mut bool) {
    if *done {
        return;
    }
    if is_simplifiable(&expr.kind) {
        if *counter == target {
            expr.kind = ExprKind::Int {
                value: serde_json::Value::from(0),
                raw: "0".to_string(),
            };
            *done = true;
            return;
        }
        *counter += 1;
    }
    for child in child_exprs_mut(expr) {
        simplify_expr(child, target, counter, done);
        if *done {
            return;
        }
    }
}

fn is_simplifiable(kind: &ExprKind) -> bool {
    matches!(
        kind,
        ExprKind::Call { .. }
            | ExprKind::If { .. }
            | ExprKind::Match { .. }
            | ExprKind::Binary { .. }
            | ExprKind::Pipe { .. }
            | ExprKind::List { .. }
            | ExprKind::InterpolatedString { .. }
    )
}

fn child_exprs(expr: &Expr) -> Vec<&Expr> {
    let mut out: Vec<&Expr> = Vec::new();
    match &expr.kind {
        ExprKind::Call { callee, args, .. } => {
            out.push(callee);
            out.extend(args.iter());
        }
        ExprKind::If { cond, then, else_ } => {
            out.push(cond);
            out.push(then);
            out.push(else_);
        }
        ExprKind::Binary { left, right, .. } => {
            out.push(left);
            out.push(right);
        }
        ExprKind::Pipe { left, right } => {
            out.push(left);
            out.push(right);
        }
        ExprKind::List { elements } => out.extend(elements.iter()),
        ExprKind::Paren { expr } | ExprKind::Some { expr } | ExprKind::Ok { expr } => {
            out.push(expr)
        }
        ExprKind::Lambda { body, .. } => out.push(body),
        _ => {}
    }
    out
}

fn child_exprs_mut(expr: &mut Expr) -> Vec<&mut Expr> {
    let mut out: Vec<&mut Expr> = Vec::new();
    match &mut expr.kind {
        ExprKind::Call { callee, args, .. } => {
            out.push(callee);
            out.extend(args.iter_mut());
        }
        ExprKind::If { cond, then, else_ } => {
            out.push(cond);
            out.push(then);
            out.push(else_);
        }
        ExprKind::Binary { left, right, .. } => {
            out.push(left);
            out.push(right);
        }
        ExprKind::Pipe { left, right } => {
            out.push(left);
            out.push(right);
        }
        ExprKind::List { elements } => out.extend(elements.iter_mut()),
        ExprKind::Paren { expr } | ExprKind::Some { expr } | ExprKind::Ok { expr } => {
            out.push(expr)
        }
        ExprKind::Lambda { body, .. } => out.push(body),
        _ => {}
    }
    out
}
