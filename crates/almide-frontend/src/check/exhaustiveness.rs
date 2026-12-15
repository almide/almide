use almide_lang::ast;
use almide_base::intern::Sym;
use crate::types::{Ty, TypeConstructorId, VariantPayload};
use crate::type_env::TypeEnv;
use std::collections::HashSet;

#[derive(Clone, Debug)]
enum Pat {
    Ctor(CtorId, Vec<Pat>),
    Wild,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
enum CtorId {
    Variant(Sym),
    Some,
    None,
    Ok,
    Err,
    True,
    False,
    Tuple,
    Record,
    Lit(String),
    List { len: usize, open: bool },
}

enum CtorSet {
    Finite(Vec<CtorId>),
    Single(CtorId),
    Infinite,
    List,
    Unknown,
    Opaque,
}

fn lower(pat: &ast::Pattern, ty: &Ty, env: &TypeEnv) -> Pat {
    match pat {
        ast::Pattern::Wildcard | ast::Pattern::Ident { .. } => Pat::Wild,
        ast::Pattern::Or { alts } => {
            alts.first().map(|a| lower(a, ty, env)).unwrap_or(Pat::Wild)
        }
        ast::Pattern::Constructor { name, args, .. } => {
            let ctor = CtorId::Variant(bare_ctor_name(*name));
            let sub_tys = field_types(&ctor, ty, env);
            let args = args.iter().enumerate().map(|(i, a)| lower(a, sub_tys.get(i).unwrap_or(&Ty::Unknown), env)).collect();
            Pat::Ctor(ctor, args)
        }
        ast::Pattern::RecordPattern { name, fields, .. } => {
            let ctor = match env.resolve_named(ty) {
                Ty::Record { .. } => CtorId::Record,
                _ => CtorId::Variant(bare_ctor_name(*name)),
            };
            let args = match record_payload_fields(&ctor, ty, env) {
                Some(decl) => decl
                    .iter()
                    .map(|(fname, fty)| {
                        fields
                            .iter()
                            .find(|f| f.name == *fname)
                            .and_then(|f| f.pattern.as_ref())
                            .map_or(Pat::Wild, |p| lower(p, fty, env))
                    })
                    .collect(),
                Option::None => vec![],
            };
            Pat::Ctor(ctor, args)
        }
        ast::Pattern::Some { inner, .. } => Pat::Ctor(CtorId::Some, vec![lower_sub(inner, &CtorId::Some, ty, env)]),
        ast::Pattern::None => Pat::Ctor(CtorId::None, vec![]),
        ast::Pattern::Ok { inner, .. } => Pat::Ctor(CtorId::Ok, vec![lower_sub(inner, &CtorId::Ok, ty, env)]),
        ast::Pattern::Err { inner, .. } => Pat::Ctor(CtorId::Err, vec![lower_sub(inner, &CtorId::Err, ty, env)]),
        ast::Pattern::Tuple { elements, .. } => {
            let sub_tys = field_types(&CtorId::Tuple, ty, env);
            Pat::Ctor(CtorId::Tuple, elements.iter().enumerate().map(|(i, e)| lower(e, sub_tys.get(i).unwrap_or(&Ty::Unknown), env)).collect())
        }
        ast::Pattern::As { inner, .. } => lower(inner, ty, env),
        ast::Pattern::List { elements, rest } => {
            let elem = env.resolve_named(ty).list_elem_ty().unwrap_or(Ty::Unknown);
            Pat::Ctor(
                CtorId::List { len: elements.len(), open: rest.is_some() },
                elements.iter().map(|e| lower(e, &elem, env)).collect(),
            )
        }
        ast::Pattern::Literal { value, .. } => lower_literal(value),
    }
}

fn lower_sub(inner: &ast::Pattern, ctor: &CtorId, ty: &Ty, env: &TypeEnv) -> Pat {
    let sub = field_types(ctor, ty, env).into_iter().next().unwrap_or(Ty::Unknown);
    lower(inner, &sub, env)
}

fn bare_ctor_name(name: Sym) -> Sym {
    name.as_str().rsplit_once('.').map(|(_, b)| almide_base::intern::sym(b)).unwrap_or(name)
}

fn record_payload_fields(ctor: &CtorId, ty: &Ty, env: &TypeEnv) -> Option<Vec<(Sym, Ty)>> {
    if let CtorId::Record = ctor {
        let Ty::Record { fields } = env.resolve_named(ty) else { return Option::None };
        return Some(fields);
    }
    let CtorId::Variant(vname) = ctor else { return Option::None };
    let Ty::Variant { cases, .. } = env.resolve_named(ty) else { return Option::None };
    cases.iter().find(|c| c.name == *vname).and_then(|c| match &c.payload {
        VariantPayload::Record(fields) => Some(fields.iter().map(|(n, t)| (*n, t.clone())).collect()),
        _ => Option::None,
    })
}

fn lower_literal(expr: &ast::Expr) -> Pat {
    match &expr.kind {
        ast::ExprKind::Bool { value, .. } => {
            Pat::Ctor(if *value { CtorId::True } else { CtorId::False }, vec![])
        }
        ast::ExprKind::Int { raw, .. } => Pat::Ctor(CtorId::Lit(raw.clone()), vec![]),
        ast::ExprKind::Float { value, .. } => Pat::Ctor(CtorId::Lit(format!("{value}")), vec![]),
        ast::ExprKind::String { value, .. } => {
            Pat::Ctor(CtorId::Lit(format!("\"{value}\"")), vec![])
        }
        ast::ExprKind::Unary { op, operand } if op.as_str() == "-" => {
            match lower_literal(operand) {
                Pat::Ctor(CtorId::Lit(text), args) => Pat::Ctor(CtorId::Lit(format!("-{text}")), args),
                other => other,
            }
        }
        ast::ExprKind::Paren { expr, .. } => lower_literal(expr),
        _ => Pat::Wild,
    }
}

fn ctor_set(ty: &Ty, env: &TypeEnv) -> CtorSet {
    let resolved = env.resolve_named(ty);
    match &resolved {
        Ty::Variant { cases, .. } => {
            CtorSet::Finite(cases.iter().map(|c| CtorId::Variant(c.name)).collect())
        }
        Ty::Applied(TypeConstructorId::Option, _) => {
            CtorSet::Finite(vec![CtorId::Some, CtorId::None])
        }
        Ty::Applied(TypeConstructorId::Result, _) => {
            CtorSet::Finite(vec![CtorId::Ok, CtorId::Err])
        }
        Ty::Bool => CtorSet::Finite(vec![CtorId::True, CtorId::False]),
        Ty::Tuple(_) => CtorSet::Single(CtorId::Tuple),
        Ty::Record { .. } => CtorSet::Single(CtorId::Record),
        Ty::Applied(TypeConstructorId::List, _) => CtorSet::List,
        Ty::Int | Ty::Float | Ty::String
        | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        | Ty::Float32 | Ty::Float64
        | Ty::Bytes | Ty::Matrix | Ty::RawPtr
        | Ty::Fn { .. }
        | Ty::Applied(TypeConstructorId::Map | TypeConstructorId::Set, _) => CtorSet::Infinite,
        Ty::TypeVar(_) => CtorSet::Unknown,
        _ => CtorSet::Opaque,
    }
}

fn list_classes<'a>(heads: impl Iterator<Item = &'a Pat>) -> Vec<CtorId> {
    let bound = heads
        .filter_map(|p| match p {
            Pat::Ctor(CtorId::List { len, .. }, _) => Some(*len),
            _ => Option::None,
        })
        .max()
        .unwrap_or(0);
    (0..=bound)
        .map(|len| CtorId::List { len, open: false })
        .chain(std::iter::once(CtorId::List { len: bound + 1, open: true }))
        .collect()
}

