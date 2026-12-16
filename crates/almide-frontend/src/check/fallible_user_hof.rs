use std::collections::{BTreeMap, BTreeSet, HashSet};

use almide_base::intern::{sym, Sym};
use almide_lang::ast::{self, Decl, Expr, ExprId, ExprKind, TypeExpr, Visibility};

fn twin_name(hof: Sym) -> Sym {
    sym(&format!("__fallible{}{}", almide_ir::AST_SYNTH_SEP, hof.as_str()))
}

const ALIAS_DEPTH: usize = 16;

struct HofCandidate {
    param_idx: usize,
    cb_name: Sym,
    decl_idx: usize,
    method: bool,
}

/// Returns the number of twin decls appended to `program.decls` (all at the
/// tail), so the caller can register their signatures.
pub fn normalize_fallible_user_hofs(
    program: &mut ast::Program,
    fallible_marker_fns: &HashSet<Sym>,
) -> usize {
    let candidates = collect_candidates(program);
    if candidates.is_empty() {
        return 0;
    }
    let imported = imported_names(program);
    let mut needed: BTreeSet<Sym> = BTreeSet::new();
    for decl in program.decls.iter() {
        let Decl::Fn { body: Some(body), .. } = decl else { continue };
        ast::visit_expr(body, &mut |e| {
            if let Some(name) = fallible_slot_call(e, &candidates, &imported, fallible_marker_fns) {
                needed.insert(name);
            }
        });
    }
    if needed.is_empty() {
        return 0;
    }
    let mut next_id = max_expr_id(program) + 1;
    let mut twins: Vec<Decl> = Vec::new();
    for hof in &needed {
        let c = &candidates[hof];
        let Decl::Fn { effect, generics, params, return_type, body: Some(body), span, .. } =
            &program.decls[c.decl_idx]
        else {
            continue;
        };
        let mut twin_params = params.clone();
        let TypeExpr::Fn { params: fp, ret, is_effect } = twin_params[c.param_idx].ty.clone() else {
            continue;
        };
        twin_params[c.param_idx].ty = TypeExpr::Fn {
            params: fp,
            ret: Box::new(TypeExpr::Generic { name: sym("!"), args: vec![*ret] }),
            is_effect,
        };
        let mut twin_body = body.clone();
        renumber_expr_ids(&mut twin_body, &mut next_id);
        unwrap_direct_cb_calls(&mut twin_body, c.cb_name, &mut next_id);
        twins.push(Decl::Fn {
            name: twin_name(*hof),
            effect: *effect,
            scoped: false,
            visibility: Visibility::Local,
            extern_attrs: vec![],
            export_attrs: vec![],
            attrs: vec![],
            generics: generics.clone(),
            params: twin_params,
            return_type: TypeExpr::Generic { name: sym("!"), args: vec![return_type.clone()] },
            body: Some(twin_body),
            span: span.clone(),
        });
    }
    let n = twins.len();
    program.decls.extend(twins);
    for decl in program.decls.iter_mut() {
        let Decl::Fn { body: Some(body), .. } = decl else { continue };
        ast::visit_expr_mut(body, &mut |e| {
            let Some(name) = fallible_slot_call(e, &candidates, &imported, fallible_marker_fns) else {
                return;
            };
            if let Some(callee) = called_mut(e) {
                *callee = twin_name(name);
            }
        });
    }
    n
}

fn piped_call(right: &mut Expr) -> &mut Expr {
    if !matches!(right.kind, ExprKind::Unwrap { .. } | ExprKind::Try { .. }) {
        return right;
    }
    let (ExprKind::Unwrap { expr } | ExprKind::Try { expr }) = &mut right.kind else { unreachable!() };
    piped_call(expr)
}

fn called_mut(e: &mut Expr) -> Option<&mut Sym> {
    let call = if matches!(e.kind, ExprKind::Pipe { .. }) {
        let ExprKind::Pipe { right, .. } = &mut e.kind else { unreachable!() };
        piped_call(right)
    } else {
        e
    };
    let ExprKind::Call { callee, .. } = &mut call.kind else { return None };
    match &mut callee.kind {
        ExprKind::Ident { name } => Some(name),
        ExprKind::Member { field, .. } => Some(field),
        _ => None,
    }
}

