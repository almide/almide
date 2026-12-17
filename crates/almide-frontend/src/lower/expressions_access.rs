
fn lower_expr_interp_string(ctx: &mut LowerCtx, expr: &ast::Expr, _ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::InterpolatedString { parts, .. } = &expr.kind else { unreachable!("lower_expr_interp_string called on the wrong ExprKind") };
            let ir_parts = parts.iter().map(|part| match part {
                ast::StringPart::Lit { value } => IrStringPart::Lit { value: value.clone() },
                ast::StringPart::Expr { expr } => {
                    let ir_expr = lower_expr(ctx, expr);
                    IrStringPart::Expr { expr: ctx.render_declared(ir_expr) }
                }
            }).collect();
            ctx.mk(IrExprKind::StringInterp { parts: ir_parts }, Ty::String, span)
}

fn lower_expr_index_access(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::IndexAccess { object, index, .. } = &expr.kind else { unreachable!("lower_expr_index_access called on the wrong ExprKind") };
            if let ast::ExprKind::Range { start, end, inclusive } = &index.kind {
                let obj = lower_expr(ctx, object);
                let start_expr = lower_expr(ctx, start);
                let end_expr = lower_expr(ctx, end);
                let end_final = if *inclusive {
                    ctx.mk(IrExprKind::BinOp {
                        op: BinOp::AddInt,
                        left: Box::new(end_expr),
                        right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
                    }, Ty::Int, span)
                } else {
                    end_expr
                };
                let module = match obj.ty {
                    Ty::Bytes => "bytes",
                    Ty::String => "string",
                    _ => "list",
                };
                let target = CallTarget::Module {
                    module: sym(module),
                    func: sym("slice"),
                    def_id: ctx.def_map.get(&sym(&format!("{module}.slice"))).copied(),
                };
                ctx.mk(IrExprKind::Call {
                    target,
                    args: vec![obj, start_expr, end_final],
                    type_args: vec![],
                }, ty, span)
            } else {
                let obj = lower_expr(ctx, object);
                let idx = lower_expr(ctx, index);
                if obj.ty.is_map() {
                    ctx.mk(IrExprKind::MapAccess { object: Box::new(obj), key: Box::new(idx) }, ty, span)
                } else {
                    ctx.mk(IrExprKind::IndexAccess { object: Box::new(obj), index: Box::new(idx) }, ty, span)
                }
            }
}

fn lower_expr_member(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::Member { object, field, .. } = &expr.kind else { unreachable!("lower_expr_member called on the wrong ExprKind") };
    if let ast::ExprKind::Ident { name: mod_name, .. } = &object.kind {
        if let Some(e) = lower_module_member(ctx, *mod_name, field, &ty, span) {
            return e;
        }
    }
    let obj = lower_expr(ctx, object);
    ctx.mk(IrExprKind::Member { object: Box::new(obj), field: *field }, ty, span)
}

fn lower_module_member(
    ctx: &mut LowerCtx,
    mod_name: almide_base::intern::Sym,
    field: &almide_base::intern::Sym,
    ty: &Ty,
    span: Option<crate::ast::Span>,
) -> Option<IrExpr> {
    if let Ty::Fn { is_effect: _, params, ret } = ty {
        let resolved_mod_for_fn = ctx.env.import_table.resolve(&mod_name)
            .map(|s| s.to_string())
            .unwrap_or_else(|| mod_name.to_string());
        let names_fn = crate::stdlib::lookup_sig(&mod_name, field).is_some()
            || ctx.env.functions.contains_key(&sym(&format!("{}.{}", resolved_mod_for_fn, field)));
        if !names_fn
            && let Some(e) = lower_module_ctor_value(ctx, mod_name, field, ty, span)
        {
            return Some(e);
        }
        if !names_fn
            && let Some(e) = module_top_let_ref(ctx, mod_name, *field, ty, span)
        {
            return Some(e);
        }
        let is_module_fn = names_fn
            || ctx.env.user_modules.contains(&sym(&mod_name))
            || ctx.env.import_table.aliases.contains_key(&sym(&mod_name));
        if is_module_fn {
            return Some(eta_expand_module_fn(
                ctx, mod_name, *field, params.clone(), (**ret).clone(), span));
        }
    }
    if let Some(e) = module_top_let_ref(ctx, mod_name, *field, ty, span) {
        return Some(e);
    }
    lower_module_ctor_value(ctx, mod_name, field, ty, span)
}

