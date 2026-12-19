fn lower_loop_body_stmts(ctx: &mut LowerCtx, body: &[ast::Stmt]) -> Vec<IrStmt> {
    let Some(i) = body.iter().position(leaves_by_guard_let) else {
        let out: Vec<IrStmt> = body.iter().map(|s| lower_stmt(ctx, s)).collect();
        return super::span_cut::hoist_cut_preludes(ctx, out);
    };
    let out: Vec<IrStmt> = body[..i].iter().map(|s| lower_stmt(ctx, s)).collect();
    let mut out = super::span_cut::hoist_cut_preludes(ctx, out);
    let rest = lower_block_body_in(ctx, &body[i..], None, &Ty::Unit, None, BlockPos::LoopBody, None);
    out.push(IrStmt { kind: IrStmtKind::Expr { expr: rest }, span: None });
    out
}

#[derive(Clone, Copy)]
pub(super) struct At {
    pub(super) stmt: bool,
    pub(super) tail: bool,
}

fn lower_branch(ctx: &mut LowerCtx, e: &ast::Expr, at: At) -> IrExpr {
    ctx.stmt_pos = at.stmt;
    ctx.tail_pos = at.tail;
    lower_expr(ctx, e)
}

#[derive(Clone, Copy, PartialEq)]
enum BlockPos {
    Value,
    Nested,
    Stmt,
    LoopBody,
}

impl BlockPos {
    fn of(at: At) -> BlockPos {
        match at {
            At { stmt: true, .. } => BlockPos::Stmt,
            At { tail: true, .. } => BlockPos::Value,
            _ => BlockPos::Nested,
        }
    }

    fn tail_at(self) -> At {
        At { stmt: matches!(self, BlockPos::Stmt | BlockPos::LoopBody), tail: self == BlockPos::Value }
    }

    fn leaves_by_channel(self, alt: &IrExpr, ty: &Ty, loop_control: bool) -> bool {
        let raise_leaf = matches!(alt.kind, IrExprKind::ResultErr { .. });
        let by_guard = match self {
            BlockPos::LoopBody => true,
            BlockPos::Stmt => !raise_leaf,
            BlockPos::Value => !raise_leaf && alt.ty != Ty::Unit && !yields_only_ok(alt),
            BlockPos::Nested => alt.ty != Ty::Never,
        };
        by_guard && !loop_control && (*ty == Ty::Unit || self == BlockPos::Nested)
    }
}

#[derive(Clone, Copy)]
enum Sink<'a> {
    Bind(Option<&'a ast::TypeExpr>, Mutability),
    Assign,
}

type OpenedBind<'a> = (&'a str, Sink<'a>, &'a [ast::Stmt], &'a ast::Expr);

fn opened_bind(s: &ast::Stmt) -> Option<OpenedBind<'_>> {
    let (name, sink, value) = match s {
        ast::Stmt::Let { name, ty, value, .. } => (name, Sink::Bind(ty.as_ref(), Mutability::Let), value),
        ast::Stmt::Var { name, ty, value, .. } => (name, Sink::Bind(ty.as_ref(), Mutability::Var), value),
        ast::Stmt::Assign { name, value, .. } => (name, Sink::Assign, value),
        _ => return None,
    };
    let ast::ExprKind::Block { stmts, expr: Some(tail), .. } = &value.kind else { return None };
    stmts.iter().any(leaves_by_guard_let).then_some((name.as_str(), sink, stmts.as_slice(), &**tail))
}

fn leaves_by_guard_let(s: &ast::Stmt) -> bool {
    matches!(s, ast::Stmt::GuardLet { .. }) || opened_bind(s).is_some()
}

struct Cont<'a> {
    name: &'a str,
    sink: Sink<'a>,
    bind_span: Option<ast::Span>,
    depth: usize,
    stmts: &'a [ast::Stmt],
    tail: Option<&'a ast::Expr>,
    ty: &'a Ty,
    span: Option<ast::Span>,
    pos: BlockPos,
    outer: Option<&'a Cont<'a>>,
}

