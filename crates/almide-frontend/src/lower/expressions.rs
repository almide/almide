use almide_lang::ast;
use almide_base::intern::sym;
use almide_ir::*;
use crate::types::{Ty, TypeConstructorId};
use super::LowerCtx;
use super::calls::{lower_call, lower_call_target};
use super::statements::lower_stmt;
use super::statements::lower_pattern;
use super::types::resolve_type_expr_env;

pub(super) fn lower_body(ctx: &mut LowerCtx, body: &ast::Expr) -> IrExpr {
    ctx.tail_pos = true;
    lower_expr(ctx, body)
}

pub(super) fn lower_expr(ctx: &mut LowerCtx, expr: &ast::Expr) -> IrExpr {
    let mut e = match super::element_args::is_written(ctx, expr).then(|| super::element_args::open(ctx, expr)).flatten() {
        Some(place) => return place,
        None => lower_expr_dispatch(ctx, expr),
    };
    if matches!(e.kind, IrExprKind::List { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. }) {
        let own = e.ty.clone();
        super::statements::coerce_literal_to_sized(&mut e, &own, ctx.env);
    }
    e
}

fn lower_expr_dispatch(ctx: &mut LowerCtx, expr: &ast::Expr) -> IrExpr {
    let ty = ctx.expr_ty(expr);
    let span = expr.span;
    let stmt_pos = std::mem::take(&mut ctx.stmt_pos);
    let tail_pos = std::mem::take(&mut ctx.tail_pos);
    let at = At { stmt: stmt_pos, tail: tail_pos };

    if let Some(e) = lower_expr_literal(ctx, expr, ty.clone(), span) { return e; }
    if let Some(e) = lower_expr_collection(ctx, expr, ty.clone(), span) { return e; }
    if let Some(e) = lower_expr_operator(ctx, expr, ty.clone(), span) { return e; }
    if let Some(e) = lower_expr_control(ctx, expr, ty.clone(), span, at) { return e; }
    if let Some(e) = lower_expr_call(ctx, expr, ty.clone(), span) { return e; }
    if let Some(e) = lower_expr_lambda(ctx, expr, ty.clone(), span) { return e; }
    if let Some(e) = lower_expr_access(ctx, expr, ty.clone(), span) { return e; }
    if let Some(e) = lower_expr_variant(ctx, expr, ty.clone(), span) { return e; }
    if let Some(e) = lower_expr_misc(ctx, expr, ty.clone(), span) { return e; }
    unreachable!("lower_expr: no lowering for {:?}", std::mem::discriminant(&expr.kind))
}

fn lower_expr_literal(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::Int { raw, .. } => {
            let value = crate::literals::int_value(raw);
            ctx.mk(IrExprKind::LitInt { value }, ty, span)
        }
        ast::ExprKind::Float { value, .. } => ctx.mk(IrExprKind::LitFloat { value: *value }, ty, span),
        ast::ExprKind::String { value, .. } => ctx.mk(IrExprKind::LitStr { value: value.clone() }, ty, span),
        ast::ExprKind::Bool { value, .. } => ctx.mk(IrExprKind::LitBool { value: *value }, ty, span),
        ast::ExprKind::Unit => ctx.mk(IrExprKind::Unit, Ty::Unit, span),
        ast::ExprKind::Ident { name: _, .. } => lower_expr_ident(ctx, expr, ty, span),
        ast::ExprKind::TypeName { name: _, .. } => lower_expr_type_name(ctx, expr, ty, span),
        _ => return None,
    })
}

