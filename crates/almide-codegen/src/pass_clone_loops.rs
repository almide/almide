use std::collections::HashSet;
use almide_ir::*;
use almide_lang::types::{Ty, TypeConstructorId};
use super::pass_clone::{CloneCtx, insert_clones_live, insert_clone_stmts_live};
use super::use_kind::{element_reads_only, ExplicitBorrows, Site, Use, UseSites};

#[derive(Default)]
pub(crate) struct LoopMarks {
    /// Binders whose bodies only borrow them: the walker iterates `xs.iter()`
    /// and binds `&T`.
    pub borrowed: HashSet<VarId>,
    /// Binders over a list field whose owned root is dead after the head:
    /// the walker iterates `into_iter()` and moves each element.
    pub consumed: HashSet<VarId>,
    /// Every `for` binder seen so far, and every element binder of a chain
    /// whose source is a borrow: fresh per iteration like a body-level
    /// `let`, but possibly bound `&T` (see `borrowed`), so a FIELD of one is
    /// never moved out — a lambda's own params and lets may be.
    pub binders: HashSet<VarId>,
    /// Chain binders a filter-family adapter hands `&&T` (`.iter()` source,
    /// `.filter(|x| ..)`): rebound `let x = *x` with an inferred annotation
    /// (`infer_binding_tys`) so the body reads one `&T` like every other step.
    pub infer: HashSet<VarId>,
}

pub(crate) fn note_chain_element_binders(chain: &IrExpr, loops: &mut LoopMarks) {
    let IrExprKind::IterChain { source, consume, steps, collector } = &chain.kind else { return };
    if *consume || !borrowed_element_is_heap(&source.ty) {
        return;
    }
    if let Some(receivers) = almide_ir::source_element_receivers(steps, collector) {
        loops.binders.extend(receivers.iter().map(|(v, _)| *v));
    }
}

pub(crate) fn mark_chain_element_binders(chain: &mut IrExpr, loops: &mut LoopMarks) {
    let IrExprKind::IterChain { source, consume, steps, collector } = &mut chain.kind else { return };
    if *consume {
        return;
    }
    let Some(elem) = list_elem(&source.ty).cloned() else { return };
    if !super::pass_clone::needs_clone(&elem) {
        return;
    }
    let Some(receivers) = almide_ir::source_element_receivers(steps, collector) else { return };
    let reads_only = receivers.iter().all(|(binder, lambda)| match &lambda.kind {
        IrExprKind::Lambda { body, .. } => element_reads_only(&UseSites::of_expr(body, Site::Result, &ExplicitBorrows), *binder, &elem, true),
        _ => false,
    });
    if !reads_only {
        return;
    }
    let binders: HashSet<VarId> = receivers.iter().map(|(v, _)| *v).collect();
    loops.borrowed.extend(binders.iter().copied());
    for step in steps.iter_mut() {
        if let IterStep::Filter { lambda } = step && let Some(v) = deref_rebinding(lambda, &binders) {
            loops.infer.insert(v);
        }
    }
    if let IterCollector::Count { lambda } | IterCollector::Find { lambda } = collector && let Some(v) = deref_rebinding(lambda, &binders) {
        loops.infer.insert(v);
    }
}

fn deref_rebinding(lambda: &mut IrExpr, binders: &HashSet<VarId>) -> Option<VarId> {
    let IrExprKind::Lambda { params, body, .. } = &mut lambda.kind else { return None };
    let (param, _) = params.first()?;
    if !binders.contains(param) {
        return None;
    }
    let IrExprKind::Block { stmts, .. } = &mut body.kind else { return None };
    let IrStmtKind::Bind { var, value, .. } = &mut stmts.first_mut()?.kind else { return None };
    if var != param || !matches!(&value.kind, IrExprKind::Clone { expr } if matches!(expr.kind, IrExprKind::Var { id } if id == *var)) {
        return None;
    }
    let IrExprKind::Clone { expr } = std::mem::replace(&mut value.kind, IrExprKind::Unit) else { unreachable!("matched above") };
    value.kind = IrExprKind::Deref { expr };
    Some(*var)
}

fn list_elem(ty: &Ty) -> Option<&Ty> {
    match ty {
        Ty::Applied(TypeConstructorId::List, args) => args.first(),
        _ => None,
    }
}

fn borrowed_element_is_heap(ty: &Ty) -> bool {
    list_elem(ty).is_some_and(super::pass_clone::needs_clone)
}