fn lower_module_ctor_value(
    ctx: &mut LowerCtx,
    mod_name: almide_base::intern::Sym,
    field: &almide_base::intern::Sym,
    ty: &Ty,
    span: Option<crate::ast::Span>,
) -> Option<IrExpr> {
    let resolved = ctx.env.import_table.aliases.get(&mod_name).copied().unwrap_or(mod_name);
    let (type_name, case) = ctx.env.lookup_ctor_owned(field, resolved.as_str())?;
    let qualified = format!("{}.{}", resolved.as_str(), type_name.as_str());
    if !ctx.env.types.contains_key(&sym(&qualified)) {
        return None;
    }
    let payload_tys = match (&case.payload, ty) {
        (crate::types::VariantPayload::Tuple(param_tys), Ty::Fn { params, .. })
            if !param_tys.is_empty() => params.clone(),
        _ => return Some(ctx.mk(IrExprKind::Call {
            target: CallTarget::Named { name: *field },
            args: vec![], type_args: vec![],
        }, ty.clone(), span)),
    };
    let params: Vec<(VarId, Ty)> = payload_tys.iter().enumerate().map(|(i, pt)| {
        let vid = ctx.var_table.alloc(sym(&format!("_ctor_arg{}", i)), pt.clone(), Mutability::Let, None);
        (vid, pt.clone())
    }).collect();
    let ctor_args: Vec<IrExpr> = params.iter()
        .map(|(vid, pt)| ctx.mk(IrExprKind::Var { id: *vid }, pt.clone(), span))
        .collect();
    let ret_ty = match ty {
        Ty::Fn { ret, .. } => ret.as_ref().clone(),
        _ => ty.clone(),
    };
    let body = ctx.mk(IrExprKind::Call {
        target: CallTarget::Named { name: *field },
        args: ctor_args, type_args: vec![],
    }, ret_ty, span);
    Some(ctx.mk(IrExprKind::Lambda {
        params, body: Box::new(body), lambda_id: None,
    }, ty.clone(), span))
}

fn lower_expr_compose(ctx: &mut LowerCtx, expr: &ast::Expr, _ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::Compose { left, right, .. } = &expr.kind else { unreachable!("lower_expr_compose called on the wrong ExprKind") };
            let ir_left = lower_expr(ctx, left);
            let ir_right = lower_expr(ctx, right);
            let (param_ty, mid_ty) = match &ir_left.ty {
                Ty::Fn { is_effect: _, params, ret } => (
                    params.first().cloned().unwrap_or(Ty::Unknown),
                    *ret.clone(),
                ),
                _ => (Ty::Unknown, Ty::Unknown),
            };
            let ret_ty = match &ir_right.ty {
                Ty::Fn { ret, .. } => *ret.clone(),
                _ => Ty::Unknown,
            };
            ctx.push_scope();
            let param_var = ctx.define_var("__compose_x", param_ty.clone(), Mutability::Let, span.clone());
            let param_ref = ctx.mk(IrExprKind::Var { id: param_var }, param_ty.clone(), span.clone());
            let f_call = ctx.mk(IrExprKind::Call {
                target: CallTarget::Computed { callee: Box::new(ir_left) },
                args: vec![param_ref], type_args: vec![],
            }, mid_ty, span.clone());
            let g_call = ctx.mk(IrExprKind::Call {
                target: CallTarget::Computed { callee: Box::new(ir_right) },
                args: vec![f_call], type_args: vec![],
            }, ret_ty.clone(), span.clone());
            ctx.pop_scope();
            let lambda_id = Some(ctx.next_lambda_id());
            let lambda_ty = Ty::Fn { is_effect: false, params: vec![param_ty.clone()], ret: Box::new(ret_ty) };
            ctx.mk(IrExprKind::Lambda {
                params: vec![(param_var, param_ty)],
                body: Box::new(g_call),
                lambda_id,
            }, lambda_ty, span)
}