impl Cont<'_> {
    fn root(&self) -> (&Ty, BlockPos) {
        match self.outer {
            Some(o) => o.root(),
            None => (self.ty, self.pos),
        }
    }
}

fn seq_block(ctx: &mut LowerCtx, mut stmts: Vec<IrStmt>, tail: IrExpr, ty: &Ty, span: Option<ast::Span>) -> IrExpr {
    match tail.kind {
        IrExprKind::Block { stmts: more, expr } => {
            stmts.extend(more);
            ctx.mk(IrExprKind::Block { stmts, expr }, ty.clone(), span)
        }
        _ => ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, ty.clone(), span),
    }
}

fn lower_block_body_in(
    ctx: &mut LowerCtx,
    stmts: &[ast::Stmt],
    tail: Option<&ast::Expr>,
    ty: &Ty,
    span: Option<ast::Span>,
    pos: BlockPos,
    cont: Option<&Cont<'_>>,
) -> IrExpr {
    let (inner_ty, inner_pos) = (ty, pos);
    let (ty, pos) = cont.map_or((ty, pos), |c| c.root());
    let Some(i) = stmts.iter().position(leaves_by_guard_let) else {
        let ir_stmts: Vec<IrStmt> = stmts.iter().map(|s| lower_stmt(ctx, s)).collect();
        let mut ir_stmts = super::span_cut::hoist_cut_preludes(ctx, ir_stmts);
        let Some(c) = cont else {
            let ir_expr = tail.map(|e| Box::new(lower_branch(ctx, e, pos.tail_at())));
            return ctx.mk(IrExprKind::Block { stmts: ir_stmts, expr: ir_expr }, ty.clone(), span);
        };
        let value = match tail {
            Some(e) => lower_expr(ctx, e),
            None => ctx.mk(IrExprKind::Unit, Ty::Unit, None),
        };
        let hidden = ctx.scopes.split_off(c.depth);
        let kind = match c.sink {
            Sink::Bind(annot, mutability) => super::statements::bind_lowered(ctx, c.name, annot, value, mutability, c.bind_span),
            Sink::Assign => super::statements::assign_lowered(ctx, c.name, value, c.bind_span),
        };
        ir_stmts.push(IrStmt { kind, span: c.bind_span });
        let rest = lower_block_body_in(ctx, c.stmts, c.tail, c.ty, c.span, c.pos, c.outer);
        ctx.scopes.extend(hidden);
        return seq_block(ctx, ir_stmts, rest, ty, span);
    };
    if let Some((name, sink, b_stmts, b_tail)) = opened_bind(&stmts[i]) {
        let pre: Vec<IrStmt> = stmts[..i].iter().map(|s| lower_stmt(ctx, s)).collect();
        let pre = super::span_cut::hoist_cut_preludes(ctx, pre);
        let opened = Cont {
            name,
            sink,
            bind_span: super::statements::stmt_span(&stmts[i]),
            depth: ctx.scopes.len(),
            stmts: &stmts[i + 1..],
            tail,
            ty: inner_ty,
            span,
            pos: inner_pos,
            outer: cont,
        };
        ctx.push_scope();
        let body = lower_block_body_in(ctx, b_stmts, Some(b_tail), inner_ty, span, inner_pos, Some(&opened));
        ctx.pop_scope();
        return seq_block(ctx, pre, body, ty, span);
    }
    {
        let pre: Vec<IrStmt> = stmts[..i].iter().map(|s| lower_stmt(ctx, s)).collect();
        let pre = super::span_cut::hoist_cut_preludes(ctx, pre);
        let (name, scrutinee, else_, mutable, fail) = match &stmts[i] {
            ast::Stmt::GuardLet { name, scrutinee, else_, mutable, fail, .. } => (*name, scrutinee, else_, *mutable, fail),
            _ => unreachable!(),
        };
        let s = lower_expr(ctx, scrutinee);
        let subject_ty = if let IrExprKind::Var { id } = &s.kind {
            let vt_ty = &ctx.var_table.get(*id).ty;
            if matches!(vt_ty, Ty::Applied(_, _)) && !matches!(&s.ty, Ty::Applied(_, _)) {
                vt_ty.clone()
            } else {
                s.ty.clone()
            }
        } else {
            s.ty.clone()
        };
        let s = if subject_ty != s.ty { IrExpr { ty: subject_ty.clone(), ..s } } else { s };
        let arm_name = if mutable { sym(&format!("__guard_var_{name}")) } else { name };
        let inner = ast::Pattern::Ident { name: arm_name };
        let bind_pat = match &subject_ty {
            Ty::Applied(TypeConstructorId::Result, _) => {
                ast::Pattern::Ok { inner: Box::new(inner) }
            }
            _ => ast::Pattern::Some { inner: Box::new(inner) },
        };
        ctx.push_scope();
        let pat1 = lower_pattern(ctx, &bind_pat, &subject_ty);
        let rest = if mutable {
            lower_guard_var_rest(ctx, name, arm_name, &pat1, &stmts[i + 1..], tail, inner_ty, span, inner_pos, cont)
        } else {
            lower_block_body_in(ctx, &stmts[i + 1..], tail, inner_ty, span, inner_pos, cont)
        };
        ctx.pop_scope();
        let arm1 = IrMatchArm { pattern: pat1, guard: None, body: rest };
        ctx.push_scope();
        let fail_pat = match fail {
            Some(ast::Pattern::Err { inner }) if !matches!(**inner, ast::Pattern::Wildcard) => {
                ast::Pattern::Err { inner: inner.clone() }
            }
            _ => ast::Pattern::Wildcard,
        };
        let pat2 = lower_pattern(ctx, &fail_pat, &subject_ty);
        let mut alt = lower_expr(ctx, else_);
        ctx.pop_scope();
        let alt_is_loop_control = |e: &IrExpr| -> bool {
            matches!(&e.kind, IrExprKind::Break | IrExprKind::Continue)
                || matches!(&e.kind, IrExprKind::Block { stmts, expr: None }
                    if stmts.len() == 1
                        && matches!(&stmts[0].kind, IrStmtKind::Expr { expr }
                            if matches!(&expr.kind, IrExprKind::Break | IrExprKind::Continue)))
        };
        if pos == BlockPos::LoopBody && alt_is_loop_control(&alt) {
            if let IrExprKind::Block { stmts, expr: None } = &alt.kind {
                if let Some(IrStmtKind::Expr { expr }) = stmts.first().map(|s| &s.kind) {
                    alt = expr.clone();
                }
            }
        }
        if pos.leaves_by_channel(&alt, ty, alt_is_loop_control(&alt)) {
            alt = guard_channel_arm(ctx, alt, ty);
        }
        let arm2 = IrMatchArm { pattern: pat2, guard: None, body: alt };
        let match_expr =
            ctx.mk(IrExprKind::Match { subject: Box::new(s), arms: vec![arm1, arm2] }, ty.clone(), span);
        ctx.mk(IrExprKind::Block { stmts: pre, expr: Some(Box::new(match_expr)) }, ty.clone(), span)
    }
}