fn owns_final_read(iterable: &IrExpr, body: &[IrStmt], ctx: &CloneCtx) -> bool {
    if ctx.in_loop
        || !matches!(iterable.kind, IrExprKind::Var { .. } | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. })
    {
        return false;
    }
    let Some(root) = iterable_root(iterable) else { return false; };
    ctx.owned.contains(&root) && !ctx.always.contains(&root) && !ctx.captured.contains(&root)
        && ctx.remaining.get(&root).copied().unwrap_or(1) <= 1
        && !body_writes_var(body, root)
}

pub(crate) fn insert_clones_for_in(var: VarId, var_tuple: Option<Vec<VarId>>, iterable: IrExpr, body: Vec<IrStmt>, ctx: &mut CloneCtx) -> IrExprKind {
    let owns_head = owns_final_read(&iterable, &body, ctx);
    let new_iterable = keep_rewritten_source(strip_list_iterable_clone(insert_clones_live(iterable, ctx), &body), &body);
    let fresh = loop_fresh_vars(Some(var), var_tuple.as_deref(), &body);
    ctx.loops.binders.insert(var);
    ctx.loops.binders.extend(var_tuple.iter().flatten().copied());
    let mut loop_ctx = CloneCtx { ref_lets: ctx.ref_lets, bumped: ctx.bumped, always: ctx.always, eligible: ctx.eligible, remaining: ctx.remaining, in_loop: true, memo: ctx.memo, fresh: &fresh, owned: ctx.owned, loops: ctx.loops, captured: ctx.captured };
    let new_body = insert_clone_stmts_live(body, &mut loop_ctx);
    let is_list = matches!(&new_iterable.ty, Ty::Applied(TypeConstructorId::List, _));
    let by_ref_head = is_list && !matches!(new_iterable.kind, IrExprKind::Range { .. });
    if by_ref_head && var_tuple.is_none() && only_borrowed_uses(&new_body, var) {
        ctx.loops.borrowed.insert(var);
    } else if is_list && owns_head {
        ctx.loops.consumed.insert(var);
    }
    IrExprKind::ForIn { var, var_tuple, iterable: Box::new(new_iterable), body: new_body }
}

fn only_borrowed_uses(body: &[IrStmt], v: VarId) -> bool {
    UseSites::of_stmts(body, &ExplicitBorrows).of(v).all(|u| {
        u.depth == 0 && matches!(u.site, Site::Borrow { mutable: false } | Site::Member | Site::Clone | Site::StrView)
    })
}

pub(crate) fn insert_clones_while(cond: IrExpr, body: Vec<IrStmt>, ctx: &mut CloneCtx) -> IrExprKind {
    let fresh = loop_fresh_vars(None, None, &body);
    let mut loop_ctx = CloneCtx { ref_lets: ctx.ref_lets, bumped: ctx.bumped, always: ctx.always, eligible: ctx.eligible, remaining: ctx.remaining, in_loop: true, memo: ctx.memo, fresh: &fresh, owned: ctx.owned, loops: ctx.loops, captured: ctx.captured };
    let new_cond = insert_clones_live(cond, &mut loop_ctx);
    let new_body = insert_clone_stmts_live(body, &mut loop_ctx);
    IrExprKind::While { cond: Box::new(new_cond), body: new_body }
}

fn strip_list_iterable_clone(iterable: IrExpr, body: &[IrStmt]) -> IrExpr {
    let is_list = matches!(&iterable.ty, Ty::Applied(TypeConstructorId::List, _));
    match iterable.kind {
        IrExprKind::Clone { expr: inner }
            if is_list && iterable_root(&inner).is_some_and(|id| !body_writes_var(body, id)) =>
        {
            *inner
        }
        kind => IrExpr { kind, ..iterable },
    }
}

fn keep_rewritten_source(iterable: IrExpr, body: &[IrStmt]) -> IrExpr {
    let is_list = matches!(&iterable.ty, Ty::Applied(TypeConstructorId::List, _));
    if !is_list || !iterable_root(&iterable).is_some_and(|id| body_writes_var(body, id)) {
        return iterable;
    }
    let (ty, span) = (iterable.ty.clone(), iterable.span);
    IrExpr { kind: IrExprKind::Clone { expr: Box::new(iterable) }, ty, span, def_id: None }
}

