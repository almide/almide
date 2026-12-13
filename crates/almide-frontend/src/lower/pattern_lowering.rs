fn applied_arg(ty: &Ty, ctor: TypeConstructorId, index: usize) -> Ty {
    match ty {
        Ty::Applied(id, args) if *id == ctor && args.len() > index => args[index].clone(),
        _ => Ty::Unknown,
    }
}

fn bare_ctor_name(name: &almide_base::intern::Sym) -> almide_base::intern::Sym {
    name.as_str().rsplit_once('.').map(|(_, b)| sym(b)).unwrap_or(*name)
}

pub(super) fn lower_pattern(ctx: &mut LowerCtx, pat: &ast::Pattern, ty: &Ty) -> IrPattern {
    match pat {
        ast::Pattern::Or { alts } => match alts.first() {
            Some(first) => lower_pattern(ctx, first, ty),
            None => IrPattern::Wildcard,
        },
        ast::Pattern::Wildcard => IrPattern::Wildcard,
        ast::Pattern::Ident { name } => {
            let var = ctx.define_var(name, ty.clone(), Mutability::Let, None);
            IrPattern::Bind { var, ty: ty.clone() }
        }
        ast::Pattern::As { name, inner } => {
            let var = ctx.define_var(name, ty.clone(), Mutability::Let, None);
            IrPattern::As {
                var,
                ty: ty.clone(),
                inner: Box::new(lower_pattern(ctx, inner, ty)),
            }
        }
        ast::Pattern::Literal { value } => lower_pattern_literal(ctx, value, ty),
        ast::Pattern::Constructor { name, args } => {
            let bare_name = bare_ctor_name(name);
            let payload_tys = get_constructor_payload_tys_from_subject(ctx, name, ty);
            let ir_args = args.iter().enumerate().map(|(i, a)| {
                let arg_ty = payload_tys.get(i).cloned().unwrap_or(Ty::Unknown);
                lower_pattern(ctx, a, &arg_ty)
            }).collect();
            IrPattern::Constructor { name: ctor_pattern_name(ctx, &bare_name, ty), args: ir_args }
        }
        ast::Pattern::RecordPattern { name, fields, rest } =>
            lower_pattern_record(ctx, name, fields, *rest, ty),
        ast::Pattern::Tuple { elements } => {
            let elem_tys = match ty {
                Ty::Tuple(tys) => tys.to_vec(),
                _ => vec![Ty::Unknown; elements.len()],
            };
            let ir_elems = elements.iter().enumerate().map(|(i, e)| {
                lower_pattern(ctx, e, elem_tys.get(i).unwrap_or(&Ty::Unknown))
            }).collect();
            IrPattern::Tuple { elements: ir_elems }
        }
        ast::Pattern::Some { inner } => {
            let inner_ty = applied_arg(ty, TypeConstructorId::Option, 0);
            IrPattern::Some { inner: Box::new(lower_pattern(ctx, inner, &inner_ty)) }
        }
        ast::Pattern::None => IrPattern::None,
        ast::Pattern::Ok { inner } => {
            let inner_ty = applied_arg(ty, TypeConstructorId::Result, 0);
            IrPattern::Ok { inner: Box::new(lower_pattern(ctx, inner, &inner_ty)) }
        }
        ast::Pattern::Err { inner } => {
            let inner_ty = applied_arg(ty, TypeConstructorId::Result, 1);
            IrPattern::Err { inner: Box::new(lower_pattern(ctx, inner, &inner_ty)) }
        }
        ast::Pattern::List { elements, rest } => {
            let elem_ty = applied_arg(ty, TypeConstructorId::List, 0);
            let ir_elems = elements.iter().map(|e| lower_pattern(ctx, e, &elem_ty)).collect();
            let ir_rest = rest.as_ref().map(|r| {
                Box::new(match r {
                    Some(name) => {
                        let var = ctx.define_var(name, ty.clone(), Mutability::Let, None);
                        IrPattern::Bind { var, ty: ty.clone() }
                    }
                    None => IrPattern::Wildcard,
                })
            });
            IrPattern::List { elements: ir_elems, rest: ir_rest }
        }
    }
}

