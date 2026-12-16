fn render_string_interp(ctx: &RenderContext, parts: &[IrStringPart]) -> String {
    let mut fmt_parts = Vec::new();
    let mut arg_parts = Vec::new();
    for part in parts {
        match part {
            IrStringPart::Lit { value } => {
                fmt_parts.push(super::helpers::escape_rust_fmt_str(value));
            }
            IrStringPart::Expr { expr } => {
                fmt_parts.push("{}".to_string());
                let rendered = global_read_place(ctx, expr).unwrap_or_else(|| render_expr(ctx, expr));
                if ty_needs_repr(ctx, &expr.ty) {
                    arg_parts.push(format!("almide_repr(&({rendered}))"));
                } else if let (depth @ 1.., _) = peel_newtypes(ctx, &expr.ty) {
                    arg_parts.push(format!("({rendered}){}", ".0".repeat(depth)));
                } else {
                    arg_parts.push(rendered);
                }
            }
        }
    }
    let format_str_s = fmt_parts.join("");
    let args_s = arg_parts.join(", ");
    let template_str_s = {
        let mut s = String::new();
        for part in parts {
            match part {
                IrStringPart::Lit { value } => s.push_str(value),
                IrStringPart::Expr { expr } => {
                    s.push_str("${");
                    s.push_str(&render_expr(ctx, expr));
                    s.push('}');
                }
            }
        }
        s
    };
    ctx.templates.render_with("string_interp", None, &[], &[("format_str", format_str_s.as_str()), ("args", args_s.as_str()), ("template_str", template_str_s.as_str())])
        .unwrap_or_else(|| "\"...\"".into())
}

fn render_expr_var(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Var { id } = &expr.kind else { unreachable!() };
    let raw_name = ctx.var_name(*id).to_string();
    if ctx.ann.is_shared_mut(id) {
        return format!("{}.get()", raw_name);
    }
    if let Some(info) = ctx.ann.global(*id) {
        use almide_ir::top_let_storage::TopLetStorage as Tls;
        let read = match info.storage {
            Tls::Cell => format!("{}.with(|__almide_cell| __almide_cell.get())", info.static_name),
            Tls::RcRefCell => format!("{}.with(|__almide_cell| (**__almide_cell.borrow()).clone())", info.static_name),
            Tls::Lazy { .. } => ctx.templates
                .render_with("deref_lazy", None, &[], &[("name", info.static_name.as_str())])
                .unwrap_or_else(|| info.static_name.clone()),
            Tls::Const => info.static_name.clone(),
        };
        return read;
    }
    raw_name
}

fn render_expr_if(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::If { cond, then, else_ } = &expr.kind else { unreachable!() };
    let cond_s = super::helpers::paren_head(render_expr(ctx, cond));
    let then_content = render_body_content(ctx, then);
    let else_content = render_body_content(ctx, else_);

    let (then_content, else_content) = if matches!(ctx.target, super::super::pass::Target::Rust)
        && matches!(expr.ty, Ty::String) {
        (
            coerce_to_owned_string(&then_content, then),
            coerce_to_owned_string(&else_content, else_),
        )
    } else {
        (then_content, else_content)
    };

    if then_content.contains('\n') || else_content.contains('\n') {
        let indented_then = indent_lines(&then_content, 4);
        let indented_else = indent_lines(&else_content, 4);
        format!("if {} {{\n{}\n}} else {{\n{}\n}}", cond_s, indented_then, indented_else)
    } else {
        ctx.templates.render_with("if_expr", None, &[], &[("cond", cond_s.as_str()), ("then", then_content.as_str()), ("else", else_content.as_str())])
            .unwrap_or_else(|| format!("if {} {{ {} }} else {{ {} }}", cond_s, then_content, else_content))
    }
}

