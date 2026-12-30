use almide_ir::runtime_use::{race_prim, RACE_ARM_PREFIX};

const NOBODY_WON: &str = "fan.min: no branch succeeded within budget";

fn is_real_time(ctx: &LowerCtx, clock: &ast::Expr) -> bool {
    matches!(ctx.expr_ty(clock), Ty::Named(n, _) if n.as_str() == "Duration")
}

struct First {
    span: Option<ast::Span>,
    result: Ty,
}

impl First {
    fn int(&self, ctx: &LowerCtx, value: i64) -> IrExpr {
        ctx.mk(IrExprKind::LitInt { value }, Ty::Int, self.span)
    }

    fn var(&self, ctx: &LowerCtx, id: VarId, ty: &Ty) -> IrExpr {
        ctx.mk(IrExprKind::Var { id }, ty.clone(), self.span)
    }

    fn prim(&self, ctx: &LowerCtx, name: &str, args: Vec<IrExpr>) -> IrExpr {
        ctx.mk(IrExprKind::RuntimeCall { symbol: sym(&race_prim(name)), args }, Ty::Int, self.span)
    }

    fn bind(&self, ctx: &mut LowerCtx, name: &str, value: IrExpr) -> (VarId, IrStmt) {
        let ty = value.ty.clone();
        let var = ctx.var_table.alloc(sym(name), ty.clone(), Mutability::Let, self.span);
        (var, IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span: self.span })
    }

    fn block(&self, ctx: &LowerCtx, stmts: Vec<IrStmt>, tail: IrExpr) -> IrExpr {
        let ty = tail.ty.clone();
        ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, ty, self.span)
    }

    fn when(&self, ctx: &LowerCtx, var: VarId, is: i64, then: IrExpr, else_: IrExpr) -> IrExpr {
        let cond = ctx.mk(IrExprKind::BinOp {
            op: BinOp::Eq,
            left: Box::new(self.var(ctx, var, &Ty::Int)),
            right: Box::new(self.int(ctx, is)),
        }, Ty::Bool, self.span);
        let ty = then.ty.clone();
        ctx.mk(IrExprKind::If { cond: Box::new(cond), then: Box::new(then), else_: Box::new(else_) }, ty, self.span)
    }

    fn lost(&self, ctx: &LowerCtx) -> IrExpr {
        let text = ctx.mk(IrExprKind::LitStr { value: NOBODY_WON.to_string() }, Ty::String, self.span);
        ctx.mk(IrExprKind::ResultErr { expr: Box::new(text) }, self.result.clone(), self.span)
    }

    fn arm(&self, ctx: &mut LowerCtx, race: VarId, index: IrExpr, body: IrExpr) -> IrExpr {
        let body = region_body(ctx, body, self.span);
        let race_ir = self.var(ctx, race, &Ty::Int);
        let region = outline_metered_arm_ir(ctx, race_ir, body, self.span, &race_prim("enter"), &race_prim("exit"));
        let (at, at_st) = self.bind(ctx, "__first_at", index);
        let who = |ctx: &LowerCtx| vec![self.var(ctx, race, &Ty::Int), self.var(ctx, at, &Ty::Int)];
        let may_start = self.prim(ctx, "go", who(ctx));
        let (go, go_st) = self.bind(ctx, "__first_go", may_start);

        let got_ty = region.ty.clone();
        let (got, got_st) = self.bind(ctx, "__first_got", region);
        let was_cut = ctx.mk(IrExprKind::RuntimeCall { symbol: sym("almide_rt_prim_timeout_hit"), args: Vec::new() }, Ty::Int, self.span);
        let (cut, cut_st) = self.bind(ctx, "__first_cut", was_cut);
        let succeeded = if got_ty.is_result() { self.is_ok(ctx, got, &got_ty) } else { self.int(ctx, 1) };
        let (ok, ok_st) = self.bind(ctx, "__first_ok", succeeded);
        let mut claim = who(ctx);
        claim.push(self.var(ctx, ok, &Ty::Int));
        let claimed = self.prim(ctx, "claim", claim);
        let (won, won_st) = self.bind(ctx, "__first_won", claimed);
        let value = self.var(ctx, got, &got_ty);
        let value = if got_ty.is_result() {
            value
        } else {
            ctx.mk(IrExprKind::ResultOk { expr: Box::new(value) }, self.result.clone(), self.span)
        };
        let decided = self.when(ctx, won, 1, value, self.lost(ctx));
        let finished = self.block(ctx, vec![ok_st, won_st], decided);
        let landed = self.when(ctx, cut, 1, self.lost(ctx), finished);
        let ran = self.block(ctx, vec![got_st, cut_st], landed);
        let tail = self.when(ctx, go, 1, ran, self.lost(ctx));
        let whole = self.block(ctx, vec![at_st, go_st], tail);
        outline_ir_as_fn(ctx, whole, RACE_ARM_PREFIX, self.span)
    }

    fn is_ok(&self, ctx: &LowerCtx, got: VarId, ty: &Ty) -> IrExpr {
        let any = || Box::new(IrPattern::Wildcard);
        let arms = vec![
            IrMatchArm { pattern: IrPattern::Ok { inner: any() }, guard: None, body: self.int(ctx, 1) },
            IrMatchArm { pattern: IrPattern::Err { inner: any() }, guard: None, body: self.int(ctx, 0) },
        ];
        ctx.mk(IrExprKind::Match { subject: Box::new(self.var(ctx, got, ty)), arms }, Ty::Int, self.span)
    }

    fn blocks(&self, ctx: &mut LowerCtx, race: VarId, arms: &[ast::Expr]) -> (Vec<IrStmt>, IrExpr) {
        let calls: Vec<IrExpr> = arms.iter().enumerate().map(|(i, a)| {
            let body = lower_body(ctx, a);
            let index = self.int(ctx, i as i64);
            self.arm(ctx, race, index, body)
        }).collect();
        let count = calls.len();
        let ran = match <[IrExpr; 1]>::try_from(calls) {
            Ok([only]) => only,
            Err(calls) => {
                let ty = Ty::Tuple(vec![self.result.clone(); count].into());
                let tuple = ctx.mk(IrExprKind::Tuple { elements: calls }, ty.clone(), self.span);
                ctx.mk(IrExprKind::Fan { exprs: vec![tuple] }, ty, self.span)
            }
        };
        let ran_ty = ran.ty.clone();
        let (all, all_st) = self.bind(ctx, "__first_all", ran);
        let (won, won_st) = self.close(ctx, race);
        let mut picked = self.lost(ctx);
        for i in (0..count).rev() {
            let all = self.var(ctx, all, &ran_ty);
            let value = if count == 1 {
                all
            } else {
                ctx.mk(IrExprKind::TupleIndex { object: Box::new(all), index: i }, self.result.clone(), self.span)
            };
            picked = self.when(ctx, won, i as i64, value, picked);
        }
        (vec![all_st, won_st], picked)
    }

    fn close(&self, ctx: &mut LowerCtx, race: VarId) -> (VarId, IrStmt) {
        let args = vec![self.var(ctx, race, &Ty::Int)];
        let who = self.prim(ctx, "close", args);
        self.bind(ctx, "__first_won", who)
    }

    fn elements(&self, ctx: &mut LowerCtx, race: VarId, list: IrExpr, mapper: &ast::Expr) -> (Vec<IrStmt>, IrExpr) {
        let ast::ExprKind::Lambda { params, body } = &mapper.kind else {
            unreachable!("FanRaceMap mapper is parser-gated to a 1-param lambda")
        };
        let module = |ctx: &LowerCtx, module: &str, func: &str, args: Vec<IrExpr>, ty: Ty| {
            let target = CallTarget::Module { module: sym(module), func: sym(func), def_id: None };
            ctx.mk(IrExprKind::Call { target, args, type_args: Vec::new() }, ty, self.span)
        };
        let elem = match &list.ty {
            Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => a[0].clone(),
            _ => Ty::Unknown,
        };
        let pair = Ty::Tuple(vec![Ty::Int, elem.clone()].into());
        let numbered = module(ctx, "list", "enumerate", vec![list], Ty::list(pair.clone()));

        ctx.push_scope();
        let x = ctx.define_var(&params[0].name, elem.clone(), Mutability::Let, self.span);
        let body = lower_body(ctx, body);
        ctx.pop_scope();
        let p = ctx.var_table.alloc(sym("__first_p"), pair.clone(), Mutability::Let, self.span);
        let part = |ctx: &LowerCtx, index: usize, ty: &Ty| {
            ctx.mk(IrExprKind::TupleIndex { object: Box::new(self.var(ctx, p, &pair)), index }, ty.clone(), self.span)
        };
        let index = part(ctx, 0, &Ty::Int);
        let at = ctx.var_table.alloc(sym("__first_i"), Ty::Int, Mutability::Let, self.span);
        let let_ = |var, ty: &Ty, value| IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value }, span: self.span };
        let binds = vec![let_(at, &Ty::Int, index), let_(x, &elem, part(ctx, 1, &elem))];
        let at = self.var(ctx, at, &Ty::Int);
        let call = self.arm(ctx, race, at, body);
        let carried = Ty::result(self.result.clone(), Ty::String);
        let kept = ctx.mk(IrExprKind::ResultOk { expr: Box::new(call) }, carried.clone(), self.span);
        let each = self.block(ctx, binds, kept);
        let lambda_ty = Ty::Fn { params: vec![pair.clone()], ret: Box::new(carried), is_effect: false };
        let lambda_id = Some(ctx.next_lambda_id());
        let lambda = ctx.mk(IrExprKind::Lambda { params: vec![(p, pair)], body: Box::new(each), lambda_id }, lambda_ty, self.span);

        let all_ty = Ty::list(self.result.clone());
        let mapped = module(ctx, "fan", "map", vec![numbered, lambda], Ty::result(all_ty.clone(), Ty::String));
        let none = ctx.mk(IrExprKind::List { elements: Vec::new() }, all_ty, self.span);
        let all_ty = none.ty.clone();
        let mapped = ctx.mk(IrExprKind::UnwrapOr { expr: Box::new(mapped), fallback: Box::new(none) }, all_ty.clone(), self.span);
        let (all, all_st) = self.bind(ctx, "__first_all", mapped);
        let (won, won_st) = self.close(ctx, race);
        let found_ty = Ty::option(self.result.clone());
        let args = vec![self.var(ctx, all, &all_ty), self.var(ctx, won, &Ty::Int)];
        let found = module(ctx, "list", "get", args, found_ty);
        let picked = ctx.mk(IrExprKind::UnwrapOr { expr: Box::new(found), fallback: Box::new(self.lost(ctx)) }, self.result.clone(), self.span);
        (vec![all_st, won_st], picked)
    }
}