fn guard_channel_arm(ctx: &mut LowerCtx, alt: IrExpr, ty: &Ty) -> IrExpr {
    let guard_stmt = IrStmt {
        kind: IrStmtKind::Guard { cond: ctx.mk(IrExprKind::LitBool { value: false }, Ty::Bool, None), else_: alt },
        span: None,
    };
    let value = if *ty == Ty::Unit {
        ctx.mk(IrExprKind::Unit, Ty::Unit, None)
    } else {
        let message = ctx.mk(IrExprKind::LitStr { value: "internal: a guard let else returned".into() }, Ty::String, None);
        let target = CallTarget::Named { name: sym("panic") };
        ctx.mk(IrExprKind::Call { target, args: vec![message], type_args: Vec::new() }, Ty::Never, None)
    };
    ctx.mk(IrExprKind::Block { stmts: vec![guard_stmt], expr: Some(Box::new(value)) }, ty.clone(), None)
}

fn yields_only_ok(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::ResultOk { .. } => true,
        IrExprKind::Block { expr: Some(tail), .. } => yields_only_ok(tail),
        IrExprKind::If { then, else_, .. } => yields_only_ok(then) && yields_only_ok(else_),
        IrExprKind::Match { arms, .. } => arms.iter().all(|a| yields_only_ok(&a.body)),
        _ => false,
    }
}

