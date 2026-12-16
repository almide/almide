use super::*;

fn call_borrowed_vars(args: &[IrExpr], target: Option<&CallTarget>, heap: &HashSet<VarId>) -> HashSet<VarId> {
    let mut borrowed: HashSet<VarId> = HashSet::new();
    for a in args {
        if let IrExprKind::Borrow { expr, .. } = &a.kind {
            let expr = match &expr.kind { IrExprKind::Deref { expr: d } => d, _ => expr };
            if let IrExprKind::Var { id } = &expr.kind {
                borrowed.insert(*id);
            }
            if let IrExprKind::Lambda { params, body, .. } = &expr.kind {
                let bound: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
                borrowed.extend(almide_ir::free_vars::free_vars(body, &bound).into_iter().filter(|v| heap.contains(v)));
            }
        }
    }
    if let Some(CallTarget::Method { object, .. }) = target {
        if let IrExprKind::Borrow { expr, .. } = &object.kind {
            if let IrExprKind::Var { id } = &expr.kind {
                borrowed.insert(*id);
            }
        }
    }
    borrowed
}

pub(super) fn insert_clones_runtime_call(symbol: almide_base::intern::Sym, args: Vec<IrExpr>, ctx: &mut CloneCtx) -> Vec<IrExpr> {
    if crate::owned_source::takes_source_either_way(symbol.as_str()) {
        return insert_clones_either_way_source(args, ctx);
    }
    insert_clones_runtime_args(args, None, ctx)
}

fn insert_clones_either_way_source(mut args: Vec<IrExpr>, ctx: &mut CloneCtx) -> Vec<IrExpr> {
    let movable = args.first().and_then(|a| match &a.kind {
        IrExprKind::Borrow { expr, mutable: false, .. } => match &expr.kind {
            IrExprKind::Var { id } if ctx.owned.contains(id) && !ctx.loops.binders.contains(id) => Some(*id),
            _ => None,
        },
        _ => None,
    });
    let Some(id) = movable else { return insert_clones_runtime_args(args, None, ctx) };
    let IrExprKind::Borrow { expr, as_str, .. } = args.remove(0).kind else { unreachable!() };
    let source = insert_clones_var(id, expr.ty.clone(), expr.span, ctx);
    let (source, kept_borrow) = match source.kind {
        IrExprKind::Var { .. } => (source, None),
        IrExprKind::Clone { expr: var } => {
            let (ty, span) = (var.ty.clone(), var.span);
            (IrExpr { kind: IrExprKind::Borrow { expr: var, as_str, mutable: false }, ty, span, def_id: None }, Some(id))
        }
        _ => unreachable!("insert_clones_var yields a Var or its Clone"),
    };
    let rest = insert_clones_runtime_args(args, kept_borrow, ctx);
    std::iter::once(source).chain(rest).collect()
}

fn insert_clones_runtime_args(args: Vec<IrExpr>, also_borrowed: Option<VarId>, ctx: &mut CloneCtx) -> Vec<IrExpr> {
    let mut borrowed = call_borrowed_vars(&args, None, ctx.eligible);
    borrowed.extend(also_borrowed);
    if borrowed.is_empty() {
        return args.into_iter().map(|a| insert_clones_live(a, ctx)).collect();
    }
    let merged: HashSet<VarId> = ctx.always.union(&borrowed).copied().collect();
    let mut call_ctx = CloneCtx {
        ref_lets: ctx.ref_lets, bumped: ctx.bumped,
        always: &merged,
        eligible: ctx.eligible,
        remaining: ctx.remaining,
        in_loop: ctx.in_loop,
        memo: ctx.memo,
        fresh: ctx.fresh,
        owned: ctx.owned,
        loops: ctx.loops, captured: ctx.captured,
    };
    args.into_iter().map(|a| insert_clones_live(a, &mut call_ctx)).collect()
}

pub(super) fn insert_clones_call(target: CallTarget, args: Vec<IrExpr>, type_args: Vec<Ty>, ctx: &mut CloneCtx) -> IrExprKind {
    let borrowed = call_borrowed_vars(&args, Some(&target), ctx.eligible);
    if !borrowed.is_empty() {
        let merged: HashSet<VarId> = ctx.always.union(&borrowed).copied().collect();
        let mut call_ctx = CloneCtx {
            ref_lets: ctx.ref_lets, bumped: ctx.bumped,
            always: &merged,
            eligible: ctx.eligible,
            remaining: ctx.remaining,
            in_loop: ctx.in_loop,
            memo: ctx.memo,
            fresh: ctx.fresh,
            owned: ctx.owned,
            loops: ctx.loops, captured: ctx.captured,
        };
        let target = match target {
            CallTarget::Computed { callee } => CallTarget::Computed {
                callee: Box::new(insert_clones_live(*callee, &mut call_ctx)),
            },
            other => other,
        };
        let args = args.into_iter().map(|a| insert_clones_live(a, &mut call_ctx)).collect();
        let target = match target {
            CallTarget::Method { object, method } => CallTarget::Method {
                object: Box::new(insert_clones_live(*object, &mut call_ctx)),
                method,
            },
            other => other,
        };
        return IrExprKind::Call { target, args, type_args };
    }
    let target = match target {
        CallTarget::Computed { callee } => CallTarget::Computed {
            callee: Box::new(insert_clones_live(*callee, ctx)),
        },
        other => other,
    };
    let args = args.into_iter().map(|a| insert_clones_live(a, ctx)).collect();
    let target = match target {
        CallTarget::Method { object, method } => CallTarget::Method {
            object: Box::new(insert_clones_live(*object, ctx)), method,
        },
        other => other,
    };
    IrExprKind::Call { target, args, type_args }
}

pub(super) fn insert_clones_iter_chain(chain: IrExpr, ctx: &mut CloneCtx) -> IrExpr {
    super::super::pass_clone_loops::note_chain_element_binders(&chain, ctx.loops);
    let captured = chain_captured_vars(&chain, ctx.eligible);
    let mut chain = if captured.is_empty() {
        chain.map_children(&mut |child| insert_clones_live(child, ctx))
    } else {
        let merged: HashSet<VarId> = ctx.always.union(&captured).copied().collect();
        let mut chain_ctx = CloneCtx {
            ref_lets: ctx.ref_lets, bumped: ctx.bumped,
            always: &merged,
            eligible: ctx.eligible,
            remaining: ctx.remaining,
            in_loop: ctx.in_loop,
            memo: ctx.memo,
            fresh: ctx.fresh,
            owned: ctx.owned,
            loops: ctx.loops, captured: ctx.captured,
        };
        chain.map_children(&mut |child| insert_clones_live(child, &mut chain_ctx))
    };
    super::super::pass_clone_loops::mark_chain_element_binders(&mut chain, ctx.loops);
    chain
}

fn chain_captured_vars(chain: &IrExpr, eligible: &HashSet<VarId>) -> HashSet<VarId> {
    let IrExprKind::IterChain { steps, collector, .. } = &chain.kind else { return HashSet::new() };
    let lambdas = steps.iter().filter_map(IterStep::lambda).chain(collector.lambda());
    let mut captured = HashSet::new();
    for lam in lambdas {
        if let IrExprKind::Lambda { params, body, .. } = &lam.kind {
            let bound: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
            captured.extend(almide_ir::free_vars::free_vars(body, &bound).into_iter().filter(|v| eligible.contains(v)));
        }
    }
    captured
}
