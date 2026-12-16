use almide_ir::call_writes::{can_raise, only_reads, place_root, stays};
use almide_ir::*;
use almide_lang::ast;

use super::expressions::lower_expr;
use super::statements::{detach_levels, emptied, reads_a_container, store_level, PlaceLevel, Slot};
use super::LowerCtx;
use crate::types::Ty;

pub(super) enum OpenPlace {
    Plain(VarId),
    Element(Element),
}

pub(super) struct Element {
    held: VarId,
    root: VarId,
    indexes: Vec<IrStmt>,
    steps: Vec<(Slot, Ty)>,
}

fn node(kind: IrExprKind, ty: Ty, span: Option<Span>) -> IrExpr {
    IrExpr { kind, ty, span, def_id: None }
}

fn read(ctx: &LowerCtx, id: VarId, span: Option<Span>) -> IrExpr {
    node(IrExprKind::Var { id }, ctx.var_table.get(id).ty.clone(), span)
}

fn bind(ctx: &mut LowerCtx, name: &str, mutability: Mutability, value: IrExpr) -> (VarId, IrStmt) {
    let (ty, span) = (value.ty.clone(), value.span);
    let var = ctx.var_table.alloc_fresh(name, ty.clone(), mutability, span);
    if ty.is_result() {
        ctx.annotated_result_vars.insert(var);
    }
    (var, IrStmt { kind: IrStmtKind::Bind { var, mutability, ty, value }, span })
}

pub(super) fn is_written(ctx: &LowerCtx, expr: &ast::Expr) -> bool {
    ctx.type_map.contains_key(&expr.id.written_place())
}

pub(super) fn open(ctx: &mut LowerCtx, expr: &ast::Expr) -> Option<IrExpr> {
    let mut path = Vec::new();
    let mut cur = expr;
    let root = loop {
        path.push(cur);
        cur = match &cur.kind {
            ast::ExprKind::Ident { name } => break ctx.lookup_var(name)?,
            ast::ExprKind::Member { object, .. }
            | ast::ExprKind::TupleIndex { object, .. }
            | ast::ExprKind::IndexAccess { object, .. } => object,
            _ => return None,
        };
    };
    path.pop();
    path.reverse();
    if path.iter().all(|e| matches!(e.kind, ast::ExprKind::Member { .. })) {
        ctx.open_places.push(OpenPlace::Plain(root));
        return None;
    }

    let mut indexes = Vec::new();
    let mut steps = Vec::new();
    for step in path {
        let slot = match &step.kind {
            ast::ExprKind::Member { field, .. } => Slot::Field(*field),
            ast::ExprKind::TupleIndex { index, .. } => Slot::Part(*index),
            ast::ExprKind::IndexAccess { index, .. } => {
                let value = lower_expr(ctx, index);
                let (at, stmt) = bind(ctx, "__place_index", Mutability::Let, value);
                indexes.push(stmt);
                Slot::Element(at)
            }
            _ => return None,
        };
        steps.push((slot, ctx.expr_ty(step)));
    }
    let held_ty = steps.last()?.1.clone();
    let held = ctx.var_table.alloc_fresh("__place", held_ty.clone(), Mutability::Var, expr.span);
    if held_ty.is_result() {
        ctx.annotated_result_vars.insert(held);
    }
    ctx.open_places.push(OpenPlace::Element(Element { held, root, indexes, steps }));
    Some(node(IrExprKind::Var { id: held }, held_ty, expr.span))
}

fn slot_read(ctx: &LowerCtx, object: IrExpr, slot: &Slot, ty: &Ty, span: Option<Span>) -> IrExpr {
    let object = Box::new(object);
    let kind = match *slot {
        Slot::Field(field) => IrExprKind::Member { object, field },
        Slot::Part(index) => IrExprKind::TupleIndex { object, index },
        Slot::Element(at) => IrExprKind::IndexAccess { object, index: Box::new(read(ctx, at, span)) },
    };
    node(kind, ty.clone(), span)
}

fn read_levels(
    ctx: &mut LowerCtx,
    root: VarId,
    steps: &[(Slot, Ty)],
    last: Option<VarId>,
    span: Option<Span>,
    stmts: &mut Vec<IrStmt>,
) -> Vec<PlaceLevel> {
    let mut levels: Vec<PlaceLevel> = Vec::new();
    for (n, (slot, ty)) in steps.iter().enumerate() {
        let holder = levels.last().map_or(root, |l| l.tmp);
        let value = slot_read(ctx, read(ctx, holder, span), slot, ty, span);
        let tmp = match last.filter(|_| n + 1 == steps.len()) {
            Some(held) => {
                let kind = IrStmtKind::Bind { var: held, mutability: Mutability::Var, ty: ty.clone(), value };
                stmts.push(IrStmt { kind, span });
                held
            }
            None => {
                let (tmp, stmt) = bind(ctx, "__place", Mutability::Var, value);
                stmts.push(stmt);
                tmp
            }
        };
        levels.push(PlaceLevel { holder, slot: *slot, tmp, ty: ty.clone() });
    }
    levels
}

fn read_held(ctx: &mut LowerCtx, e: &Element, span: Option<Span>) -> IrExpr {
    let through = |ctx: &LowerCtx, from: VarId, steps: &[(Slot, Ty)]| {
        steps.iter().fold(read(ctx, from, span), |value, (slot, ty)| slot_read(ctx, value, slot, ty, span))
    };
    let indexes = e.steps.iter().filter(|(slot, _)| matches!(slot, Slot::Element(_))).count();
    if indexes < 3 {
        return through(ctx, e.root, &e.steps);
    }
    let (outer, last) = e.steps.split_at(e.steps.len() - 1);
    let mut stmts = Vec::new();
    let levels = read_levels(ctx, e.root, outer, None, span, &mut stmts);
    let holder = levels.last().map_or(e.root, |l| l.tmp);
    let value = through(ctx, holder, last);
    let ty = value.ty.clone();
    node(IrExprKind::Block { stmts, expr: Some(Box::new(value)) }, ty, span)
}

