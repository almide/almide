fn resolve_list_poly_ret_ty(func: &str, args: &[IrExpr]) -> Option<Ty> {
    resolve_list_poly_ret_ty_lambda(func, args)
        .or_else(|| resolve_list_poly_ret_ty_aggregate(func, args))
        .or_else(|| resolve_list_poly_ret_ty_structural(func, args))
}

fn list_poly_elem(args: &[IrExpr], idx: usize) -> Option<Ty> {
    let arg = args.get(idx)?;
    if let Ty::Applied(_, a) = &arg.ty {
        a.first().cloned().filter(|t| !t.has_unresolved_deep())
    } else { None }
}

fn list_poly_lambda_ret(args: &[IrExpr], idx: usize) -> Option<Ty> {
    let arg = args.get(idx)?;
    if let Ty::Fn { ret, .. } = &arg.ty {
        if !ret.has_unresolved_deep() { Some((**ret).clone()) } else { None }
    } else { None }
}

fn list_poly_list_of(t: Ty) -> Ty {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    Ty::Applied(TCI::List, vec![t].into())
}

fn resolve_list_poly_ret_ty_lambda(func: &str, args: &[IrExpr]) -> Option<Ty> {
    match func {
        "map" | "filter_map" => {
            list_poly_lambda_ret(args, 1).map(list_poly_list_of)
        }
        "filter" | "take_while" | "drop_while" | "unique_by" | "dedup_by" => {
            list_poly_elem(args, 0).map(list_poly_list_of)
        }
        "flat_map" => {
            let inner = list_poly_lambda_ret(args, 1)?;
            if let Ty::Applied(_, a) = &inner {
                a.first().cloned().filter(|t| !t.has_unresolved_deep()).map(list_poly_list_of)
            } else { None }
        }
        _ => None,
    }
}

fn resolve_list_poly_ret_ty_aggregate(func: &str, args: &[IrExpr]) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    match func {
        "zip" => {
            let a = list_poly_elem(args, 0)?;
            let b = list_poly_elem(args, 1)?;
            Some(list_poly_list_of(Ty::Tuple(vec![a, b].into())))
        }
        "fold" => {
            let init = args.get(1)?;
            if !init.ty.has_unresolved_deep() { Some(init.ty.clone()) } else { None }
        }
        "reduce" | "min_by" | "max_by" => {
            let elem = list_poly_elem(args, 0)?;
            Some(Ty::Applied(TCI::Option, vec![elem].into()))
        }
        "any" | "all" => Some(Ty::Bool),
        "count" => Some(Ty::Int),
        "len" => Some(Ty::Int),
        "first" | "last" | "find" => {
            let elem = list_poly_elem(args, 0)?;
            Some(Ty::Applied(TCI::Option, vec![elem].into()))
        }
        _ => None,
    }
}

fn resolve_list_poly_ret_ty_structural(func: &str, args: &[IrExpr]) -> Option<Ty> {
    match func {
        "reverse" | "sort" | "sort_by" | "dedup" => list_poly_elem(args, 0).map(list_poly_list_of),
        "concat" | "append" | "prepend" => list_poly_elem(args, 0).map(list_poly_list_of),
        "slice" | "take" | "drop" | "chunks" => list_poly_elem(args, 0).map(list_poly_list_of),
        "flatten" => {
            list_poly_elem(args, 0).and_then(|inner| {
                if let Ty::Applied(_, a) = &inner {
                    a.first().cloned().filter(|t| !t.has_unresolved_deep()).map(list_poly_list_of)
                } else { None }
            })
        }
        "partition" => {
            let elem = list_poly_elem(args, 0)?;
            let l = list_poly_list_of(elem);
            Some(Ty::Tuple(vec![l.clone(), l].into()))
        }
        "enumerate" => {
            let elem = list_poly_elem(args, 0)?;
            Some(list_poly_list_of(Ty::Tuple(vec![Ty::Int, elem].into())))
        }
        _ => None,
    }
}

fn resolve_call_ret_ty(
    target: &CallTarget,
    args: &[IrExpr],
    _vt: &VarTable,
    symbols: &SymbolTable,
) -> Option<Ty> {
    if let Some(ret) = try_resolve_user_defined_ret_ty(target, symbols) {
        return Some(ret);
    }

    let (module_owned, func_owned) = decode_stdlib_call_target(target)?;

    if module_owned != "list" { return None; }
    resolve_list_poly_ret_ty(&func_owned, args)
}

fn try_resolve_user_defined_ret_ty(target: &CallTarget, symbols: &SymbolTable) -> Option<Ty> {
    match target {
        CallTarget::Module { module, func, .. } => {
            let ret = symbols.lookup_module(module.as_str(), func.as_str())?;
            if !ret.has_unresolved_deep() { Some(ret.clone()) } else { None }
        }
        CallTarget::Named { name } => {
            let ret = symbols.lookup_named(name.as_str())?;
            if !ret.has_unresolved_deep() { Some(ret.clone()) } else { None }
        }
        CallTarget::Computed { callee } => {
            if let Ty::Fn { ret, .. } = &callee.ty {
                if !ret.has_unresolved_deep() { Some((**ret).clone()) } else { None }
            } else {
                None
            }
        }
        _ => None,
    }
}

