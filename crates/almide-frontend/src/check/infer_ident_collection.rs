pub(crate) fn collect_block_result_match_vars(
    stmts: &[ast::Stmt],
    tail: Option<&ast::Expr>,
) -> (Vec<std::collections::HashSet<Sym>>, std::collections::HashSet<Sym>) {
    let mut live = std::collections::HashSet::new();
    if let Some(e) = tail { collect_in_expr(e, &mut live); }
    let mut per_stmt = vec![std::collections::HashSet::new(); stmts.len()];
    for (i, s) in stmts.iter().enumerate().rev() {
        per_stmt[i] = live.clone();
        if let Some(n) = stmt_bound_name(s) { live.remove(&n); }
        collect_in_stmt(s, &mut live);
    }
    (per_stmt, live)
}

fn stmt_bound_name(stmt: &ast::Stmt) -> Option<Sym> {
    match stmt {
        ast::Stmt::Let { name, .. } | ast::Stmt::Var { name, .. } => Some(*name),
        _ => None,
    }
}

fn collect_in_block(stmts: &[ast::Stmt], tail: Option<&ast::Expr>, out: &mut std::collections::HashSet<Sym>) {
    out.extend(collect_block_result_match_vars(stmts, tail).1);
}

fn collect_in_stmt(stmt: &ast::Stmt, out: &mut std::collections::HashSet<Sym>) {
    match stmt {
        ast::Stmt::Let { value, .. } | ast::Stmt::Var { value, .. }
        | ast::Stmt::LetDestructure { value, .. }
        | ast::Stmt::Assign { value, .. }
        => collect_in_expr(value, out),
        ast::Stmt::FieldAssign { path, value, .. } => {
            path.iter().filter_map(ast::PlaceStep::index).for_each(|e| collect_in_expr(e, out));
            collect_in_expr(value, out);
        }
        ast::Stmt::IndexAssign { path, index, value, .. } => {
            path.iter().filter_map(ast::PlaceStep::index).for_each(|e| collect_in_expr(e, out));
            collect_in_expr(index, out);
            collect_in_expr(value, out);
        }
        ast::Stmt::Expr { expr, .. } => collect_in_expr(expr, out),
        ast::Stmt::Guard { cond, else_, .. } => { collect_in_expr(cond, out); collect_in_expr(else_, out); }
        ast::Stmt::GuardLet { scrutinee, else_, .. } => { collect_in_expr(scrutinee, out); collect_in_expr(else_, out); }
        _ => {}
    }
}

fn collect_in_match_expr(subject: &ast::Expr, arms: &[ast::MatchArm], out: &mut std::collections::HashSet<Sym>) {
    let arms_match_result = arms.iter().any(|a| matches!(
        &a.pattern,
        ast::Pattern::Ok { .. } | ast::Pattern::Err { .. }
    ));
    if arms_match_result {
        if let ExprKind::Ident { name, .. } = &subject.kind {
            out.insert(*name);
        }
    }
    collect_in_expr(subject, out);
    for arm in arms {
        if let Some(g) = &arm.guard { collect_in_expr(g, out); }
        collect_in_expr(&arm.body, out);
    }
}

fn collect_in_expr(expr: &ast::Expr, out: &mut std::collections::HashSet<Sym>) {
    if collect_in_expr_control(expr, out) { return; }
    if collect_in_expr_operators(expr, out) { return; }
    if collect_in_expr_access(expr, out) { return; }
    collect_in_expr_collections(expr, out);
}

fn collect_in_expr_control(expr: &ast::Expr, out: &mut std::collections::HashSet<Sym>) -> bool {
    match &expr.kind {
        ExprKind::Match { subject, arms, .. } => { collect_in_match_expr(subject, arms, out); true }
        ExprKind::Block { stmts, expr: tail, .. } => {
            collect_in_block(stmts, tail.as_deref(), out);
            true
        }
        ExprKind::If { cond, then, else_, .. } => {
            collect_in_expr(cond, out);
            collect_in_expr(then, out);
            collect_in_expr(else_, out);
            true
        }
        ExprKind::IfLet { scrutinee, then, else_, .. } => {
            collect_in_expr(scrutinee, out);
            collect_in_expr(then, out);
            collect_in_expr(else_, out);
            true
        }
        ExprKind::ForIn { iterable, body, .. } => {
            collect_in_expr(iterable, out);
            collect_in_block(body, None, out);
            true
        }
        ExprKind::While { cond, body, .. } => {
            collect_in_expr(cond, out);
            collect_in_block(body, None, out);
            true
        }
        _ => false,
    }
}

fn collect_in_expr_operators(expr: &ast::Expr, out: &mut std::collections::HashSet<Sym>) -> bool {
    match &expr.kind {
        ExprKind::Paren { expr: inner, .. } | ExprKind::Some { expr: inner, .. }
        | ExprKind::Ok { expr: inner, .. } | ExprKind::Err { expr: inner, .. }
        | ExprKind::Try { expr: inner, .. } | ExprKind::Unwrap { expr: inner, .. }
        | ExprKind::ToOption { expr: inner, .. }
        | ExprKind::TypeAscription { expr: inner, .. }
        | ExprKind::Scoped { body: inner, .. }
        | ExprKind::OptionalChain { expr: inner, .. } => { collect_in_expr(inner, out); true }
        ExprKind::UnwrapOr { expr: inner, fallback, .. } => {
            collect_in_expr(inner, out);
            collect_in_expr(fallback, out);
            true
        }
        ExprKind::Unary { operand, .. } => { collect_in_expr(operand, out); true }
        ExprKind::Binary { left, right, .. } | ExprKind::Pipe { left, right, .. }
        | ExprKind::Compose { left, right, .. } => {
            collect_in_expr(left, out);
            collect_in_expr(right, out);
            true
        }
        ExprKind::Range { start, end, .. } => {
            collect_in_expr(start, out);
            collect_in_expr(end, out);
            true
        }
        _ => false,
    }
}

