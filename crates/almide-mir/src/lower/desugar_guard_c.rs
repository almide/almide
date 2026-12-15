pub fn hoist_record_literal_args(program: &mut almide_ir::IrProgram) {
    let almide_ir::IrProgram { functions, modules, var_table, .. } = program;
    for func in functions
        .iter_mut()
        .chain(modules.iter_mut().flat_map(|m| m.functions.iter_mut()))
    {
        hoist_rewrite_expr(&mut func.body, var_table);
    }
}

mod hoist_impl {
    use almide_ir::{CallTarget, IrExpr, IrExprKind, IrStmt, IrStmtKind, Mutability, VarTable};
    use almide_lang::types::Ty;

    fn is_scalar_ty(ty: &Ty) -> bool {
        matches!(ty, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit)
            || crate::lower::calls_p4_is_small_int(ty)
    }

    fn hoist_to_bind(slot: &mut IrExpr, vt: &mut VarTable, name: &str) -> IrStmt {
        let ty = slot.ty.clone();
        let var = vt.alloc(almide_lang::intern::sym(name), ty.clone(), Mutability::Let, None);
        let value = std::mem::replace(
            slot,
            IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span: None, def_id: None },
        );
        IrStmt {
            kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value },
            span: None,
        }
    }

    fn hoist_record_literal_call_args(
        value: &mut IrExpr,
        vt: &mut VarTable,
        hoists: &mut Vec<IrStmt>,
    ) {
        if !is_scalar_ty(&value.ty) {
            return;
        }
        let IrExprKind::Call {
            target: CallTarget::Named { .. } | CallTarget::Module { .. },
            args,
            ..
        } = &mut value.kind
        else {
            return;
        };
        for a in args.iter_mut() {
            if matches!(a.kind, IrExprKind::Record { .. } | IrExprKind::SpreadRecord { .. }) {
                hoists.push(hoist_to_bind(a, vt, "__rec_arg"));
            }
        }
    }

    fn hoist_scalar_call_record_fields(
        value: &mut IrExpr,
        vt: &mut VarTable,
        hoists: &mut Vec<IrStmt>,
    ) {
        let IrExprKind::Record { fields, .. } = &mut value.kind else { return };
        for (_, fe) in fields.iter_mut() {
            if is_scalar_ty(&fe.ty) && matches!(fe.kind, IrExprKind::Call { .. }) {
                hoists.push(hoist_to_bind(fe, vt, "__rec_fld"));
            }
        }
    }

    fn trivially_pure(e: &IrExpr) -> bool {
        matches!(
            e.kind,
            IrExprKind::Var { .. }
                | IrExprKind::LitInt { .. }
                | IrExprKind::LitFloat { .. }
                | IrExprKind::LitStr { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::Unit
        )
    }

    fn hoist_record_fields_upto(
        fields: &mut [(almide_lang::intern::Sym, IrExpr)],
        upto: usize,
        vt: &mut VarTable,
        hoists: &mut Vec<IrStmt>,
    ) {
        for (idx, (_, fe)) in fields.iter_mut().enumerate() {
            if idx > upto {
                break;
            }
            if !trivially_pure(fe) {
                hoists.push(hoist_to_bind(fe, vt, "__rec_fld"));
            }
        }
    }

    fn bang_bearing(e: &IrExpr) -> bool {
        use almide_ir::visit::{walk_expr, IrVisitor};
        struct B(bool);
        impl IrVisitor for B {
            fn visit_expr(&mut self, e: &IrExpr) {
                match &e.kind {
                    IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } => self.0 = true,
                    IrExprKind::Lambda { .. } => {}
                    _ => walk_expr(self, e),
                }
            }
        }
        let mut b = B(false);
        b.visit_expr(e);
        b.0
    }

    fn record_last_bang(e: &IrExpr) -> Option<usize> {
        let IrExprKind::Record { fields, .. } = &e.kind else { return None };
        record_last_bang_fields(fields)
    }

    fn hoist_bang_record_fields(
        value: &mut IrExpr,
        vt: &mut VarTable,
        hoists: &mut Vec<IrStmt>,
    ) {
        let rec = match &mut value.kind {
            IrExprKind::ResultOk { expr }
            | IrExprKind::ResultErr { expr }
            | IrExprKind::OptionSome { expr } => &mut **expr,
            _ => value,
        };
        match &mut rec.kind {
            IrExprKind::Record { fields, .. } => {
                let Some(last_bang) = record_last_bang_fields(fields) else {
                    return;
                };
                hoist_record_fields_upto(fields, last_bang, vt, hoists);
            }
            IrExprKind::Tuple { elements } => {
                let Some(last_slot) =
                    elements.iter().rposition(|e| record_last_bang(e).is_some())
                else {
                    return;
                };
                for (idx, slot) in elements.iter_mut().enumerate() {
                    if idx > last_slot {
                        break;
                    }
                    if let IrExprKind::Record { fields, .. } = &mut slot.kind {
                        let upto = if idx == last_slot {
                            match record_last_bang_fields(fields) {
                                Some(b) => b,
                                None => fields.len().saturating_sub(1),
                            }
                        } else {
                            fields.len().saturating_sub(1)
                        };
                        hoist_record_fields_upto(fields, upto, vt, hoists);
                    } else if !trivially_pure(slot) {
                        hoists.push(hoist_to_bind(slot, vt, "__tup_slot"));
                    }
                }
            }
            _ => {}
        }
    }

    fn record_last_bang_fields(
        fields: &[(almide_lang::intern::Sym, IrExpr)],
    ) -> Option<usize> {
        fields.iter().rposition(|(_, fe)| bang_bearing(fe))
    }

    fn rewrite_block(stmts: &mut Vec<IrStmt>, vt: &mut VarTable) {
        let mut i = 0;
        while i < stmts.len() {
            let mut hoists: Vec<IrStmt> = Vec::new();
            match &mut stmts[i].kind {
                IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => {
                    rewrite_expr(value, vt);
                    hoist_record_literal_call_args(value, vt, &mut hoists);
                    hoist_scalar_call_record_fields(value, vt, &mut hoists);
                    hoist_bang_record_fields(value, vt, &mut hoists);
                }
                IrStmtKind::Expr { expr } => rewrite_expr(expr, vt),
                _ => {}
            }
            let has_hoists = !hoists.is_empty();
            for (k, h) in hoists.into_iter().enumerate() {
                stmts.insert(i + k, h);
            }
            if !has_hoists {
                i += 1;
            }
        }
    }

    fn rewrite_expr(e: &mut IrExpr, vt: &mut VarTable) {
        match &mut e.kind {
            IrExprKind::Block { stmts, expr } => {
                rewrite_block(stmts, vt);
                if let Some(t) = expr.as_deref_mut() {
                    rewrite_expr(t, vt);
                    let mut hoists: Vec<IrStmt> = Vec::new();
                    hoist_bang_record_fields(t, vt, &mut hoists);
                    stmts.extend(hoists);
                }
            }
            IrExprKind::If { cond, then, else_ } => {
                rewrite_expr(cond, vt);
                rewrite_expr(then, vt);
                rewrite_expr(else_, vt);
            }
            IrExprKind::While { cond, body } => {
                rewrite_expr(cond, vt);
                rewrite_block(body, vt);
            }
            _ => {}
        }
    }

    pub(crate) fn rewrite_expr_entry(e: &mut IrExpr, vt: &mut VarTable) {
        rewrite_expr(e, vt);
        let mut hoists: Vec<IrStmt> = Vec::new();
        hoist_bang_record_fields(e, vt, &mut hoists);
        if !hoists.is_empty() {
            let ty = e.ty.clone();
            let tail = std::mem::replace(
                e,
                IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: None, def_id: None },
            );
            *e = IrExpr {
                kind: IrExprKind::Block { stmts: hoists, expr: Some(Box::new(tail)) },
                ty,
                span: None,
                def_id: None,
            };
        }
    }
}

pub(crate) use hoist_impl::rewrite_expr_entry as hoist_rewrite_expr;

pub(crate) fn calls_p4_is_small_int(ty: &almide_lang::types::Ty) -> bool {
    use almide_lang::types::Ty;
    matches!(
        ty,
        Ty::Int8
            | Ty::Int16
            | Ty::Int32
            | Ty::Int64
            | Ty::UInt8
            | Ty::UInt16
            | Ty::UInt32
            | Ty::UInt64
            | Ty::Float32
    )
}
