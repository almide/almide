struct RegionForm {
    val: &'static str,
    hit: &'static str,
    cut_text: &'static str,
}

fn lower_cut_region(ctx: &mut LowerCtx, expr: &ast::Expr, span: Option<ast::Span>) -> (IrExpr, IrExpr, RegionForm) {
    match &expr.kind {
        ast::ExprKind::FanTimeout { .. } => {
            let (call, verdict) = lower_fan_timeout_call(ctx, expr, span);
            (call, verdict, RegionForm { val: "__t_v", hit: "__t_hit2", cut_text: "fan.timeout: deadline exceeded" })
        }
        _ => {
            let (call, verdict) = lower_fan_bounded_call(ctx, expr, span);
            (call, verdict, RegionForm { val: "__b_v", hit: "__b_ex2", cut_text: "fan.bounded: budget exhausted" })
        }
    }
}

fn lower_region_or_else(ctx: &mut LowerCtx, expr: &ast::Expr, fallback: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let (call, verdict, form) = lower_cut_region(ctx, expr, span);
    if call.ty.is_result() {
        let result = region_result(ctx, call, verdict, form, ctx.expr_ty(expr), span);
        let mut fb = lower_expr(ctx, fallback);
        super::statements::coerce_literal_to_sized(&mut fb, &ty, ctx.env);
        return ctx.mk(IrExprKind::UnwrapOr { expr: Box::new(result), fallback: Box::new(fb) }, ty, span);
    }
    let body_ty = call.ty.clone();
    let fb_ir = lower_expr(ctx, fallback);
    let (stmts, was_cut, val) = open_region(ctx, call, verdict, &form, span);
    let tail = ctx.mk(IrExprKind::If { cond: Box::new(was_cut), then: Box::new(fb_ir), else_: Box::new(val) }, body_ty.clone(), span);
    ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, body_ty, span)
}

fn limit_outside(ctx: &mut LowerCtx, call: &mut IrExpr, span: Option<ast::Span>) -> Option<IrStmt> {
    let IrExprKind::Call { args, .. } = &mut call.kind else { return None };
    let limit = args.first_mut()?;
    if !runs_program_code(limit) {
        return None;
    }
    let ty = limit.ty.clone();
    let var = ctx.var_table.alloc(sym("__limit"), ty.clone(), Mutability::Let, span);
    let read = ctx.mk(IrExprKind::Var { id: var }, ty.clone(), span);
    let value = std::mem::replace(limit, read);
    Some(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span })
}

fn runs_program_code(e: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan(bool);
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 |= match &e.kind {
                IrExprKind::Unwrap { .. } => true,
                IrExprKind::Call { target, .. } => !matches!(target, CallTarget::Module { module, .. } if matches!(module.as_str(), "duration" | "compute")),
                _ => false,
            };
            walk_expr(self, e);
        }
    }
    let mut s = Scan(false);
    s.visit_expr(e);
    s.0
}

fn region_result(ctx: &mut LowerCtx, mut call: IrExpr, verdict: IrExpr, form: RegionForm, result_ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let limit = limit_outside(ctx, &mut call, span);
    let carries = call.ty.is_result();
    let (stmts, was_cut, val) = open_region(ctx, call, verdict, &form, span);
    let text = ctx.mk(IrExprKind::LitStr { value: form.cut_text.to_string() }, Ty::String, span);
    let err_arm = ctx.mk(IrExprKind::ResultErr { expr: Box::new(text) }, result_ty.clone(), span);
    let ok_arm = if carries { val } else { ctx.mk(IrExprKind::ResultOk { expr: Box::new(val) }, result_ty.clone(), span) };
    let tail = ctx.mk(IrExprKind::If { cond: Box::new(was_cut), then: Box::new(err_arm), else_: Box::new(ok_arm) }, result_ty.clone(), span);
    let full = ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, result_ty.clone(), span);
    let region = outline_ir_as_fn(ctx, full, "__almd_res", span);
    match limit {
        Some(bind) => ctx.mk(IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(region)) }, result_ty, span),
        None => region,
    }
}