fn lower_expr_collection(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::List { elements, .. } => {
            let elems = elements.iter().map(|e| lower_expr(ctx, e)).collect();
            ctx.mk(IrExprKind::List { elements: elems }, ty, span)
        }
        ast::ExprKind::MapLiteral { entries, .. } => {
            let pairs = entries.iter().map(|(k, v)| (lower_expr(ctx, k), lower_expr(ctx, v))).collect();
            ctx.mk(IrExprKind::MapLiteral { entries: pairs }, ty, span)
        }
        ast::ExprKind::EmptyMap => ctx.mk(IrExprKind::EmptyMap, ty, span),
        ast::ExprKind::Tuple { elements, .. } => {
            let elems: Vec<IrExpr> = elements.iter().map(|e| lower_expr(ctx, e)).collect();
            let resolved_ty = if ty.has_unresolved_deep()
                && elems.iter().all(|e| !e.ty.has_unresolved_deep())
            {
                Ty::Tuple(elems.iter().map(|e| e.ty.clone()).collect())
            } else { ty };
            ctx.mk(IrExprKind::Tuple { elements: elems }, resolved_ty, span)
        }
        ast::ExprKind::Record { name: _, fields: _, .. } => lower_expr_record(ctx, expr, ty, span),
        ast::ExprKind::SpreadRecord { base, fields, .. } => {
            let ir_base = lower_expr(ctx, base);
            let fs = fields.iter().map(|f| (f.name, lower_expr(ctx, &f.value))).collect();
            ctx.mk(IrExprKind::SpreadRecord { base: Box::new(ir_base), fields: fs }, ty, span)
        }
        _ => return None,
    })
}

fn lower_expr_operator(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::Binary { op: _, left: _, right: _, .. } => lower_expr_binary(ctx, expr, ty, span),
        ast::ExprKind::Unary { op: _, operand: _, .. } => lower_expr_unary(ctx, expr, ty, span),
        _ => return None,
    })
}

