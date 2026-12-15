fn lower_assert_aborts(ctx: &mut LowerCtx, callee: &ast::Expr, args: &[ast::Expr], span: Option<ast::Span>) -> Option<IrExpr> {
    if !ctx.in_test || args.len() != 2 {
        return None;
    }
    let ast::ExprKind::Member { field, .. } = &callee.kind else { return None };
    if field.as_str() != "assert_aborts" {
        return None;
    }
    let CallTarget::Module { module, .. } = lower_call_target(ctx, callee) else { return None };
    if module.as_str() != "testing" {
        return None;
    }
    let ast::ExprKind::Lambda { params, body } = &args[1].kind else { return None };
    if !params.is_empty() {
        return None;
    }
    let is_effect = true;
    let expected = lower_expr(ctx, &args[0]);
    ctx.in_test = false;
    ctx.push_scope();
    let site_body = super::expressions::lower_body(ctx, body);
    ctx.pop_scope();
    ctx.in_test = true;
    let site = ctx.abort_sites.len();
    ctx.abort_sites.push(is_effect);
    let kind = match site_body.ty {
        Ty::Unit => IrStmtKind::Expr { expr: site_body },
        ref ty => {
            let ty = ty.clone();
            let var = ctx.define_var("_", ty.clone(), Mutability::Let, span);
            if ty.is_result() {
                ctx.annotated_result_vars.insert(var);
            }
            IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: site_body }
        }
    };
    let stmt = IrStmt { kind, span: None };
    let site_body = ctx.mk(IrExprKind::Block { stmts: vec![stmt], expr: None }, Ty::Unit, span);
    ctx.synthesized_fns.push(abort_site_fn(sym(&almide_ir::abort_site_fn_name(site)), vec![], site_body, is_effect));
    let k = ctx.mk(IrExprKind::LitInt { value: site as i64 }, Ty::Int, span);
    let run = testing_call(ctx, "__abort_site_run", vec![k], Ty::list(Ty::String), span);
    let line = ctx.mk(IrExprKind::LitInt { value: span.map_or(0, |s| s.line as i64) }, Ty::Int, span);
    Some(testing_call(ctx, "__assert_aborts_check", vec![expected, run, line], Ty::Unit, span))
}

fn testing_call(ctx: &mut LowerCtx, func: &str, args: Vec<IrExpr>, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let def_id = ctx.def_map.get(&sym(&format!("testing.{func}"))).copied();
    let target = CallTarget::Module { module: sym("testing"), func: sym(func), def_id };
    ctx.mk(IrExprKind::Call { target, args, type_args: vec![] }, ty, span)
}

fn abort_site_fn(name: Sym, params: Vec<IrParam>, body: IrExpr, is_effect: bool) -> IrFunction {
    IrFunction {
        name,
        params,
        ret_ty: Ty::Unit,
        body,
        is_effect,
        is_test: false,
        generics: None,
        extern_attrs: vec![],
        export_attrs: vec![],
        attrs: vec![],
        visibility: IrVisibility::Public,
        doc: None,
        blank_lines_before: 0,
        def_id: None,
        module_origin: None,
        mutated_params: vec![], // fresh-fn: a lifted closure (no params) or the dispatcher's by-value Int
    }
}

pub(super) fn abort_site_dispatcher(ctx: &mut LowerCtx) -> Option<IrFunction> {
    if ctx.abort_sites.is_empty() {
        return None;
    }
    let param = ctx.var_table.alloc(sym("site"), Ty::Int, Mutability::Let, None);
    let unit = |ctx: &mut LowerCtx| ctx.mk(IrExprKind::Block { stmts: vec![], expr: None }, Ty::Unit, None);
    let mut chain = unit(ctx);
    for (k, is_effect) in ctx.abort_sites.clone().into_iter().enumerate().rev() {
        let call_ty = if is_effect { Ty::result(Ty::Unit, Ty::String) } else { Ty::Unit };
        let target = CallTarget::Named { name: sym(&almide_ir::abort_site_fn_name(k)) };
        let mut call = ctx.mk(IrExprKind::Call { target, args: vec![], type_args: vec![] }, call_ty, None);
        if is_effect {
            call = ctx.mk(IrExprKind::Try { expr: Box::new(call) }, Ty::Unit, None);
        }
        let stmt = IrStmt { kind: IrStmtKind::Expr { expr: call }, span: None };
        let run = ctx.mk(IrExprKind::Block { stmts: vec![stmt], expr: None }, Ty::Unit, None);
        let site = ctx.mk(IrExprKind::Var { id: param }, Ty::Int, None);
        let lit = ctx.mk(IrExprKind::LitInt { value: k as i64 }, Ty::Int, None);
        let cond = ctx.mk(IrExprKind::BinOp { op: BinOp::Eq, left: Box::new(site), right: Box::new(lit) }, Ty::Bool, None);
        chain = ctx.mk(IrExprKind::If { cond: Box::new(cond), then: Box::new(run), else_: Box::new(chain) }, Ty::Unit, None);
    }
    let param = IrParam {
        var: param,
        ty: Ty::Int,
        name: sym("site"),
        borrow: ParamBorrow::Own,
        is_mut: false,
        open_record: None,
        default: None,
        attrs: vec![],
    };
    Some(abort_site_fn(sym(almide_ir::ABORT_DISPATCH_FN), vec![param], chain, true))
}