fn min_result(
    ctx: &mut LowerCtx,
    (mut stmts, ok_var, val_var, arm_ty, slotted): (Vec<IrStmt>, VarId, VarId, Ty, bool),
    inputs: usize,
    result_ty: Ty,
    span: Option<ast::Span>,
) -> IrExpr {
    let outside = stmts.iter().take(inputs).any(|s| matches!(&s.kind, IrStmtKind::Bind { value, .. } if runs_program_code(value)));
    let inner = if outside { stmts.split_off(inputs) } else { std::mem::take(&mut stmts) };
    let won = ctx.mk(IrExprKind::BinOp {
        op: BinOp::Eq,
        left: Box::new(ctx.mk(IrExprKind::Var { id: ok_var }, Ty::Int, span)),
        right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
    }, Ty::Bool, span);
    let val = ctx.mk(IrExprKind::Var { id: val_var }, if slotted { result_ty.clone() } else { arm_ty }, span);
    let ok_arm = if slotted { val } else { ctx.mk(IrExprKind::ResultOk { expr: Box::new(val) }, result_ty.clone(), span) };
    let text = ctx.mk(IrExprKind::LitStr { value: "fan.min: no branch succeeded within budget".to_string() }, Ty::String, span);
    let err_arm = ctx.mk(IrExprKind::ResultErr { expr: Box::new(text) }, result_ty.clone(), span);
    let tail = ctx.mk(IrExprKind::If { cond: Box::new(won), then: Box::new(ok_arm), else_: Box::new(err_arm) }, result_ty.clone(), span);
    let full = ctx.mk(IrExprKind::Block { stmts: inner, expr: Some(Box::new(tail)) }, result_ty.clone(), span);
    let region = outline_ir_as_fn(ctx, full, "__almd_res", span);
    if stmts.is_empty() {
        return region;
    }
    ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(region)) }, result_ty, span)
}

fn open_region(ctx: &mut LowerCtx, call: IrExpr, verdict: IrExpr, form: &RegionForm, span: Option<ast::Span>) -> (Vec<IrStmt>, IrExpr, IrExpr) {
    let body_ty = call.ty.clone();
    let val_var = ctx.var_table.alloc(sym(form.val), body_ty.clone(), Mutability::Let, span);
    let hit_var = ctx.var_table.alloc(sym(form.hit), Ty::Int, Mutability::Let, span);
    let bind = |var, ty, value| IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span };
    let stmts = vec![bind(val_var, body_ty.clone(), call), bind(hit_var, Ty::Int, verdict)];
    let was_cut = ctx.mk(IrExprKind::BinOp {
        op: BinOp::Eq,
        left: Box::new(ctx.mk(IrExprKind::Var { id: hit_var }, Ty::Int, span)),
        right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
    }, Ty::Bool, span);
    let val = ctx.mk(IrExprKind::Var { id: val_var }, body_ty, span);
    (stmts, was_cut, val)
}

fn runs_effects(ctx: &LowerCtx, body: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Scan<'a>(&'a crate::types::TypeEnv, bool);
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            let declared = |name: almide_base::intern::Sym| self.0.functions.get(&name).is_some_and(|sig| sig.is_effect);
            self.1 |= match &e.kind {
                IrExprKind::Fan { .. } => true,
                IrExprKind::Call { target: CallTarget::Named { name }, .. } => {
                    let own = || self.0.self_module_name.is_some_and(|m| declared(sym(&format!("{m}.{name}"))));
                    declared(*name) || own() || name.as_str().starts_with("__almd_")
                }
                IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => match self.0.functions.get(&sym(&format!("{module}.{func}"))) {
                    Some(sig) => sig.is_effect,
                    None => crate::stdlib::lookup_sig(module.as_str(), func.as_str()).is_none_or(|sig| sig.is_effect),
                },
                IrExprKind::Call { target: CallTarget::Computed { callee }, .. } => matches!(callee.ty, Ty::Fn { is_effect: true, .. }),
                _ => false,
            };
            walk_expr(self, e);
        }
    }
    let mut s = Scan(ctx.env, false);
    s.visit_expr(body);
    s.1
}

fn with_unit_tail(ctx: &mut LowerCtx, body: IrExpr, span: Option<ast::Span>) -> IrExpr {
    match body.kind {
        IrExprKind::Block { stmts, expr: None } if body.ty == Ty::Unit => {
            let unit = ctx.mk(IrExprKind::Unit, Ty::Unit, span);
            IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(unit)) }, ..body }
        }
        _ => body,
    }
}

fn region_body(ctx: &mut LowerCtx, body: IrExpr, span: Option<ast::Span>) -> IrExpr {
    let effects = runs_effects(ctx, &body);
    let typed_err = body.ty.result_err_ty().is_some_and(|e| e != Ty::String);
    if !effects && bang_channel_in_scope(&body).is_none() && !typed_err {
        return body;
    }
    let mut body = with_unit_tail(ctx, body, span);
    convert_option_unwraps_to_result(ctx, &mut body);
    if typed_err {
        let ok = body.ty.result_ok_ty().unwrap_or(Ty::Unknown);
        body = ctx.mk(IrExprKind::Unwrap { expr: Box::new(body) }, ok, span);
    }
    if !body.ty.is_result() {
        body = crate::lower::wrap_fallible_value_tail(body, &Ty::String);
    }
    let call = outline_ir_as_fn(ctx, body, almide_ir::runtime_use::REGION_BODY_PREFIX, span);
    if let Some(f) = ctx.synthesized_fns.last_mut() {
        f.is_effect = effects;
    }
    call
}