fn lower_expr_for_in(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::ForIn { var, var_tuple, iterable, body, .. } = &expr.kind else { unreachable!("lower_expr_for_in called on the wrong ExprKind") };
            let ir_iter = lower_expr(ctx, iterable);
            ctx.push_scope();
            let elem_ty = match &ir_iter.ty {
                Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => args[0].clone(),
                Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 => Ty::Tuple(vec![args[0].clone(), args[1].clone()].into()),
                _ => Ty::Unknown,
            };
            let loop_var_span = if var_tuple.is_some() { None } else { span.clone() };
            let var_id = ctx.define_var(var, elem_ty.clone(), Mutability::Let, loop_var_span);
            let tuple_vars = var_tuple.as_ref().map(|names| {
                let tys = match &elem_ty {
                    Ty::Tuple(tys) => tys.to_vec(),
                    _ => vec![],
                };
                names.iter().enumerate().map(|(i, n)| {
                    let ty = tys.get(i).cloned().unwrap_or(Ty::Unknown);
                    ctx.define_var(n, ty, Mutability::Let, None)
                }).collect()
            });
            let ir_body: Vec<IrStmt> = super::expressions::lower_loop_body_stmts(ctx, body);
            ctx.pop_scope();
            ctx.mk(IrExprKind::ForIn { var: var_id, var_tuple: tuple_vars, iterable: Box::new(ir_iter), body: ir_body }, ty, span)
}

fn lower_expr_if_let(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>, at: super::expressions::At) -> IrExpr {
    let ast::ExprKind::IfLet { name, scrutinee, then, else_ } = &expr.kind else { unreachable!("lower_expr_if_let called on the wrong ExprKind") };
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
            let inner = ast::Pattern::Ident { name: *name };
            let bind_pat = match &subject_ty {
                Ty::Applied(TypeConstructorId::Result, _) => {
                    ast::Pattern::Ok { inner: Box::new(inner) }
                }
                _ => ast::Pattern::Some { inner: Box::new(inner) },
            };
            ctx.push_scope();
            let pat1 = lower_pattern(ctx, &bind_pat, &subject_ty);
            let body1 = super::expressions::lower_branch(ctx, then, at);
            ctx.pop_scope();
            let arm1 = IrMatchArm { pattern: pat1, guard: None, body: body1 };
            ctx.push_scope();
            let pat2 = lower_pattern(ctx, &ast::Pattern::Wildcard, &subject_ty);
            let body2 = super::expressions::lower_branch(ctx, else_, at);
            ctx.pop_scope();
            let arm2 = IrMatchArm { pattern: pat2, guard: None, body: body2 };
            ctx.mk(IrExprKind::Match { subject: Box::new(s), arms: vec![arm1, arm2] }, ty, span)
}

fn lower_expr_match_arm(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>, at: super::expressions::At) -> IrExpr {
    let ast::ExprKind::Match { subject, arms, .. } = &expr.kind else { unreachable!("lower_expr_match_arm called on the wrong ExprKind") };
            let s = lower_expr(ctx, subject);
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
            let s = if subject_ty != s.ty {
                IrExpr { ty: subject_ty.clone(), ..s }
            } else { s };
            let ir_arms = arms.iter().flat_map(|arm| {
                let alts: Vec<&ast::Pattern> = match &arm.pattern {
                    ast::Pattern::Or { alts } => alts.iter().collect(),
                    p => vec![p],
                };
                alts.into_iter().map(|alt| {
                    ctx.push_scope();
                    let pat = lower_pattern(ctx, alt, &subject_ty);
                    let guard = arm.guard.as_ref().map(|g| lower_expr(ctx, g));
                    let body = super::expressions::lower_branch(ctx, &arm.body, at);
                    ctx.pop_scope();
                    IrMatchArm { pattern: pat, guard, body }
                }).collect::<Vec<_>>()
            }).collect();
            ctx.mk(IrExprKind::Match { subject: Box::new(s), arms: ir_arms }, ty, span)
}