fn render_expr_block(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Block { stmts, expr: tail } = &expr.kind else { unreachable!() };
    let mut parts: Vec<String> = render_stmts(ctx, stmts).into_iter()
        .map(|s| terminate_stmt(ctx, s))
        .collect();
    if let Some(e) = tail {
        let expr_str = render_expr(ctx, e);
        let is_control_flow = matches!(&e.kind, IrExprKind::Break | IrExprKind::Continue);
        if is_control_flow {
            parts.push(expr_str);
        } else {
            parts.push(ctx.templates.render_with("block_result_expr", None, &[], &[("expr", expr_str.as_str())])
                .unwrap_or_else(|| expr_str.clone()));
        }
    }
    let body = parts.join("\n");
    let indented_body = indent_lines(&body, 4);
    let has_control = stmts.iter().any(|s| match &s.kind {
        IrStmtKind::Expr { expr } => contains_loop_control(expr),
        IrStmtKind::Bind { value, .. } => contains_loop_control(value),
        _ => false,
    }) || tail.as_ref().map_or(false, |e| contains_loop_control(e));
    if has_control {
        format!("{{\n{}\n}}", indented_body)
    } else {
        ctx.templates.render_with("block_expr", None, &[], &[("body", indented_body.as_str())])
            .unwrap_or_else(|| format!("{{\n{}\n}}", indented_body))
    }
}

include!("expressions_loops.rs");

fn rewrite_legacy_almd_rec_names(ctx: &RenderContext, out: &mut String) {
    if !out.contains("AlmdRec") { return; }
    let mut legacy_names: Vec<String> = Vec::new();
    let bytes = out.as_bytes();
    let prefix = b"AlmdRec";
    let mut pos = 0;
    while pos + prefix.len() < bytes.len() {
        if bytes[pos..].starts_with(prefix) {
            let start = pos;
            pos += prefix.len();
            let digit_start = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() { pos += 1; }
            if pos > digit_start {
                let name = std::str::from_utf8(&bytes[start..pos]).unwrap().to_string();
                if !name.contains('_') {
                    legacy_names.push(name);
                }
            }
        } else {
            pos += 1;
        }
    }
    legacy_names.sort();
    legacy_names.dedup();
    for legacy in &legacy_names {
        let matched = ctx.ann.anon_records.iter().find(|(field_names, _)| {
            field_names.iter().all(|f| {
                let pattern = format!("{} {{ {}: ", legacy, f);
                let pattern2 = format!(", {}: ", f);
                out.contains(&pattern) || out.contains(&pattern2)
            })
        });
        if let Some((_, struct_name)) = matched {
            *out = out.replace(legacy, struct_name);
        }
    }
}

fn render_expr_inline_rust(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::InlineRust { template, args } = &expr.kind else { unreachable!() };
    let rendered: Vec<(&str, String)> = args.iter()
        .map(|(name, arg)| (name.as_str(), render_expr(ctx, arg)))
        .collect();

    let mut out = String::with_capacity(template.len());
    let mut rest = template.as_str();
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').and_then(|close| {
            let name = &after[..close];
            rendered.iter()
                .find(|(n, _)| *n == name)
                .map(|(_, text)| (text.as_str(), close))
        }) {
            Some((text, close)) => {
                out.push_str(text);
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);

    rewrite_legacy_almd_rec_names(ctx, &mut out);
    out
}

fn scope_cell_guard_of_call(ctx: &RenderContext, expr: &IrExpr, rendered: String) -> String {
    let takes_cell = match &expr.kind {
        IrExprKind::Call { args, .. } | IrExprKind::TailCall { args, .. } | IrExprKind::RuntimeCall { args, .. } => {
            args.iter().any(|a| borrows_shared_cell_mutably(ctx, a))
        }
        IrExprKind::InlineRust { args, .. } => args.iter().any(|(_, a)| borrows_shared_cell_mutably(ctx, a)),
        _ => false,
    };
    if takes_cell { scope_cell_guard(rendered) } else { rendered }
}