fn lower_expr_control(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>, at: At) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::If { cond, then, else_, .. } => {
            let c = lower_expr(ctx, cond);
            let t = lower_branch(ctx, then, at);
            let e = lower_branch(ctx, else_, at);
            ctx.mk(IrExprKind::If { cond: Box::new(c), then: Box::new(t), else_: Box::new(e) }, ty, span)
        }
        ast::ExprKind::Match { subject: _, arms: _, .. } => lower_expr_match_arm(ctx, expr, ty, span, at),
        ast::ExprKind::IfLet { name: _, scrutinee: _, then: _, else_: _ } => lower_expr_if_let(ctx, expr, ty, span, at),
        ast::ExprKind::Block { stmts, expr, .. } => {
            ctx.push_scope();
            let pos = BlockPos::of(at);
            let body = lower_block_body_in(ctx, stmts, expr.as_deref(), &ty, span, pos, None);
            ctx.pop_scope();
            body
        }
        ast::ExprKind::Scoped { body, .. } => {
            let body_ir = lower_body(ctx, body);
            let call = outline_ir_as_fn(ctx, body_ir, "__almd_scoped", span);
            if let Some(f) = ctx.synthesized_fns.last_mut() {
                f.attrs.push(almide_ir::IrFunction::scoped_marker(almide_ir::SCOPED_BLOCK_ATTR));
            }
            call
        }

        ast::ExprKind::Fan { exprs, names } => {
            let ir_exprs: Vec<IrExpr> = exprs.iter()
                .map(|e| { let arm = lower_body(ctx, e); fan_arm_scope(ctx, arm) })
                .collect();
            if names.is_empty() {
                ctx.mk(IrExprKind::Fan { exprs: ir_exprs }, ty, span)
            } else {
                lower_fan_record(ctx, ir_exprs, names, ty, span)
            }
        }
        ast::ExprKind::FanBounded { .. } => {
            let (call, verdict) = lower_fan_bounded_call(ctx, expr, span);
            let body_ty = call.ty.clone();
            let result_ty = ty.clone();
            let val_var = ctx.var_table.alloc(sym("__b_v"), body_ty.clone(), almide_ir::Mutability::Let, span);
            let ex_var = ctx.var_table.alloc(sym("__b_ex2"), Ty::Int, almide_ir::Mutability::Let, span);
            let stmts = vec![
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: val_var, mutability: almide_ir::Mutability::Let, ty: body_ty.clone(), value: call,
                }, span },
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: ex_var, mutability: almide_ir::Mutability::Let, ty: Ty::Int, value: verdict,
                }, span },
            ];
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ex_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            let err_arm = ctx.mk(IrExprKind::ResultErr {
                expr: Box::new(ctx.mk(IrExprKind::LitStr {
                    value: "fan.bounded: budget exhausted".to_string(),
                }, Ty::String, span)),
            }, result_ty.clone(), span);
            let ok_arm = ctx.mk(IrExprKind::ResultOk {
                expr: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, body_ty, span)),
            }, result_ty.clone(), span);
            let tail = ctx.mk(IrExprKind::If {
                cond: Box::new(cond),
                then: Box::new(err_arm),
                else_: Box::new(ok_arm),
            }, result_ty.clone(), span);
            let full = ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, result_ty.clone(), span);
            outline_ir_as_fn(ctx, full, "__almd_res", span)
        }
        ast::ExprKind::FanSettle { arms } => lower_fan_settle(ctx, arms, ty, span),
        ast::ExprKind::FanTimeout { .. } => {
            let (call, verdict) = lower_fan_timeout_call(ctx, expr, span);
            let body_ty = call.ty.clone();
            let result_ty = ty.clone();
            let val_var = ctx.var_table.alloc(sym("__t_v"), body_ty.clone(), almide_ir::Mutability::Let, span);
            let ex_var = ctx.var_table.alloc(sym("__t_hit2"), Ty::Int, almide_ir::Mutability::Let, span);
            let stmts = vec![
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: val_var, mutability: almide_ir::Mutability::Let, ty: body_ty.clone(), value: call,
                }, span },
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: ex_var, mutability: almide_ir::Mutability::Let, ty: Ty::Int, value: verdict,
                }, span },
            ];
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ex_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            let err_arm = ctx.mk(IrExprKind::ResultErr {
                expr: Box::new(ctx.mk(IrExprKind::LitStr {
                    value: "fan.timeout: deadline exceeded".to_string(),
                }, Ty::String, span)),
            }, result_ty.clone(), span);
            let ok_arm = ctx.mk(IrExprKind::ResultOk {
                expr: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, body_ty, span)),
            }, result_ty.clone(), span);
            let tail = ctx.mk(IrExprKind::If {
                cond: Box::new(cond),
                then: Box::new(err_arm),
                else_: Box::new(ok_arm),
            }, result_ty.clone(), span);
            let full = ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, result_ty.clone(), span);
            outline_ir_as_fn(ctx, full, "__almd_res", span)
        }
        ast::ExprKind::FanRaceMap { .. } => {
            let result_ty = ty.clone();
            let (stmts, ok_var, val_var, arm_ty, slotted) = lower_fan_race_map_fold(ctx, expr, span);
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ok_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            let ok_arm = if slotted {
                ctx.mk(IrExprKind::Var { id: val_var }, result_ty.clone(), span)
            } else {
                ctx.mk(IrExprKind::ResultOk {
                    expr: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, arm_ty, span)),
                }, result_ty.clone(), span)
            };
            let err_arm = ctx.mk(IrExprKind::ResultErr {
                expr: Box::new(ctx.mk(IrExprKind::LitStr {
                    value: "fan.min: no branch succeeded within budget".to_string(),
                }, Ty::String, span)),
            }, result_ty.clone(), span);
            let tail = ctx.mk(IrExprKind::If {
                cond: Box::new(cond),
                then: Box::new(ok_arm),
                else_: Box::new(err_arm),
            }, result_ty.clone(), span);
            let full = ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, result_ty.clone(), span);
            outline_ir_as_fn(ctx, full, "__almd_res", span)
        }
        ast::ExprKind::FanRace { .. } => {
            let result_ty = ty.clone();
            let (stmts, ok_var, val_var, arm_ty, slotted) = lower_fan_race_fold(ctx, expr, span);
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ok_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            let ok_arm = if slotted {
                ctx.mk(IrExprKind::Var { id: val_var }, result_ty.clone(), span)
            } else {
                ctx.mk(IrExprKind::ResultOk {
                    expr: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, arm_ty, span)),
                }, result_ty.clone(), span)
            };
            let err_arm = ctx.mk(IrExprKind::ResultErr {
                expr: Box::new(ctx.mk(IrExprKind::LitStr {
                    value: "fan.min: no branch succeeded within budget".to_string(),
                }, Ty::String, span)),
            }, result_ty.clone(), span);
            let tail = ctx.mk(IrExprKind::If {
                cond: Box::new(cond),
                then: Box::new(ok_arm),
                else_: Box::new(err_arm),
            }, result_ty.clone(), span);
            let full = ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, result_ty.clone(), span);
            outline_ir_as_fn(ctx, full, "__almd_res", span)
        }
        ast::ExprKind::ForIn { var: _, var_tuple: _, iterable: _, body: _, .. } => lower_expr_for_in(ctx, expr, ty, span),
        ast::ExprKind::While { cond, body, .. } => {
            let ir_cond = lower_expr(ctx, cond);
            ctx.push_scope();
            let ir_body: Vec<IrStmt> = lower_loop_body_stmts(ctx, body);
            ctx.pop_scope();
            ctx.mk(IrExprKind::While { cond: Box::new(ir_cond), body: ir_body }, ty, span)
        }
        ast::ExprKind::Break => ctx.mk(IrExprKind::Break, Ty::Unit, span),
        ast::ExprKind::Continue => ctx.mk(IrExprKind::Continue, Ty::Unit, span),
        ast::ExprKind::Range { start, end, inclusive, .. } => {
            let s = lower_expr(ctx, start);
            let e = lower_expr(ctx, end);
            ctx.mk(IrExprKind::Range { start: Box::new(s), end: Box::new(e), inclusive: *inclusive }, ty, span)
        }
        _ => return None,
    })
}