fn collect_candidates(program: &ast::Program) -> BTreeMap<Sym, HofCandidate> {
    let mut out = BTreeMap::new();
    for (decl_idx, decl) in program.decls.iter().enumerate() {
        let Decl::Fn { name, effect, extern_attrs, params, return_type, body: Some(body), .. } =
            decl
        else {
            continue;
        };
        if effect.unwrap_or(false) || !extern_attrs.is_empty() {
            continue;
        }
        if is_result(return_type, program, ALIAS_DEPTH) {
            continue;
        }
        let fn_slots: Vec<usize> = params
            .iter()
            .enumerate()
            .filter(|(_, p)| matches!(&p.ty, TypeExpr::Fn { .. }))
            .map(|(i, _)| i)
            .collect();
        let [param_idx] = fn_slots[..] else { continue };
        let TypeExpr::Fn { ret, .. } = &params[param_idx].ty else { continue };
        if is_result(ret, program, ALIAS_DEPTH) {
            continue;
        }
        let cb_name = params[param_idx].name;
        if !cb_used_only_as_callee(body, cb_name) {
            continue;
        }
        if cb_called_inside_loop_or_lambda(body, cb_name) || leaves_early(body) {
            continue;
        }
        out.insert(*name, HofCandidate { param_idx, cb_name, decl_idx, method: !is_member_name(program, *name) });
    }
    out
}

fn is_member_name(program: &ast::Program, name: Sym) -> bool {
    let suffix = format!(".{}", name.as_str());
    almide_lang::fallible_hofs::FALLIBLE_HOFS.iter().any(|&(_, hof)| hof == name.as_str())
        || !crate::stdlib::resolve_ufcs_candidates(name.as_str()).is_empty()
        || program.decls.iter().any(|d| match d {
            Decl::Fn { name: other, .. } => other.as_str().ends_with(&suffix),
            Decl::Type { ty, .. } => declares_field(ty, name),
            Decl::Protocol { methods, .. } => methods.iter().any(|m| m.name == name),
            _ => false,
        })
}

fn declares_field(ty: &TypeExpr, name: Sym) -> bool {
    let has = |fields: &[ast::FieldType]| fields.iter().any(|f| f.name == name);
    match ty {
        TypeExpr::Record { fields } | TypeExpr::OpenRecord { fields } => has(fields),
        TypeExpr::Variant { cases, .. } => {
            cases.iter().any(|c| matches!(c, ast::VariantCase::Record { fields, .. } if has(fields)))
        }
        _ => false,
    }
}

fn names_a_module(object: &Expr, imported: &HashSet<Sym>) -> bool {
    match &object.kind {
        ExprKind::Ident { name } => imported.contains(name) || crate::stdlib::is_any_stdlib(name.as_str()),
        ExprKind::TypeName { .. } => true,
        _ => false,
    }
}

fn imported_names(program: &ast::Program) -> HashSet<Sym> {
    let mut out = HashSet::new();
    for decl in program.imports.iter().chain(&program.decls) {
        if let Decl::Import { path, alias, .. } = decl {
            out.extend(path.iter().copied());
            out.extend(alias.iter().copied());
        }
    }
    out
}

fn leaves_early(body: &Expr) -> bool {
    let mut in_lambda: HashSet<*const ast::Stmt> = HashSet::new();
    ast::visit_expr(body, &mut |e| {
        if let ExprKind::Lambda { body: inner, .. } = &e.kind {
            ast::visit_expr(inner, &mut |c| {
                if let ExprKind::Block { stmts, .. } = &c.kind {
                    in_lambda.extend(stmts.iter().map(|s| s as *const ast::Stmt));
                }
            });
        }
    });
    let mut found = body_has_own_bang(body);
    ast::visit_expr(body, &mut |e| {
        let ExprKind::Block { stmts, .. } = &e.kind else { return };
        for s in stmts {
            let (ast::Stmt::Guard { else_, .. } | ast::Stmt::GuardLet { else_, .. }) = s else { continue };
            let stays = matches!(unparenthesized(else_).kind, ExprKind::Unit | ExprKind::Break | ExprKind::Continue);
            if !stays && !in_lambda.contains(&(s as *const ast::Stmt)) {
                found = true;
            }
        }
    });
    found
}

fn fallible_slot_call(
    e: &Expr,
    candidates: &BTreeMap<Sym, HofCandidate>,
    imported: &HashSet<Sym>,
    fallible_marker_fns: &HashSet<Sym>,
) -> Option<Sym> {
    let (call, piped) = match &e.kind {
        ExprKind::Pipe { right, .. } => (through_postfix(right), true),
        _ => (e, false),
    };
    let ExprKind::Call { callee, args, named_args, .. } = &call.kind else { return None };
    if !named_args.is_empty() {
        return None;
    }
    let (name, before) = match &callee.kind {
        ExprKind::Ident { name } => (name, usize::from(piped && !matches!(args.first().map(|a| &a.kind), Some(ExprKind::Placeholder)))),
        ExprKind::Member { field, .. } if !piped => (field, 1),
        _ => return None,
    };
    let c = candidates.get(name)?;
    if let ExprKind::Member { object, .. } = &callee.kind
        && (!c.method || names_a_module(object, imported))
    {
        return None;
    }
    let arg = args.get(c.param_idx.checked_sub(before)?)?;
    arg_is_fallible(arg, fallible_marker_fns).then_some(*name)
}

