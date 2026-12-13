fn nested_mut_roots(e: &IrExpr) -> Vec<VarId> {
    struct Roots(Vec<VarId>);
    impl IrVisitor for Roots {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let Some(v) = find_mut_borrow_var(e) {
                self.0.push(v);
            }
            walk_expr(self, e);
        }
    }
    let mut r = Roots(Vec::new());
    r.visit_expr(e);
    let mut assigned = HashSet::new();
    collect_assigned_vars(e, &mut assigned);
    let mut assigned: Vec<u32> = assigned.into_iter().collect();
    assigned.sort_unstable();
    r.0.extend(assigned.into_iter().map(VarId));
    r.0
}

fn hoist_before_nested_mut(items: Vec<IrExpr>, hoisted: &mut Vec<IrStmt>, cx: &mut HoistCx<'_>) -> Vec<IrExpr> {
    let roots: Vec<Vec<VarId>> = items.iter().map(nested_mut_roots).collect();
    let conflicts: Vec<bool> = (0..items.len())
        .map(|i| {
            find_mut_borrow_var(&items[i]).is_none()
                && roots[i + 1..].iter().flatten().any(|r| cx.must_hoist(&items[i], *r))
        })
        .collect();
    let Some(last) = conflicts.iter().rposition(|c| *c) else { return items };
    items
        .into_iter()
        .enumerate()
        .map(|(i, it)| {
            let in_prefix = i <= last && find_mut_borrow_var(&it).is_none();
            if in_prefix && (conflicts[i] || may_run_user_code(&it) || !roots[i].is_empty()) {
                hoist_one_arg(it, hoisted, cx)
            } else {
                it
            }
        })
        .collect()
}

fn hoist_index_operands(node: IrExpr, cx: &mut HoistCx<'_>) -> IrExpr {
    let IrExpr { kind, ty, span, def_id } = node;
    let (object, index, map) = match kind {
        IrExprKind::IndexAccess { object, index } => (object, index, false),
        IrExprKind::MapAccess { object, key } => (object, key, true),
        kind => return IrExpr { kind, ty, span, def_id },
    };
    let mut hoisted = Vec::new();
    let mut ops = hoist_before_nested_mut(vec![*object, *index], &mut hoisted, cx).into_iter();
    let (object, index) = (Box::new(ops.next().expect("object")), Box::new(ops.next().expect("index")));
    let kind = if map {
        IrExprKind::MapAccess { object, key: index }
    } else {
        IrExprKind::IndexAccess { object, index }
    };
    wrap_hoisted(hoisted, IrExpr { kind, ty, span, def_id })
}

fn hoist_direct_mut_conflicts(args: Vec<IrExpr>, hoisted: &mut Vec<IrStmt>, cx: &mut HoistCx<'_>) -> Vec<IrExpr> {
    let roots: Vec<VarId> = args.iter().filter_map(find_mut_borrow_var).collect();
    if roots.is_empty() {
        return args;
    }
    let conflicts: Vec<bool> = args.iter()
        .map(|a| find_mut_borrow_var(a).is_none() && roots.iter().any(|r| cx.must_hoist(a, *r)))
        .collect();
    let Some(last) = conflicts.iter().rposition(|c| *c) else { return args };
    args.into_iter()
        .enumerate()
        .map(|(i, arg)| {
            let in_prefix = i <= last && find_mut_borrow_var(&arg).is_none();
            if in_prefix && (conflicts[i] || may_run_user_code(&arg)) {
                hoist_one_arg(arg, hoisted, cx)
            } else {
                arg
            }
        })
        .collect()
}

fn hoist_interp_parts(node: IrExpr, cx: &mut HoistCx<'_>) -> IrExpr {
    let IrExpr { kind: IrExprKind::StringInterp { parts }, ty, span, def_id } = node else { return node };
    let mut exprs = Vec::new();
    let mut skeleton = Vec::with_capacity(parts.len());
    for part in parts {
        match part {
            IrStringPart::Expr { expr } => {
                exprs.push(expr);
                skeleton.push(None);
            }
            lit => skeleton.push(Some(lit)),
        }
    }
    let mut hoisted = Vec::new();
    let mut exprs = hoist_before_nested_mut(exprs, &mut hoisted, cx).into_iter();
    let parts = skeleton
        .into_iter()
        .map(|slot| slot.unwrap_or_else(|| IrStringPart::Expr { expr: exprs.next().expect("one expr per slot") }))
        .collect();
    let interp = IrExpr { kind: IrExprKind::StringInterp { parts }, ty, span, def_id };
    wrap_hoisted(hoisted, interp)
}

fn wrap_hoisted(hoisted: Vec<IrStmt>, value: IrExpr) -> IrExpr {
    if hoisted.is_empty() {
        return value;
    }
    let (ty, span) = (value.ty.clone(), value.span);
    IrExpr { kind: IrExprKind::Block { stmts: hoisted, expr: Some(Box::new(value)) }, ty, span, def_id: None }
}
