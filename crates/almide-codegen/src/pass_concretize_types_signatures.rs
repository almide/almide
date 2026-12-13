fn register_named_fn_sigs(program: &IrProgram, sigs: &mut std::collections::HashMap<(String, String), Ty>) {
    for func in &program.functions {
        if !func.ret_ty.has_unresolved_deep() {
            sigs.insert((String::new(), func.name.to_string()), func.ret_ty.clone());
        }
    }
    for module in &program.modules {
        let mname = module.name.to_string();
        for func in &module.functions {
            if func.is_test { continue; }
            if !func.ret_ty.has_unresolved_deep() {
                sigs.insert((mname.clone(), func.name.to_string()), func.ret_ty.clone());
            }
        }
    }
}

fn register_type_decl_fields(decl: &almide_ir::IrTypeDecl, record_fields: &mut std::collections::HashMap<String, Vec<(almide_base::intern::Sym, Ty)>>) {
    match &decl.kind {
        almide_ir::IrTypeDeclKind::Record { fields } => {
            let fs: Vec<_> = fields.iter()
                .map(|f| (f.name, f.ty.clone()))
                .collect();
            record_fields.insert(decl.name.to_string(), fs);
        }
        almide_ir::IrTypeDeclKind::Variant { cases, .. } => {
            for case in cases {
                if let almide_ir::IrVariantKind::Record { fields } = &case.kind {
                    let v: Vec<_> = fields.iter()
                        .map(|f| (f.name, f.ty.clone()))
                        .collect();
                    record_fields.insert(case.name.to_string(), v);
                }
            }
        }
        _ => {}
    }
}

fn build_symbol_table(program: &IrProgram) -> SymbolTable {
    let mut sigs = std::collections::HashMap::new();
    register_named_fn_sigs(program, &mut sigs);

    let mut record_fields = std::collections::HashMap::new();
    for decl in &program.type_decls {
        register_type_decl_fields(decl, &mut record_fields);
    }
    for module in &program.modules {
        for decl in &module.type_decls {
            register_type_decl_fields(decl, &mut record_fields);
        }
    }
    SymbolTable { sigs, record_fields }
}

fn infer_err_ty_from_enclosing(enclosing_ret: &Ty, inner_ty: &Ty) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    if let Ty::Applied(TypeConstructorId::Result, args) = enclosing_ret {
        if args.len() == 2 && !args[0].has_unresolved_deep() {
            let ok_ty = args[0].clone();
            let err_ty = if !inner_ty.has_unresolved_deep() {
                inner_ty.clone()
            } else {
                args[1].clone()
            };
            return Some(Ty::Applied(TypeConstructorId::Result, vec![ok_ty, err_ty].into()));
        }
    }
    if !enclosing_ret.has_unresolved_deep() && *enclosing_ret != Ty::Unit {
        let ok_ty = enclosing_ret.clone();
        let err_ty = if !inner_ty.has_unresolved_deep() {
            inner_ty.clone()
        } else {
            Ty::String
        };
        return Some(Ty::Applied(TypeConstructorId::Result, vec![ok_ty, err_ty].into()));
    }
    None
}

fn propagate_expected_ty(expr: &mut IrExpr, expected: &Ty) {
    use almide_lang::types::constructor::TypeConstructorId;
    match (&expr.ty, expected) {
        (Ty::Applied(TypeConstructorId::List, args),
         Ty::Applied(TypeConstructorId::List, exp_args))
            if args.len() == 1 && exp_args.len() == 1
                && args[0].has_unresolved_deep()
                && !exp_args[0].has_unresolved_deep() =>
        {
            expr.ty = expected.clone();
            if let IrExprKind::List { elements } = &mut expr.kind {
                if elements.is_empty() {
                }
            }
        }
        _ => {}
    }
}

fn merge_more_concrete(a: &Ty, b: &Ty) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId;
    let _ = TypeConstructorId::List;
    match (a, b) {
        (Ty::Unknown, other) | (other, Ty::Unknown) => Some(other.clone()),
        (Ty::Applied(c1, a1), Ty::Applied(c2, a2)) if c1 == c2 && a1.len() == a2.len() => {
            let merged: Option<Vec<Ty>> = a1.iter().zip(a2.iter())
                .map(|(x, y)| merge_more_concrete(x, y))
                .collect();
            merged.map(|m| Ty::Applied(c1.clone(), m.into()))
        }
        (Ty::Tuple(e1), Ty::Tuple(e2)) if e1.len() == e2.len() => {
            let merged: Option<Vec<Ty>> = e1.iter().zip(e2.iter())
                .map(|(x, y)| merge_more_concrete(x, y))
                .collect();
            merged.map(|m| Ty::Tuple(m.into()))
        }
        (Ty::Fn { is_effect: _, params: p1, ret: r1 }, Ty::Fn { is_effect: _, params: p2, ret: r2 })
            if p1.len() == p2.len() =>
        {
            let merged_params: Option<Vec<Ty>> = p1.iter().zip(p2.iter())
                .map(|(x, y)| merge_more_concrete(x, y))
                .collect();
            let merged_ret = merge_more_concrete(r1, r2);
            match (merged_params, merged_ret) {
                (Some(ps), Some(r)) => Some(Ty::Fn { is_effect: false, params: ps, ret: Box::new(r) }),
                _ => None,
            }
        }
        (x, y) if x == y => Some(x.clone()),
        _ => None,
    }
}