#[allow(clippy::too_many_arguments)]
fn lower_guard_var_rest(
    ctx: &mut LowerCtx,
    name: almide_base::intern::Sym,
    arm_name: almide_base::intern::Sym,
    arm_pat: &IrPattern,
    rest: &[ast::Stmt],
    tail: Option<&ast::Expr>,
    ty: &Ty,
    span: Option<ast::Span>,
    pos: BlockPos,
    cont: Option<&Cont<'_>>,
) -> IrExpr {
    let payload_ty = match arm_pat {
        IrPattern::Ok { inner } | IrPattern::Some { inner } => match &**inner {
            IrPattern::Bind { ty, .. } => ty.clone(),
            _ => Ty::Unknown,
        },
        _ => Ty::Unknown,
    };
    let from = ctx.lookup_var(arm_name.as_str()).unwrap_or(VarId(0));
    let var = ctx.define_var(name.as_str(), payload_ty.clone(), Mutability::Var, span);
    let bind = IrStmt {
        kind: IrStmtKind::Bind {
            var,
            mutability: Mutability::Var,
            ty: payload_ty.clone(),
            value: ctx.mk(IrExprKind::Var { id: from }, payload_ty, span),
        },
        span,
    };
    let body = lower_block_body_in(ctx, rest, tail, ty, span, pos, cont);
    let ty = cont.map_or(ty, |c| c.root().0);
    ctx.mk(IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(body)) }, ty.clone(), span)
}

