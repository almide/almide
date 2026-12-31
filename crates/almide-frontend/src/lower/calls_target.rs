pub(super) fn lower_call_target(ctx: &mut LowerCtx, callee: &ast::Expr) -> CallTarget {
    match &callee.kind {
        ast::ExprKind::Ident { name, .. } | ast::ExprKind::TypeName { name, .. } => {
            if let Some(var_id) = ctx.lookup_var(name) {
                let use_ty = ctx.expr_ty(callee);
                let stored = ctx.var_table.get(var_id).ty.clone();
                if matches!(use_ty, Ty::Fn { .. })
                    || matches!(stored, Ty::Fn { .. })
                    || matches!(strip_result_ok(&stored), Ty::Fn { .. })
                {
                    let callee_ty = if matches!(use_ty, Ty::Fn { .. }) {
                        use_ty
                    } else {
                        strip_result_ok(&stored)
                    };
                    return CallTarget::Computed {
                        callee: Box::new(ctx.mk(IrExprKind::Var { id: var_id }, callee_ty, callee.span)),
                    };
                }
            }
            if let Some(module) = ctx.env.selective_fn_module(name) {
                return CallTarget::Module { module, func: *name, def_id: ctx.def_map.get(&sym(&format!("{}.{}", module, name))).copied() };
            }
            if let Some((module, _)) = ctx.env.selective_top_let(name) {
                let callee_ty = ctx.expr_ty(callee);
                if let Some(callee) = crate::lower::expressions::module_top_let_ref(ctx, module, *name, &callee_ty, callee.span) {
                    return CallTarget::Computed { callee: Box::new(callee) };
                }
            }
            if matches!(callee.kind, ast::ExprKind::TypeName { .. }) {
                let cur_mod = ctx.current_module.map(|m| m.as_str());
                if ctx.env.lookup_ctor_in(name, cur_mod).is_none()
                    && let Some(key) = ctx.env.opaque_alias_key(name.as_str(), cur_mod)
                {
                    return CallTarget::Named { name: key };
                }
            }
            CallTarget::Named { name: *name }
        }
        ast::ExprKind::Member { object, field, .. } => lower_call_target_member(ctx, callee, object, field),
        _ => {
            let ir_callee = lower_expr(ctx, callee);
            CallTarget::Computed { callee: Box::new(ir_callee) }
        }
    }
}

fn lower_call_target_member(ctx: &mut LowerCtx, callee: &ast::Expr, object: &ast::Expr, field: &Sym) -> CallTarget {
    if let Some(t) = lower_call_target_cross_module_type(ctx, object, field) {
        return t;
    }
    if let Some(t) = lower_call_target_module_top_let(ctx, callee, object, field) {
        return t;
    }
    if let Some(t) = lower_call_target_module_call(ctx, object, field) {
        return t;
    }
    if let Some(dotted) = ctx.env.import_table.resolve_dotted_path(&object.kind) {
        return CallTarget::Module { module: sym(&dotted), func: *field, def_id: ctx.def_map.get(&sym(&format!("{}.{}", dotted, field))).copied() };
    }
    if let Some(t) = lower_call_target_typename(ctx, object, field) {
        return t;
    }
    let obj_ty = ctx.expr_ty(object);
    if let Some(t) = lower_call_target_record_field(ctx, callee, object, field, &obj_ty) {
        return t;
    }
    if let Some(t) = lower_call_target_builtin_module(ctx, object, field, &obj_ty) {
        return t;
    }
    if let Some(t) = lower_call_target_convention_method(ctx, object, field, &obj_ty) {
        return t;
    }
    if let Some(t) = lower_call_target_protocol_typevar(ctx, object, field, &obj_ty) {
        return t;
    }
    if let Some(t) = lower_call_target_cross_module_ufcs(ctx, object, field, &obj_ty) {
        return t;
    }
    let ir_obj = lower_expr(ctx, object);
    CallTarget::Method { object: Box::new(ir_obj), method: *field }
}

