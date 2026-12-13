fn call_matches_path(expr: &ast::Expr, path: &[Sym]) -> bool {
    let ast::ExprKind::Call { callee, .. } = &expr.kind else { return false };
    match path.len() {
        1 => matches!(&callee.kind, ast::ExprKind::Ident { name } if *name == path[0]),
        2 => matches!(&callee.kind, ast::ExprKind::Member { object, field, .. }
            if matches!(&object.kind, ast::ExprKind::Ident { name } if *name == path[0]) && *field == path[1]),
        _ => false,
    }
}

fn rewrite_call_callee(expr: &mut ast::Expr, override_name: &str) {
    if let ast::ExprKind::Call { args, named_args, .. } = &mut expr.kind {
        let new_callee = ast::Expr::new(ast::ExprId(0), None, ast::ExprKind::Ident { name: sym(override_name) });
        expr.kind = ast::ExprKind::Call {
            callee: Box::new(new_callee),
            args: std::mem::take(args),
            named_args: std::mem::take(named_args),
            type_args: None,
        };
    }
}

fn rewrite_calls_in_expr(expr: &mut ast::Expr, path: &[Sym], override_name: &str) {
    if call_matches_path(expr, path) {
        rewrite_call_callee(expr, override_name);
        return;
    }
    ast::visit_expr_mut(expr, &mut |e| {
        if call_matches_path(e, path) { rewrite_call_callee(e, override_name); }
    });
}

fn lower_where_bind(ctx: &mut LowerCtx, bind_name: &Sym, value: &ast::Expr) -> IrStmt {
    let mut ir_val = lower_expr(ctx, value);
    let fn_ty = ir_val.ty.clone();
    if let (IrExprKind::Lambda { params: ir_params, .. }, Ty::Fn { params: ptys, .. }) =
        (&mut ir_val.kind, &fn_ty)
    {
        for ((var_id, var_ty), concrete) in ir_params.iter_mut().zip(ptys.iter()) {
            if matches!(var_ty, Ty::Unknown)
                && !matches!(concrete, Ty::Unknown | Ty::TypeVar(_))
            {
                *var_ty = concrete.clone();
                ctx.var_table.entries[var_id.0 as usize].ty = concrete.clone();
            }
        }
    }
    let ty = ir_val.ty.clone();
    let var = ctx.define_var(bind_name.as_str(), ty.clone(), Mutability::Let, None);
    IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: ir_val }, span: None }
}

fn lower_where_override(ctx: &mut LowerCtx, path: &[Sym], value: &ast::Expr, stmts: &mut Vec<IrStmt>, overrides: &mut Vec<(Vec<Sym>, String)>) {
    let override_name = where_override_name(path);
    let ir_val = lower_expr(ctx, value);
    let ty = ir_val.ty.clone();
    let var = ctx.define_var(&override_name, ty.clone(), Mutability::Let, None);
    stmts.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: ir_val }, span: None });
    overrides.push((path.to_vec(), override_name));
}

fn lower_where_call_response(ctx: &mut LowerCtx, target: &[Sym], params: &[ast::Pattern], response: &ast::Expr, stmts: &mut Vec<IrStmt>, overrides: &mut Vec<(Vec<Sym>, String)>) {
    let override_name = where_override_name(target);
    let lambda_params: Vec<ast::LambdaParam> = params.iter().enumerate().map(|(i, pat)| {
        let pname = match pat {
            ast::Pattern::Ident { name } => name.as_str().to_string(),
            _ => format!("_arg{}", i),
        };
        ast::LambdaParam { name: sym(&pname), tuple_names: None, ty: None }
    }).collect();
    let lambda = ast::Expr::new(ast::ExprId(0), None, ast::ExprKind::Lambda {
        params: lambda_params, body: Box::new(response.clone()),
    });
    let mut ir_val = lower_expr(ctx, &lambda);
    let original_fn_ty = resolve_target_fn_type(ctx, target);
    let sig_param_tys: Vec<Ty> = match &original_fn_ty {
        Some(Ty::Fn { params: ptys, .. }) => ptys.iter().map(erase_typevars).collect(),
        _ => params.iter().map(|_| Ty::Unknown).collect(),
    };
    let sig_ret_ty = match &original_fn_ty {
        Some(Ty::Fn { ret, .. }) => erase_typevars(ret),
        _ => Ty::Unknown,
    };
    if let IrExprKind::Lambda { params: ir_params, body, .. } = &mut ir_val.kind {
        for (i, (var_id, var_ty)) in ir_params.iter_mut().enumerate() {
            if let Some(concrete) = sig_param_tys.get(i) {
                if !matches!(concrete, Ty::Unknown) {
                    *var_ty = concrete.clone();
                    ctx.var_table.entries[var_id.0 as usize].ty = concrete.clone();
                }
            }
        }
        if matches!(body.ty, Ty::Unknown) && !matches!(sig_ret_ty, Ty::Unknown) {
            body.ty = sig_ret_ty.clone();
        }
    }
    let ty = Ty::Fn { is_effect: false, params: sig_param_tys, ret: Box::new(sig_ret_ty) };
    ir_val.ty = ty.clone();
    let var = ctx.define_var(&override_name, ty.clone(), Mutability::Let, None);
    ctx.var_table.entries[var.0 as usize].ty = ty.clone();
    stmts.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: ir_val }, span: None });
    overrides.push((target.to_vec(), override_name));
}

