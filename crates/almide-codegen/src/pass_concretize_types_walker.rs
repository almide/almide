fn concretize_expr(expr: &mut IrExpr, vt: &mut VarTable, symbols: &SymbolTable, enclosing_ret: &Ty) {
    let mut c = Concretizer { vt, symbols, enclosing_ret };
    c.visit_expr_mut(expr);
}

struct Concretizer<'a> {
    vt: &'a mut VarTable,
    symbols: &'a SymbolTable,
    enclosing_ret: &'a Ty,
}

impl<'a> Concretizer<'a> {
    fn pin_from_list_arg_elem(&mut self, ret: &Ty, value: &mut IrExpr) {
        use almide_lang::types::constructor::TypeConstructorId as TCI;
        if ret.has_unresolved_deep() { return; }
        let (is_map, is_set) = detect_from_list_call_kind(value);
        let Some(elem) = from_list_elem_ty(ret, is_map, is_set) else { return };
        let list_ty = Ty::Applied(TCI::List, vec![elem].into());
        let args = match &mut value.kind {
            IrExprKind::Call { args, .. } | IrExprKind::RuntimeCall { args, .. } => args,
            _ => return,
        };
        if args.len() != 1 || !args[0].ty.has_unresolved_deep() { return; }
        propagate_expected_ty(&mut args[0], &list_ty);
        self.pin_list_ty_through_wrappers(&mut args[0], &list_ty);
    }

    fn pin_list_ty_through_wrappers(&mut self, arg: &mut IrExpr, list_ty: &Ty) {
        let mut node = arg;
        loop {
            if node.ty.has_unresolved_deep() { node.ty = list_ty.clone(); }
            match &mut node.kind {
                IrExprKind::Borrow { expr, .. } | IrExprKind::Clone { expr } | IrExprKind::Deref { expr } => node = expr,
                IrExprKind::Var { id } => {
                    let i = id.0 as usize;
                    if i < self.vt.entries.len() && self.vt.entries[i].ty.has_unresolved_deep() {
                        self.vt.entries[i].ty = list_ty.clone();
                    }
                    break;
                }
                _ => break,
            }
        }
    }

    fn visit_match_expr(&mut self, expr: &mut IrExpr) {
        let IrExprKind::Match { subject, arms } = &mut expr.kind else { unreachable!() };
        self.visit_expr_mut(subject);
        let sty = subject.ty.clone();
        if !sty.has_unresolved_deep() {
            for arm in arms.iter_mut() {
                propagate_pattern_ty(&mut arm.pattern, &sty, self.vt);
            }
        }
        for arm in arms.iter_mut() {
            if let Some(g) = &mut arm.guard { self.visit_expr_mut(g); }
            self.visit_expr_mut(&mut arm.body);
        }
        let concrete_arm_ty = arms.iter().find_map(|arm| {
            if !arm.body.ty.has_unresolved_deep() { Some(arm.body.ty.clone()) } else { None }
        });
        if let Some(cty) = concrete_arm_ty {
            for arm in arms.iter_mut() {
                if arm.body.ty.has_unresolved_deep() {
                    propagate_ty_down(&mut arm.body, &cty);
                }
            }
        }
        if expr.ty.has_unresolved_deep() {
            if let Some(ty) = resolve_node_ty(expr, self.vt, self.symbols) {
                expr.ty = ty;
            }
        }
    }

    fn resolve_lambda_param_tys(&mut self, expr: &mut IrExpr) {
        let IrExprKind::Lambda { params, body, .. } = &mut expr.kind else { return };
        let mut patched = false;
        for (var_id, var_ty) in params.iter_mut() {
            if matches!(var_ty, Ty::Unknown) {
                if let Some(inferred) = infer_var_type_from_body(body, *var_id) {
                    *var_ty = inferred.clone();
                    self.vt.entries[var_id.0 as usize].ty = inferred;
                    patched = true;
                }
            }
        }
        if patched { walk_expr_mut(self, body); }
    }

    fn propagate_record_field_tys(&mut self, expr: &mut IrExpr) {
        let IrExprKind::Record { name: Some(name), fields } = &mut expr.kind else { return };
        let rname = name.to_string();
        for (fname, fvalue) in fields.iter_mut() {
            if fvalue.ty.has_unresolved_deep() {
                if let Some(expected) = self.symbols.lookup_field(&rname, fname.as_str()) {
                    if !expected.has_unresolved_deep() {
                        propagate_expected_ty(fvalue, expected);
                    }
                }
            }
        }
    }