fn borrows_shared_cell_mutably(ctx: &RenderContext, arg: &IrExpr) -> bool {
    let IrExprKind::Borrow { expr: inner, mutable: true, .. } = &arg.kind else { return false };
    let place = strip_place_clones(inner);
    let mut cur = &place;
    let id = loop {
        match &cur.kind {
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => cur = object,
            IrExprKind::Var { id } => break *id,
            _ => return false,
        }
    };
    ctx.ann.is_shared_mut(&id) && !almide_ir::top_let_storage::capture_copy_cell(&ctx.var_table.get(id).ty)
}

fn scope_cell_guard(call: String) -> String {
    format!("{{ let __almide_cell_call = {call}; __almide_cell_call }}")
}

fn render_expr_call(ctx: &RenderContext, expr: &IrExpr) -> String {
    let (IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args }) = &expr.kind else { unreachable!() };
    match target {
        CallTarget::Module { module, func, .. } => {
            let mod_ident = almide_base::names::module_ident(module.as_str());
            let func_ident = func.replace('.', "_");
            let call = render_module_call(ctx, module.as_str(), &format!("almide_rt_{mod_ident}_{func_ident}"), args);
            if almide_lang::stdlib_info::is_stdlib_module(module.as_str()) {
                rc_cow_result_glue(call, &expr.ty)
            } else {
                call
            }
        }
        _ => render_generic_call(ctx, target, args, &expr.ty)
    }
}

fn render_expr_list(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::List { elements } = &expr.kind else { unreachable!() };
    if elements.is_empty() {
        let inner_ty = match &expr.ty {
            Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
                let inner = &args[0];
                let ty = if ty_has_named_typevar(inner) {
                    erase_named_typevars(inner.clone())
                } else {
                    inner.clone()
                };
                if matches!(&ty, Ty::Fn { .. }) {
                    super::helpers::render_type_field_fn(ctx, &ty)
                } else {
                    render_type(ctx, &ty)
                }
            }
            _ => "_".into(),
        };
        if let Some(rendered) = ctx.templates.render_with("empty_list", None, &[], &[("inner_type", inner_ty.as_str())]) {
            return rendered;
        }
    }
    let elems = elements.iter().map(|e| render_expr_owned(ctx, e)).collect::<Vec<_>>().join(", ");
    ctx.templates.render_with("list_literal", None, &[], &[("elements", elems.as_str())])
        .unwrap_or_else(|| format!("[...]"))
}

fn case_literal_defaults<'a>(ctx: &'a RenderContext, ctor: &str, ty: &Ty) -> Option<Vec<(String, &'a IrExpr)>> {
    let Ty::Named(n, _) = ty else { return None };
    if !ctx.ann.enum_cases.get(n.as_str()).is_some_and(|cs| cs.contains(ctor)) || super::literal_is_declared_struct(ctx, ctor, ty) {
        return None;
    }
    Some(ctx.ann.case_default_fields.iter()
        .filter(|((e, c, _), _)| e == n.as_str() && c == ctor)
        .map(|((_, _, f), d)| (f.clone(), d))
        .collect())
}

fn literal_field_is_boxed(ctx: &RenderContext, expr: &IrExpr, name: Option<&Sym>, field: &str) -> bool {
    name.is_some_and(|cn| super::case_field_is_boxed(ctx, Some(&expr.ty), cn.as_str(), field))
        || super::record_field_is_boxed(ctx, &expr.ty, field)
}