fn through_postfix(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Unwrap { expr } | ExprKind::Try { expr } => through_postfix(expr),
        _ => e,
    }
}

fn is_direct_cb_call(e: &Expr, cb: Sym) -> bool {
    matches!(
        &e.kind,
        ExprKind::Call { callee, .. }
            if matches!(&callee.kind, ExprKind::Ident { name } if *name == cb)
    )
}

fn cb_used_only_as_callee(body: &Expr, cb: Sym) -> bool {
    let mut ident_uses = 0usize;
    let mut callee_uses = 0usize;
    ast::visit_expr(body, &mut |e| {
        if matches!(&e.kind, ExprKind::Ident { name } if *name == cb) {
            ident_uses += 1;
        }
        if is_direct_cb_call(e, cb) {
            callee_uses += 1;
        }
    });
    ident_uses == callee_uses
}

fn cb_called_inside_loop_or_lambda(body: &Expr, cb: Sym) -> bool {
    let mut found = false;
    ast::visit_expr(body, &mut |e| {
        if found {
            return;
        }
        if matches!(&e.kind, ExprKind::ForIn { .. } | ExprKind::While { .. } | ExprKind::Lambda { .. }) {
            ast::visit_expr(e, &mut |c| {
                if is_direct_cb_call(c, cb) {
                    found = true;
                }
            });
        }
    });
    found
}

fn arg_is_fallible(arg: &Expr, fallible_marker_fns: &HashSet<Sym>) -> bool {
    match &unparenthesized(arg).kind {
        ExprKind::Lambda { body, .. } => body_has_own_bang(body),
        ExprKind::Ident { name } => fallible_marker_fns.contains(name),
        _ => false,
    }
}

pub(crate) fn unparenthesized(e: &Expr) -> &Expr {
    match &e.kind {
        ExprKind::Paren { expr } => unparenthesized(expr),
        _ => e,
    }
}

fn is_result(ty: &TypeExpr, program: &ast::Program, depth: usize) -> bool {
    let name = match ty {
        TypeExpr::Generic { name, .. } if matches!(name.as_str(), "!" | "Result") => return true,
        TypeExpr::Generic { name, .. } | TypeExpr::Simple { name } => *name,
        _ => return false,
    };
    depth > 0
        && program.decls.iter().any(|d| {
            matches!(d, Decl::Type { name: declared, ty, .. } if *declared == name && is_result(ty, program, depth - 1))
        })
}

pub(crate) fn body_has_own_bang(body: &Expr) -> bool {
    let mut nested: HashSet<*const Expr> = HashSet::new();
    ast::visit_expr(body, &mut |e| {
        if let ExprKind::Lambda { body: inner, .. } = &e.kind {
            ast::visit_expr(inner, &mut |c| {
                nested.insert(c as *const Expr);
            });
        }
    });
    let mut found = false;
    ast::visit_expr(body, &mut |e| {
        if matches!(e.kind, ExprKind::Unwrap { .. }) && !nested.contains(&(e as *const Expr)) {
            found = true;
        }
    });
    found
}

fn unwrap_direct_cb_calls(body: &mut Expr, cb: Sym, next_id: &mut u32) {
    let mut done: HashSet<ExprId> = HashSet::new();
    ast::visit_expr_mut(body, &mut |e| {
        if done.contains(&e.id) {
            return;
        }
        if !is_direct_cb_call(e, cb) {
            return;
        }
        done.insert(e.id);
        let span = e.span.clone();
        let inner = std::mem::replace(
            e,
            Expr { id: ExprId(*next_id), span: span.clone(), kind: ExprKind::Unit },
        );
        *next_id += 1;
        *e = Expr {
            id: ExprId(*next_id),
            span,
            kind: ExprKind::Unwrap { expr: Box::new(inner) },
        };
        *next_id += 1;
    });
}

fn renumber_expr_ids(body: &mut Expr, next_id: &mut u32) {
    ast::visit_expr_mut(body, &mut |e| {
        e.id = ExprId(*next_id);
        *next_id += 1;
    });
}

fn max_expr_id(program: &ast::Program) -> u32 {
    let mut max = 0u32;
    for decl in program.decls.iter() {
        let (Decl::Fn { body: Some(b), .. } | Decl::Test { body: b, .. } | Decl::TopLet { value: b, .. }) =
            decl
        else {
            continue;
        };
        ast::visit_expr(b, &mut |e| {
            if e.id.0 > max {
                max = e.id.0;
            }
        });
    }
    max
}