fn lower_call_target_cross_module_type(ctx: &mut LowerCtx, object: &ast::Expr, field: &Sym) -> Option<CallTarget> {
    if let ast::ExprKind::Member { object: inner, field: type_name } = &object.kind {
        if let ast::ExprKind::Ident { name: module, .. } = &inner.kind {
            if ctx.lookup_var(module).is_none()
                && ctx.env.import_table.resolve(module).is_some()
            {
                let key = sym(&format!("{}.{}", type_name, field));
                if ctx.env.functions.contains_key(&key) {
                    return Some(CallTarget::Named { name: key });
                }
            }
        }
    }
    None
}

fn lower_call_target_module_top_let(ctx: &mut LowerCtx, callee: &ast::Expr, object: &ast::Expr, field: &Sym) -> Option<CallTarget> {
    let ast::ExprKind::Ident { name: module, .. } = &object.kind else { return None };
    if ctx.lookup_var(module).is_some()
        || !(ctx.env.user_modules.contains(module) || ctx.env.import_table.aliases.contains_key(module))
    {
        return None;
    }
    let resolved = ctx.env.import_table.resolve(module).map(|s| s.to_string()).unwrap_or_else(|| module.to_string());
    if ctx.env.functions.contains_key(&sym(&format!("{}.{}", resolved, field))) {
        return None;
    }
    let ty = ctx.expr_ty(callee);
    let (var_id, def_id) = crate::lower::expressions::module_top_let_var(ctx, *module, *field, &ty)?;
    let span = callee.span;
    let var = match def_id {
        Some(def_id) => ctx.mk_def(IrExprKind::Var { id: var_id }, ty, span, def_id),
        None => ctx.mk(IrExprKind::Var { id: var_id }, ty, span),
    };
    Some(CallTarget::Computed { callee: Box::new(var) })
}

fn lower_call_target_module_call(ctx: &mut LowerCtx, object: &ast::Expr, field: &Sym) -> Option<CallTarget> {
    if let ast::ExprKind::Ident { name: module, .. } = &object.kind {
        if ctx.lookup_var(module).is_none() && (module == "fan"
            || crate::stdlib::is_stdlib_module(module) || crate::stdlib::is_any_stdlib(module)
            || ctx.env.user_modules.contains(module)
            || ctx.env.import_table.aliases.contains_key(module)
            || module.as_str().starts_with('.'))
        {
            let resolved = ctx.env.import_table.resolve(module).unwrap_or(*module);
            if let Some((type_name, _)) = ctx.env.lookup_ctor_owned(field, resolved.as_str()) {
                let qualified = format!("{}.{}", resolved.as_str(), type_name.as_str());
                if ctx.env.types.contains_key(&sym(&qualified)) {
                    return Some(CallTarget::Named { name: *field });
                }
            }
            let resolved = ctx.env.import_table.resolve(module).unwrap_or(*module);
            return Some(CallTarget::Module { module: resolved, func: *field, def_id: ctx.def_map.get(&sym(&format!("{}.{}", resolved, field))).copied() });
        }
        if ctx.lookup_var(module).is_none() {
            let key = format!("{}.{}", module, field);
            if ctx.env.functions.contains_key(&sym(&key))
                || ctx.find_convention_fn(&Ty::Named(sym(module), Default::default()), field).is_some()
            {
                return Some(CallTarget::Named { name: sym(&key) });
            }
        }
    }
    None
}

fn lower_call_target_typename(ctx: &mut LowerCtx, object: &ast::Expr, field: &Sym) -> Option<CallTarget> {
    if let ast::ExprKind::TypeName { name: type_name, .. } = &object.kind {
        let key = format!("{}.{}", type_name, field);
        let tv = sym(type_name);
        let is_requirement = ctx.protocol_bounds.get(&tv).is_some_and(|protos| protos.iter().any(|p| {
            ctx.env.protocols.get(&sym(p)).is_some_and(|d| d.methods.iter().any(|m| m.name == *field))
        }));
        if is_requirement {
            return Some(CallTarget::Named { name: sym(&key) });
        }
        if ctx.env.functions.contains_key(&sym(&key))
            || ctx.find_convention_fn(&Ty::Named(sym(type_name), Default::default()), field).is_some()
        {
            return Some(CallTarget::Named { name: sym(&key) });
        }
    }
    None
}