fn ctor_matches(pat: &CtorId, class: &CtorId) -> bool {
    match (pat, class) {
        (CtorId::List { len: k, open: true }, CtorId::List { len, .. }) => k <= len,
        (CtorId::List { len: n, open: false }, CtorId::List { len, .. }) => n == len,
        _ => pat == class,
    }
}

fn enumerable_ctors(matrix: &[Vec<Pat>], extra: Option<&Pat>, ty: &Ty, env: &TypeEnv) -> Option<Vec<CtorId>> {
    match ctor_set(ty, env) {
        CtorSet::List => Some(list_classes(matrix.iter().filter_map(|r| r.first()).chain(extra))),
        CtorSet::Finite(all) if all.iter().all(|c| head_ctors(matrix).contains(c)) => Some(all),
        CtorSet::Single(c) if head_ctors(matrix).contains(&c) => Some(vec![c]),
        _ => Option::None,
    }
}

fn arity(ctor: &CtorId, ty: &Ty, env: &TypeEnv) -> usize {
    let resolved = env.resolve_named(ty);
    match ctor {
        CtorId::Variant(name) => match &resolved {
            Ty::Variant { cases, .. } => {
                cases.iter().find(|c| c.name == *name).map_or(0, |c| match &c.payload {
                    VariantPayload::Unit => 0,
                    VariantPayload::Tuple(tys) => tys.len(),
                    VariantPayload::Record(fields) => fields.len(),
                })
            }
            _ => 0,
        },
        CtorId::Some | CtorId::Ok | CtorId::Err => 1,
        CtorId::None | CtorId::True | CtorId::False | CtorId::Lit(_) => 0,
        CtorId::Tuple => match &resolved {
            Ty::Tuple(tys) => tys.len(),
            _ => 0,
        },
        CtorId::Record => match &resolved {
            Ty::Record { fields } => fields.len(),
            _ => 0,
        },
        CtorId::List { len, .. } => *len,
    }
}