fn store_levels(ctx: &LowerCtx, levels: &[PlaceLevel], span: Option<Span>, stmts: &mut Vec<IrStmt>) {
    for level in levels.iter().rev() {
        let value = read(ctx, level.tmp, span);
        stmts.push(store_level(ctx, level, value, span));
    }
}

fn store_held(ctx: &mut LowerCtx, e: &Element, span: Option<Span>, stmts: &mut Vec<IrStmt>) {
    let Some(((slot, ty), outer)) = e.steps.split_last() else { return };
    let levels = read_levels(ctx, e.root, outer, None, span, stmts);
    detach_levels(ctx, &levels, span, stmts);
    let holder = levels.last().map_or(e.root, |l| l.tmp);
    let last = PlaceLevel { holder, slot: *slot, tmp: e.held, ty: ty.clone() };
    store_levels(ctx, &[last], span, stmts);
    store_levels(ctx, &levels, span, stmts);
}

fn call_operands(kind: &mut IrExprKind) -> Vec<&mut IrExpr> {
    let IrExprKind::Call { target, args, .. } = kind else { return Vec::new() };
    let receiver = match target {
        CallTarget::Method { object, .. } => Some(&mut **object),
        _ => None,
    };
    receiver.into_iter().chain(args.iter_mut()).collect()
}

fn writes_in_place(ctx: &LowerCtx, call: &mut IrExpr, e: &Element, span: Option<Span>) -> bool {
    let IrExprKind::Call { target: CallTarget::Module { module, .. }, .. } = &call.kind else { return false };
    let runs_code = |t: &Ty| t.is_fn() || matches!(t, Ty::Unknown);
    almide_lang::stdlib_info::is_bundled_module(module.as_str())
        && e.steps.last().is_some_and(|(_, ty)| emptied(ctx, ty, span).is_some())
        && !call_operands(&mut call.kind).iter().any(|a| runs_code(&a.ty) || a.ty.any_child_recursive(&runs_code))
}

pub(super) fn close(ctx: &mut LowerCtx, opened: Vec<OpenPlace>, mut call: IrExpr) -> IrExpr {
    if let IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } | IrExprKind::ToOption { expr } = &mut call.kind {
        let inner = std::mem::take(&mut **expr);
        **expr = close(ctx, opened, inner);
        return call;
    }
    let mut plain = Vec::new();
    let mut elements = Vec::new();
    for place in opened {
        match place {
            OpenPlace::Plain(root) => plain.push(root),
            OpenPlace::Element(e) => elements.push(e),
        }
    }
    if elements.is_empty() {
        return call;
    }
    let (ty, span) = (call.ty.clone(), call.span);
    let in_place = match elements.as_slice() {
        [only] => writes_in_place(ctx, &mut call, only, span),
        _ => false,
    };

    let is_place = |a: &IrExpr| {
        place_root(a).is_some_and(|r| plain.contains(&r) || elements.iter().any(|e| e.held == r))
    };
    let runs = |a: &IrExpr| !only_reads(a) || can_raise(a) || (in_place && reads_a_container(a));
    let operands = call_operands(&mut call.kind);
    let hoists = operands.iter().any(|a| !is_place(a) && !stays(a) && runs(a));
    let mut stmts = Vec::new();
    let mut placed = vec![false; elements.len()];
    for a in operands {
        if let Some(at) = place_root(a).and_then(|r| elements.iter().position(|e| e.held == r)) {
            placed[at] = true;
            stmts.append(&mut elements[at].indexes.clone());
        } else if hoists && !is_place(a) && !stays(a) {
            let value = std::mem::take(a);
            let (arg_ty, arg_span) = (value.ty.clone(), value.span);
            let (tmp, stmt) = bind(ctx, "__place_operand", Mutability::Let, value);
            stmts.push(stmt);
            *a = node(IrExprKind::Var { id: tmp }, arg_ty, arg_span);
        }
    }
    for (e, _) in elements.iter().zip(placed).filter(|(_, placed)| !placed) {
        stmts.append(&mut e.indexes.clone());
    }

    let mut detached = Vec::new();
    for e in &elements {
        if in_place {
            detached = read_levels(ctx, e.root, &e.steps, Some(e.held), span, &mut stmts);
            detach_levels(ctx, &detached, span, &mut stmts);
            continue;
        }
        let value = read_held(ctx, e, span);
        let kind = IrStmtKind::Bind { var: e.held, mutability: Mutability::Var, ty: value.ty.clone(), value };
        stmts.push(IrStmt { kind, span });
    }

    let answer = if matches!(ty, Ty::Unit) {
        stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: call }, span });
        None
    } else {
        let (answer, stmt) = bind(ctx, "__place_answer", Mutability::Let, call);
        stmts.push(stmt);
        Some(Box::new(node(IrExprKind::Var { id: answer }, ty.clone(), span)))
    };
    if in_place {
        store_levels(ctx, &detached, span, &mut stmts);
    } else {
        for e in &elements {
            store_held(ctx, e, span, &mut stmts);
        }
    }
    node(IrExprKind::Block { stmts, expr: answer }, ty, span)
}