fn lower_expr_unary(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::Unary { op, operand, .. } = &expr.kind else { unreachable!("lower_expr_unary called on the wrong ExprKind") };
            if op.as_str() == "-" {
                if let ast::ExprKind::Int { raw, .. } = &operand.kind {
                    if let Some(value) = crate::literals::negated_int_value(raw) {
                        return ctx.mk(IrExprKind::LitInt { value }, ty.clone(), span);
                    }
                }
                if let ast::ExprKind::Float { value, .. } = &operand.kind {
                    return ctx.mk(IrExprKind::LitFloat { value: -value }, ty.clone(), span);
                }
            }
            let o = lower_expr(ctx, operand);
            if op.as_str() == "-" {
                let operand_ty = o.ty.clone();
                if let Some(target) = requirement_call_target(ctx, &operand_ty, crate::canonicalize::protocols::NEG_REQUIREMENT) {
                    return ctx.mk(IrExprKind::Call { target, args: vec![o], type_args: vec![] }, ty, span);
                }
                if operand_ty == Ty::Matrix {
                    let def_id = ctx.def_map.get(&sym("matrix.__neg")).copied();
                    let target = CallTarget::Module { module: sym("matrix"), func: sym("__neg"), def_id };
                    return ctx.mk(IrExprKind::Call { target, args: vec![o], type_args: vec![] }, Ty::Matrix, span);
                }
            }
            let un_op = match (op.as_str(), &o.ty) {
                ("not", _) => UnOp::Not,
                ("-", Ty::Float | Ty::Float32 | Ty::Float64) => UnOp::NegFloat,
                _ => UnOp::NegInt,
            };
            ctx.mk(IrExprKind::UnOp { op: un_op, operand: Box::new(o) }, ty, span)
}

fn operand_ty(ctx: &LowerCtx, e: &IrExpr) -> Ty {
    match &e.kind {
        IrExprKind::Var { id } if e.ty == Ty::Unknown => ctx.var_table.get(*id).ty.clone(),
        _ => e.ty.clone(),
    }
}

fn lower_eq_protocol(
    ctx: &mut LowerCtx, negate: bool, left_ty: &Ty, mut l: IrExpr, mut r: IrExpr, span: Option<crate::ast::Span>,
) -> Result<IrExpr, (IrExpr, IrExpr)> {
    if crate::secret_type::holds_secret(ctx.env, left_ty) {
        l.ty = left_ty.clone();
        r.ty = left_ty.clone();
        let Some(eq) = ctx.lower_secret_eq(l, r, negate) else { unreachable!("holds_secret was checked") };
        return Ok(eq);
    }
    let Some(eq_fn) = ctx.find_convention_fn(left_ty, "eq") else { return Err((l, r)) };
    let call = ctx.mk(IrExprKind::Call {
        target: CallTarget::Named { name: eq_fn },
        args: vec![l, r], type_args: vec![],
    }, Ty::Bool, span);
    if negate {
        return Ok(ctx.mk(IrExprKind::UnOp { op: UnOp::Not, operand: Box::new(call) }, Ty::Bool, span));
    }
    Ok(call)
}

