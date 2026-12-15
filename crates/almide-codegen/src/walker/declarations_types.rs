fn collect_anon_from_loop_body(head: &IrExpr, body: &[IrStmt], named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    collect_anon_from_expr(head, named, seen);
    for s in body { collect_anon_from_stmt(s, named, seen); }
}

fn collect_anon_from_stmt(stmt: &IrStmt, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    match &stmt.kind {
        IrStmtKind::Bind { value, ty, .. } => {
            collect_anon_from_ty(ty, named, seen);
            collect_anon_from_expr(value, named, seen);
        }
        IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. }
        | IrStmtKind::BindDestructure { value, .. } => {
            collect_anon_from_expr(value, named, seen);
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            collect_anon_from_expr(key, named, seen);
            collect_anon_from_expr(value, named, seen);
        }
        IrStmtKind::IndexAssign { index, value, .. } => {
            collect_anon_from_expr(index, named, seen);
            collect_anon_from_expr(value, named, seen);
        }
        IrStmtKind::Guard { cond, else_ } => {
            collect_anon_from_expr(cond, named, seen);
            collect_anon_from_expr(else_, named, seen);
        }
        IrStmtKind::Expr { expr } => collect_anon_from_expr(expr, named, seen),
        _ => {}
    }
}

pub(super) fn ty_has_fn_with(ty: &Ty, fn_blocked: &HashSet<String>) -> bool {
    ty_holds_with(ty, fn_blocked, &|t| matches!(t, Ty::Fn { .. }))
}

fn ty_holds_with(ty: &Ty, blocked: &HashSet<String>, leaf: &dyn Fn(&Ty) -> bool) -> bool {
    if leaf(ty) {
        return true;
    }
    match ty {
        Ty::Named(name, args) => {
            blocked.contains(name.as_str())
                || args.iter().any(|t| ty_holds_with(t, blocked, leaf))
        }
        Ty::Tuple(elems) | Ty::Applied(_, elems) => elems.iter().any(|t| ty_holds_with(t, blocked, leaf)),
        Ty::Record { fields } | Ty::OpenRecord { fields } => {
            fields.iter().any(|(_, t)| ty_holds_with(t, blocked, leaf))
        }
        _ => false,
    }
}

fn ty_is_rc_leaf(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    matches!(ty, Ty::Fn { .. } | Ty::Bytes | Ty::Matrix | Ty::Applied(TC::Matrix, _))
}

pub(super) fn ty_has_raw_ptr(ty: &Ty) -> bool {
    ty.any_child_recursive(&|t| matches!(t, Ty::RawPtr))
}

pub(super) fn compute_fn_blocked_types(type_decls: &[IrTypeDecl]) -> HashSet<String> {
    compute_blocked_types(type_decls, &|t| matches!(t, Ty::Fn { .. }))
}

pub(super) fn compute_rc_blocked_types(type_decls: &[IrTypeDecl]) -> HashSet<String> {
    compute_blocked_types(type_decls, &ty_is_rc_leaf)
}

fn compute_blocked_types(type_decls: &[IrTypeDecl], leaf: &dyn Fn(&Ty) -> bool) -> HashSet<String> {
    let mut blocked: HashSet<String> = HashSet::new();
    loop {
        let mut changed = false;
        for td in type_decls {
            if blocked.contains(td.name.as_str()) { continue }
            let holds = |t: &Ty| ty_holds_with(t, &blocked, leaf);
            let blocks = match &td.kind {
                IrTypeDeclKind::Record { fields } => fields.iter().any(|f| holds(&f.ty)),
                IrTypeDeclKind::Variant { cases, .. } => cases.iter().any(|c| match &c.kind {
                    IrVariantKind::Unit => false,
                    IrVariantKind::Tuple { fields } => fields.iter().any(&holds),
                    IrVariantKind::Record { fields } => fields.iter().any(|f| holds(&f.ty)),
                }),
                _ => false,
            };
            if blocks {
                blocked.insert(td.name.to_string());
                changed = true;
            }
        }
        if !changed { break }
    }
    blocked
}

