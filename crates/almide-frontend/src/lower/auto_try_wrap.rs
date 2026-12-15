fn insert_try_wrapper(kind: IrExprKind, ty: &Ty, ctx: &mut TryCtx) -> Result<IrExprKind, IrExprKind> {
    Ok(match kind {
        IrExprKind::Clone { expr } => IrExprKind::Clone {
            expr: Box::new(insert_try(*expr, false, ctx)),
        },
        IrExprKind::Deref { expr } => IrExprKind::Deref {
            expr: Box::new(insert_try(*expr, false, ctx)),
        },
        IrExprKind::MapLiteral { entries } => {
            let val_is_result = match &ty {
                Ty::Applied(c, args) if *c == TypeConstructorId::Map && args.len() == 2 => args[1].is_result(),
                _ => false,
            };
            IrExprKind::MapLiteral {
                entries: entries.into_iter()
                    .map(|(k, v)| (insert_try(k, false, ctx), insert_try(v, val_is_result, ctx)))
                    .collect(),
            }
        }
        IrExprKind::Unwrap { expr: inner } => IrExprKind::Unwrap {
            expr: Box::new(insert_try(*inner, true, ctx)),
        },
        IrExprKind::Try { expr: inner } => IrExprKind::Try {
            expr: Box::new(insert_try(*inner, true, ctx)),
        },
        IrExprKind::ToOption { expr: inner } => IrExprKind::ToOption {
            expr: Box::new(insert_try(*inner, true, ctx)),
        },
        IrExprKind::UnwrapOr { expr: inner, fallback } => IrExprKind::UnwrapOr {
            expr: Box::new(insert_try(*inner, true, ctx)),
            fallback: Box::new(insert_try(*fallback, ty.is_result(), ctx)),
        },
        other => return Err(other),
    })
}

fn insert_try_stmt(stmt: IrStmt, ctx: &mut TryCtx) -> IrStmt {
    let kind = insert_try_stmt_bind(stmt.kind, ctx)
        .or_else(|k| insert_try_stmt_assign(k, ctx))
        .unwrap_or_else(|k| k);
    IrStmt { kind, span: stmt.span }
}

fn insert_try_stmt_bind(kind: IrStmtKind, ctx: &mut TryCtx) -> Result<IrStmtKind, IrStmtKind> {
    Ok(match kind {
        IrStmtKind::Bind { var, mutability, ty, value } =>
            insert_try_bind(var, mutability, ty, value, ctx),
        IrStmtKind::Assign { var, value } => {
            let target_is_result = ctx.var_table.get(var).ty.is_result();
            IrStmtKind::Assign {
                var, value: insert_try(value, target_is_result, ctx),
            }
        }
        IrStmtKind::IndexAssign { target, index, value } => {
            let elem_is_result = match &ctx.var_table.get(target).ty {
                Ty::Applied(TypeConstructorId::List, args) if !args.is_empty() => args[0].is_result(),
                _ => false,
            };
            IrStmtKind::IndexAssign {
                target,
                index: insert_try(index, false, ctx),
                value: insert_try(value, elem_is_result, ctx),
            }
        }
        IrStmtKind::MapInsert { target, key, value } => {
            let val_is_result = match &ctx.var_table.get(target).ty {
                Ty::Applied(TypeConstructorId::Map, args) if args.len() == 2 => args[1].is_result(),
                _ => false,
            };
            IrStmtKind::MapInsert {
                target,
                key: insert_try(key, false, ctx),
                value: insert_try(value, val_is_result, ctx),
            }
        }
        other => return Err(other),
    })
}

fn insert_try_bind(
    var: VarId,
    mutability: Mutability,
    ty: Ty,
    value: IrExpr,
    ctx: &mut TryCtx,
) -> IrStmtKind {
    let keeps = ctx.force_skip.contains(&var.0)
        || ctx.annotated_result_vars.contains(&var)
        || (ctx.skip_unwrap.contains(&var.0) && value_ok_is_result(&value));
    if keeps {
        let kept = insert_try(value, true, ctx);
        IrStmtKind::Bind { var, mutability, ty, value: kept }
    } else {
        let mut new_value = insert_try(value, false, ctx);
        if !matches!(&new_value.kind, IrExprKind::Try { .. })
            && is_result_value(&new_value)
        {
            let inner_ty = match &new_value.ty {
                Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
                _ => new_value.ty.clone(),
            };
            let span = new_value.span;
            new_value = IrExpr {
                kind: IrExprKind::Try { expr: Box::new(new_value) },
                ty: inner_ty,
                span, def_id: None,
            };
        }
        let _ = ty;
        let new_ty = new_value.ty.clone();
        if ctx.var_table.get(var).ty != new_ty {
            ctx.var_table.entries[var.0 as usize].ty = new_ty.clone();
        }
        IrStmtKind::Bind { var, mutability, ty: new_ty, value: new_value }
    }
}

fn insert_try_stmt_assign(kind: IrStmtKind, ctx: &mut TryCtx) -> Result<IrStmtKind, IrStmtKind> {
    Ok(match kind {
        IrStmtKind::FieldAssign { target, field, value } => {
            let field_is_result = match &ctx.var_table.get(target).ty {
                Ty::Record { fields } | Ty::OpenRecord { fields } =>
                    fields.iter().any(|(n, t)| *n == field && t.is_result()),
                Ty::Named(name, _) => ctx.record_fields.get(name)
                    .map_or(false, |fs| fs.iter().any(|(n, t)| *n == field && t.is_result())),
                _ => false,
            };
            IrStmtKind::FieldAssign {
                target, field,
                value: insert_try(value, field_is_result, ctx),
            }
        }
        IrStmtKind::Expr { expr } => IrStmtKind::Expr {
            expr: insert_try(expr, false, ctx),
        },
        IrStmtKind::Guard { cond, else_ } => IrStmtKind::Guard {
            cond: insert_try(cond, false, ctx),
            else_: insert_try(else_, false, ctx),
        },
        other => return Err(other),
    })
}

fn is_result_call(expr: &IrExpr) -> bool {
    expr.ty.is_result() && matches!(&expr.kind, IrExprKind::Call { .. })
}

fn is_result_value(expr: &IrExpr) -> bool {
    expr.ty.is_result() && matches!(&expr.kind,
        IrExprKind::Call { .. }
        | IrExprKind::ResultOk { .. }
        | IrExprKind::ResultErr { .. }
    )
}
