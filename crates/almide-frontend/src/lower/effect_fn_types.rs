fn normalize_effect_fn_types(program: &mut IrProgram) {
    use almide_ir::visit_mut::IrMutVisitor;
    let mut v = EffectFnNorm;
    for f in program.functions.iter_mut().chain(program.modules.iter_mut().flat_map(|m| m.functions.iter_mut())) {
        for p in f.params.iter_mut() {
            norm_effect_fn_in_place(&mut p.ty);
        }
        norm_effect_fn_in_place(&mut f.ret_ty);
        v.visit_expr_mut(&mut f.body);
    }
    for tl in program.top_lets.iter_mut() {
        norm_effect_fn_in_place(&mut tl.ty);
        v.visit_expr_mut(&mut tl.value);
    }
    for td in program.type_decls.iter_mut() {
        norm_type_decl_effect_fns(&mut td.kind);
    }
    for entry in program.var_table.entries.iter_mut() {
        norm_effect_fn_in_place(&mut entry.ty);
    }
}

fn norm_effect_fn(ty: &Ty) -> Ty {
    use almide_lang::types::constructor::TypeConstructorId;
    let mapped = ty.map_children(&mut |c: &Ty| norm_effect_fn(c));
    match mapped {
        Ty::Fn { params, ret, is_effect: true } => Ty::Fn {
            params,
            ret: Box::new(Ty::Applied(TypeConstructorId::Result, vec![*ret, Ty::String].into())),
            is_effect: false,
        },
        other => other,
    }
}

fn has_effect_fn(ty: &Ty) -> bool {
    ty.any_node(&mut |t| matches!(t, Ty::Fn { is_effect: true, .. }))
}

fn norm_effect_fn_in_place(ty: &mut Ty) {
    if has_effect_fn(ty) {
        *ty = norm_effect_fn(ty);
    }
}

fn norm_type_decl_effect_fns(kind: &mut almide_ir::IrTypeDeclKind) {
    let norm_fields = |fields: &mut [almide_ir::IrFieldDecl]| fields.iter_mut().for_each(|fd| norm_effect_fn_in_place(&mut fd.ty));
    match kind {
        almide_ir::IrTypeDeclKind::Record { fields } => norm_fields(fields),
        almide_ir::IrTypeDeclKind::Variant { cases, .. } => {
            for c in cases.iter_mut() {
                match &mut c.kind {
                    almide_ir::IrVariantKind::Tuple { fields } => fields.iter_mut().for_each(norm_effect_fn_in_place),
                    almide_ir::IrVariantKind::Record { fields } => norm_fields(fields),
                    almide_ir::IrVariantKind::Unit => {}
                }
            }
        }
        almide_ir::IrTypeDeclKind::Alias { target } => norm_effect_fn_in_place(target),
    }
}

struct EffectFnNorm;

impl almide_ir::visit_mut::IrMutVisitor for EffectFnNorm {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        norm_effect_fn_in_place(&mut expr.ty);
        if let IrExprKind::Lambda { params, .. } = &mut expr.kind {
            params.iter_mut().for_each(|(_, pt)| norm_effect_fn_in_place(pt));
        }
        if let IrExprKind::Call { type_args, .. } = &mut expr.kind {
            type_args.iter_mut().for_each(norm_effect_fn_in_place);
        }
        almide_ir::visit_mut::walk_expr_mut(self, expr);
    }
    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        if let IrStmtKind::Bind { ty, .. } = &mut stmt.kind {
            norm_effect_fn_in_place(ty);
        }
        almide_ir::visit_mut::walk_stmt_mut(self, stmt);
    }
    fn visit_pattern_mut(&mut self, pat: &mut IrPattern) {
        if let IrPattern::Bind { ty, .. } | IrPattern::As { ty, .. } = pat {
            norm_effect_fn_in_place(ty);
        }
        almide_ir::visit_mut::walk_pattern_mut(self, pat);
    }
}