fn lower_pattern_literal(ctx: &mut LowerCtx, value: &ast::Expr, matched: &Ty) -> IrPattern {
    let Some((kind, ty)) = scalar_pattern_literal(value) else {
        return IrPattern::Literal { expr: lower_expr(ctx, value) };
    };
    let (kind, ty) = match kind {
        IrExprKind::LitFloat { value } if matches!(ctx.env.resolve_named(matched), Ty::Float32) =>
            (IrExprKind::LitFloat { value: f64::from(value as f32) }, Ty::Float32),
        other => (other, ty),
    };
    IrPattern::Literal { expr: ctx.mk(kind, ty, value.span) }
}

fn scalar_pattern_literal(value: &ast::Expr) -> Option<(IrExprKind, Ty)> {
    match &value.kind {
        ast::ExprKind::Int { raw, .. } =>
            Some((IrExprKind::LitInt { value: crate::literals::int_value(raw) }, Ty::Int)),
        ast::ExprKind::Float { value: v, .. } => Some((IrExprKind::LitFloat { value: *v }, Ty::Float)),
        ast::ExprKind::String { value: v, .. } => Some((IrExprKind::LitStr { value: v.clone() }, Ty::String)),
        ast::ExprKind::Bool { value: v, .. } => Some((IrExprKind::LitBool { value: *v }, Ty::Bool)),
        ast::ExprKind::Paren { expr } => scalar_pattern_literal(expr),
        ast::ExprKind::Unary { op, operand } if op.as_str() == "-" => match scalar_pattern_literal(operand)? {
            (IrExprKind::LitInt { value: v }, ty) => Some((IrExprKind::LitInt { value: -v }, ty)),
            (IrExprKind::LitFloat { value: v }, ty) => Some((IrExprKind::LitFloat { value: -v }, ty)),
            _ => None,
        },
        _ => None,
    }
}

fn lower_pattern_record(
    ctx: &mut LowerCtx,
    name: &almide_base::intern::Sym,
    fields: &[ast::FieldPattern],
    rest: bool,
    subject_ty: &Ty,
) -> IrPattern {
    let pat_name = struct_pattern_name(ctx, name, subject_ty);
    let field_ty_of = |ctx: &LowerCtx, field: &str| {
        record_case_field_ty_from_subject(ctx, name, field, subject_ty)
            .or_else(|| struct_field_ty_from_subject(ctx, field, subject_ty))
            .unwrap_or_else(|| resolve_record_field_ty(ctx, &pat_name, field))
    };
    let mut ir_fields: Vec<IrFieldPattern> = fields.iter().map(|f| {
        let field_ty = field_ty_of(ctx, &f.name);
        IrFieldPattern {
            name: f.name.to_string(),
            pattern: f.pattern.as_ref().map(|p| lower_pattern(ctx, p, &field_ty)),
        }
    }).collect();
    for (i, f) in fields.iter().enumerate() {
        if f.pattern.is_none() {
            let field_ty = field_ty_of(ctx, &f.name);
            let var = ctx.define_var(&f.name, field_ty.clone(), Mutability::Let, None);
            ir_fields[i].pattern = Some(IrPattern::Bind { var, ty: field_ty });
        }
    }
    IrPattern::RecordPattern { name: pat_name.to_string(), fields: ir_fields, rest }
}