fn render_expr_record(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Record { name, fields } = &expr.kind else { unreachable!() };
    let ctor_name_str = name.as_ref().map(|s| s.as_str()).unwrap_or("");
    let explicit_names: std::collections::HashSet<&str> = fields.iter().map(|(k, _)| &**k).collect();
    let mut field_strs: Vec<String> = Vec::new();
    for (k, v) in fields.iter() {
        let mut val_str = render_expr_owned(ctx, v);
        if literal_field_is_boxed(ctx, expr, name.as_ref(), k.as_str()) {
            val_str = format!("AlmideBox::new({})", val_str);
        }
        let fname = ctx.field_ident(k.as_str());
        field_strs.push(ctx.templates.render_with("record_field", None, &[], &[("name", fname.as_str()), ("value", val_str.as_str())])
            .unwrap_or_else(|| format!("{}: {}", fname, val_str)));
    }
    let case_defaults = case_literal_defaults(ctx, ctor_name_str, &expr.ty);
    let mut default_keys: Vec<(String, String)> = match &case_defaults {
        Some(d) => d.iter().map(|(f, _)| (ctor_name_str.to_string(), f.clone())).collect(),
        None => ctx.ann.default_fields.keys()
            .filter(|(cn, _)| cn == ctor_name_str)
            .cloned()
            .collect(),
    };
    if default_keys.is_empty() && almide_base::env::flag("ALMIDE_DEFAULTS_DEBUG") {
        let all: Vec<&String> = ctx.ann.default_fields.keys().map(|(c, _)| c).collect();
        eprintln!("[defaults-miss] ctor={:?} known={:?}", ctor_name_str, all);
    }
    default_keys.sort();
    for (_, field_name) in &default_keys {
        if explicit_names.contains(field_name.as_str()) { continue; }
        let default_expr = match &case_defaults {
            Some(d) => d.iter().find(|(f, _)| f == field_name).map(|(_, e)| *e),
            None => ctx.ann.default_fields.get(&(ctor_name_str.to_string(), field_name.clone())),
        };
        let Some(default_expr) = default_expr else { continue; };
        let mut val_str = render_expr(ctx, default_expr);
        if literal_field_is_boxed(ctx, expr, name.as_ref(), field_name) { val_str = format!("AlmideBox::new({})", val_str); }
        let fname = ctx.field_ident(field_name.as_str());
        field_strs.push(ctx.templates.render_with("record_field", None, &[], &[("name", fname.as_str()), ("value", val_str.as_str())])
            .unwrap_or_else(|| format!("{}: {}", fname, val_str)));
    }
    let fields_str = field_strs.join(", ");
    let mut type_name = name.map(|n| {
        let s = n.as_str();
        s.rsplit('.').next().unwrap_or(s).to_string()
    }).unwrap_or_else(|| {
        match &expr.ty {
            Ty::Named(n, _) => n.to_string(),
            Ty::Record { fields: ty_fields } | Ty::OpenRecord { fields: ty_fields } => {
                let mut names: Vec<String> = ty_fields.iter().map(|(n, _)| n.to_string()).collect();
                names.sort();
                ctx.ann.anon_records.get(&names).cloned().unwrap_or_else(|| names.join("_"))
            }
            _ => render_type(ctx, &expr.ty),
        }
    });
    if let Some(reserved) = ctx.ann.runtime_owned_types.get(&type_name) {
        type_name = reserved.clone();
    }
    if let Some(enum_name) = super::ctor_enum_for(ctx, &type_name, Some(&expr.ty))
        .filter(|_| !super::literal_is_declared_struct(ctx, &type_name, &expr.ty))
    {
        if let Some(rendered) = ctx.templates.render_with("ctor_record", None, &[], &[("enum_name", enum_name.as_str()), ("ctor_name", type_name.as_str()), ("fields", fields_str.as_str())]) {
            return rendered;
        }
        type_name = ctx.templates.render_with("ctor_qualify", None, &[], &[("enum_name", enum_name.as_str()), ("ctor_name", type_name.as_str()), ("fields", fields_str.as_str())])
            .unwrap_or_else(|| format!("{}::{}", enum_name, type_name));
    }
    let fallback = format!("{{ {} }}", fields_str);
    ctx.templates.render_with("record_literal", None, &[], &[("type_name", type_name.as_str()), ("fields", fields_str.as_str())])
        .unwrap_or(fallback)
}