fn lower_time_operands(
    ctx: &mut LowerCtx, op: &str, (mut l, mut r): (IrExpr, IrExpr), l_time: bool, ty: Ty, span: Option<crate::ast::Span>,
) -> IrExpr {
    if let Some(out) = super::calls::lower_time_binop(ctx, op, l.clone(), r.clone(), l_time, span) {
        return out;
    }
    for e in [&mut l, &mut r] {
        if super::calls::is_time_ty(&e.ty) {
            e.ty = Ty::Int;
        }
    }
    let bin_op = binop_for(op, &Ty::Int, &Ty::Int);
    ctx.mk(IrExprKind::BinOp { op: bin_op, left: Box::new(l), right: Box::new(r) }, ty, span)
}

fn lower_expr_binary(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::Binary { op, left, right, .. } = &expr.kind else { unreachable!("lower_expr_binary called on the wrong ExprKind") };
            let mut l = lower_expr(ctx, left);
            let mut r = lower_expr(ctx, right);
            super::statements::coerce_literal_to_sized(&mut r, &l.ty, ctx.env);
            super::statements::coerce_literal_to_sized(&mut l, &r.ty, ctx.env);
            let left_ty = &operand_ty(ctx, &l);
            if op == "==" || op == "!=" {
                match lower_eq_protocol(ctx, op == "!=", left_ty, l, r, span) {
                    Ok(eq) => return eq,
                    Err((l2, r2)) => { l = l2; r = r2; }
                }
            }
            let right_ty = &operand_ty(ctx, &r);
            let l_time = super::calls::is_time_ty(&ctx.expr_ty(left));
            let r_time = super::calls::is_time_ty(&ctx.expr_ty(right));
            if l_time || r_time {
                return lower_time_operands(ctx, op.as_str(), (l, r), l_time, ty, span);
            }
            if let Some(out) = lower_requirement_operator(ctx, op.as_str(), left_ty, (l.clone(), r.clone()), ty.clone(), span) {
                return out;
            }
            // A Buf or a Span is lent to `+` on bytes; all three are Bytes here.
            let bytes_like = |t: &Ty| matches!(t, Ty::Bytes | Ty::Buf | Ty::Span);
            if op == "+" && bytes_like(left_ty) && bytes_like(right_ty) {
                let def_id = ctx.def_map.get(&sym("bytes.__concat")).copied();
                let target = CallTarget::Module { module: sym("bytes"), func: sym("__concat"), def_id };
                return ctx.mk(IrExprKind::Call { target, args: vec![l, r], type_args: vec![] }, Ty::Bytes, span);
            }
            if op == "/" && *left_ty == Ty::Matrix && *right_ty == Ty::Matrix {
                let def_id = ctx.def_map.get(&sym("matrix.__div")).copied();
                let target = CallTarget::Module { module: sym("matrix"), func: sym("__div"), def_id };
                return ctx.mk(IrExprKind::Call { target, args: vec![l, r], type_args: vec![] }, Ty::Matrix, span);
            }
            let bin_op = binop_for(op.as_str(), left_ty, right_ty);
            ctx.mk(IrExprKind::BinOp { op: bin_op, left: Box::new(l), right: Box::new(r) }, ty, span)
}

fn lower_expr_record(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::Record { name, fields, .. } = &expr.kind else { unreachable!("lower_expr_record called on the wrong ExprKind") };
            let mut fs: Vec<_> = fields.iter().map(|f| (f.name, lower_expr(ctx, &f.value))).collect();
            let ctor_name = (*name).map(|n| record_ctor_name(ctx, n, &ty));
            super::record_defaults::fill_field_defaults(ctx, ctor_name, &ty, &mut fs);
            let mut rec = ctx.mk(IrExprKind::Record { name: ctor_name, fields: fs }, ty, span);
            let cur_mod = ctx.current_module.map(|m| m.as_str());
            let decl = name.and_then(|n| super::statements::declared_record_ty(ctx.env, n, cur_mod))
                .or_else(|| ctor_name.and_then(|n| super::statements::declared_record_ty(ctx.env, n, cur_mod)));
            if let Some(decl) = decl {
                super::statements::coerce_literal_to_sized(&mut rec, &decl, ctx.env);
            }
            rec
}