fn variant_payload_types(name: &Sym, resolved: &Ty) -> Vec<Ty> {
    let Ty::Variant { cases, .. } = resolved else { return vec![] };
    cases.iter().find(|c| c.name == *name).map_or(vec![], |c| match &c.payload {
        VariantPayload::Unit => vec![],
        VariantPayload::Tuple(tys) => tys.clone(),
        VariantPayload::Record(fields) => fields.iter().map(|(_, t)| t.clone()).collect(),
    })
}

fn field_types(ctor: &CtorId, ty: &Ty, env: &TypeEnv) -> Vec<Ty> {
    let resolved = env.resolve_named(ty);
    match ctor {
        CtorId::Variant(name) => variant_payload_types(name, &resolved),
        CtorId::Some => vec![resolved.option_inner().unwrap_or(Ty::Unknown)],
        CtorId::Ok => vec![resolved.result_ok_ty().unwrap_or(Ty::Unknown)],
        CtorId::Err => vec![resolved.result_err_ty().unwrap_or(Ty::Unknown)],
        CtorId::Tuple => match &resolved {
            Ty::Tuple(tys) => tys.clone().into_vec(),
            _ => vec![],
        },
        CtorId::Record => match &resolved {
            Ty::Record { fields } => fields.iter().map(|(_, t)| t.clone()).collect(),
            _ => vec![],
        },
        CtorId::None | CtorId::True | CtorId::False | CtorId::Lit(_) => vec![],
        CtorId::List { len, .. } => vec![resolved.list_elem_ty().unwrap_or(Ty::Unknown); *len],
    }
}

fn head_ctors(matrix: &[Vec<Pat>]) -> Vec<CtorId> {
    let mut seen = HashSet::new();
    let mut result = Vec::new();
    for row in matrix {
        if let Some(Pat::Ctor(c, _)) = row.first() {
            if seen.insert(c.clone()) {
                result.push(c.clone());
            }
        }
    }
    result
}

fn specialize(matrix: &[Vec<Pat>], ctor: &CtorId, ar: usize) -> Vec<Vec<Pat>> {
    let mut out = Vec::new();
    for row in matrix {
        if row.is_empty() { continue; }
        match &row[0] {
            Pat::Ctor(c, args) if ctor_matches(c, ctor) => {
                let mut new_row = Vec::with_capacity(ar + row.len() - 1);
                new_row.extend(args.iter().cloned());
                new_row.resize(ar, Pat::Wild);
                new_row.extend_from_slice(&row[1..]);
                out.push(new_row);
            }
            Pat::Wild => {
                let mut new_row = vec![Pat::Wild; ar];
                new_row.extend_from_slice(&row[1..]);
                out.push(new_row);
            }
            _ => {}
        }
    }
    out
}

fn default_matrix(matrix: &[Vec<Pat>]) -> Vec<Vec<Pat>> {
    let mut out = Vec::new();
    for row in matrix {
        if row.is_empty() { continue; }
        if matches!(&row[0], Pat::Wild) {
            out.push(row[1..].to_vec());
        }
    }
    out
}

fn is_complete(head: &[CtorId], ty: &Ty, env: &TypeEnv) -> bool {
    match ctor_set(ty, env) {
        CtorSet::Finite(all) => all.iter().all(|c| head.contains(c)),
        CtorSet::Single(c) => head.contains(&c),
        CtorSet::Infinite => false,
        CtorSet::Unknown => !head.is_empty(),
        CtorSet::List => true,
        CtorSet::Opaque => true,
    }
}

fn missing_ctors(head: &[CtorId], ty: &Ty, env: &TypeEnv) -> Vec<CtorId> {
    match ctor_set(ty, env) {
        CtorSet::Finite(all) => all.into_iter().filter(|c| !head.contains(c)).collect(),
        CtorSet::Single(c) => if head.contains(&c) { vec![] } else { vec![c] },
        CtorSet::Infinite | CtorSet::Unknown | CtorSet::List | CtorSet::Opaque => vec![],
    }
}