fn propagate_ty_down_list(elements: &mut [IrExpr], elem_ty: &Ty) {
    for e in elements.iter_mut() { propagate_ty_down(e, elem_ty); }
}

fn propagate_ty_down_tuple(elements: &mut [IrExpr], ts: &[Ty]) {
    for (e, t) in elements.iter_mut().zip(ts.iter()) {
        propagate_ty_down(e, t);
    }
}

fn propagate_ty_down_match_arms(arms: &mut [IrMatchArm], expected: &Ty) {
    for arm in arms.iter_mut() {
        propagate_ty_down(&mut arm.body, expected);
    }
}

fn propagate_ty_down(expr: &mut IrExpr, expected: &Ty) {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    if let Some(merged) = merge_more_concrete(&expr.ty, expected) {
        expr.ty = merged;
    }
    match (&mut expr.kind, expected) {
        (IrExprKind::OptionSome { expr: inner }, Ty::Applied(TCI::Option, args))
            if args.len() == 1 =>
        {
            propagate_ty_down(inner, &args[0]);
        }
        (IrExprKind::ResultOk { expr: inner }, Ty::Applied(TCI::Result, args))
            if !args.is_empty() =>
        {
            propagate_ty_down(inner, &args[0]);
        }
        (IrExprKind::ResultErr { expr: inner }, Ty::Applied(TCI::Result, args))
            if args.len() >= 2 =>
        {
            propagate_ty_down(inner, &args[1]);
        }
        (IrExprKind::List { elements }, Ty::Applied(TCI::List, args))
            if args.len() == 1 =>
        {
            propagate_ty_down_list(elements, &args[0]);
        }
        (IrExprKind::Tuple { elements }, Ty::Tuple(ts)) if elements.len() == ts.len() => {
            propagate_ty_down_tuple(elements, ts);
        }
        (IrExprKind::If { then, else_, .. }, _) => {
            propagate_ty_down(then, expected);
            propagate_ty_down(else_, expected);
        }
        (IrExprKind::Block { expr: Some(tail), .. }, _) => {
            propagate_ty_down(tail, expected);
        }
        (IrExprKind::Match { arms, .. }, _) => propagate_ty_down_match_arms(arms, expected),
        (IrExprKind::OptionSome { .. }, _)
        | (IrExprKind::ResultOk { .. }, _)
        | (IrExprKind::ResultErr { .. }, _)
        | (IrExprKind::List { .. }, _)
        | (IrExprKind::Tuple { .. }, _)
        | (IrExprKind::Block { .. }, _)
        | (IrExprKind::LitInt { .. }, _) | (IrExprKind::LitFloat { .. }, _)
        | (IrExprKind::LitStr { .. }, _) | (IrExprKind::LitBool { .. }, _)
        | (IrExprKind::Unit, _) | (IrExprKind::Var { .. }, _)
        | (IrExprKind::FnRef { .. }, _) | (IrExprKind::BinOp { .. }, _)
        | (IrExprKind::UnOp { .. }, _) | (IrExprKind::Fan { .. }, _)
        | (IrExprKind::ForIn { .. }, _) | (IrExprKind::While { .. }, _)
        | (IrExprKind::Break, _) | (IrExprKind::Continue, _)
        | (IrExprKind::Call { .. }, _) | (IrExprKind::TailCall { .. }, _)
        | (IrExprKind::RuntimeCall { .. }, _)
        | (IrExprKind::MapLiteral { .. }, _) | (IrExprKind::EmptyMap, _)
        | (IrExprKind::Record { .. }, _) | (IrExprKind::SpreadRecord { .. }, _)
        | (IrExprKind::Range { .. }, _) | (IrExprKind::Member { .. }, _)
        | (IrExprKind::TupleIndex { .. }, _) | (IrExprKind::IndexAccess { .. }, _)
        | (IrExprKind::MapAccess { .. }, _) | (IrExprKind::Lambda { .. }, _)
        | (IrExprKind::StringInterp { .. }, _) | (IrExprKind::OptionNone, _)
        | (IrExprKind::Try { .. }, _) | (IrExprKind::Unwrap { .. }, _)
        | (IrExprKind::UnwrapOr { .. }, _) | (IrExprKind::ToOption { .. }, _)
        | (IrExprKind::OptionalChain { .. }, _)
        | (IrExprKind::Clone { .. }, _) | (IrExprKind::Deref { .. }, _)
        | (IrExprKind::Borrow { .. }, _) | (IrExprKind::BoxNew { .. }, _)
        | (IrExprKind::RcWrap { .. }, _) | (IrExprKind::RustMacro { .. }, _)
        | (IrExprKind::ToVec { .. }, _) | (IrExprKind::RenderedCall { .. }, _)
        | (IrExprKind::InlineRust { .. }, _) | (IrExprKind::ClosureCreate { .. }, _)
        | (IrExprKind::EnvLoad { .. }, _) | (IrExprKind::IterChain { .. }, _)
        | (IrExprKind::Hole, _) | (IrExprKind::Todo { .. }, _) => {}
    }
}