fn render_expr_spread_record(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::SpreadRecord { base, fields } = &expr.kind else { unreachable!() };
    let base_str = render_expr(ctx, base);
    if fields.is_empty() {
        return base_str;
    }
    let fields_str = fields.iter()
        .map(|(k, v)| {
            let val = render_expr(ctx, v);
            let val = if super::record_field_is_boxed(ctx, &expr.ty, k.as_str()) { format!("AlmideBox::new({})", val) } else { val };
            format!("{}: {}", ctx.field_ident(k.as_str()), val)
        })
        .collect::<Vec<_>>()
        .join(", ");
    let type_name = match &expr.ty {
        Ty::Named(n, _) => n.to_string(),
        Ty::Record { fields: ty_fields } | Ty::OpenRecord { fields: ty_fields } => {
            let mut names: Vec<String> = ty_fields.iter().map(|(n, _)| n.to_string()).collect();
            names.sort();
            ctx.ann.anon_records.get(&names).cloned().unwrap_or_else(|| names.join("_"))
        }
        _ => render_type(ctx, &expr.ty),
    };
    ctx.templates.render_with("spread_record", None, &[], &[("type_name", type_name.as_str()), ("fields", fields_str.as_str()), ("base", base_str.as_str())])
        .unwrap_or_else(|| "{ ...spread }".into())
}

fn unwrap_err_coerce_attr(ctx: &RenderContext, inner_ty: &Ty) -> Option<&'static str> {
    if inner_ty.is_option() { return None; }
    let (_, err_ty) = inner_ty.inner2()?;
    let matches_fn_err = ctx.fn_err_ty.as_ref() == Some(err_ty);
    if matches_fn_err {
        None
    } else if matches!(err_ty, Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 && matches!(args[0], Ty::String)) {
        Some("map_err_join")
    } else if !matches!(err_ty, Ty::String) {
        Some("map_err_debug")
    } else {
        None
    }
}

fn unwraps_a_constructor(expr: &IrExpr) -> bool {
    matches!(&expr.kind, IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }
        if matches!(inner.kind, IrExprKind::ResultOk { .. } | IrExprKind::OptionSome { .. }))
}

fn render_expr_try_or_unwrap(ctx: &RenderContext, expr: &IrExpr) -> String {
    let rendered = match &expr.kind {
        IrExprKind::Try { expr: inner } => render_expr_try(ctx, inner),
        _ => render_expr_unwrap(ctx, expr),
    };
    let rendered = if ctx.bang_aborts && !unwraps_a_constructor(expr) {
        let err = ctx.fn_err_ty.as_ref().map_or_else(|| "AlmideString".to_string(), |ty| render_type(ctx, ty));
        format!("(match (|| Ok::<_, {err}>({rendered}))() {{ Ok(__v) => __v, Err(__e) => almide_abort(__e) }})")
    } else {
        rendered
    };
    if expr.ty == Ty::Never { format!("{{ {rendered}; unreachable!() }}") } else { rendered }
}

fn render_expr_unwrap(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Unwrap { expr: inner } = &expr.kind else { unreachable!() };
    if matches!(&inner.kind, IrExprKind::ResultOk { .. } | IrExprKind::OptionSome { .. }) {
        let inner_expr = match &inner.kind {
            IrExprKind::ResultOk { expr } | IrExprKind::OptionSome { expr } => expr,
            _ => unreachable!(),
        };
        return render_expr(ctx, inner_expr);
    }
    if !ctx.bang_unwraps {
        if let IrExprKind::RuntimeCall { symbol, args } = &inner.kind {
            if rc_cow_symbol_is_native_runtime(symbol.as_str()) {
                if let Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Result, rargs) = &inner.ty {
                    if rargs.len() == 2
                        && rc_cow_needs_glue(&rargs[0])
                        && matches!(rargs[1], Ty::String)
                        && render_runtime_ctor_turbofish(ctx, symbol.as_str(), args, &inner.ty).is_none()
                    {
                        let raw = render_runtime_call(ctx, symbol, args);
                        return rc_cow_result_glue(format!("({raw})?"), &rargs[0]);
                    }
                }
            }
        }
    }
    let s = render_expr(ctx, inner);
    if ctx.bang_unwraps {
        format!("({}).unwrap()", s)
    } else {
        if inner.ty.is_option() && ctx.fn_err_ty.is_none() && !ctx.auto_unwrap {
            return format!("({})?", s);
        }
        let when_type = if inner.ty.is_option() { Some("Option") } else { None };
        let err_coerce_attr = unwrap_err_coerce_attr(ctx, &inner.ty);
        let attrs: Vec<&str> = err_coerce_attr.into_iter().collect();
        ctx.templates.render_with("unwrap_expr", when_type, &attrs, &[("inner", s.as_str())])
            .unwrap_or_else(|| format!("({})?", s))
    }
}

