use almide_ir::*;
use almide_base::{Span, Sym};
use almide_lang::types::Ty;
use super::pass_clone::{CloneCtx, insert_clones_live, needs_clone};

pub(crate) fn map_insert_value_first(key: &IrExpr, value: &IrExpr) -> bool {
    let inner = match &key.kind {
        IrExprKind::Clone { expr } => &expr.kind,
        other => other,
    };
    let IrExprKind::Var { id } = inner else { return false };
    let mut assigned = std::collections::HashSet::new();
    collect_assigned_vars(value, &mut assigned);
    !assigned.contains(&id.0)
}

pub(super) fn insert_clones_index_access(object: IrExpr, index: IrExpr, ty: Ty, span: Option<Span>, ctx: &mut CloneCtx) -> IrExpr {
    let mut processed_object = insert_clones_live(object, ctx);
    if let IrExprKind::Clone { expr } = processed_object.kind {
        processed_object = *expr;
    }
    let processed_index = insert_clones_live(index, ctx);
    let access = IrExpr {
        kind: IrExprKind::IndexAccess {
            object: Box::new(processed_object),
            index: Box::new(processed_index),
        },
        ty: ty.clone(), span, def_id: None,
    };
    if needs_clone(&ty) {
        return IrExpr { kind: IrExprKind::Clone { expr: Box::new(access) }, ty, span, def_id: None };
    }
    access
}

pub(super) fn insert_clones_map_access(object: IrExpr, key: IrExpr, ty: Ty, span: Option<Span>, ctx: &mut CloneCtx) -> IrExpr {
    let mut processed_object = insert_clones_live(object, ctx);
    if let IrExprKind::Clone { expr } = processed_object.kind {
        processed_object = *expr;
    }
    let processed_key = insert_clones_live(key, ctx);
    let access = IrExpr {
        kind: IrExprKind::MapAccess {
            object: Box::new(processed_object),
            key: Box::new(processed_key),
        },
        ty: ty.clone(), span, def_id: None,
    };
    if needs_clone(&ty) {
        return IrExpr { kind: IrExprKind::Clone { expr: Box::new(access) }, ty, span, def_id: None };
    }
    access
}

pub(super) fn insert_clones_member(object: IrExpr, field: Sym, ty: Ty, span: Option<Span>, ctx: &mut CloneCtx) -> IrExpr {
    let root = match &object.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Deref { expr } => match expr.kind { IrExprKind::Var { id } => Some(id), _ => None },
        _ => None,
    };
    let can_move = root.is_some_and(|id|
        ctx.owned.contains(&id) && !ctx.always.contains(&id)
            && (!ctx.in_loop || (ctx.fresh.contains(&id) && !ctx.loops.binders.contains(&id)))
            && ctx.remaining.get(&id).copied().unwrap_or(1) <= 1);
    let object = if let IrExprKind::IndexAccess { object: base, index } = &object.kind
        && super::pass_clone_projection::root(base).is_some()
        && super::pass_clone_projection::borrowable_index(index)
    {
        IrExpr { ty: object.ty.clone(), span: object.span, def_id: None,
            kind: IrExprKind::Borrow { expr: Box::new(object), as_str: false, mutable: false } }
    } else { object };
    let mut processed_object = insert_clones_live(object, ctx);
    if let IrExprKind::Clone { expr } = processed_object.kind {
        processed_object = *expr;
    }
    let access = IrExpr {
        kind: IrExprKind::Member {
            object: Box::new(processed_object),
            field,
        },
        ty: ty.clone(), span, def_id: None,
    };
    if needs_clone(&ty) && !can_move {
        return IrExpr { kind: IrExprKind::Clone { expr: Box::new(access) }, ty, span, def_id: None };
    }
    access
}

