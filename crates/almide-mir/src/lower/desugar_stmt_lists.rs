pub(crate) fn normalize_stmt_lists(body: &mut IrExpr, vt: &mut almide_ir::VarTable) {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    struct N<'a> {
        vt: &'a mut almide_ir::VarTable,
    }
    impl IrMutVisitor for N<'_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let stmts = match &mut e.kind {
                IrExprKind::Block { stmts, .. } => stmts,
                IrExprKind::While { body, .. } | IrExprKind::ForIn { body, .. } => body,
                _ => return,
            };
            bind_nested_list_literal_elems(stmts, self.vt);
            flatten_block_destructures(stmts);
            rewrite_c132_bang_sites(stmts, self.vt);
            flatten_bang_statement_blocks(stmts);
        }
    }
    N { vt }.visit_expr_mut(body);
}

fn bind_nested_list_literal_elems(stmts: &mut Vec<almide_ir::IrStmt>, vt: &mut almide_ir::VarTable) {
    use almide_ir::{IrStmt, IrStmtKind, Mutability};
    use almide_lang::types::constructor::TypeConstructorId;
    let nested = |e: &IrExpr| {
        matches!(&e.kind, IrExprKind::List { elements } if !elements.is_empty())
            && matches!(&e.ty, Ty::Applied(TypeConstructorId::List, a)
                if a.len() == 1 && crate::lower::is_heap_ty(&a[0]))
    };
    let plain = |e: &IrExpr| {
        matches!(
            e.kind,
            IrExprKind::Var { .. }
                | IrExprKind::LitInt { .. }
                | IrExprKind::LitFloat { .. }
                | IrExprKind::LitBool { .. }
                | IrExprKind::LitStr { .. }
        )
    };
    let mut i = 0;
    while i < stmts.len() {
        let IrStmtKind::Bind { value, .. } = &mut stmts[i].kind else {
            i += 1;
            continue;
        };
        let IrExprKind::List { elements } = &mut value.kind else {
            i += 1;
            continue;
        };
        if !elements.iter().any(nested) || !elements.iter().all(|e| nested(e) || plain(e)) {
            i += 1;
            continue;
        }
        let mut binds = Vec::new();
        for el in elements.iter_mut().filter(|e| nested(e)) {
            let ty = el.ty.clone();
            let span = el.span;
            let var = vt.alloc(almide_base::intern::sym("__elem"), ty.clone(), Mutability::Let, None);
            let value = std::mem::replace(
                el,
                IrExpr { kind: IrExprKind::Var { id: var }, ty: ty.clone(), span, def_id: None },
            );
            binds.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span });
        }
        stmts.splice(i..i, binds);
    }
}

fn flatten_block_destructures(stmts: &mut Vec<almide_ir::IrStmt>) {
    use almide_ir::IrStmtKind;
    let mut i = 0;
    while i < stmts.len() {
        let IrStmtKind::BindDestructure { value, .. } = &mut stmts[i].kind else {
            i += 1;
            continue;
        };
        let IrExprKind::Block { stmts: inner, expr: Some(tail) } = &mut value.kind else {
            i += 1;
            continue;
        };
        if inner.is_empty() {
            i += 1;
            continue;
        }
        let hoisted = std::mem::take(inner);
        let t = (**tail).clone();
        *value = t;
        let n = hoisted.len();
        stmts.splice(i..i, hoisted);
        i += n;
    }
}