fn lower_expr_call(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    let outer = std::mem::take(&mut ctx.open_places);
    let call = lower_expr_call_form(ctx, expr, ty, span);
    let opened = std::mem::replace(&mut ctx.open_places, outer);
    call.map(|call| super::element_args::close(ctx, opened, call))
}

fn lower_expr_call_form(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::Call { callee, args, named_args, type_args, .. } => {
            lower_call(ctx, callee, super::calls::CallArgs {
                args, named_args, type_args: type_args.as_ref(),
            }, ty, span)
        }
        ast::ExprKind::Pipe { left, right, .. } => {
            lower_pipe(ctx, left, right, ty, span)
        }
        ast::ExprKind::Compose { .. } => lower_expr_compose(ctx, expr, ty, span),
        _ => return None,
    })
}

fn lower_expr_lambda(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::Lambda { params, body, .. } => {
            ctx.push_scope();
            let lambda_param_tys: Vec<Ty> = match &ty {
                Ty::Fn { params: ptys, .. } => ptys.clone(),
                _ => vec![],
            };
            let mut destructure: Vec<IrStmt> = Vec::new();
            let ir_params: Vec<(VarId, Ty)> = params.iter().enumerate().map(|(i, p)| {
                let param_ty = p.ty.as_ref().map(|te| resolve_type_expr_env(ctx, te))
                    .or_else(|| lambda_param_tys.get(i).cloned())
                    .unwrap_or(Ty::Unknown);
                match &p.tuple_names {
                    Some(names) if names.len() > 1 => {
                        let var = ctx.define_var(
                            &format!("__tuple_param_{}", i), param_ty.clone(), Mutability::Let, None);
                        let elem_tys: Vec<Ty> = match &param_ty {
                            Ty::Tuple(es) if es.len() == names.len() => es.to_vec(),
                            _ => vec![Ty::Unknown; names.len()],
                        };
                        let elements: Vec<IrPattern> = names.iter().zip(elem_tys.iter())
                            .map(|(n, et)| {
                                let v = ctx.define_var(n, et.clone(), Mutability::Let, None);
                                IrPattern::Bind { var: v, ty: et.clone() }
                            })
                            .collect();
                        let value = ctx.mk(IrExprKind::Var { id: var }, param_ty.clone(), None);
                        destructure.push(IrStmt {
                            kind: IrStmtKind::BindDestructure {
                                pattern: IrPattern::Tuple { elements }, value,
                            },
                            span: None,
                        });
                        (var, param_ty)
                    }
                    _ => {
                        let var = ctx.define_var(&p.name, param_ty.clone(), Mutability::Let, None);
                        (var, param_ty)
                    }
                }
            }).collect();
            let mut ir_body = lower_body(ctx, body);
            if !destructure.is_empty() {
                let body_ty = ir_body.ty.clone();
                ir_body = ctx.mk(IrExprKind::Block {
                    stmts: destructure, expr: Some(Box::new(ir_body)),
                }, body_ty, span);
            }
            ctx.pop_scope();
            if let Ty::Fn { ret, .. } = &ty {
                if ret.is_result() {
                    convert_option_unwraps_to_result(ctx, &mut ir_body);
                    crate::lower::unit_tail_for_tailless_blocks(&mut ir_body);
                    if !ir_body.ty.is_result() {
                        let err_ty = match &**ret {
                            Ty::Applied(TypeConstructorId::Result, a) if a.len() == 2 => {
                                a[1].clone()
                            }
                            _ => Ty::String,
                        };
                        ir_body = crate::lower::wrap_fallible_value_tail(ir_body, &err_ty);
                    }
                }
            }
            let lambda_id = Some(ctx.next_lambda_id());
            ctx.mk(IrExprKind::Lambda { params: ir_params, body: Box::new(ir_body), lambda_id }, ty, span)
        }
        _ => return None,
    })
}