fn resolve_target_fn_type(ctx: &LowerCtx, target: &[Sym]) -> Option<Ty> {
    let name = if target.len() == 1 {
        target[0]
    } else {
        sym(&target.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("."))
    };
    if let Some(var_id) = ctx.lookup_var(name.as_str()) {
        let ty = &ctx.var_table.get(var_id).ty;
        if matches!(ty, Ty::Fn { .. }) { return Some(ty.clone()); }
    }
    if let Some(sig) = ctx.env.functions.get(&name) {
        return Some(Ty::Fn { is_effect: false , params: sig.params.iter().map(|(_, t)| t.clone()).collect(), ret: Box::new(sig.ret.clone()) });
    }
    if target.len() == 2 {
        let qual = sym(&format!("{}.{}", target[0], target[1]));
        if let Some(sig) = ctx.env.functions.get(&qual) {
            return Some(Ty::Fn { is_effect: false , params: sig.params.iter().map(|(_, t)| t.clone()).collect(), ret: Box::new(sig.ret.clone()) });
        }
    }
    None
}

fn erase_typevars(ty: &Ty) -> Ty {
    match ty {
        Ty::TypeVar(_) => Ty::Unknown,
        Ty::Fn { is_effect: _, params, ret } => Ty::Fn { is_effect: false, 
            params: params.iter().map(erase_typevars).collect(),
            ret: Box::new(erase_typevars(ret)),
        },
        Ty::Applied(tc, args) => Ty::Applied(tc.clone(), args.iter().map(erase_typevars).collect()),
        other => other.clone(),
    }
}

fn where_override_name(path: &[Sym]) -> String {
    format!("__where_{}", path.iter().map(|s| s.as_str()).collect::<Vec<_>>().join("_"))
}

/// `(IR fn name, label)` of every test fn `prog` lowers to, in the order
/// lowering emits them: one per `test`, or one per `where` case
/// (`"<test> / <case>"`) when it has cases. THE one enumeration — lowering
/// names its test fns from it and the native report maps libtest's names back
/// to labels from it (#3488), so the two cannot disagree on an ordinal.
pub fn test_fn_names(prog: &ast::Program) -> Vec<(String, String)> {
    let labels = prog.decls.iter().flat_map(|d| match d {
        ast::Decl::Test { name, where_clauses, .. } => {
            let cases: Vec<String> = where_clauses
                .iter()
                .filter_map(|wc| match wc {
                    ast::TestWhere::Case { name: case, .. } => Some(format!("{} / {}", name, case)),
                    _ => None,
                })
                .collect();
            if cases.is_empty() { vec![name.to_string()] } else { cases }
        }
        _ => Vec::new(),
    });
    labels.enumerate().map(|(k, label)| (almide_ir::test_fn_name(k, &label), label)).collect()
}

fn lower_test_with_where(ctx: &mut LowerCtx, ir_name: &str, body: &ast::Expr, where_clauses: &[ast::TestWhere]) -> IrFunction {
    ctx.push_scope();
    let mut stmts: Vec<IrStmt> = Vec::new();
    let mut overrides: Vec<(Vec<Sym>, String)> = Vec::new();
    for wc in where_clauses {
        match wc {
            ast::TestWhere::Bind { name: bind_name, value } =>
                stmts.push(lower_where_bind(ctx, bind_name, value)),
            ast::TestWhere::Override { path, value } =>
                lower_where_override(ctx, path, value, &mut stmts, &mut overrides),
            ast::TestWhere::CallResponse { target, params, response } =>
                lower_where_call_response(ctx, target, params, response, &mut stmts, &mut overrides),
            ast::TestWhere::Case { .. } => {}
        }
    }
    let mut body_rewritten = body.clone();
    for (path, override_name) in &overrides {
        rewrite_calls_in_expr(&mut body_rewritten, path, override_name);
    }
    ctx.in_test = true;
    let ir_body = expressions::lower_body(ctx, &body_rewritten);
    ctx.in_test = false;
    let final_body = if stmts.is_empty() {
        ir_body
    } else {
        let ty = ir_body.ty.clone();
        let span = ir_body.span;
        IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(ir_body)) }, ty, span, def_id: None }
    };
    ctx.pop_scope();
    IrFunction {
        name: sym(ir_name),
        params: vec![], ret_ty: Ty::Unit, body: final_body,
        is_effect: true, is_test: true,
        generics: None, extern_attrs: vec![], export_attrs: vec![], attrs: vec![],
        visibility: IrVisibility::Public,
        doc: None, blank_lines_before: 0,
        def_id: None,
        mutated_params: vec![], module_origin: None, // fresh-fn: synthesized test driver, zero params
    }
}