fn decode_stdlib_call_target(target: &CallTarget) -> Option<(String, String)> {
    match target {
        CallTarget::Module { module, func, .. } => Some((module.as_str().to_string(), func.as_str().to_string())),
        CallTarget::Named { name } => {
            let s = name.as_str();
            let rest = s.strip_prefix("almide_rt_")?;
            let under = rest.find('_')?;
            Some((rest[..under].to_string(), rest[under+1..].to_string()))
        }
        _ => None,
    }
}

fn effective_ty(expr: &IrExpr, vt: &VarTable) -> Ty {
    match &expr.kind {
        IrExprKind::Var { id } => {
            let vt_ty = &vt.get(*id).ty;
            if !vt_ty.has_unresolved_deep() { vt_ty.clone() }
            else { expr.ty.clone() }
        }
        IrExprKind::EnvLoad { env_var, .. } => {
            let vt_ty = &vt.get(*env_var).ty;
            if !vt_ty.has_unresolved_deep() { vt_ty.clone() }
            else { expr.ty.clone() }
        }
        _ => expr.ty.clone(),
    }
}

fn reconcile_binop(op: BinOp, lt: &Ty, rt: &Ty) -> Option<BinOp> {
    let operand_is_float = matches!(lt, Ty::Float) || matches!(rt, Ty::Float);
    let operand_is_int = matches!(lt, Ty::Int) && matches!(rt, Ty::Int);

    if operand_is_float {
        reconcile_binop_to_float(op)
    } else if operand_is_int {
        reconcile_binop_to_int(op)
    } else {
        None
    }
}

fn reconcile_binop_to_float(op: BinOp) -> Option<BinOp> {
    match op {
        BinOp::AddInt => Some(BinOp::AddFloat),
        BinOp::SubInt => Some(BinOp::SubFloat),
        BinOp::MulInt => Some(BinOp::MulFloat),
        BinOp::DivInt => Some(BinOp::DivFloat),
        BinOp::ModInt => Some(BinOp::ModFloat),
        BinOp::PowInt => Some(BinOp::PowFloat),
        _ => None,
    }
}

fn reconcile_binop_to_int(op: BinOp) -> Option<BinOp> {
    match op {
        BinOp::AddFloat => Some(BinOp::AddInt),
        BinOp::SubFloat => Some(BinOp::SubInt),
        BinOp::MulFloat => Some(BinOp::MulInt),
        BinOp::DivFloat => Some(BinOp::DivInt),
        BinOp::ModFloat => Some(BinOp::ModInt),
        BinOp::PowFloat => Some(BinOp::PowInt),
        _ => None,
    }
}

/// One residual-unresolved expression, with enough context for a diagnostic
/// that names the function and source span. `span` is `None` when the IR node
/// lost its provenance (synthetic nodes inserted by passes).
#[derive(Debug, Clone)]
pub struct UnresolvedSite {
    /// Enclosing function, e.g. `fn main` or `list::map`.
    pub location: String,
    /// IR node kind name (`Var`, `Member`, `Call`, …).
    pub kind: &'static str,
    /// `{:?}` of the offending `Ty` (e.g. `Unknown`, `Tuple([Unknown, Int])`).
    pub ty: String,
    /// Source span of the node, if it carries one.
    pub span: Option<almide_base::span::Span>,
    /// Extra context (var name + stored ty, member field, …).
    pub detail: String,
    /// True when the violation is a value-position `Ty::Never` rather than an
    /// `Unknown`/`TypeVar`. Distinguished so the diagnostic can say which.
    pub value_never: bool,
}

fn is_legit_unresolved(expr: &IrExpr) -> bool {
    matches!(&expr.kind,
        IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::Hole | IrExprKind::Todo { .. }
        | IrExprKind::OptionNone
        | IrExprKind::EmptyMap
    )
    || matches!(&expr.kind,
        IrExprKind::List { elements } if elements.is_empty())
    || matches!(&expr.kind, IrExprKind::ResultErr { .. })
    || matches!(&expr.kind,
        IrExprKind::Unwrap { expr: inner }
            if matches!(inner.kind, IrExprKind::ResultErr { .. }))
    || matches!(&expr.kind,
        IrExprKind::Block { stmts, expr: Some(tail) }
            if stmts.is_empty()
                && matches!(&tail.kind,
                    IrExprKind::Unwrap { expr: inner }
                        if matches!(inner.kind, IrExprKind::ResultErr { .. })))
    || matches!(&expr.ty, Ty::OpenRecord { .. })
    || unresolved_only_in_empty_payloads(&expr.ty)
}

fn unresolved_only_in_empty_payloads(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    if !ty.has_unresolved_deep() { return false; }
    fn ok(ty: &Ty) -> bool {
        if !ty.has_unresolved_deep() { return true; }
        use almide_lang::types::constructor::TypeConstructorId as TCI;
        match ty {
            Ty::Applied(TCI::Option, args) if args.len() == 1 => {
                matches!(args[0], Ty::Unknown | Ty::TypeVar(_)) || ok(&args[0])
            }
            Ty::Applied(TCI::List, args)
            | Ty::Applied(TCI::Set, args) if args.len() == 1 => ok(&args[0]),
            Ty::Applied(TCI::Map, args) if args.len() == 2 => {
                !args[0].has_unresolved_deep() && ok(&args[1])
            }
            Ty::Record { fields } | Ty::OpenRecord { fields } => {
                fields.iter().all(|(_, t)| ok(t))
            }
            Ty::Tuple(elems) => elems.iter().all(ok),
            _ => false,
        }
    }
    let _ = TCI::Option;
    ok(ty)
}