fn record_ctor_name(ctx: &LowerCtx, n: almide_base::intern::Sym, ty: &Ty) -> almide_base::intern::Sym {
    let is_struct = |key: &str| matches!(ctx.env.types.get(&sym(key)), Some(crate::types::Ty::Record { .. }));
    if let crate::types::Ty::Named(k, _) = ty
        && matches!(ctx.env.types.get(k), Some(crate::types::Ty::Variant { .. }))
    {
        return sym(n.as_str().rsplit('.').next().unwrap_or(n.as_str()));
    }
    let key = record_ctor_name_by_spelling(ctx, n);
    if !is_struct(key.as_str())
        && let crate::types::Ty::Named(k, _) = ty
        && is_struct(k.as_str())
    {
        return *k;
    }
    key
}

fn record_ctor_name_by_spelling(ctx: &LowerCtx, n: almide_base::intern::Sym) -> almide_base::intern::Sym {
    let s = n.as_str();
    let is_struct = |key: &str| matches!(ctx.env.types.get(&sym(key)), Some(crate::types::Ty::Record { .. }));
    if let Some((m, base)) = s.rsplit_once('.') {
        if !almide_lang::stdlib_info::is_bundled_module(m) {
            let cur_mod = ctx.current_module.map(|cm| cm.as_str());
            if let Some(key) = crate::canonicalize::resolve::canonical_user_type_sym(s, &ctx.env.types, cur_mod) {
                let key = crate::canonicalize::resolve::follow_record_alias(key, &ctx.env.types);
                if is_struct(key.as_str()) {
                    return key;
                }
            }
        }
        return sym(base);
    }
    if let Some(m) = ctx.current_module {
        let qual = format!("{}.{}", m.as_str(), s);
        if is_struct(&qual) {
            return sym(&qual);
        }
    }
    let cur_mod = ctx.current_module.map(|cm| cm.as_str());
    if let Some(key) = crate::canonicalize::resolve::canonical_user_type_sym(s, &ctx.env.types, cur_mod)
        && key.as_str().contains('.')
        && is_struct(key.as_str())
    {
        return key;
    }
    if let Some(qual) = crate::canonicalize::resolve::stdlib_shadow_key(s, ctx.current_module.map(|m| m.as_str())) {
        if is_struct(&qual) {
            return sym(&qual);
        }
    }
    n
}

fn lower_expr_type_name(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::TypeName { name, .. } = &expr.kind else { unreachable!("lower_expr_type_name called on the wrong ExprKind") };
            if let Some((_, case)) = ctx.env.lookup_ctor_in(&sym(name), ctx.current_module.map(|s| s.as_str())) {
                if let crate::types::VariantPayload::Tuple(param_tys) = &case.payload {
                    if !param_tys.is_empty() && matches!(&ty, Ty::Fn { .. }) {
                        let inst_params = match &ty {
                            Ty::Fn { params: ip, .. } => ip.clone(),
                            _ => param_tys.clone(),
                        };
                        let params: Vec<(VarId, Ty)> = inst_params.iter().enumerate().map(|(i, pt)| {
                            let vid = ctx.var_table.alloc(sym(&format!("_ctor_arg{}", i)), pt.clone(), Mutability::Let, None);
                            (vid, pt.clone())
                        }).collect();
                        let ctor_args: Vec<IrExpr> = params.iter().map(|(vid, pt)| {
                            ctx.mk(IrExprKind::Var { id: *vid }, pt.clone(), span)
                        }).collect();
                        let ret_ty = match &ty {
                            Ty::Fn { ret, .. } => ret.as_ref().clone(),
                            _ => ty.clone(),
                        };
                        let body = ctx.mk(IrExprKind::Call {
                            target: CallTarget::Named { name: sym(name) },
                            args: ctor_args, type_args: vec![],
                        }, ret_ty, span);
                        return ctx.mk(IrExprKind::Lambda {
                            params, body: Box::new(body), lambda_id: None,
                        }, ty, span);
                    }
                }
                ctx.mk(IrExprKind::Call {
                    target: CallTarget::Named { name: sym(name) },
                    args: vec![], type_args: vec![],
                }, ty, span)
            } else if let Some(e) = selective_top_let_ref(ctx, *name, &ty, span) {
                e
            } else if let Some(var_id) = ctx.lookup_var(name) {
                ctx.mk(IrExprKind::Var { id: var_id }, ty, span)
            } else if let Some(Ty::ConstParam { name: pname, ty: param_ty }) = ctx.env.types.get(&sym(name)).cloned() {
                let var_id = if let Some(vid) = ctx.const_param_vars.get(&pname) {
                    *vid
                } else {
                    let vid = ctx.var_table.alloc_source(pname, *param_ty.clone(), Mutability::Let, None);
                    ctx.const_param_vars.insert(pname, vid);
                    vid
                };
                ctx.mk(IrExprKind::Var { id: var_id }, *param_ty, span)
            } else {
                ctx.mk(IrExprKind::Var { id: VarId(0) }, ty, span)
            }
}