fn iterable_root(expr: &IrExpr) -> Option<VarId> {
    match &expr.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. }
        | IrExprKind::Deref { expr: object } => iterable_root(object),
        _ => None,
    }
}

pub(crate) fn lambda_fresh_vars(params: &[VarId], body: &IrExpr) -> HashSet<VarId> {
    let (stmts, tail): (&[IrStmt], Option<&IrExpr>) = match &body.kind {
        IrExprKind::Block { stmts, expr } => (stmts, expr.as_deref()),
        _ => (&[], Some(body)),
    };
    let mut fresh = loop_fresh_vars(None, Some(params), stmts);
    if let Some(tail) = tail {
        almide_ir::visit::IrVisitor::visit_expr(&mut FreshBinds { fresh: &mut fresh }, tail);
    }
    fresh
}

pub(crate) fn loop_fresh_vars(var: Option<VarId>, var_tuple: Option<&[VarId]>, body: &[IrStmt]) -> HashSet<VarId> {
    let mut fresh: HashSet<VarId> = var.into_iter().collect();
    fresh.extend(var_tuple.into_iter().flatten().copied());
    let mut w = FreshBinds { fresh: &mut fresh };
    for s in body {
        almide_ir::visit::IrVisitor::visit_stmt(&mut w, s);
    }
    fresh
}

struct FreshBinds<'a> {
    fresh: &'a mut HashSet<VarId>,
}

impl almide_ir::visit::IrVisitor for FreshBinds<'_> {
    fn visit_expr(&mut self, expr: &IrExpr) {
        if matches!(expr.kind, IrExprKind::Lambda { .. }) {
            return;
        }
        if let IrExprKind::Match { subject, arms } = &expr.kind
            && (matches!(&subject.kind, IrExprKind::Var { id } if self.fresh.contains(id))
                || crate::pass_match_subject::matches_through_str_view(&subject.ty, arms))
        {
            for arm in arms {
                almide_ir::free_vars::collect_pattern_bindings(&arm.pattern, self.fresh);
            }
        }
        almide_ir::visit::walk_expr(self, expr);
    }
    fn visit_stmt(&mut self, stmt: &IrStmt) {
        if let IrStmtKind::Bind { var, .. } = &stmt.kind {
            self.fresh.insert(*var);
        }
        almide_ir::visit::walk_stmt(self, stmt);
    }
}

fn body_writes_var(body: &[IrStmt], v: VarId) -> bool {
    UseSites::of_stmts(body, &ExplicitBorrows).of(v).any(|u| Use::is_write(u, true))
}

pub(crate) fn loop_fresh_union(body: &IrExpr) -> HashSet<VarId> {
    struct Scan {
        fresh: HashSet<VarId>,
        tainted: HashSet<VarId>,
    }
    impl almide_ir::visit::IrVisitor for Scan {
        fn visit_expr(&mut self, expr: &IrExpr) {
            let loop_body: Option<(HashSet<VarId>, &Vec<IrStmt>)> = match &expr.kind {
                IrExprKind::Lambda { .. } => return,
                IrExprKind::ForIn { var, var_tuple, body, .. } => {
                    Some((loop_fresh_vars(Some(*var), var_tuple.as_deref(), body), body))
                }
                IrExprKind::While { body, .. } => Some((loop_fresh_vars(None, None, body), body)),
                _ => None,
            };
            if let Some((f, body)) = loop_body {
                for v in vars_occurring(body) {
                    if !f.contains(&v) {
                        self.tainted.insert(v);
                    }
                }
                self.fresh.extend(f);
            }
            almide_ir::visit::walk_expr(self, expr);
        }
    }
    let mut v = Scan { fresh: HashSet::new(), tainted: HashSet::new() };
    almide_ir::visit::IrVisitor::visit_expr(&mut v, body);
    v.fresh.retain(|id| !v.tainted.contains(id));
    v.fresh
}

fn vars_occurring(body: &[IrStmt]) -> HashSet<VarId> {
    struct V {
        seen: HashSet<VarId>,
    }
    impl almide_ir::visit::IrVisitor for V {
        fn visit_expr(&mut self, expr: &IrExpr) {
            if let IrExprKind::Var { id } = &expr.kind {
                self.seen.insert(*id);
            }
            almide_ir::visit::walk_expr(self, expr);
        }
    }
    let mut v = V { seen: HashSet::new() };
    for s in body {
        almide_ir::visit::IrVisitor::visit_stmt(&mut v, s);
    }
    v.seen
}