fn propagate_pattern_ty(pat: &mut IrPattern, subj_ty: &Ty, vt: &mut VarTable) {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    match (pat, subj_ty) {
        (IrPattern::Bind { var, ty }, t) => {
            if ty.has_unresolved_deep() && !t.has_unresolved_deep() {
                *ty = t.clone();
                if (var.0 as usize) < vt.len() {
                    vt.entries[var.0 as usize].ty = t.clone();
                }
            }
        }
        (IrPattern::Some { inner }, Ty::Applied(TCI::Option, args)) if args.len() == 1 => {
            propagate_pattern_ty(inner, &args[0], vt);
        }
        (IrPattern::Ok { inner }, Ty::Applied(TCI::Result, args)) if !args.is_empty() => {
            propagate_pattern_ty(inner, &args[0], vt);
        }
        (IrPattern::Err { inner }, Ty::Applied(TCI::Result, args)) if args.len() >= 2 => {
            propagate_pattern_ty(inner, &args[1], vt);
        }
        (IrPattern::Tuple { elements }, Ty::Tuple(ts)) if elements.len() == ts.len() => {
            for (e, t) in elements.iter_mut().zip(ts.iter()) {
                propagate_pattern_ty(e, t, vt);
            }
        }
        _ => {}
    }
}

fn is_fold_like_call(expr: &IrExpr) -> bool {
    match &expr.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
            module.as_str() == "list" && matches!(func.as_str(), "fold" | "scan")
        }
        _ => false,
    }
}

fn compute_fold_acc_ty(init_ty: &Ty, body_ty: &Ty) -> Option<Ty> {
    if !init_ty.has_unresolved_deep() && !body_ty.has_unresolved_deep() {
        merge_more_concrete(init_ty, body_ty)
    } else if !init_ty.has_unresolved_deep() {
        Some(init_ty.clone())
    } else if !body_ty.has_unresolved_deep() {
        Some(body_ty.clone())
    } else {
        None
    }
}

fn update_fold_lambda_acc(args: &mut [IrExpr], acc_ty: &Ty, vt: &mut VarTable) -> bool {
    let mut changed = false;
    if let IrExprKind::Lambda { params, .. } = &mut args[2].kind {
        if let Some((vid, pty)) = params.get_mut(0) {
            if pty.has_unresolved_deep() {
                *pty = acc_ty.clone();
                if (vid.0 as usize) < vt.len() {
                    vt.entries[vid.0 as usize].ty = acc_ty.clone();
                }
                changed = true;
            }
        }
    }
    if let Ty::Fn { is_effect: _, params: ps, ret } = &mut args[2].ty {
        if let Some(p0) = ps.get_mut(0) {
            if p0.has_unresolved_deep() {
                *p0 = acc_ty.clone();
                changed = true;
            }
        }
        if ret.has_unresolved_deep() {
            **ret = acc_ty.clone();
            changed = true;
        }
    }
    changed
}

fn back_propagate_fold_acc(expr: &mut IrExpr, vt: &mut VarTable) -> bool {
    let args = match &mut expr.kind {
        IrExprKind::Call { args, .. } => args,
        _ => return false,
    };
    if args.len() < 3 { return false; }

    let body_ty = match &args[2].kind {
        IrExprKind::Lambda { body, .. } => body.ty.clone(),
        _ => return false,
    };
    let init_ty = args[1].ty.clone();

    let Some(acc_ty) = compute_fold_acc_ty(&init_ty, &body_ty) else { return false; };

    let mut changed = false;

    if init_ty != acc_ty {
        propagate_ty_down(&mut args[1], &acc_ty);
        changed = true;
    }

    if update_fold_lambda_acc(args, &acc_ty, vt) { changed = true; }

    if expr.ty.has_unresolved_deep() {
        expr.ty = acc_ty;
        changed = true;
    }
    changed
}