thread_local! {
    static STEPS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

fn step() -> bool {
    let n = STEPS.with(|s| {
        let n = s.get() + 1;
        s.set(n);
        n
    });
    n <= almide_base::budget::limit(almide_base::budget::BudgetId::ExhaustivenessSteps)
}

fn start_steps() {
    STEPS.with(|s| s.set(0));
}

/// The steps the last check took, and whether that passed the budget.
pub fn steps_taken() -> (u64, bool) {
    let n = STEPS.with(|s| s.get());
    let over = n > almide_base::budget::limit(almide_base::budget::BudgetId::ExhaustivenessSteps);
    almide_base::budget::add_work(almide_base::budget::BudgetId::ExhaustivenessSteps, n);
    if !over {
        almide_base::budget::observe(almide_base::budget::BudgetId::ExhaustivenessSteps, n);
    }
    (n, over)
}

fn find_witness(matrix: &[Vec<Pat>], types: &[Ty], env: &TypeEnv) -> Option<Vec<Pat>> {
    if !step() {
        return Option::None;
    }
    if types.is_empty() {
        return if matrix.iter().any(|r| r.is_empty()) { Option::None } else { Some(vec![]) };
    }

    let ty = &types[0];
    let rest_types = &types[1..];
    let head = head_ctors(matrix);

    if is_complete(&head, ty, env) {
        let all = enumerable_ctors(matrix, Option::None, ty, env)?;
        for ctor in &all {
            let ar = arity(ctor, ty, env);
            let ftys = field_types(ctor, ty, env);
            let spec = specialize(matrix, ctor, ar);
            let mut sub_types = ftys;
            sub_types.extend_from_slice(rest_types);
            if let Some(mut witness) = find_witness(&spec, &sub_types, env) {
                let fields: Vec<Pat> = witness.drain(..ar).collect();
                let mut result = vec![Pat::Ctor(ctor.clone(), fields)];
                result.extend(witness);
                return Some(result);
            }
        }
        Option::None
    } else {
        let def = default_matrix(matrix);
        if let Some(mut witness) = find_witness(&def, rest_types, env) {
            let missing = missing_ctors(&head, ty, env);
            let first = if let Some(ctor) = missing.first() {
                let ar = arity(ctor, ty, env);
                Pat::Ctor(ctor.clone(), vec![Pat::Wild; ar])
            } else {
                Pat::Wild
            };
            let mut result = vec![first];
            result.append(&mut witness);
            Some(result)
        } else {
            Option::None
        }
    }
}

include!("exhaustiveness_fmt.rs");

/// Result of an exhaustiveness check for a single match.
#[derive(Debug, Clone)]
pub struct MissingArm {
    /// Compact witness pattern, e.g. `Node(_, _)` — used in the
    /// "missing: …" summary of the diagnostic.
    pub pattern: String,
    /// Paste-ready arm template, e.g. `Node(arg1, arg2) => _` — used in
    /// the hint so LLMs / users can copy the arm directly.
    pub arm_template: String,
}

/// Check if a match expression is exhaustive.
///
/// Returns a list of missing-arm descriptors (empty = exhaustive). At
/// most 3 witnesses are reported.
pub fn check_exhaustiveness(
    subject_ty: &Ty,
    arms: &[ast::MatchArm],
    env: &TypeEnv,
) -> Vec<MissingArm> {
    start_steps();
    let resolved = env.resolve_named(subject_ty);

    if matches!(ctor_set(&resolved, env), CtorSet::Opaque) {
        return vec![];
    }

    let matrix: Vec<Vec<Pat>> = arms
        .iter()
        .filter(|a| a.guard.is_none())
        .flat_map(|a| match &a.pattern {
            ast::Pattern::Or { alts } => alts.iter().map(|p| vec![lower(p, &resolved, env)]).collect::<Vec<_>>(),
            p => vec![vec![lower(p, &resolved, env)]],
        })
        .collect();

    if !heads_fit(&matrix, &resolved, env) {
        return vec![];
    }
    let types = vec![resolved.clone()];

    let mut witnesses = Vec::new();
    let mut augmented = matrix;
    for _ in 0..3 {
        match find_witness(&augmented, &types, env) {
            Some(w) => {
                augmented.push(w.clone());
                witnesses.push(w);
            }
            Option::None => break,
        }
    }

    witnesses
        .iter()
        .map(|w| {
            debug_assert_eq!(w.len(), 1, "witness should have exactly 1 column");
            let pat = w.first().unwrap_or(&Pat::Wild);
            MissingArm {
                pattern: fmt_pat(pat, subject_ty, env),
                arm_template: fmt_arm_template(pat, subject_ty, env),
            }
        })
        .collect()
}

/// Report the indices of arms whose pattern is already covered by an
/// earlier arm — i.e. the arm is unreachable / dead. Indices point into
/// the original `arms` slice (not into the guard-filtered one).
///
/// Guarded arms are treated as non-contributing for coverage: they
/// neither shadow later arms nor get shadowed (a guard can always fail
/// at runtime). This matches the "guards as proof obligations" view in
/// §4 of the roadmap and aligns with Rust's exhaustiveness rules.
pub fn find_unreachable_arms(
    subject_ty: &Ty,
    arms: &[ast::MatchArm],
    env: &TypeEnv,
) -> Vec<usize> {
    start_steps();
    let resolved = env.resolve_named(subject_ty);
    if matches!(ctor_set(&resolved, env), CtorSet::Opaque) {
        return vec![];
    }
    let all_rows: Vec<Vec<Pat>> = arms
        .iter()
        .flat_map(|a| match &a.pattern {
            ast::Pattern::Or { alts } => alts.iter().map(|p| vec![lower(p, &resolved, env)]).collect::<Vec<_>>(),
            p => vec![vec![lower(p, &resolved, env)]],
        })
        .collect();
    if !heads_fit(&all_rows, &resolved, env) {
        return vec![];
    }
    let types = vec![resolved.clone()];
    let mut matrix: Vec<Vec<Pat>> = Vec::with_capacity(arms.len());
    let mut dead = Vec::new();
    for (idx, arm) in arms.iter().enumerate() {
        let alt_rows: Vec<Vec<Pat>> = match &arm.pattern {
            ast::Pattern::Or { alts } => alts.iter().map(|a| vec![lower(a, &resolved, env)]).collect(),
            p => vec![vec![lower(p, &resolved, env)]],
        };
        if arm.guard.is_some() {
            continue;
        }
        let mut any_useful = false;
        for row in alt_rows {
            if is_useful(&matrix, &row, &types, env) {
                any_useful = true;
                matrix.push(row);
            }
        }
        if !any_useful {
            dead.push(idx);
        }
    }
    dead
}

fn is_useful(matrix: &[Vec<Pat>], row: &[Pat], types: &[Ty], env: &TypeEnv) -> bool {
    if !step() {
        return true;
    }
    if types.is_empty() {
        return matrix.iter().all(|r| !r.is_empty());
    }
    debug_assert_eq!(row.len(), types.len(), "row and types must align");
    let ty = &types[0];
    let rest_types = &types[1..];
    match &row[0] {
        Pat::Ctor(c @ CtorId::List { open: true, .. }, args) => {
            let classes = enumerable_ctors(matrix, Some(&row[0]), ty, env).unwrap_or_default();
            classes.iter().filter(|class| ctor_matches(c, class)).any(|class| {
                let ar = arity(class, ty, env);
                let mut sub_row: Vec<Pat> = args.to_vec();
                sub_row.resize(ar, Pat::Wild);
                sub_row.extend_from_slice(&row[1..]);
                let mut sub_types = field_types(class, ty, env);
                sub_types.extend_from_slice(rest_types);
                is_useful(&specialize(matrix, class, ar), &sub_row, &sub_types, env)
            })
        }
        Pat::Ctor(c, args) => {
            let ar = arity(c, ty, env);
            let mut sub_row: Vec<Pat> = args.iter().cloned().collect();
            sub_row.resize(ar, Pat::Wild);
            sub_row.extend_from_slice(&row[1..]);
            let mut sub_types = field_types(c, ty, env);
            sub_types.extend_from_slice(rest_types);
            let sub_matrix = specialize(matrix, c, ar);
            is_useful(&sub_matrix, &sub_row, &sub_types, env)
        }
        Pat::Wild => {
            if let Some(all) = enumerable_ctors(matrix, Option::None, ty, env) {
                for ctor in &all {
                    let ar = arity(ctor, ty, env);
                    let ftys = field_types(ctor, ty, env);
                    let mut sub_row = vec![Pat::Wild; ar];
                    sub_row.extend_from_slice(&row[1..]);
                    let mut sub_types = ftys;
                    sub_types.extend_from_slice(rest_types);
                    let sub_matrix = specialize(matrix, ctor, ar);
                    if is_useful(&sub_matrix, &sub_row, &sub_types, env) {
                        return true;
                    }
                }
                false
            } else {
                let def = default_matrix(matrix);
                is_useful(&def, &row[1..], rest_types, env)
            }
        }
    }
}
