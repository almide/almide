// `@spread_record(<param>, "<sibling>")` (ADR-0020 §5.7): a call of a stdlib
// fn so declared becomes a call of `<sibling>`, a `local` fn of the same
// module, with the record argument's fields in its place, in the order the
// record type declares them. `http.serve_with_limits(port, app, limits)` is
// the case: the runtime takes the four limits as plain arguments, and the
// call it sees must be the one at the caller's own site — that is where the
// native backends hand the runtime a way to build `app` once per worker
// (`@instance_factory`), which a wrapper's parameter could not give. The
// declaring fn keeps a body that makes the same call, so a use of it as a
// value still serves. The declaration is read from the environment's entry
// for the fn the call resolved to (`TypeEnv::spread_record_fns`), never from
// a module's name. `include!`d by calls.rs; it shares that module's scope.

/// Rewrite `m.f(a…, rec, z…)` to `m.<sibling>(a…, rec.f1, …, rec.fN, z…)` when
/// `m.f` is declared `@spread_record`. The record is read once: an argument
/// that is not already a variable is bound first, and the binding is what
/// this answers for the caller to put before the call.
///
/// `None` when the call is not one of those; `Some` holds the bindings (none
/// when the record argument is a variable).
fn spread_record_param(ctx: &mut LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>, span: Option<ast::Span>) -> Option<Vec<IrStmt>> {
    // Nearly every program loads no such fn: decide that before building a key.
    if ctx.env.spread_record_fns.is_empty() {
        return None;
    }
    let CallTarget::Module { module, func, def_id } = target else { return None };
    let (at, sibling) = ctx.env.spread_record_fns.get(&sym(&format!("{module}.{func}"))).copied()?;
    let record_ty = ir_args.get(at).map(|a| ctx.env.resolve_named(&a.ty))?;
    let Ty::Record { fields } = record_ty else { return None };
    let record = ir_args.remove(at);
    let mut bound = Vec::new();
    let read = if matches!(record.kind, IrExprKind::Var { .. }) {
        record
    } else {
        let ty = record.ty.clone();
        let var = ctx.var_table.alloc_fresh("__spread", ty.clone(), Mutability::Let, span);
        bound.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value: record }, span });
        IrExpr { kind: IrExprKind::Var { id: var }, ty, span, def_id: None }
    };
    for (i, (name, field_ty)) in fields.into_iter().enumerate() {
        let field = ctx.mk(IrExprKind::Member { object: Box::new(read.clone()), field: name }, field_ty, span);
        ir_args.insert(at + i, field);
    }
    *def_id = ctx.def_map.get(&sym(&format!("{module}.{sibling}"))).copied();
    *func = sibling;
    Some(bound)
}

/// The expression a spread call stands as, typed `ty` — the type the checker
/// gave the call of the declaring fn. The sibling is a runtime leaf that
/// cannot fail, so its call is the bare value; the declaring fn is an effect
/// fn with a body, whose call is that value's carrier. The leaf call is
/// therefore `ok(<leaf call>)` wherever the carrier is expected, exactly what
/// the declaring fn's body evaluates to, and a `!` on it takes the value
/// straight back (`unwrapped_ok`, expressions.rs). A sibling that declares a
/// Result (`wasmhost.__serve`) can fail: its call is the carrier itself.
fn spread_call(ctx: &mut LowerCtx, call: IrExprKind, bound: Vec<IrStmt>, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let fails = matches!(&call, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        if ctx.env.functions.get(&sym(&format!("{module}.{func}"))).is_some_and(|sig| sig.ret.is_result()));
    let value = match ty.result_ok_ty() {
        Some(leaf) if !fails => {
            let leaf = leaf.clone();
            let call = ctx.mk(call, leaf, span);
            ctx.mk(IrExprKind::ResultOk { expr: Box::new(call) }, ty.clone(), span)
        }
        _ => ctx.mk(call, ty.clone(), span),
    };
    if bound.is_empty() {
        return value;
    }
    ctx.mk(IrExprKind::Block { stmts: bound, expr: Some(Box::new(value)) }, ty, span)
}