fn lower_call_target_record_field(ctx: &mut LowerCtx, callee: &ast::Expr, object: &ast::Expr, field: &Sym, obj_ty: &Ty) -> Option<CallTarget> {
    let resolved = ctx.env.resolve_named(obj_ty);
    let fn_field = match &resolved {
        Ty::Record { fields } | Ty::OpenRecord { fields } => {
            fields.iter().find(|(n, _)| *n == *field)
                .and_then(|(_, t)| if matches!(t, Ty::Fn { .. }) { Some(()) } else { None })
        }
        _ => None,
    };
    if fn_field.is_some() {
        let ir_obj = lower_expr(ctx, object);
        let field_ty = ctx.expr_ty(callee);
        let member = ctx.mk(IrExprKind::Member { object: Box::new(ir_obj), field: *field }, field_ty, callee.span);
        return Some(CallTarget::Computed { callee: Box::new(member) });
    }
    None
}

fn lower_call_target_builtin_module(ctx: &mut LowerCtx, object: &ast::Expr, field: &Sym, obj_ty: &Ty) -> Option<CallTarget> {
    let builtin_module = builtin_module_for(obj_ty);
    if let Some(module) = builtin_module {
        let key = format!("{}.{}", module, field);
        if ctx.env.functions.contains_key(&sym(&key))
            || crate::stdlib::resolve_ufcs_candidates(field).contains(&module)
            || almide_lang::fallible_hofs::is_fallible_carrier(module, field)
        {
            let ir_obj = lower_expr(ctx, object);
            return Some(CallTarget::Method { object: Box::new(ir_obj), method: sym(&key) });
        }
    }
    None
}

fn builtin_module_for(obj_ty: &Ty) -> Option<&'static str> {
    obj_ty.stdlib_module()
}

fn lower_call_target_convention_method(ctx: &mut LowerCtx, object: &ast::Expr, field: &Sym, obj_ty: &Ty) -> Option<CallTarget> {
    let type_name_opt = match obj_ty {
        Ty::Named(name, _) => Some(name.to_string()),
        Ty::Record { .. } | Ty::Variant { .. } => {
            ctx.env.types.iter().find_map(|(name, ty)| {
                if ty == obj_ty && almide_base::names::is_type_side_name(name.as_str()) {
                    Some(name.to_string())
                } else { None }
            })
        }
        _ => None,
    };
    if let Some(type_name) = type_name_opt {
        let resolved = crate::canonicalize::registration::convention_emit_key(ctx.env, &type_name, field)
            .or_else(|| ctx.find_convention_fn(&Ty::Named(sym(&type_name), Default::default()), field));
        if let Some(key) = resolved {
            let ir_obj = lower_expr(ctx, object);
            return Some(CallTarget::Method { object: Box::new(ir_obj), method: key });
        }
    }
    None
}

fn lower_call_target_typevar_for_field(ctx: &mut LowerCtx, field: &Sym, obj_ty: &Ty) -> Option<Sym> {
    if let Ty::TypeVar(tv) = obj_ty {
        return Some(*tv);
    }
    for (tv, protos) in ctx.protocol_bounds.iter() {
        for proto_name in protos {
            if let Some(proto_def) = ctx.env.protocols.get(&sym(proto_name)) {
                if proto_def.methods.iter().any(|m| m.name == *field) {
                    return Some(*tv);
                }
            }
        }
    }
    None
}