    fn back_propagate_fold_acc_ty(&mut self, expr: &mut IrExpr) {
        if !is_fold_like_call(expr) { return; }
        if !back_propagate_fold_acc(expr, self.vt) { return; }
        let IrExprKind::Call { args, .. } = &mut expr.kind else { return };
        let Some(lambda) = args.get_mut(2) else { return };
        let IrExprKind::Lambda { body, .. } = &mut lambda.kind else { return };
        self.visit_expr_mut(body);
    }

    fn resolve_member_ty_fallback(&mut self, expr: &mut IrExpr) {
        if !(expr.ty).has_unresolved_deep() { return; }
        let IrExprKind::Member { object, field } = &expr.kind else { return };
        let obj_ty = effective_ty(object, self.vt);
        let resolved = match &obj_ty {
            Ty::Record { fields } | Ty::OpenRecord { fields } => {
                fields.iter().find(|(n, _)| n == field.as_str()).map(|(_, t)| t.clone())
                    .filter(|t| !t.has_unresolved_deep())
            }
            Ty::Named(name, _) => {
                let r = self.symbols.lookup_field(name.as_str(), field.as_str());
                r.filter(|t| !t.has_unresolved_deep()).cloned()
            }
            _ => {
                None
            }
        };
        if let Some(ty) = resolved {
            expr.ty = ty;
        }
    }
}

impl<'a> IrMutVisitor for Concretizer<'a> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        if matches!(&expr.kind, IrExprKind::Match { .. }) {
            self.visit_match_expr(expr);
            return;
        }

        walk_expr_mut(self, expr);

        self.resolve_lambda_param_tys(expr);

        if let IrExprKind::BinOp { op, left, right } = &mut expr.kind {
            if let Some(new_op) = reconcile_binop(*op, &left.ty, &right.ty) {
                *op = new_op;
            }
        }

        if let IrExprKind::ResultErr { expr: inner } = &mut expr.kind {
            if expr.ty.has_unresolved_deep() {
                if let Some(fixed) = infer_err_ty_from_enclosing(self.enclosing_ret, &inner.ty) {
                    expr.ty = fixed;
                }
            }
        }
        {
            let ret_ty = expr.ty.clone();
            self.pin_from_list_arg_elem(&ret_ty, expr);
        }

        self.propagate_record_field_tys(expr);
        self.back_propagate_fold_acc_ty(expr);

        if (expr.ty).has_unresolved_deep() {
            if let Some(ty) = resolve_node_ty(expr, self.vt, self.symbols) {
                expr.ty = ty.clone();
            }
        }
        self.resolve_member_ty_fallback(expr);
    }

    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        walk_stmt_mut(self, stmt);
        if let IrStmtKind::Bind { var, ty, value, .. } = &mut stmt.kind {
            if !(value.ty).has_unresolved_deep() {
                if ty.has_unresolved_deep() {
                    *ty = value.ty.clone();
                }
                if (var.0 as usize) < self.vt.len()
                    && self.vt.get(*var).ty.has_unresolved_deep()
                {
                    self.vt.entries[var.0 as usize].ty = value.ty.clone();
                }
            }
            self.pin_from_list_arg_elem(ty, value);
        }
        if let IrStmtKind::BindDestructure { pattern, value } = &mut stmt.kind {
            if !(value.ty).has_unresolved_deep() {
                propagate_pattern_ty(pattern, &value.ty, self.vt);
            }
        }
    }
}

fn detect_from_list_call_kind(value: &IrExpr) -> (bool, bool) {
    match &value.kind {
        IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
            let fl = func.as_str() == "from_list" || func.as_str() == "from_entries";
            (module.as_str() == "map" && fl, module.as_str() == "set" && fl)
        }
        IrExprKind::RuntimeCall { symbol, .. } => {
            let s = symbol.as_str();
            (s.contains("map_from_entries") || s.contains("map_from_list"),
             s.contains("set_from_entries") || s.contains("set_from_list"))
        }
        _ => (false, false),
    }
}

fn from_list_elem_ty(ret: &Ty, is_map: bool, is_set: bool) -> Option<Ty> {
    use almide_lang::types::constructor::TypeConstructorId as TCI;
    if is_map {
        match ret { Ty::Applied(TCI::Map, kv) if kv.len() == 2 => Some(Ty::Tuple(vec![kv[0].clone(), kv[1].clone()].into())), _ => None }
    } else if is_set {
        match ret { Ty::Applied(TCI::Set, e) if e.len() == 1 => Some(e[0].clone()), _ => None }
    } else {
        None
    }
}