fn lower_pipe(ctx: &mut LowerCtx, left: &ast::Expr, right: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    match &right.kind {
        ast::ExprKind::Unwrap { expr: inner, .. } => {
            let inner_checked_ty = ctx.expr_ty(inner);
            let plain_call = matches!(inner.kind, ast::ExprKind::Call { .. })
                && !matches!(inner_checked_ty, Ty::Unknown | Ty::TypeVar(_) | Ty::Fn { .. });
            if plain_call && !inner_checked_ty.is_result() && !inner_checked_ty.is_option() {
                return lower_pipe(ctx, left, inner, ty, span);
            }
            let inner_ty = if inner_checked_ty.is_result() || inner_checked_ty.is_option() {
                inner_checked_ty
            } else {
                Ty::result(ty.clone(), Ty::String)
            };
            let piped = lower_pipe(ctx, left, inner, inner_ty, span.clone());
            ctx.mk(IrExprKind::Unwrap { expr: Box::new(piped) }, ty, span)
        }
        ast::ExprKind::Try { expr: inner, .. } => {
            let piped = lower_pipe(ctx, left, inner, ty.clone(), span.clone());
            ctx.mk(IrExprKind::ToOption { expr: Box::new(piped) }, ty, span)
        }

        ast::ExprKind::Call { callee, args, type_args, .. } => {
            let ir_left = lower_expr(ctx, left);
            let mut all_args = vec![ir_left];
            all_args.extend(args.iter().map(|a| lower_expr(ctx, a)));
            let mut target = lower_call_target(ctx, callee);
            super::calls::specialize_byte_form(ctx, &mut target, &mut all_args);
            super::calls::hand_back_final_results(&target, &mut all_args);
            let ta = type_args.as_ref().map(|tas| tas.iter().map(|t| super::types::resolve_type_expr_env(ctx, t)).collect()).unwrap_or_default();
            let resolved_ty = if matches!(ty, Ty::Unknown) {
                if let CallTarget::Named { name } = &target {
                    ctx.env.functions.get(name).map(|f| f.ret.clone()).unwrap_or(ty)
                } else { ty }
            } else { ty };
            let target = ctx.ir_call_target(target);
            ctx.mk(IrExprKind::Call { target, args: all_args, type_args: ta }, resolved_ty, span)
        }
        ast::ExprKind::Ident { .. } | ast::ExprKind::Member { .. } => {
            let ir_left = lower_expr(ctx, left);
            let target = lower_call_target(ctx, right);
            let target = ctx.ir_call_target(target);
            ctx.mk(IrExprKind::Call { target, args: vec![ir_left], type_args: vec![] }, ty, span)
        }
        ast::ExprKind::Lambda { params, body, .. } if params.len() == 1 => {
            let ir_left = lower_expr(ctx, left);
            let p = &params[0];
            let param_ty = p
                .ty
                .as_ref()
                .map(|te| super::types::resolve_type_expr_env(ctx, te))
                .unwrap_or_else(|| ctx.expr_ty(left));
            ctx.push_scope();
            let bind = lower_pipe_lambda_bind(ctx, p, param_ty, ir_left, span);
            let ir_body = lower_body(ctx, body);
            ctx.pop_scope();
            ctx.mk(IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(ir_body)) }, ty, span)
        }
        _ => {
            let ir_left = lower_expr(ctx, left);
            let ir_right = lower_expr(ctx, right);
            ctx.mk(IrExprKind::Call {
                target: CallTarget::Computed { callee: Box::new(ir_right) },
                args: vec![ir_left], type_args: vec![],
            }, ty, span)
        }
    }
}

fn lower_pipe_lambda_bind(ctx: &mut LowerCtx, p: &ast::LambdaParam, param_ty: Ty, ir_left: IrExpr, span: Option<ast::Span>) -> IrStmt {
    match &p.tuple_names {
        Some(names) if names.len() > 1 => {
            let elem_tys: Vec<Ty> = match &param_ty {
                Ty::Tuple(es) if es.len() == names.len() => es.to_vec(),
                _ => vec![Ty::Unknown; names.len()],
            };
            let elements: Vec<IrPattern> = names.iter().zip(elem_tys.iter())
                .map(|(n, et)| {
                    if n.as_str() == "_" {
                        IrPattern::Wildcard
                    } else {
                        let v = ctx.define_var(n, et.clone(), Mutability::Let, span);
                        IrPattern::Bind { var: v, ty: et.clone() }
                    }
                })
                .collect();
            IrStmt {
                kind: IrStmtKind::BindDestructure {
                    pattern: IrPattern::Tuple { elements },
                    value: ir_left,
                },
                span,
            }
        }
        _ => {
            let var = ctx.define_var(&p.name, param_ty.clone(), Mutability::Let, span);
            IrStmt {
                kind: IrStmtKind::Bind {
                    var,
                    mutability: Mutability::Let,
                    ty: param_ty,
                    value: ir_left,
                },
                span,
            }
        }
    }
}