fn render_expr_clone(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Clone { expr: inner } = &expr.kind else { unreachable!() };
    if let IrExprKind::Var { id } = &inner.kind {
        if ctx.ann.is_rc_cow(id) {
            let var_name = ctx.var_name(*id).to_string();
            return format!("(*{}).clone()", var_name);
        }
        if ctx.ann.global(*id).is_some() && rc_cow_needs_glue(&inner.ty) {
            let read = render_expr(ctx, inner);
            return rc_cow_result_glue(format!("{read}.clone()"), &inner.ty);
        }
        if global_rc_snapshot(ctx, *id).is_some() {
            return render_expr(ctx, inner);
        }
    }
    if let Some(place) = global_snapshot_place(ctx, inner)
        && !matches!(inner.kind, IrExprKind::Var { .. })
    {
        return format!("{place}.clone()");
    }
    if matches!(inner.kind, IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }) {
        return render_expr(ctx, inner);
    }
    let expr_s = render_expr(ctx, inner);
    ctx.templates.render_with("clone_expr", None, &[], &[("expr", expr_s.as_str())])
        .unwrap_or_else(|| format!("{}.clone()", expr_s))
}

fn try_render_borrow_shared_mut(ctx: &RenderContext, inner: &IrExpr, mutable: bool, as_str: bool) -> Option<String> {
    let deref = if as_str { "*" } else { "" };
    if let IrExprKind::Deref { expr: dinner } = &inner.kind {
        if let IrExprKind::Var { id } = &dinner.kind {
            if !mutable
                && ctx.ann.is_shared_mut(id)
                && !almide_ir::top_let_storage::capture_copy_cell(&ctx.var_table.get(*id).ty)
            {
                let almide_name = source_var_name(ctx, *id);
                return Some(format!("&*{deref}{}.borrow_proven({almide_name:?})", ctx.var_name(*id)));
            }
        }
    }
    let IrExprKind::Var { id } = &inner.kind else { return None; };
    if !ctx.ann.is_shared_mut(id) { return None; }
    if almide_ir::top_let_storage::capture_copy_cell(&ctx.var_table.get(*id).ty) { return None; }
    let var_name = ctx.var_name(*id).to_string();
    Some(if mutable {
        format!("&mut *{}.borrow_mut()", var_name)
    } else {
        format!("&{deref}{}.get()", var_name)
    })
}

fn render_shared_mut_place(ctx: &RenderContext, place: &IrExpr) -> Option<String> {
    let mut path: Vec<String> = Vec::new();
    let mut cur = place;
    let id = loop {
        match &cur.kind {
            IrExprKind::Member { object, field } => {
                path.push(ctx.field_ident(field.as_str()).to_string());
                cur = object;
            }
            IrExprKind::TupleIndex { object, index } => {
                path.push(index.to_string());
                cur = object;
            }
            IrExprKind::Var { id } => break *id,
            _ => return None,
        }
    };
    if !ctx.ann.is_shared_mut(&id) || almide_ir::top_let_storage::capture_copy_cell(&ctx.var_table.get(id).ty) {
        return None;
    }
    let suffix: String = path.iter().rev().map(|f| format!(".{f}")).collect();
    Some(format!("&mut (*{}.borrow_mut()){suffix}", ctx.var_name(id)))
}