fn binop_operand_type(op: &BinOp, left: &IrExpr, right: &IrExpr, var: VarId) -> Option<Ty> {
    let fixed_ty = match op {
        BinOp::AddInt | BinOp::SubInt | BinOp::MulInt | BinOp::DivInt | BinOp::ModInt | BinOp::PowInt => Some(Ty::Int),
        BinOp::AddFloat | BinOp::SubFloat | BinOp::MulFloat | BinOp::DivFloat => Some(Ty::Float),
        BinOp::ConcatStr => Some(Ty::String),
        BinOp::Eq | BinOp::Neq | BinOp::Lt | BinOp::Gt | BinOp::Lte | BinOp::Gte =>
            infer_from_other_side(left, right, var),
        _ => None,
    };
    if let Some(ref ty) = fixed_ty {
        if matches!(&left.kind, IrExprKind::Var { id } if *id == var) { return Some(ty.clone()); }
        if matches!(&right.kind, IrExprKind::Var { id } if *id == var) { return Some(ty.clone()); }
    }
    None
}

fn infer_from_other_side(left: &IrExpr, right: &IrExpr, var: VarId) -> Option<Ty> {
    if matches!(&left.kind, IrExprKind::Var { id } if *id == var) {
        if !right.ty.has_unresolved_deep() { Some(right.ty.clone()) } else { None }
    } else if matches!(&right.kind, IrExprKind::Var { id } if *id == var) {
        if !left.ty.has_unresolved_deep() { Some(left.ty.clone()) } else { None }
    } else { None }
}

pub fn infer_var_type_from_body(body: &IrExpr, var: VarId) -> Option<Ty> {
    match &body.kind {
        IrExprKind::BinOp { op, left, right } =>
            binop_operand_type(op, left, right, var)
                .or_else(|| infer_var_type_from_body(left, var))
                .or_else(|| infer_var_type_from_body(right, var)),
        IrExprKind::Call { args, .. } | IrExprKind::RuntimeCall { args, .. } =>
            args.iter().find_map(|a| infer_var_type_from_body(a, var)),
        IrExprKind::Block { stmts, expr } => {
            stmts.iter().find_map(|s| match &s.kind {
                IrStmtKind::Bind { value, .. } | IrStmtKind::Expr { expr: value } =>
                    infer_var_type_from_body(value, var),
                _ => None,
            }).or_else(|| expr.as_ref().and_then(|e| infer_var_type_from_body(e, var)))
        }
        IrExprKind::If { cond, then, else_ } =>
            infer_var_type_from_body(cond, var)
                .or_else(|| infer_var_type_from_body(then, var))
                .or_else(|| infer_var_type_from_body(else_, var)),
        IrExprKind::Match { subject, arms } =>
            infer_var_type_from_body(subject, var)
                .or_else(|| arms.iter().find_map(|a| infer_var_type_from_body(&a.body, var))),
        IrExprKind::ResultOk { expr }
        | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } =>
            infer_var_type_from_body(expr, var),
        _ => None,
    }
}

fn if_concrete(ty: &Ty) -> Option<Ty> {
    if !ty.has_unresolved_deep() { Some(ty.clone()) } else { None }
}

fn resolve_member_ty(object: &IrExpr, field: &almide_base::intern::Sym, vt: &VarTable, symbols: &SymbolTable) -> Option<Ty> {
    let obj_ty = effective_ty(object, vt);
    match &obj_ty {
        Ty::Record { fields } | Ty::OpenRecord { fields } => {
            fields.iter()
                .find(|(n, _)| n == field.as_str())
                .map(|(_, t)| t.clone())
                .filter(|t| !t.has_unresolved_deep())
        }
        Ty::Named(name, _) => {
            symbols.lookup_field(name.as_str(), field.as_str())
                .filter(|t| !t.has_unresolved_deep())
                .cloned()
        }
        _ => None,
    }
}

fn resolve_lambda_ty(params: &[(VarId, Ty)], body: &IrExpr) -> Option<Ty> {
    let fparams: Vec<Ty> = params.iter().map(|(_, t)| t.clone()).collect();
    if fparams.iter().any(Ty::has_unresolved_deep) || (body.ty).has_unresolved_deep() {
        return None;
    }
    Some(Ty::Fn { is_effect: false, 
        params: fparams,
        ret: Box::new(body.ty.clone()),
    })
}

fn resolve_index_access_ty(object: &IrExpr, vt: &VarTable) -> Option<Ty> {
    let obj_ty = effective_ty(object, vt);
    if obj_ty.has_unresolved_deep() {
    }
    if let Ty::Applied(_, args) = &obj_ty {
        args.first().cloned().filter(|t| !t.has_unresolved_deep())
    } else { None }
}

fn resolve_map_access_ty(object: &IrExpr, vt: &VarTable) -> Option<Ty> {
    let obj_ty = effective_ty(object, vt);
    if let Ty::Applied(_, args) = &obj_ty {
        args.get(1).cloned()
            .filter(|t| !t.has_unresolved_deep())
            .map(|v| Ty::Applied(
                almide_lang::types::constructor::TypeConstructorId::Option, vec![v].into(),
            ))
    } else { None }
}