pub(super) fn insert_clones_reassign(var: VarId, value: IrExpr, ctx: &mut CloneCtx) -> IrStmtKind {
    let local = ctx.owned.contains(&var) && !ctx.always.contains(&var) && !ctx.captured.contains(&var);
    let value = if local { interp_as_append(value, var, None) } else { value };
    if let Some(value) = super::pass_clone_record_fields::rewrite_spread_reassign(var, &value, ctx) {
        return IrStmtKind::Assign { var, value };
    }
    let bumped_only = ctx.always.contains(&var) && ctx.bumped.contains(&var);
    let movable = (local || (bumped_only && ctx.owned.contains(&var) && !ctx.captured.contains(&var)))
        && reads_once_plainly(&value, var);
    let mut value = insert_clones_live(value, ctx);
    if movable {
        strip_var_clone(&mut value, var);
    }
    IrStmtKind::Assign { var, value }
}

pub(super) fn insert_clones_field_reassign(target: VarId, field: Sym, value: IrExpr, ctx: &mut CloneCtx) -> IrExpr {
    let local = ctx.owned.contains(&target) && !ctx.always.contains(&target) && !ctx.captured.contains(&target);
    let value = if local { interp_as_append(value, target, Some(field)) } else { value };
    insert_clones_live(value, ctx)
}

fn interp_as_append(value: IrExpr, root: VarId, field: Option<Sym>) -> IrExpr {
    let IrExprKind::StringInterp { parts } = &value.kind else { return value };
    let is_place = |e: &IrExpr| match (&e.kind, field) {
        (IrExprKind::Var { id }, None) => *id == root,
        (IrExprKind::Member { object, field: f }, Some(want)) => *f == want
            && matches!(object.kind, IrExprKind::Var { id } if id == root),
        _ => false,
    };
    if !almide_ir::free_vars::interp_extends_place(parts, root, is_place) {
        return value;
    }
    let IrExprKind::StringInterp { mut parts } = value.kind else { unreachable!() };
    let rest: Vec<IrStringPart> = parts.split_off(1);
    let Some(IrStringPart::Expr { expr: head }) = parts.pop() else { unreachable!() };
    let tail_kind = match rest.as_slice() {
        [IrStringPart::Lit { value: lit }] => IrExprKind::LitStr { value: lit.clone() },
        _ => IrExprKind::StringInterp { parts: rest },
    };
    let tail = IrExpr { kind: tail_kind, ty: Ty::String, span: value.span, def_id: None };
    let kind = IrExprKind::BinOp { op: BinOp::ConcatStr, left: Box::new(head), right: Box::new(tail) };
    IrExpr { kind, ty: Ty::String, span: value.span, def_id: None }
}

fn reads_once_plainly(value: &IrExpr, var: VarId) -> bool {
    use super::use_kind::{ExplicitBorrows, Site, UseSites};
    let sites = UseSites::of_expr(value, Site::Assigned, &ExplicitBorrows);
    let mut uses = sites.of(var);
    let Some(u) = uses.next() else { return false };
    uses.next().is_none() && u.is_node() && u.depth == 0 && !u.in_loop && !u.in_mut
        && !u.in_guard && !u.guard_forced
}

fn strip_var_clone(e: &mut IrExpr, var: VarId) {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
    struct Strip(VarId);
    impl IrMutVisitor for Strip {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            if let IrExprKind::Clone { expr } = &e.kind
                && matches!(expr.kind, IrExprKind::Var { id } if id == self.0)
            {
                e.kind = IrExprKind::Var { id: self.0 };
                return;
            }
            if let IrExprKind::RuntimeCall { symbol, args } = &mut e.kind
                && crate::owned_source::takes_source_either_way(symbol.as_str())
                && let Some(src) = args.first_mut()
                && crate::owned_source::borrowed_var(src) == Some(self.0)
                && let IrExprKind::Borrow { expr, .. } = &mut src.kind
            {
                let var = std::mem::replace(&mut **expr, IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None });
                *src = var;
            }
            walk_expr_mut(self, e);
        }
    }
    Strip(var).visit_expr_mut(e);
}