fn selective_top_let_ref(ctx: &mut LowerCtx, name: almide_base::intern::Sym, ty: &Ty, span: Option<crate::ast::Span>) -> Option<IrExpr> {
    let (module, _) = ctx.env.selective_top_let(&name)?;
    module_top_let_ref(ctx, module, name, ty, span)
}

fn lower_expr_ident(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<crate::ast::Span>) -> IrExpr {
    let ast::ExprKind::Ident { name, .. } = &expr.kind else { unreachable!("lower_expr_ident called on the wrong ExprKind") };
            if let Some(var_id) = ctx.lookup_var(name) {
                let resolved = if matches!(ty, Ty::Unknown) {
                    let vt_ty = ctx.var_table.get(var_id).ty.clone();
                    if !vt_ty.contains_unknown() && !vt_ty.contains_typevar() {
                        vt_ty
                    } else { ty }
                } else { ty };
                ctx.mk(IrExprKind::Var { id: var_id }, resolved, span)
            } else if let Some(e) = selective_top_let_ref(ctx, *name, &ty, span) {
                e
            } else if let Ty::Fn { is_effect: _, params: param_tys, ret } = &ty {
                let params: Vec<(VarId, Ty)> = param_tys.iter().enumerate().map(|(i, pt)| {
                    let vid = ctx.var_table.alloc(sym(&format!("_fn_arg{}", i)), pt.clone(), Mutability::Let, None);
                    (vid, pt.clone())
                }).collect();
                let call_args: Vec<IrExpr> = params.iter().map(|(vid, pt)| {
                    ctx.mk(IrExprKind::Var { id: *vid }, pt.clone(), span)
                }).collect();
                let ret_ty = ret.as_ref().clone();
                let target = match ctx.env.selective_fn_module(name) {
                    Some(module) => CallTarget::Module {
                        module, func: *name,
                        def_id: ctx.def_map.get(&sym(&format!("{}.{}", module, name))).copied(),
                    },
                    None => CallTarget::Named { name: ctx.ir_fn_name(sym(name)) },
                };
                let body = ctx.mk(IrExprKind::Call {
                    target,
                    args: call_args, type_args: vec![],
                }, ret_ty, span);
                ctx.mk(IrExprKind::Lambda {
                    params, body: Box::new(body), lambda_id: None,
                }, ty, span)
            } else if ctx.env.functions.contains_key(&sym(name)) {
                ctx.mk(IrExprKind::FnRef { name: ctx.ir_fn_name(sym(name)) }, ty, span)
            } else {
                ctx.mk(IrExprKind::Var { id: VarId(0) }, ty, span)
            }
}

include!("effect_slot_adapter.rs");
include!("expressions_binop.rs");