fn collect_in_expr_access(expr: &ast::Expr, out: &mut std::collections::HashSet<Sym>) -> bool {
    match &expr.kind {
        ExprKind::Call { callee, args, named_args, .. } => {
            collect_in_expr(callee, out);
            for a in args { collect_in_expr(a, out); }
            for (_, a) in named_args { collect_in_expr(a, out); }
            true
        }
        ExprKind::Member { object, .. } | ExprKind::TupleIndex { object, .. } => { collect_in_expr(object, out); true }
        ExprKind::IndexAccess { object, index, .. } => {
            collect_in_expr(object, out);
            collect_in_expr(index, out);
            true
        }
        _ => false,
    }
}

fn collect_in_expr_collections(expr: &ast::Expr, out: &mut std::collections::HashSet<Sym>) {
    if collect_in_expr_seq_literals(expr, out) { return; }
    collect_in_expr_keyed_literals(expr, out);
}

fn collect_in_expr_seq_literals(expr: &ast::Expr, out: &mut std::collections::HashSet<Sym>) -> bool {
    match &expr.kind {
        ExprKind::List { elements, .. } | ExprKind::Tuple { elements, .. } => {
            for e in elements { collect_in_expr(e, out); }
            true
        }
        ExprKind::Fan { exprs, .. } => {
            for e in exprs { collect_in_expr(e, out); }
            true
        }
        ExprKind::Lambda { body, .. } => { collect_in_expr(body, out); true }
        _ => false,
    }
}

fn collect_in_expr_keyed_literals(expr: &ast::Expr, out: &mut std::collections::HashSet<Sym>) {
    match &expr.kind {
        ExprKind::MapLiteral { entries, .. } => {
            for (k, v) in entries { collect_in_expr(k, out); collect_in_expr(v, out); }
        }
        ExprKind::Record { fields, .. } => {
            for f in fields { collect_in_expr(&f.value, out); }
        }
        ExprKind::SpreadRecord { base, fields, .. } => {
            collect_in_expr(base, out);
            for f in fields { collect_in_expr(&f.value, out); }
        }
        ExprKind::InterpolatedString { parts, .. } => {
            for p in parts {
                if let ast::StringPart::Expr { expr } = p { collect_in_expr(expr, out); }
            }
        }
        _ => {}
    }
}

fn arm_assign_target(expr: &ast::Expr) -> Option<String> {
    let ExprKind::Block { stmts, expr: tail } = &expr.kind else { return None };
    if tail.is_some() { return None; }
    if stmts.len() != 1 { return None; }
    match &stmts[0] {
        ast::Stmt::Assign { name, .. } => Some(name.to_string()),
        ast::Stmt::Let { name, .. } | ast::Stmt::Var { name, .. } => Some(name.to_string()),
        _ => None,
    }
}

fn if_arm_fix_hint(then: &ast::Expr, else_: &ast::Expr) -> Option<FixHint> {
    let then_tgt = arm_assign_target(then);
    let else_tgt = arm_assign_target(else_);
    match (then_tgt, else_tgt) {
        (Some(t), Some(e)) => Some(FixHint::IfArmsAssign {
            then_var: Some(t), else_var: Some(e),
        }),
        (Some(t), None) => Some(FixHint::IfArmAssign {
            arm: IfArm::Then, var_name: t,
        }),
        (None, Some(e)) => Some(FixHint::IfArmAssign {
            arm: IfArm::Else, var_name: e,
        }),
        (None, None) => None,
    }
}

fn ty_mentions_fn(ty: &Ty) -> bool {
    ty.any_node(&mut |t| matches!(t, Ty::Fn { .. }))
}

fn invalid_collection_type(ty: &Ty) -> Option<(&'static str, &'static str)> {
    ty.find_map_node(&mut |t| match t {
        Ty::Applied(TypeConstructorId::Set, args) if args.len() == 1 && ty_mentions_fn(&args[0]) => Some((
            "a `Set` element type cannot contain a function — closures have no equality or hashing",
            "Closures can't be deduplicated. Keep them in a `List`, or build the set from a comparable key.",
        )),
        Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 && ty_mentions_fn(&args[0]) => Some((
            "a `Map` key type cannot contain a function — closures have no equality or hashing",
            "Closures are fine as `Map` values; only the key must be comparable.",
        )),
        _ => None,
    })
}

fn empty_collection_ctor_kind(callee: &ast::Expr) -> Option<super::EmptyCollectionKind> {
    let ExprKind::Member { object, field } = &callee.kind else { return None; };
    let ExprKind::Ident { name: module } = &object.kind else { return None; };
    match (module.as_str(), field.as_str()) {
        ("set", "new") => Some(super::EmptyCollectionKind::SetNew),
        ("list", "with_capacity") => Some(super::EmptyCollectionKind::ListWithCapacity),
        ("map", "new") => Some(super::EmptyCollectionKind::MapLiteral),
        _ => None,
    }
}