fn source_var_name(ctx: &RenderContext, id: VarId) -> String {
    let mut cur = id;
    for _ in 0..8 {
        let name = ctx.var_table.get(cur).name.as_str();
        let cap = ctx.is_temp_named(cur, "__cap_").then(|| name.strip_prefix("__cap_")).flatten();
        let Some(origin) = cap.and_then(|n| n.parse::<u32>().ok()) else {
            return name.to_string();
        };
        if origin as usize >= ctx.var_table.len() {
            return name.to_string();
        }
        cur = VarId(origin);
    }
    ctx.var_table.get(cur).name.as_str().to_string()
}

fn strip_place_clones(place: &IrExpr) -> IrExpr {
    let strip_object = |object: &IrExpr| -> Box<IrExpr> {
        let object = match &object.kind {
            IrExprKind::Clone { expr } if matches!(expr.kind,
                IrExprKind::Var { .. } | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }) => &**expr,
            _ => object,
        };
        Box::new(strip_place_clones(object))
    };
    let kind = match &place.kind {
        IrExprKind::Member { object, field } => IrExprKind::Member { object: strip_object(object), field: *field },
        IrExprKind::TupleIndex { object, index } => IrExprKind::TupleIndex { object: strip_object(object), index: *index },
        _ => return place.clone(),
    };
    IrExpr { kind, ty: place.ty.clone(), span: place.span, def_id: place.def_id }
}

fn render_expr_borrow(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Borrow { expr: inner, as_str, mutable } = &expr.kind else { unreachable!() };
    if !*mutable && let IrExprKind::Lambda { params, body, .. } = &inner.kind {
        return format!("&{}", super::expressions::render_lambda_with(ctx, params, body, false, true));
    }
    if !*mutable && matches!(inner.kind, IrExprKind::IndexAccess { .. }) {
        return format!("(&{})", render_expr(ctx, inner));
    }
    if let Some(rendered) = try_render_borrow_shared_mut(ctx, inner, *mutable, *as_str) {
        return rendered;
    }
    if let Some(rendered) = render_global_snapshot_borrow(ctx, expr) {
        return rendered;
    }
    if *mutable {
        if let IrExprKind::Var { id } = &inner.kind {
            if ctx.ann.is_rc_cow(id) {
                let var_name = ctx.var_name(*id).to_string();
                return format!("{}.make_mut()", var_name);
            }
        }
        if matches!(inner.kind, IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }) {
            let place = strip_place_clones(inner);
            if let Some(rendered) = render_shared_mut_place(ctx, &place) {
                return rendered;
            }
            return format!("&mut {}", render_expr(ctx, &place));
        }
        format!("&mut {}", render_expr(ctx, inner))
    } else if *as_str {
        if let IrExprKind::LitStr { value } = &inner.kind {
            return format!("\"{}\"", super::helpers::escape_rust_str(value));
        }
        format!("&*{}", render_expr(ctx, inner))
    } else {
        if let IrExprKind::Deref { expr: value } = &inner.kind
            && !matches!(value.kind, IrExprKind::Var { .. })
            && !matches!(&value.kind, IrExprKind::Member { object, field } if super::record_field_is_boxed(ctx, &object.ty, field.as_str()))
        {
            return format!("&*({})", render_expr(ctx, value));
        }
        if matches!(inner.kind, IrExprKind::Try { .. } | IrExprKind::Unwrap { .. }) && rc_cow_needs_glue(&inner.ty) {
            return format!("&*&{}", render_expr(ctx, inner));
        }
        format!("&{}", render_expr(ctx, inner))
    }
}

include!("expressions_fan.rs");