fn eta_expand_module_fn(
    ctx: &mut LowerCtx,
    module: almide_base::intern::Sym,
    field: almide_base::intern::Sym,
    params: Vec<Ty>,
    ret_ty: Ty,
    span: Option<ast::Span>,
) -> IrExpr {
    ctx.push_scope();
    let mut param_vars: Vec<(VarId, Ty)> = Vec::with_capacity(params.len());
    for (i, pt) in params.iter().enumerate() {
        let name = format!("__eta_{}", i);
        let var = ctx.define_var(&name, pt.clone(), Mutability::Let, span.clone());
        param_vars.push((var, pt.clone()));
    }
    let args: Vec<IrExpr> = param_vars.iter()
        .map(|(var, pt)| ctx.mk(IrExprKind::Var { id: *var }, pt.clone(), span.clone()))
        .collect();
    let mod_name = module.as_str();
    let target = if crate::stdlib::is_stdlib_module(mod_name)
        || crate::stdlib::is_any_stdlib(mod_name)
        || ctx.env.user_modules.contains(&module)
        || ctx.env.import_table.aliases.contains_key(&module)
    {
        let resolved = ctx.env.import_table.aliases.get(&module).copied().unwrap_or(module);
        CallTarget::Module { module: resolved, func: field, def_id: ctx.def_map.get(&sym(&format!("{}.{}", resolved, field))).copied() }
    } else {
        CallTarget::Named { name: sym(&format!("{}.{}", module, field)) }
    };
    let target = ctx.ir_call_target(target);
    let call = ctx.mk(IrExprKind::Call {
        target, args, type_args: vec![],
    }, ret_ty.clone(), span.clone());
    ctx.pop_scope();
    let lambda_id = Some(ctx.next_lambda_id());
    let lambda_ty = Ty::Fn { is_effect: false, 
        params: params.clone(),
        ret: Box::new(ret_ty),
    };
    ctx.mk(IrExprKind::Lambda {
        params: param_vars,
        body: Box::new(call),
        lambda_id,
    }, lambda_ty, span)
}

pub(super) fn module_top_let_ref(
    ctx: &mut LowerCtx,
    mod_name: almide_base::intern::Sym,
    field: almide_base::intern::Sym,
    ty: &Ty,
    span: Option<crate::ast::Span>,
) -> Option<IrExpr> {
    let (var_id, def_id) = module_top_let_var(ctx, mod_name, field, ty)?;
    Some(match def_id {
        Some(def_id) => ctx.mk_def(IrExprKind::Var { id: var_id }, ty.clone(), span, def_id),
        None => ctx.mk(IrExprKind::Var { id: var_id }, ty.clone(), span),
    })
}

pub(super) fn module_top_let_var(
    ctx: &mut LowerCtx,
    mod_name: almide_base::intern::Sym,
    field: almide_base::intern::Sym,
    ty: &Ty,
) -> Option<(VarId, Option<almide_ir::DefId>)> {
    let resolved_mod = ctx.env.import_table.resolve(&mod_name)
        .map(|s| s.to_string())
        .unwrap_or_else(|| mod_name.to_string());
    let qual_let_key = format!("{}.{}", resolved_mod, field);
    if !ctx.env.top_lets.contains_key(&sym(&qual_let_key)) {
        return None;
    }
    let mod_ident = ctx.env.module_versioned_names.get(&sym(&resolved_mod))
        .map(|s| s.as_str().to_string())
        .or_else(|| {
            let parts: Vec<&str> = resolved_mod.split('.').collect();
            for i in (1..parts.len()).rev() {
                let prefix = parts[..i].join(".");
                if let Some(versioned) = ctx.env.module_versioned_names.get(&sym(&prefix)) {
                    let suffix = &resolved_mod[prefix.len()..];
                    return Some(format!("{}{}", versioned.as_str(), suffix));
                }
            }
            None
        })
        .unwrap_or_else(|| resolved_mod.clone());
    let origin = almide_base::names::module_ident(&mod_ident);
    let var_id = ctx.var_table.alloc_source(field, ty.clone(), Mutability::Let, None);
    ctx.var_table.entries[var_id.0 as usize].module_origin = Some(origin);
    let def_id = ctx.def_map.get(&sym(&qual_let_key)).copied();
    Some((var_id, def_id))
}