fn lower_call_target_protocol_typevar(ctx: &mut LowerCtx, object: &ast::Expr, field: &Sym, obj_ty: &Ty) -> Option<CallTarget> {
    let tv_from_obj = lower_call_target_typevar_for_field(ctx, field, obj_ty)?;
    if let Some(proto_names) = ctx.protocol_bounds.get(&tv_from_obj).cloned() {
        for proto_name in &proto_names {
            if let Some(proto_def) = ctx.env.protocols.get(&sym(proto_name)) {
                if proto_def.methods.iter().any(|m| m.name == *field) {
                    let ir_obj = lower_expr(ctx, object);
                    let convention_key = sym(&format!("{}.{}", tv_from_obj, field));
                    return Some(CallTarget::Method { object: Box::new(ir_obj), method: convention_key });
                }
            }
        }
    }
    None
}

fn lower_call_target_cross_module_ufcs(ctx: &mut LowerCtx, object: &ast::Expr, field: &Sym, obj_ty: &Ty) -> Option<CallTarget> {
    if let Ty::Named(type_name, _) = obj_ty {
        let defining_module = match type_name.as_str().rsplit_once('.') {
            Some((m, _)) => Some(m.to_string()),
            None => {
                let needle = format!(".{}", type_name.as_str());
                ctx.env.types.keys()
                    .find(|k| {
                        let s = k.as_str();
                        s.ends_with(&needle) && s.len() > type_name.as_str().len() + 1
                    })
                    .map(|k| k.as_str()[..k.as_str().len() - type_name.as_str().len() - 1].to_string())
            }
        };
        if let Some(module) = defining_module {
            let key = format!("{}.{}", module, field);
            if ctx.env.functions.contains_key(&sym(&key)) {
                let ir_obj = lower_expr(ctx, object);
                return Some(CallTarget::Method { object: Box::new(ir_obj), method: sym(&key) });
            }
        }
    }
    None
}

pub(crate) fn qualify_callee_module_idents(expr: &mut ast::Expr, module: Sym, env: &crate::types::TypeEnv) {
    let callee_aliases = env.module_import_aliases.get(&module);
    ast::visit_expr_mut(expr, &mut |e| {
        if let ast::ExprKind::Member { object, .. } = &mut e.kind
            && let ast::ExprKind::Ident { name: alias } = &mut object.kind
            && let Some(target) = callee_aliases.and_then(|a| a.get(alias))
            && !names_callee_module_item(env, module, *alias)
        {
            *alias = caller_name_of(env, *target);
            return;
        }
        let name = match &e.kind {
            ast::ExprKind::Ident { name } | ast::ExprKind::TypeName { name } => *name,
            _ => return,
        };
        if !names_callee_module_item(env, module, name) {
            return;
        }
        let obj = ast::Expr::new(e.id, e.span, ast::ExprKind::Ident { name: caller_name_of(env, module) });
        e.kind = ast::ExprKind::Member { object: Box::new(obj), field: name };
    });
}

fn caller_name_of(env: &crate::types::TypeEnv, module: Sym) -> Sym {
    if env.import_table.aliases.get(&module) == Some(&module) {
        return module;
    }
    env.import_table.aliases.iter()
        .filter(|(_, target)| **target == module)
        .map(|(alias, _)| *alias)
        .min_by(|a, b| a.as_str().cmp(b.as_str()))
        .unwrap_or_else(|| if env.import_table.is_module(module.as_str()) || module.as_str().contains('.') { module } else { sym(&format!(".{module}")) })
}

fn names_callee_module_item(env: &crate::types::TypeEnv, module: Sym, name: Sym) -> bool {
    let qualified = sym(&format!("{}.{}", module, name));
    env.top_lets.contains_key(&qualified)
        || env.functions.contains_key(&qualified)
        || env.constructors.get(&name).is_some_and(|cands| cands.iter().any(|(_, owner, _)| *owner == Some(module)))
}

pub(crate) fn substitute_call_params(expr: &mut ast::Expr, param_values: &std::collections::HashMap<Sym, ast::Expr>) {
    ast::visit_expr_mut(expr, &mut |e| {
        if let ast::ExprKind::Ident { name } = &e.kind {
            if let Some(repl) = param_values.get(name) {
                if !matches!(&repl.kind, ast::ExprKind::Ident { name: rn } if rn == name) {
                    *e = repl.clone();
                }
            }
        }
    });
}