fn lower_first_to_succeed(ctx: &mut LowerCtx, expr: &ast::Expr, result: Ty, span: Option<ast::Span>) -> IrExpr {
    let form = First { span, result };
    let (clock, list) = match &expr.kind {
        ast::ExprKind::FanRace { budget: Some(b), .. } => (b, None),
        ast::ExprKind::FanRaceMap { budget: Some(b), list, .. } => (b, Some(list)),
        _ => unreachable!("only fan.min over a duration takes the first arm to succeed"),
    };
    let limit = lower_expr(ctx, clock);
    let (limit, limit_st) = form.bind(ctx, "__first_limit", limit);
    let list = list.map(|l| {
        let l = lower_expr(ctx, l);
        let ty = l.ty.clone();
        let (var, st) = form.bind(ctx, "__first_xs", l);
        (form.var(ctx, var, &ty), st)
    });
    let limit = form.var(ctx, limit, &Ty::Int);
    let opened = form.prim(ctx, "open", vec![limit]);
    let (race, race_st) = form.bind(ctx, "__first_race", opened);
    let mut outside = vec![limit_st];
    let (stmts, picked) = match (&expr.kind, list) {
        (ast::ExprKind::FanRaceMap { mapper, .. }, Some((list, st))) => {
            outside.push(st);
            form.elements(ctx, race, list, mapper)
        }
        (ast::ExprKind::FanRace { arms, .. }, _) => form.blocks(ctx, race, arms),
        _ => unreachable!("only fan.min over a duration takes the first arm to succeed"),
    };
    let stmts = std::iter::once(race_st).chain(stmts).collect();
    let whole = form.block(ctx, stmts, picked);
    let region = outline_ir_as_fn(ctx, whole, "__almd_res", span);
    form.block(ctx, outside, region)
}