pub(super) fn ty_blocks_eq_with(ty: &Ty, eq_blocked_types: &HashSet<String>) -> bool {
    match ty {
        Ty::Matrix => true,
        Ty::Fn { .. } => true,
        Ty::Named(name, args) => {
            eq_blocked_types.contains(name.as_str())
                || args.iter().any(|t| ty_blocks_eq_with(t, eq_blocked_types))
        }
        Ty::Tuple(elems) => elems.iter().any(|t| ty_blocks_eq_with(t, eq_blocked_types)),
        Ty::Applied(_, args) => args.iter().any(|t| ty_blocks_eq_with(t, eq_blocked_types)),
        Ty::Record { fields } | Ty::OpenRecord { fields } => {
            fields.iter().any(|(_, t)| ty_blocks_eq_with(t, eq_blocked_types))
        }
        _ => false,
    }
}

pub(super) fn compute_eq_blocked_types(type_decls: &[IrTypeDecl]) -> HashSet<String> {
    let mut blocked: HashSet<String> = HashSet::new();
    loop {
        let mut changed = false;
        for td in type_decls {
            if blocked.contains(td.name.as_str()) { continue }
            let blocks = match &td.kind {
                IrTypeDeclKind::Record { fields } => {
                    fields.iter().any(|f| ty_blocks_eq_with(&f.ty, &blocked))
                }
                IrTypeDeclKind::Variant { cases, .. } => {
                    cases.iter().any(|c| match &c.kind {
                        IrVariantKind::Unit => false,
                        IrVariantKind::Tuple { fields } => {
                            fields.iter().any(|t| ty_blocks_eq_with(t, &blocked))
                        }
                        IrVariantKind::Record { fields } => {
                            fields.iter().any(|f| ty_blocks_eq_with(&f.ty, &blocked))
                        }
                    })
                }
                _ => false,
            };
            if blocks {
                blocked.insert(td.name.to_string());
                changed = true;
            }
        }
        if !changed { break }
    }
    blocked
}

fn ty_mentions_param(ty: &Ty, name: &str) -> bool {
    match ty {
        Ty::TypeVar(n) => n.as_str() == name,
        Ty::Named(n, args) => n.as_str() == name || args.iter().any(|a| ty_mentions_param(a, name)),
        Ty::Applied(_, args) => args.iter().any(|a| ty_mentions_param(a, name)),
        Ty::Tuple(elems) => elems.iter().any(|e| ty_mentions_param(e, name)),
        Ty::Fn { is_effect: _, params, ret } => params.iter().any(|p| ty_mentions_param(p, name)) || ty_mentions_param(ret, name),
        Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| ty_mentions_param(t, name)),
        _ => false,
    }
}

pub(super) fn compute_phantom_param_structs(type_decls: &[IrTypeDecl]) -> HashSet<String> {
    let mut out = HashSet::new();
    for td in type_decls {
        let Some(generics) = &td.generics else { continue };
        if generics.is_empty() { continue }
        let IrTypeDeclKind::Record { fields } = &td.kind else { continue };
        let any_used = generics.iter().any(|g| {
            let pname = g.name.as_str();
            fields.iter().any(|f| ty_mentions_param(&f.ty, pname))
        });
        if !any_used {
            out.insert(td.name.to_string());
        }
    }
    out
}

thread_local! {
    static ANON_FN_KEYS: std::cell::RefCell<HashSet<Vec<String>>> =
        std::cell::RefCell::new(HashSet::new());
    static ANON_FN_BLOCKED: std::cell::RefCell<HashSet<String>> =
        std::cell::RefCell::new(HashSet::new());
}

fn collect_anon_from_ty(ty: &Ty, named: &RecordShapeIndex, seen: &mut HashSet<Vec<String>>) {
    if let Ty::Record { fields } | Ty::OpenRecord { fields } = ty {
        let mut names: Vec<String> = fields.iter().map(|(n, _)| n.to_string()).collect();
        names.sort();
        if named.lookup(fields).is_none() {
            if fields.iter().any(|(_, t)| ANON_FN_BLOCKED.with(|b| ty_has_fn_with(t, &b.borrow()))) {
                ANON_FN_KEYS.with(|s| { s.borrow_mut().insert(names.clone()); });
            }
            seen.insert(names);
        }
    }
    for child in ty.children() {
        collect_anon_from_ty(child, named, seen);
    }
}