fn lower_expr_access(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::Member { .. } => lower_expr_member(ctx, expr, ty, span),
        ast::ExprKind::TupleIndex { object, index, .. } => {
            let obj = lower_expr(ctx, object);
            ctx.mk(IrExprKind::TupleIndex { object: Box::new(obj), index: *index }, ty, span)
        }
        ast::ExprKind::IndexAccess { .. } => lower_expr_index_access(ctx, expr, ty, span),
        ast::ExprKind::InterpolatedString { .. } => lower_expr_interp_string(ctx, expr, ty, span),
        _ => return None,
    })
}

fn lower_expr_variant(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::Some { expr, .. } => {
            let inner = lower_expr(ctx, expr);
            ctx.mk(IrExprKind::OptionSome { expr: Box::new(inner) }, ty, span)
        }
        ast::ExprKind::Ok { expr, .. } => {
            let inner = lower_expr(ctx, expr);
            ctx.mk(IrExprKind::ResultOk { expr: Box::new(inner) }, ty, span)
        }
        ast::ExprKind::Err { expr, .. } => {
            let inner = lower_expr(ctx, expr);
            ctx.mk(IrExprKind::ResultErr { expr: Box::new(inner) }, ty, span)
        }
        ast::ExprKind::None => ctx.mk(IrExprKind::OptionNone, ty, span),
        ast::ExprKind::Try { expr, .. } => {
            let inner = lower_expr(ctx, expr);
            ctx.mk(IrExprKind::Try { expr: Box::new(inner) }, ty, span)
        }

        ast::ExprKind::Unwrap { expr, .. } => {
            let inner = lower_expr(ctx, expr);
            let is_container = inner.ty.result_ok_ty().is_some()
                || inner.ty.option_inner().is_some()
                || matches!(inner.ty, Ty::Unknown | Ty::TypeVar(_));
            if !is_container {
                return Some(inner);
            }
            let inner = match unwrapped_ok(inner) {
                Ok(value) => return Some(value),
                Err(inner) => inner,
            };
            ctx.mk(IrExprKind::Unwrap { expr: Box::new(inner) }, ty, span)
        }
        ast::ExprKind::UnwrapOr { expr, fallback, .. }
            if matches!(expr.kind, ast::ExprKind::FanRaceMap { .. }) =>
        {
            let (stmts, ok_var, val_var, arm_ty, slotted) = lower_fan_race_map_fold(ctx, expr, span);
            let fb_ir = lower_expr(ctx, fallback);
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ok_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            if !slotted {
                let tail = ctx.mk(IrExprKind::If {
                    cond: Box::new(cond),
                    then: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, arm_ty.clone(), span)),
                    else_: Box::new(fb_ir),
                }, arm_ty.clone(), span);
                return Some(ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, arm_ty, span));
            }
            let _ = cond;
            let slot_ty = Ty::result(arm_ty.clone(), Ty::String);
            let payload = ctx.var_table.alloc(sym("__r_win"), arm_ty.clone(), almide_ir::Mutability::Let, span);
            let tail = ctx.mk(IrExprKind::Match {
                subject: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, slot_ty, span)),
                arms: vec![
                    almide_ir::IrMatchArm {
                        pattern: almide_ir::IrPattern::Ok { inner: Box::new(almide_ir::IrPattern::Bind { var: payload, ty: arm_ty.clone() }) },
                        guard: None,
                        body: ctx.mk(IrExprKind::Var { id: payload }, arm_ty.clone(), span),
                    },
                    almide_ir::IrMatchArm {
                        pattern: almide_ir::IrPattern::Err { inner: Box::new(almide_ir::IrPattern::Wildcard) },
                        guard: None,
                        body: fb_ir,
                    },
                ],
            }, arm_ty.clone(), span);
            ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, arm_ty, span)
        }
        ast::ExprKind::UnwrapOr { expr, fallback, .. }
            if matches!(expr.kind, ast::ExprKind::FanRace { .. }) =>
        {
            let (stmts, ok_var, val_var, arm_ty, slotted) = lower_fan_race_fold(ctx, expr, span);
            let fb_ir = lower_expr(ctx, fallback);
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ok_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            if !slotted {
                let tail = ctx.mk(IrExprKind::If {
                    cond: Box::new(cond),
                    then: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, arm_ty.clone(), span)),
                    else_: Box::new(fb_ir),
                }, arm_ty.clone(), span);
                return Some(ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, arm_ty, span));
            }
            let _ = cond;
            let slot_ty = Ty::result(arm_ty.clone(), Ty::String);
            let payload = ctx.var_table.alloc(sym("__r_win"), arm_ty.clone(), almide_ir::Mutability::Let, span);
            let tail = ctx.mk(IrExprKind::Match {
                subject: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, slot_ty, span)),
                arms: vec![
                    almide_ir::IrMatchArm {
                        pattern: almide_ir::IrPattern::Ok { inner: Box::new(almide_ir::IrPattern::Bind { var: payload, ty: arm_ty.clone() }) },
                        guard: None,
                        body: ctx.mk(IrExprKind::Var { id: payload }, arm_ty.clone(), span),
                    },
                    almide_ir::IrMatchArm {
                        pattern: almide_ir::IrPattern::Err { inner: Box::new(almide_ir::IrPattern::Wildcard) },
                        guard: None,
                        body: fb_ir,
                    },
                ],
            }, arm_ty.clone(), span);
            ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, arm_ty, span)
        }
        ast::ExprKind::UnwrapOr { expr, fallback, .. }
            if matches!(expr.kind, ast::ExprKind::FanTimeout { .. }) =>
        {
            let (call, verdict) = lower_fan_timeout_call(ctx, expr, span);
            let body_ty = call.ty.clone();
            let fb_ir = lower_expr(ctx, fallback);
            let val_var = ctx.var_table.alloc(sym("__t_v"), body_ty.clone(), almide_ir::Mutability::Let, span);
            let ex_var = ctx.var_table.alloc(sym("__t_hit2"), Ty::Int, almide_ir::Mutability::Let, span);
            let stmts = vec![
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: val_var, mutability: almide_ir::Mutability::Let, ty: body_ty.clone(), value: call,
                }, span },
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: ex_var, mutability: almide_ir::Mutability::Let, ty: Ty::Int, value: verdict,
                }, span },
            ];
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ex_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            let tail = ctx.mk(IrExprKind::If {
                cond: Box::new(cond),
                then: Box::new(fb_ir),
                else_: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, body_ty.clone(), span)),
            }, body_ty.clone(), span);
            ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, body_ty, span)
        }
        ast::ExprKind::UnwrapOr { expr, fallback, .. }
            if matches!(expr.kind, ast::ExprKind::FanBounded { .. }) =>
        {
            let (call, verdict) = lower_fan_bounded_call(ctx, expr, span);
            let body_ty = call.ty.clone();
            let fb_ir = lower_expr(ctx, fallback);
            let val_var = ctx.var_table.alloc(sym("__b_v"), body_ty.clone(), almide_ir::Mutability::Let, span);
            let ex_var = ctx.var_table.alloc(sym("__b_ex2"), Ty::Int, almide_ir::Mutability::Let, span);
            let stmts = vec![
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: val_var, mutability: almide_ir::Mutability::Let, ty: body_ty.clone(), value: call,
                }, span },
                almide_ir::IrStmt { kind: almide_ir::IrStmtKind::Bind {
                    var: ex_var, mutability: almide_ir::Mutability::Let, ty: Ty::Int, value: verdict,
                }, span },
            ];
            let cond = ctx.mk(IrExprKind::BinOp {
                op: almide_ir::BinOp::Eq,
                left: Box::new(ctx.mk(IrExprKind::Var { id: ex_var }, Ty::Int, span)),
                right: Box::new(ctx.mk(IrExprKind::LitInt { value: 1 }, Ty::Int, span)),
            }, Ty::Bool, span);
            let tail = ctx.mk(IrExprKind::If {
                cond: Box::new(cond),
                then: Box::new(fb_ir),
                else_: Box::new(ctx.mk(IrExprKind::Var { id: val_var }, body_ty.clone(), span)),
            }, body_ty.clone(), span);
            ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, body_ty, span)
        }
        ast::ExprKind::UnwrapOr { expr, fallback, .. } => {
            let inner = lower_expr(ctx, expr);
            let mut fb = lower_expr(ctx, fallback);
            super::statements::coerce_literal_to_sized(&mut fb, &ty, ctx.env);
            ctx.mk(IrExprKind::UnwrapOr { expr: Box::new(inner), fallback: Box::new(fb) }, ty, span)
        }
        ast::ExprKind::ToOption { expr, .. } => {
            let inner = lower_expr(ctx, expr);
            ctx.mk(IrExprKind::ToOption { expr: Box::new(inner) }, ty, span)
        }
        ast::ExprKind::OptionalChain { expr: inner_expr, field, .. } => {
            let inner = lower_expr(ctx, inner_expr);
            ctx.mk(IrExprKind::OptionalChain { expr: Box::new(inner), field: *field }, ty, span)
        }
        _ => return None,
    })
}