fn resolve_node_ty(expr: &IrExpr, vt: &VarTable, symbols: &SymbolTable) -> Option<Ty> {
    resolve_node_ty_access(expr, vt, symbols)
        .or_else(|| resolve_node_ty_control(expr, vt))
        .or_else(|| resolve_node_ty_container(expr, vt, symbols))
}

fn resolve_node_ty_access(expr: &IrExpr, vt: &VarTable, symbols: &SymbolTable) -> Option<Ty> {
    match &expr.kind {
        IrExprKind::Var { id } => if_concrete(&vt.get(*id).ty),
        IrExprKind::EnvLoad { env_var, .. } => if_concrete(&vt.get(*env_var).ty),
        IrExprKind::TupleIndex { object, index } => {
            let obj_ty = effective_ty(object, vt);
            if let Ty::Tuple(elems) = &obj_ty {
                elems.get(*index).cloned().filter(|t| !t.has_unresolved_deep())
            } else { None }
        }
        IrExprKind::Member { object, field } => resolve_member_ty(object, field, vt, symbols),
        IrExprKind::IndexAccess { object, .. } => resolve_index_access_ty(object, vt),
        IrExprKind::MapAccess { object, .. } => resolve_map_access_ty(object, vt),
        IrExprKind::SpreadRecord { base, .. } => {
            let base_ty = effective_ty(base, vt);
            if !base_ty.has_unresolved_deep() { Some(base_ty) } else { None }
        }
        _ => None,
    }
}

fn resolve_node_ty_control(expr: &IrExpr, vt: &VarTable) -> Option<Ty> {
    match &expr.kind {
        IrExprKind::BinOp { op, left, right } => {
            op.result_ty().or_else(|| if_concrete(&left.ty).or_else(|| if_concrete(&right.ty)))
        }
        IrExprKind::UnOp { operand, .. } => if_concrete(&operand.ty),
        IrExprKind::Block { expr: Some(tail), .. } => if_concrete(&tail.ty),
        IrExprKind::If { then, else_, .. } => if_concrete(&then.ty).or_else(|| if_concrete(&else_.ty)),
        IrExprKind::Match { arms, .. } => {
            arms.iter().find_map(|arm| if_concrete(&arm.body.ty))
        }
        IrExprKind::Lambda { params, body, .. } => resolve_lambda_ty(params, body),
        IrExprKind::LitInt { .. } => Some(Ty::Int),
        IrExprKind::LitFloat { .. } => Some(Ty::Float),
        IrExprKind::LitBool { .. } => Some(Ty::Bool),
        IrExprKind::LitStr { .. } => Some(Ty::String),
        IrExprKind::Unit => Some(Ty::Unit),
        IrExprKind::StringInterp { .. } => Some(Ty::String),
        _ => {
            let _ = vt;
            None
        }
    }
}

fn resolve_node_ty_container(expr: &IrExpr, vt: &VarTable, symbols: &SymbolTable) -> Option<Ty> {
    match &expr.kind {
        IrExprKind::List { elements } => {
            elements.first()
                .and_then(|e| if_concrete(&e.ty))
                .map(|t| Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, vec![t].into()))
        }
        IrExprKind::Tuple { elements } => {
            let elem_tys: Vec<Ty> = elements.iter().map(|e| e.ty.clone()).collect();
            if elem_tys.iter().any(Ty::has_unresolved_deep) { None }
            else { Some(Ty::Tuple(elem_tys.into())) }
        }
        IrExprKind::OptionSome { expr } => if_concrete(&expr.ty)
            .map(|t| Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Option, vec![t].into())),
        IrExprKind::Clone { expr } => if_concrete(&expr.ty),
        IrExprKind::Deref { expr }
        | IrExprKind::BoxNew { expr }
        | IrExprKind::ToVec { expr }
        | IrExprKind::Borrow { expr, .. }
        => if_concrete(&expr.ty),
        IrExprKind::Range { .. } => Some(Ty::Applied(
            almide_lang::types::constructor::TypeConstructorId::List, vec![Ty::Int].into(),
        )),
        IrExprKind::ResultOk { expr } => if_concrete(&expr.ty)
            .map(|t| Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, vec![t, Ty::String].into())),
        IrExprKind::Call { target, args, .. } => resolve_call_ret_ty(target, args, vt, symbols),
        IrExprKind::RuntimeCall { symbol, args } => {
            let target = CallTarget::Named { name: *symbol };
            resolve_call_ret_ty(&target, args, vt, symbols)
        }
        _ => None,
    }
}