fn struct_pattern_name(ctx: &LowerCtx, written: &almide_base::intern::Sym, subject_ty: &Ty) -> almide_base::intern::Sym {
    let bare = bare_ctor_name(written);
    if let Ty::Variant { cases, .. } = ctx.env.resolve_named(subject_ty)
        && cases.iter().any(|c| c.name == bare)
    {
        return bare;
    }
    let cur_mod = ctx.current_module.map(|m| m.as_str());
    match crate::canonicalize::resolve::canonical_user_type_sym(written.as_str(), &ctx.env.types, cur_mod) {
        Some(key) if matches!(ctx.env.types.get(&key), Some(Ty::Record { .. })) => key,
        _ => bare_ctor_name(written),
    }
}

fn ctor_pattern_name(ctx: &LowerCtx, bare_name: &almide_base::intern::Sym, subject_ty: &Ty) -> String {
    match ctx.env.resolve_named(subject_ty) {
        Ty::Named(t, _)
            if ctx.env.opaque_alias_targets.contains_key(&t)
                && almide_ir::declared_type_name(t.as_str()) == bare_name.as_str() =>
        {
            t.to_string()
        }
        _ => bare_name.to_string(),
    }
}

fn get_constructor_payload_tys_from_subject(ctx: &LowerCtx, written: &almide_base::intern::Sym, subject_ty: &Ty) -> Vec<Ty> {
    let ctor_name = bare_ctor_name(written);
    let resolved = ctx.env.resolve_named(subject_ty);
    if let Ty::Variant { cases, .. } = &resolved {
        if let Some(case) = cases.iter().find(|c| c.name == ctor_name) {
            return match &case.payload {
                crate::types::VariantPayload::Tuple(tys) => tys.clone(),
                crate::types::VariantPayload::Record(fs) => fs.iter().map(|(_, t)| t.clone()).collect(),
                crate::types::VariantPayload::Unit => vec![],
            };
        }
    }
    if let Some((_, case)) = ctx.env.lookup_ctor_written(written.as_str(), ctx.current_module.map(|s| s.as_str())) {
        match &case.payload {
            crate::types::VariantPayload::Tuple(tys) => tys.clone(),
            crate::types::VariantPayload::Record(fs) => fs.iter().map(|(_, t)| t.clone()).collect(),
            crate::types::VariantPayload::Unit => vec![],
        }
    } else if let Ty::Named(tname, _) = subject_ty {
        if let Some(target) = ctx.env.opaque_alias_targets.get(tname) {
            vec![target.clone()]
        } else {
            vec![]
        }
    } else {
        vec![]
    }
}

fn record_case_field_ty_from_subject(ctx: &LowerCtx, written: &almide_base::intern::Sym, field: &str, subject_ty: &Ty) -> Option<Ty> {
    let case_name = bare_ctor_name(written);
    let Ty::Variant { cases, .. } = ctx.env.resolve_named(subject_ty) else { return None };
    let case = cases.into_iter().find(|c| c.name == case_name)?;
    let crate::types::VariantPayload::Record(fs) = case.payload else { return None };
    fs.into_iter().find(|(n, _)| n == field).map(|(_, t)| t)
}

fn struct_field_ty_from_subject(ctx: &LowerCtx, field: &str, subject_ty: &Ty) -> Option<Ty> {
    let Ty::Record { fields } = ctx.env.resolve_named(subject_ty) else { return None };
    fields.into_iter().find(|(n, _)| n == field).map(|(_, t)| t)
}

fn resolve_record_field_ty(ctx: &LowerCtx, record_name: &str, field_name: &str) -> Ty {
    let type_def = ctx.env.types.get(&sym(record_name)).filter(|td| !matches!(td, Ty::Variant { .. }));
    if let Some(type_def) = type_def {
        ctx.resolve_field_ty(type_def, field_name)
    } else if let Some((_, case)) = ctx.env.lookup_ctor_written(record_name, ctx.current_module.map(|s| s.as_str())) {
        if let crate::types::VariantPayload::Record(fs) = &case.payload {
            fs.iter().find(|(n, _)| n == field_name).map(|(_, t)| t.clone()).unwrap_or(Ty::Unknown)
        } else { Ty::Unknown }
    } else { Ty::Unknown }
}