fn lower_expr_misc(ctx: &mut LowerCtx, expr: &ast::Expr, ty: Ty, span: Option<ast::Span>) -> Option<IrExpr> {
    Some(match &expr.kind {
        ast::ExprKind::Paren { expr, .. } => lower_expr(ctx, expr),
        ast::ExprKind::TypeAscription { expr, ty: ascribed_te } => {
            let mut inner = lower_expr(ctx, expr);
            if inner.ty.has_unresolved_deep() {
                let ascribed = resolve_type_expr_env(ctx, ascribed_te);
                if !ascribed.has_unresolved_deep() {
                    inner.ty = ascribed;
                } else if !ty.has_unresolved_deep() {
                    inner.ty = ty;
                }
            }
            inner
        }
        ast::ExprKind::Hole => ctx.mk(IrExprKind::Hole, ty, span),
        ast::ExprKind::Todo { message, .. } => ctx.mk(IrExprKind::Todo { message: message.clone() }, ty, span),
        ast::ExprKind::Error => ctx.mk(IrExprKind::Unit, Ty::Unknown, span),
        ast::ExprKind::Placeholder => ctx.mk(IrExprKind::Unit, Ty::Unknown, span),
        _ => return None,
    })
}

include!("expressions_block.rs");

include!("expressions_access.rs");

include!("expressions_requirement_ops.rs");

include!("expressions_fan.rs");

include!("expressions_fan_arms.rs");

fn unwrapped_ok(e: IrExpr) -> Result<IrExpr, IrExpr> {
    match e.kind {
        IrExprKind::ResultOk { expr } => Ok(*expr),
        IrExprKind::Block { stmts, expr: Some(tail) } if matches!(tail.kind, IrExprKind::ResultOk { .. }) => {
            let IrExprKind::ResultOk { expr: value } = tail.kind else { unreachable!("matched above") };
            let ty = value.ty.clone();
            Ok(IrExpr { kind: IrExprKind::Block { stmts, expr: Some(value) }, ty, span: e.span, def_id: e.def_id })
        }
        kind => Err(IrExpr { kind, ty: e.ty, span: e.span, def_id: e.def_id }),
    }
}
