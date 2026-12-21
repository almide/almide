fn render_iter_chain(ctx: &RenderContext, source: &IrExpr, consume: bool, steps: &[IterStep], collector: &IterCollector) -> String {
    let src = render_expr(ctx, source);
    let by_ref = !consume
        && almide_ir::source_element_receivers(steps, collector)
            .and_then(|r| r.first().map(|(v, _)| *v))
            .is_some_and(|v| ctx.ann.borrowed_loop_vars.contains(&v));
    let counted = (!by_ref)
        .then(|| list_range_bounds(ctx, source).or_else(|| range_literal_fold_bounds(ctx, source, collector)))
        .flatten();
    let reserved = counted.is_some() && matches!(collector, IterCollector::Collect) && steps_keep_length(steps);
    if let [IterStep::Map { lambda }] = steps {
        let list_source = matches!(source.ty, Ty::Applied(almide_lang::types::TypeConstructorId::List, _));
        if consume && counted.is_none() && list_source && matches!(collector, IterCollector::Collect) {
            return format!("AlmideList::map_owned({}, {})", src, render_expr(ctx, lambda));
        }
    }
    let mut chain = if let Some((s, e)) = &counted {
        if reserved { "(__almide_rs..__almide_re)".to_string() } else { format!("({s}..{e})") }
    } else if consume {
        format!("({}).into_iter()", src)
    } else if by_ref {
        format!("({}).iter()", src)
    } else {
        format!("({}).iter().cloned()", src)
    };

    for step in steps {
        match step {
            IterStep::Map { lambda } => chain = format!("{}.map({})", chain, render_expr(ctx, lambda)),
            IterStep::Filter { lambda } => chain = format!("{}.filter({})", chain, render_expr(ctx, lambda)),
            IterStep::FlatMap { lambda } => chain = format!("{}.flat_map({})", chain, render_expr(ctx, lambda)),
            IterStep::FilterMap { lambda } => chain = format!("{}.filter_map({})", chain, render_expr(ctx, lambda)),
            IterStep::Take { n } => chain = format!("{}.take(i64::max({}, 0) as usize)", chain, render_expr(ctx, n)),
            IterStep::Enumerate => chain = format!("{}.enumerate().map(|(__ei, __ex)| (__ei as i64, __ex))", chain),
        }
    }
    if let (true, Some((s, e))) = (reserved, &counted) {
        return format!(
            "{{ let __almide_rs: i64 = {s}; let __almide_re: i64 = {e}; let mut __almide_cv = AlmideList::new(); \
             if __almide_cv.try_reserve_exact(__almide_re.saturating_sub(__almide_rs).max(0) as usize).is_err() {{ almide_abort_oom(); }} \
             __almide_cv.extend({chain}); __almide_cv }}"
        );
    }
    if counted.is_some() {
        let count = match collector {
            IterCollector::Count { lambda } => Some(format!("{}.filter({}).count()", chain, render_expr(ctx, lambda))),
            IterCollector::Len => Some(format!("{}.count()", chain)),
            _ => None,
        };
        if let Some(count) = count {
            return format!(
                "({{ let __almide_cn: usize = {count}; if __almide_cn > i64::MAX as usize {{ almide_abort_oom(); }} __almide_cn as i64 }})"
            );
        }
    }
    let collected = render_iter_collector(ctx, &chain, collector);
    if by_ref && matches!(collector, IterCollector::Find { .. }) {
        return format!("{collected}.cloned()");
    }
    collected
}

fn steps_keep_length(steps: &[IterStep]) -> bool {
    steps.iter().all(|s| matches!(s, IterStep::Map { .. } | IterStep::Enumerate))
}

fn render_iter_collector(ctx: &RenderContext, chain: &str, collector: &IterCollector) -> String {
    match collector {
        IterCollector::Collect => format!("{}.collect::<AlmideList<_>>()", chain),
        IterCollector::Fold { init, lambda } if rc_cow_needs_glue(&init.ty) => format!(
            "{}.fold::<{}, _>({}, {})",
            chain,
            render_type(ctx, &init.ty),
            render_expr(ctx, init),
            render_expr(ctx, lambda)
        ),
        IterCollector::Fold { init, lambda } => format!("{}.fold({}, {})", chain, render_expr(ctx, init), render_expr(ctx, lambda)),
        IterCollector::Any { lambda } => format!("{}.any({})", chain, render_expr(ctx, lambda)),
        IterCollector::All { lambda } => format!("{}.all({})", chain, render_expr(ctx, lambda)),
        IterCollector::Find { lambda } => format!("{}.find({})", chain, render_expr(ctx, lambda)),
        IterCollector::FindIndex { lambda } => format!("{}.position({}).map(|i| i as i64)", chain, render_expr(ctx, lambda)),
        IterCollector::FindMap { lambda } => format!("{}.find_map({})", chain, render_expr(ctx, lambda)),
        IterCollector::Count { lambda } => format!("({}.filter({}).count() as i64)", chain, render_expr(ctx, lambda)),
        IterCollector::Sum { float: false } => format!("{}.fold(0i64, |a: i64, b: i64| a.wrapping_add(b))", chain),
        IterCollector::Sum { float: true } => format!("{}.sum::<f64>()", chain),
        IterCollector::Len => format!("({}.count() as i64)", chain),
    }
}

fn render_binop_matrix(ctx: &RenderContext, op: BinOp, (left, right): (&IrExpr, &IrExpr), l: &str, r: &str) -> String {
    match op {
        BinOp::MulMatrix => rc_cow_result_glue(
            ctx.templates.render_with("matrix_mul", None, &[], &[("left", l), ("right", r)])
                .unwrap_or_else(|| format!("almide_rt_matrix_mul(&{}, &{})", l, r)),
            &Ty::Matrix,
        ),
        BinOp::AddMatrix => rc_cow_result_glue(
            ctx.templates.render_with("matrix_add", None, &[], &[("left", l), ("right", r)])
                .unwrap_or_else(|| format!("almide_rt_matrix_add(&{}, &{})", l, r)),
            &Ty::Matrix,
        ),
        BinOp::SubMatrix => rc_cow_result_glue(
            ctx.templates.render_with("matrix_sub", None, &[], &[("left", l), ("right", r)])
                .unwrap_or_else(|| format!("almide_rt_matrix_sub(&{}, &{})", l, r)),
            &Ty::Matrix,
        ),
        BinOp::ScaleMatrix => {
            let (mat, scalar, scalar_ty) = if matches!(&left.ty, Ty::Matrix) {
                (l, r, &right.ty)
            } else {
                (r, l, &left.ty)
            };
            let scalar = if matches!(scalar_ty, Ty::Int) { format!("(({scalar}) as f64)") } else { scalar.to_string() };
            let scalar = scalar.as_str();
            rc_cow_result_glue(
                ctx.templates.render_with("matrix_scale", None, &[], &[("left", mat), ("right", scalar)])
                    .unwrap_or_else(|| format!("almide_rt_matrix_scale(&{}, {})", mat, scalar)),
                &Ty::Matrix,
            )
        }
        _ => unreachable!("render_binop_matrix called for non-matrix BinOp"),
    }
}

fn binop_symbol(op: BinOp) -> &'static str {
    match op {
        BinOp::AddFloat => "+",
        BinOp::SubFloat => "-",
        BinOp::MulFloat => "*",
        BinOp::DivFloat => "/",
        BinOp::ModFloat => "%",
        BinOp::Lt => "<",
        BinOp::Gt => ">",
        BinOp::Lte => "<=",
        BinOp::Gte => ">=",
        BinOp::And => "&&",
        BinOp::Or => "||",
        _ => "??",
    }
}

fn int_wrapping_method(op: BinOp) -> Option<&'static str> {
    match op {
        BinOp::AddInt => Some("wrapping_add"),
        BinOp::SubInt => Some("wrapping_sub"),
        BinOp::MulInt => Some("wrapping_mul"),
        _ => None,
    }
}

fn render_binop(ctx: &RenderContext, op: BinOp, left: &IrExpr, right: &IrExpr, _ty: &Ty) -> String {
    if matches!(op, BinOp::ConcatStr | BinOp::ConcatList) {
        let ty_tag = if op == BinOp::ConcatStr { "String" } else { "List" };
        let lo = match &left.kind {
            IrExprKind::LitStr { value } if op == BinOp::ConcatStr => format!("\"{}\"", escape_rust_str(value)),
            _ => render_expr_owned(ctx, left),
        };
        let ro = render_expr_owned(ctx, right);
        return ctx
            .templates
            .render_with("concat_expr", Some(ty_tag), &[], &[("left", lo.as_str()), ("right", ro.as_str())])
            .unwrap_or_else(|| format!("concat(_, _)"));
    }

    let (l, r) = if matches!(op, BinOp::Eq | BinOp::Neq) {
        (
            global_read_place(ctx, left).unwrap_or_else(|| render_expr(ctx, left)),
            global_read_place(ctx, right).unwrap_or_else(|| render_expr(ctx, right)),
        )
    } else {
        (render_expr(ctx, left), render_expr(ctx, right))
    };

    if let Some(method) = int_wrapping_method(op) {
        return format!("({l}).{method}({r})");
    }

    match op {
        BinOp::MulMatrix | BinOp::AddMatrix | BinOp::SubMatrix | BinOp::ScaleMatrix =>
            render_binop_matrix(ctx, op, (left, right), l.as_str(), r.as_str()),
        BinOp::Eq => {
            ctx.templates.render_with("eq_expr", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("_ == _"))
        }
        BinOp::Neq => {
            ctx.templates.render_with("ne_expr", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("_ != _"))
        }
        BinOp::PowInt => {
            ctx.templates.render_with("power_expr", Some("Int"), &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("pow(_, _)"))
        }
        BinOp::DivInt => {
            ctx.templates.render_with("div_int", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("almide_div!({}, {})", l, r))
        }
        BinOp::ModInt if matches!(left.ty, Ty::Int)
            && matches!(right.kind, IrExprKind::LitInt { value } if crate::prelude_rem::rem_const_applies(value)) =>
        {
            let IrExprKind::LitInt { value } = right.kind else { unreachable!() };
            format!("almide_rem_const::<{value}>({l})")
        }
        BinOp::ModInt => {
            ctx.templates.render_with("mod_int", None, &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("almide_mod!({}, {})", l, r))
        }
        BinOp::PowFloat if matches!(left.ty, Ty::Float32) || matches!(right.ty, Ty::Float32) => {
            let (lw, rw) = (format!("(({l}) as f64)"), format!("(({r}) as f64)"));
            let pow = ctx.templates.render_with("power_expr", Some("Float"), &[], &[("left", lw.as_str()), ("right", rw.as_str())])
                .unwrap_or_else(|| "pow(_, _)".to_string());
            format!("(({pow}) as f32)")
        }
        BinOp::PowFloat => {
            ctx.templates.render_with("power_expr", Some("Float"), &[], &[("left", l.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("pow(_, _)"))
        }
        _ => {
            let op_str = binop_symbol(op);
            let op_s = op_str.to_string();
            let (l, r) = if is_string_ordering(op, left, right) {
                (coerce_to_owned_string(&l, left), coerce_to_owned_string(&r, right))
            } else {
                (l, r)
            };
            ctx.templates.render_with("binary_op", None, &[], &[("left", l.as_str()), ("op", op_s.as_str()), ("right", r.as_str())])
                .unwrap_or_else(|| format!("({} {} {})", "l", op_str, "r"))
        }
    }
}

fn render_call_expr(ctx: &RenderContext, callee: &str, args: &[IrExpr]) -> String {
    if let Some(rendered) = render_call_through_global_places(ctx, callee, args, false, GlobalPlaceCallee::User, &|a| render_user_call_arg(ctx, a)) {
        return rendered;
    }
    let args_str = args.iter().map(|a| render_user_call_arg(ctx, a))
        .collect::<Vec<_>>().join(", ");
    ctx.templates.render_with("call_expr", None, &[], &[("callee", callee), ("args", args_str.as_str())])
        .unwrap_or_else(|| format!("call(...)"))
}

fn render_user_call_arg(ctx: &RenderContext, arg: &IrExpr) -> String {
    use almide_ir::top_let_storage::TopLetStorage;
    if let IrExprKind::Borrow { expr: inner, as_str: false, mutable: false } = &arg.kind
        && let IrExprKind::Var { id } = &inner.kind
        && let Some(global) = ctx.ann.global(*id)
        && rc_cow_needs_glue(&inner.ty)
    {
        let read = render_expr(ctx, inner);
        let owned = match global.storage {
            TopLetStorage::Cell | TopLetStorage::RcRefCell => read,
            TopLetStorage::Const | TopLetStorage::Lazy { .. } => format!("{read}.clone()"),
        };
        return format!("&{}", rc_cow_result_glue(owned, &inner.ty));
    }
    render_expr_owned(ctx, arg)
}

fn render_global_snapshot_borrow(ctx: &RenderContext, arg: &IrExpr) -> Option<String> {
    let IrExprKind::Borrow { expr: inner, as_str, mutable: false } = &arg.kind else { return None };
    let place = global_snapshot_place(ctx, inner)?;
    Some(if *as_str { format!("&*{place}") } else { format!("&{place}") })
}

pub(crate) fn global_rc_snapshot(ctx: &RenderContext, id: VarId) -> Option<String> {
    use almide_ir::top_let_storage::TopLetStorage;
    let global = ctx.ann.global(id)?;
    matches!(global.storage, TopLetStorage::RcRefCell)
        .then(|| format!("{}.with(|__almide_cell| std::rc::Rc::clone(&*__almide_cell.borrow()))", global.static_name))
}

pub(crate) fn global_snapshot_place(ctx: &RenderContext, expr: &IrExpr) -> Option<String> {
    match &expr.kind {
        IrExprKind::Var { id } => global_rc_snapshot(ctx, *id).map(|s| format!("(*{s})")),
        IrExprKind::Member { object, field } if !super::record_field_is_boxed(ctx, &object.ty, field.as_str()) => {
            Some(format!("{}.{}", global_snapshot_place(ctx, object)?, ctx.field_ident(field.as_str())))
        }
        IrExprKind::TupleIndex { object, index } => Some(format!("{}.{index}", global_snapshot_place(ctx, object)?)),
        _ => None,
    }
}

pub(crate) fn strip_place_clone(expr: &IrExpr) -> &IrExpr {
    match &expr.kind {
        IrExprKind::Clone { expr: inner } => inner,
        _ => expr,
    }
}

pub(crate) fn global_read_place(ctx: &RenderContext, expr: &IrExpr) -> Option<String> {
    let inner = strip_place_clone(expr);
    if rc_cow_needs_glue(&inner.ty) {
        return None;
    }
    global_snapshot_place(ctx, inner)
}

pub(crate) fn global_part_owned(ctx: &RenderContext, expr: &IrExpr) -> Option<String> {
    if matches!(expr.kind, IrExprKind::Var { .. }) {
        return None;
    }
    let place = global_snapshot_place(ctx, expr)?;
    Some(if ty_is_copy_scalar(&expr.ty) { place } else { format!("{place}.clone()") })
}

fn ty_is_copy_scalar(ty: &Ty) -> bool {
    matches!(ty,
        Ty::Int | Ty::Float | Ty::Bool | Ty::Unit
        | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        | Ty::Float32 | Ty::Float64)
}

fn render_generic_call_named(ctx: &RenderContext, name: almide_base::intern::Sym, args: &[IrExpr], result_ty: &almide_lang::types::Ty) -> String {
    if ctx.newtype_ctors.contains_key(&name) && !super::is_enum_case_of(ctx, name.as_str(), result_ty) {
        return render_call_expr(ctx, name.as_str(), args);
    }
    assert!(
        !name.as_str().starts_with("almide_rt_"),
        "walker received Named call with reserved runtime prefix: {} \
         (expected RuntimeCall — see pass_normalize_runtime_calls)",
        name.as_str()
    );
    if let Some(enum_name) = super::ctor_enum_for(ctx, name.as_str(), Some(result_ty)) {
        return render_enum_constructor(ctx, &name, &enum_name, args, result_ty);
    }
    let callee = if name.contains('.') {
        name.replace('.', "_")
    } else {
        super::escape_rust_ident(name.as_str(), ctx.templates)
    };
    render_call_expr(ctx, &callee, args)
}

fn render_generic_call_method(ctx: &RenderContext, object: &IrExpr, method: almide_base::intern::Sym, args: &[IrExpr]) -> String {
    if let Some(full) = render_method_call_full(ctx, object, &method, args) {
        return full;
    }
    if let IrExprKind::Var { id } = &object.kind {
        if ctx.ann.is_rc_cow(id) {
            let is_mutating_method = matches!(method.as_str(),
                "push" | "pop" | "clear" | "extend" | "insert" | "remove"
                | "sort" | "sort_by" | "reverse" | "truncate" | "retain");
            if is_mutating_method {
                let var_name = ctx.var_name(*id).to_string();
                let args_str = args.iter().map(|a| render_expr(ctx, a))
                    .collect::<Vec<_>>().join(", ");
                if args_str.is_empty() {
                    return format!("{}.make_mut().{}()", var_name, method);
                } else {
                    return format!("{}.make_mut().{}({})", var_name, method, args_str);
                }
            }
        }
    }
    let callee = {
        let obj_str = render_expr(ctx, object);
        let needs_parens = matches!(&object.kind,
            IrExprKind::UnOp { .. } | IrExprKind::BinOp { .. }
            | IrExprKind::If { .. } | IrExprKind::Match { .. }
        ) || matches!(&object.kind, IrExprKind::LitFloat { value } if *value < 0.0)
          || matches!(&object.kind, IrExprKind::LitInt { value } if *value < 0);
        let method = if method.as_str() == "to_string" && args.is_empty() && matches!(object.ty, Ty::String) { "to_almide" } else { method.as_str() };
        if needs_parens {
            format!("({}).{}", obj_str, method)
        } else {
            format!("{}.{}", obj_str, method)
        }
    };
    render_call_expr(ctx, &callee, args)
}

fn render_generic_call_computed(ctx: &RenderContext, callee_expr: &IrExpr, args: &[IrExpr]) -> String {
    let callee = if let IrExprKind::Lambda { params, body, .. } = &callee_expr.kind {
        let params_str = params.iter()
            .map(|(id, ty)| {
                let name = ctx.var_name(*id).to_string();
                if ty.has_unresolved_deep() {
                    name
                } else {
                    let ty_str = super::types::render_type(ctx, ty);
                    format!("{}: {}", name, ty_str)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let body_str = render_expr(ctx, body);
        format!("(move |{}| {})", params_str, body_str)
    } else {
        format!("({})", render_expr(ctx, callee_expr))
    };
    render_call_expr(ctx, &callee, args)
}

fn render_generic_call(ctx: &RenderContext, target: &CallTarget, args: &[IrExpr], result_ty: &almide_lang::types::Ty) -> String {
    match target {
        CallTarget::Named { name } => render_generic_call_named(ctx, *name, args, result_ty),
        CallTarget::Method { object, method } => render_generic_call_method(ctx, object, *method, args),
        CallTarget::Computed { callee } => render_generic_call_computed(ctx, callee, args),
        CallTarget::Module { .. } => unreachable!(),
    }
}

fn render_method_call_full(ctx: &RenderContext, object: &IrExpr, method: &str, args: &[IrExpr]) -> Option<String> {
    if method == "join" && args.len() == 1 {
        let obj_str = render_expr(ctx, object);
        let sep_str = render_expr(ctx, &args[0]);
        return Some(format!("almide_rt_list_join(&{}, &*{})", obj_str, sep_str));
    }

    if let Ty::Named(_type_name, type_args) = &object.ty {
        if !method.contains('.') {
            let obj_str = render_expr_owned(ctx, object);
            let mut all_args = vec![obj_str];
            all_args.extend(args.iter().map(|a| render_expr_owned(ctx, a)));
            let func_name = if type_args.is_empty() {
                method.to_string()
            } else {
                almide_ir::mono_instance_name(method, &almide_ir::mono_name::mangle_ty_list(type_args))
            };
            return Some(format!("{}({})", func_name, all_args.join(", ")));
        }
    }

    let is_native_rust_method = matches!(method,
        "clone" | "to_string"
        | "len" | "push" | "pop" | "insert" | "remove" | "contains"
        | "iter" | "into_iter" | "collect" | "is_empty" | "get"
        | "keys" | "values" | "contains_key" | "entry" | "or_insert"
        | "split" | "trim" | "starts_with" | "ends_with" | "replace" | "chars"
        | "to_owned" | "as_str"
        | "is_some" | "is_none" | "unwrap" | "unwrap_or" | "expect"
        | "ok" | "err" | "and_then" | "map_err" | "unwrap_or_else"
        | "ok_or" | "flatten" | "as_ref" | "as_deref"
        | "map" | "filter"
        | "abs" | "powi" | "powf" | "sqrt" | "floor" | "ceil" | "round"
        | "sin" | "cos" | "tan" | "asin" | "acos" | "atan" | "atan2"
        | "exp" | "ln" | "log2" | "log10" | "is_nan" | "is_infinite"
    );

    if !method.contains('.') && !is_native_rust_method {
        let obj_str = render_expr(ctx, object);
        let mut all_args = vec![obj_str];
        all_args.extend(args.iter().map(|a| render_expr(ctx, a)));
        return Some(format!("{}({})", method, all_args.join(", ")));
    }
    if let Some(dot_pos) = method.find('.') {
        let obj_str = render_expr(ctx, object);
        let mut all_args = vec![obj_str];
        all_args.extend(args.iter().map(|a| render_expr(ctx, a)));
        let module = &method[..dot_pos];
        let func = &method[dot_pos+1..];
        let is_convention = almide_base::names::is_type_side_name(module);
        if is_convention {
            let callee = format!("{}_{}", module, func);
            return Some(format!("{}({})", callee, all_args.join(", ")));
        }
        return Some(ctx.templates.render_with("module_call", None, &[], &[("module", module), ("func", func), ("args", all_args.join(", ").as_str())])
            .unwrap_or_else(|| format!("{}.{}()", module, func)));
    }
    None
}

fn result_turbofish_args(ctx: &RenderContext, ty: &Ty) -> Option<(String, String)> {
    match ty {
        Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => {
            let ok_s = match &args[0] {
                Ty::Unknown => "()".to_string(),
                Ty::TypeVar(n) if n.starts_with('?') => "()".to_string(),
                _ => render_type(ctx, &args[0]),
            };
            let err_s = match &args[1] {
                Ty::Unknown => "AlmideString".to_string(),
                Ty::TypeVar(n) if n.starts_with('?') => "AlmideString".to_string(),
                _ => render_type(ctx, &args[1]),
            };
            Some((ok_s, err_s))
        }
        _ => None,
    }
}

fn unit_ctor_owner(ctx: &RenderContext, enum_name: &str, ty: &Ty) -> Option<String> {
    let Ty::Named(_, targs) = ty else { return None };
    if targs.is_empty() || targs.iter().any(|t| t.has_unresolved_deep() || t.contains_typevar()) {
        return None;
    }
    let rendered = render_type(ctx, ty);
    let rest = rendered.strip_prefix(enum_name)?.strip_prefix('<')?;
    Some(format!("{}::<{}", enum_name, rest))
}

fn render_enum_constructor(ctx: &RenderContext, ctor_name: &str, enum_name: &str, args: &[IrExpr], result_ty: &Ty) -> String {
    let boxed_args: Vec<String> = args.iter().enumerate().map(|(i, a)| {
        let rendered = render_expr(ctx, a);
        let needs_box = ctx.ann.recursive_enums.contains(enum_name)
            && (ctx.ann.boxed_case_fields.contains(&(enum_name.to_string(), ctor_name.to_string(), format!("{}", i)))
                || (ty_contains_name(&a.ty, enum_name)
                    && !ctx.ann.boxed_case_fields.iter().any(|(declared, _, _)| declared == enum_name)));
        let is_rc_cow_var = matches!(&a.kind, IrExprKind::Var { id } if ctx.ann.is_rc_cow(id));
        let rendered = if is_rc_cow_var {
            format!("{}.into_inner()", rendered)
        } else { rendered };
        if needs_box && ctx.ann.region_enums.contains(enum_name) {
            format!("almide_rgn_alloc({})", rendered)
        } else if needs_box {
            format!("AlmideBox::new({})", rendered)
        } else {
            rendered
        }
    }).collect();
    let args_str = boxed_args.join(", ");
    if args.is_empty() {
        let pinned = unit_ctor_owner(ctx, enum_name, result_ty);
        let enum_name = pinned.as_deref().unwrap_or(enum_name);
        ctx.templates.render_with("ctor_unit", None, &[], &[("enum_name", enum_name), ("ctor_name", ctor_name), ("args", args_str.as_str())])
            .unwrap_or_else(|| format!("{}::{}", enum_name, ctor_name))
    } else {
        ctx.templates.render_with("ctor_call", None, &[], &[("enum_name", enum_name), ("ctor_name", ctor_name), ("args", args_str.as_str())])
            .unwrap_or_else(|| format!("{}::{}({})", enum_name, ctor_name, args_str))
    }
}

fn is_string_ordering(op: BinOp, left: &IrExpr, right: &IrExpr) -> bool {
    matches!(op, BinOp::Lt | BinOp::Lte | BinOp::Gt | BinOp::Gte)
        && (matches!(left.ty, Ty::String) || matches!(right.ty, Ty::String))
}

fn coerce_to_owned_string(rendered: &str, expr: &IrExpr) -> String {
    let is_bare_string_var = match &expr.kind {
        IrExprKind::Var { .. } => matches!(expr.ty, Ty::String),
        IrExprKind::Block { stmts, expr: tail } if stmts.is_empty() => {
            if let Some(t) = tail {
                matches!(t.kind, IrExprKind::Var { .. }) && matches!(t.ty, Ty::String)
            } else {
                false
            }
        }
        _ => false,
    };
    if is_bare_string_var {
        format!("{}.to_almide()", rendered)
    } else {
        rendered.to_string()
    }
}

pub(super) fn rc_cow_needs_glue(ty: &Ty) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    match ty {
        Ty::Bytes | Ty::Matrix => true,
        Ty::Applied(TC::Matrix, _) => true,
        Ty::Applied(TC::List | TC::Option, args) => args.first().is_some_and(rc_cow_needs_glue),
        Ty::Applied(TC::Result, args) => args.iter().any(rc_cow_needs_glue),
        Ty::Tuple(ts) => ts.iter().any(rc_cow_needs_glue),
        _ => false,
    }
}

pub(super) fn rc_cow_result_glue(expr_str: String, ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if !rc_cow_needs_glue(ty) {
        return expr_str;
    }
    match ty {
        Ty::Bytes => format!("AlmideRcCow::<AlmideList<u8>>::from({expr_str})"),
        Ty::Matrix => format!("AlmideRcCow::<AlmideMatrix>::from({expr_str})"),
        Ty::Applied(TC::Matrix, _) => {
            format!("AlmideRcCow::from({expr_str})")
        }
        Ty::Applied(TC::List, args) => {
            let inner = rc_cow_result_glue("__e".to_string(), &args[0]);
            format!("{expr_str}.into_iter().map(|__e| {inner}).collect::<AlmideList<_>>()")
        }
        Ty::Applied(TC::Option, args) => {
            let inner = rc_cow_result_glue("__e".to_string(), &args[0]);
            format!("{expr_str}.map(|__e| {inner})")
        }
        Ty::Applied(TC::Result, args) => {
            let mut out = expr_str;
            if rc_cow_needs_glue(&args[0]) {
                let ok_g = rc_cow_result_glue("__e".to_string(), &args[0]);
                out = format!("{out}.map(|__e| {ok_g})");
            }
            if args.len() > 1 && rc_cow_needs_glue(&args[1]) {
                let err_g = rc_cow_result_glue("__e".to_string(), &args[1]);
                out = format!("{out}.map_err(|__e| {err_g})");
            }
            out
        }
        Ty::Tuple(ts) => {
            let names: Vec<String> = (0..ts.len()).map(|i| format!("__t{i}")).collect();
            let parts: Vec<String> = ts
                .iter()
                .zip(&names)
                .map(|(t, n)| rc_cow_result_glue(n.clone(), t))
                .collect();
            format!(
                "{{ let ({}) = {expr_str}; ({}) }}",
                super::helpers::tuple_elems_join(&names),
                super::helpers::tuple_elems_join(&parts)
            )
        }
        _ => expr_str,
    }
}

fn rc_cow_arg_needs_raw_elems(symbol: &str) -> bool {
    symbol == "almide_rt_matrix_concat_cols_many"
}

pub(super) fn rc_cow_unglue(expr_str: String, ty: &Ty) -> String {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    if !rc_cow_needs_glue(ty) {
        return expr_str;
    }
    match ty {
        Ty::Bytes | Ty::Matrix | Ty::Applied(TC::Matrix, _) => {
            format!("AlmideRcCow::into_inner({expr_str})")
        }
        Ty::Applied(TC::List, args) => {
            let inner = rc_cow_unglue("__e".to_string(), &args[0]);
            format!("{expr_str}.into_iter().map(|__e| {inner}).collect::<AlmideList<_>>()")
        }
        Ty::Applied(TC::Option, args) => {
            let inner = rc_cow_unglue("__e".to_string(), &args[0]);
            format!("{expr_str}.map(|__e| {inner})")
        }
        Ty::Applied(TC::Result, args) => {
            let mut out = expr_str;
            if rc_cow_needs_glue(&args[0]) {
                let ok_g = rc_cow_unglue("__e".to_string(), &args[0]);
                out = format!("{out}.map(|__e| {ok_g})");
            }
            if args.len() > 1 && rc_cow_needs_glue(&args[1]) {
                let err_g = rc_cow_unglue("__e".to_string(), &args[1]);
                out = format!("{out}.map_err(|__e| {err_g})");
            }
            out
        }
        Ty::Tuple(ts) => {
            let names: Vec<String> = (0..ts.len()).map(|i| format!("__t{i}")).collect();
            let parts: Vec<String> = ts
                .iter()
                .zip(&names)
                .map(|(t, n)| rc_cow_unglue(n.clone(), t))
                .collect();
            format!(
                "{{ let ({}) = {expr_str}; ({}) }}",
                super::helpers::tuple_elems_join(&names),
                super::helpers::tuple_elems_join(&parts)
            )
        }
        _ => expr_str,
    }
}

pub(super) fn rc_cow_raw_type(ty_str: &str) -> String {
    ty_str
        .replace("AlmideRcCow<AlmideList<u8>>", "AlmideList<u8>")
        .replace("AlmideRcCow<AlmideMatrix>", "AlmideMatrix")
}

fn rc_cow_symbol_is_native_runtime(symbol: &str) -> bool {
    if almide_ir::mut_args::is_bundled_intrinsic_symbol(symbol) {
        return true;
    }
    let Some(rest) = symbol.strip_prefix("almide_") else {
        return false;
    };
    let rest = match rest.strip_prefix("rt_") {
        Some(r) => r,
        None if LEGACY_RUNTIME_SYMBOL_MODULES.iter().any(|m| {
            rest.strip_prefix(m).is_some_and(|r| r.starts_with('_'))
        }) => rest,
        None => return false,
    };
    crate::generated::rust_runtime::RUST_RUNTIME_MODULES.iter().any(|(m, _)| {
        rest.strip_prefix(m).and_then(|r| r.strip_prefix('_')).is_some_and(|func| {
            !almide_ir::mut_args::stdlib_fn_has_almide_body(m, func)
        })
    })
}

const LEGACY_RUNTIME_SYMBOL_MODULES: &[&str] = &["http", "json", "regex"];

fn try_render_numeric_cast(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> Option<String> {
    match symbol.as_str() {
        "almide_rt_float_from_int" | "almide_rt_int_to_float" if args.len() == 1 => {
            Some(format!("({} as f64)", render_expr(ctx, &args[0])))
        }
        "almide_rt_float_to_int" if args.len() == 1 => {
            Some(format!("({} as i64)", render_expr(ctx, &args[0])))
        }
        _ => None,
    }
}

enum GlobalPlace {
    Block { static_name: String, suffix: String },
    Scalar { name: String, global: bool },
    Shared { name: String, suffix: String },
}

impl GlobalPlace {
    fn scalar_read(name: &str, global: bool) -> String {
        if global { format!("{name}.with(|__almide_gc| __almide_gc.get())") } else { format!("{name}.get()") }
    }
    fn scalar_set(name: &str, global: bool, value: &str) -> String {
        if global { format!("{name}.with(|__almide_gc| __almide_gc.set({value}));") } else { format!("{name}.set({value});") }
    }
}

fn global_mut_place(ctx: &RenderContext, arg: &IrExpr, allow_clone: bool, runs_closures: bool) -> Option<GlobalPlace> {
    use almide_ir::top_let_storage::TopLetStorage as Tls;
    let inner = match &arg.kind {
        IrExprKind::Borrow { expr, mutable: true, .. } => expr,
        IrExprKind::Clone { expr } if allow_clone => expr,
        _ => return None,
    };
    let mut path: Vec<String> = Vec::new();
    let suffix = |path: &[String]| path.iter().rev().map(|f| format!(".{f}")).collect::<String>();
    let mut cur: &IrExpr = inner;
    loop {
        match &cur.kind {
            IrExprKind::Member { object, field } => {
                path.push(ctx.field_ident(field.as_str()).to_string());
                cur = object;
            }
            IrExprKind::TupleIndex { object, index } => {
                path.push(index.to_string());
                cur = object;
            }
            IrExprKind::Clone { expr } if !path.is_empty() => cur = expr,
            IrExprKind::Var { id } if ctx.ann.is_shared_mut(id) => {
                let name = ctx.var_name(*id).to_string();
                return if almide_ir::top_let_storage::capture_copy_cell(&ctx.var_table.get(*id).ty) {
                    path.is_empty().then_some(GlobalPlace::Scalar { name, global: false })
                } else {
                    runs_closures.then(|| GlobalPlace::Shared { name, suffix: suffix(&path) })
                };
            }
            IrExprKind::Var { id } => {
                let info = ctx.ann.global(*id)?;
                let static_name = info.static_name.clone();
                return match info.storage {
                    Tls::RcRefCell => Some(GlobalPlace::Block { static_name, suffix: suffix(&path) }),
                    Tls::Cell => Some(GlobalPlace::Scalar { name: static_name, global: true }),
                    Tls::Const | Tls::Lazy { .. } => None,
                };
            }
            _ => return None,
        }
    }
}

fn render_call_through_global_places(
    ctx: &RenderContext,
    callee: &str,
    args: &[IrExpr],
    allow_clone_at_0: bool,
    kind: GlobalPlaceCallee,
    render_arg: &dyn Fn(&IrExpr) -> String,
) -> Option<String> {
    let places: Vec<Option<GlobalPlace>> = args.iter().enumerate()
        .map(|(i, a)| global_mut_place(ctx, a, allow_clone_at_0 && i == 0, false))
        .collect();
    let closure_arg = args.iter().any(|a| matches!(a.ty, almide_lang::types::Ty::Fn { .. }));
    let shares = |a: &IrExpr| matches!(global_mut_place(ctx, a, false, true), Some(GlobalPlace::Shared { .. }));
    if args.iter().any(shares) && may_run_closures(ctx, args, closure_arg, kind) {
        let places: Vec<Option<GlobalPlace>> = args.iter().enumerate()
            .map(|(i, a)| global_mut_place(ctx, a, allow_clone_at_0 && i == 0, true))
            .collect();
        return Some(render_call_with_copied_global_places(callee, args, &places, render_arg));
    }
    if places.iter().all(Option::is_none) { return None; }
    match kind {
        GlobalPlaceCallee::User => return Some(render_call_with_copied_global_places(callee, args, &places, render_arg)),
        _ if closure_arg || places.iter().flatten().any(|p| matches!(p, GlobalPlace::Scalar { .. })) => return Some(render_call_with_copied_global_places(callee, args, &places, render_arg)),
        GlobalPlaceCallee::Stdlib => {
            return Some(match render_call_with_taken_global_places(callee, args, &places, render_arg) {
                Some(taken) => taken,
                None => render_call_with_copied_global_places(callee, args, &places, render_arg),
            });
        }
        GlobalPlaceCallee::Runtime => {}
    }
    let mut cells: Vec<String> = Vec::new();
    let rendered: Vec<String> = args.iter().zip(&places).map(|(a, place)| match place {
        Some(GlobalPlace::Block { static_name, suffix }) => {
            let k = cells.len();
            cells.push(static_name.clone());
            let target = format!("std::rc::Rc::make_mut(&mut *__almide_gc{k}.borrow_mut())");
            if suffix.is_empty() { target } else { format!("&mut {target}{suffix}") }
        }
        Some(GlobalPlace::Scalar { .. } | GlobalPlace::Shared { .. }) => unreachable!("a call with such a place took the copying form"),
        None => render_arg(a),
    }).collect();
    let mut out = format!("{}({})", callee, rendered.join(", "));
    for (k, static_name) in cells.iter().enumerate().rev() {
        out = format!("{static_name}.with(|__almide_gc{k}| {out})");
    }
    Some(out)
}

fn may_run_closures(ctx: &RenderContext, args: &[IrExpr], closure_arg: bool, kind: GlobalPlaceCallee) -> bool {
    closure_arg
        || kind == GlobalPlaceCallee::User
            && (ctx.ann.var_global_holds_fn || args.iter().any(|a| super::may_hold_closure(ctx, &a.ty)))
}

#[derive(Clone, Copy, PartialEq)]
enum GlobalPlaceCallee {
    Runtime,
    Stdlib,
    User,
}

fn runtime_symbol_callee(symbol: &str, args: &[IrExpr]) -> GlobalPlaceCallee {
    if rc_cow_symbol_is_native_runtime(symbol) {
        GlobalPlaceCallee::Runtime
    } else if stdlib_symbol_has_almide_body(symbol) && args.iter().all(|a| inert_arg_ty(&a.ty)) {
        GlobalPlaceCallee::Stdlib
    } else {
        GlobalPlaceCallee::User
    }
}

fn stdlib_symbol_has_almide_body(symbol: &str) -> bool {
    let Some(rest) = symbol.strip_prefix("almide_rt_") else { return false };
    almide_lang::stdlib_info::BUNDLED_MODULES.iter().any(|m| {
        rest.strip_prefix(m)
            .and_then(|r| r.strip_prefix('_'))
            .is_some_and(|func| almide_ir::mut_args::stdlib_fn_has_almide_body(m, func))
    })
}

fn inert_arg_ty(t: &Ty) -> bool {
    match t {
        Ty::Applied(_, args) | Ty::Tuple(args) => args.iter().all(inert_arg_ty),
        Ty::Fn { .. } | Ty::Named(..) | Ty::Record { .. } | Ty::OpenRecord { .. } | Ty::Variant { .. } => false,
        Ty::TypeVar(_) | Ty::Union(_) | Ty::Unknown | Ty::Never => false,
        _ => true,
    }
}

fn render_call_with_taken_global_places(
    callee: &str,
    args: &[IrExpr],
    places: &[Option<GlobalPlace>],
    render_arg: &dyn Fn(&IrExpr) -> String,
) -> Option<String> {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let mut taken: Vec<&str> = Vec::new();
    for (a, place) in args.iter().zip(places) {
        let static_name = match place {
            Some(GlobalPlace::Block { static_name, .. }) => static_name,
            Some(GlobalPlace::Scalar { .. } | GlobalPlace::Shared { .. }) => return None,
            None => continue,
        };
        let ty = match &a.kind {
            IrExprKind::Borrow { expr: inner, .. } | IrExprKind::Clone { expr: inner } => &inner.ty,
            _ => &a.ty,
        };
        if !matches!(ty, Ty::Bytes | Ty::Applied(TC::List, _)) || taken.contains(&static_name.as_str()) {
            return None;
        }
        taken.push(static_name);
    }
    let mut take_out: Vec<String> = Vec::new();
    let mut put_back: Vec<String> = Vec::new();
    let rendered: Vec<String> = args.iter().zip(places).map(|(a, place)| match place {
        Some(GlobalPlace::Scalar { .. } | GlobalPlace::Shared { .. }) => unreachable!("returned above"),
        Some(GlobalPlace::Block { static_name, suffix }) => {
            let k = take_out.len();
            let ty = match &a.kind {
                IrExprKind::Borrow { expr: inner, .. } | IrExprKind::Clone { expr: inner } => &inner.ty,
                _ => &a.ty,
            };
            let cell = "std::rc::Rc::make_mut(&mut *__almide_gc.borrow_mut())";
            let (read, back) = if suffix.is_empty() && matches!(ty, Ty::Bytes) {
                (
                    format!("AlmideRcCow::<AlmideList<u8>>::from_rc({static_name}.with(|__almide_gc| std::mem::replace(&mut *__almide_gc.borrow_mut(), almide_empty_bytes_rc())))"),
                    format!("{static_name}.with(|__almide_gc| *__almide_gc.borrow_mut() = (__almide_gp{k}).into_rc());"),
                )
            } else if suffix.is_empty() {
                (
                    rc_cow_result_glue(format!("{static_name}.with(|__almide_gc| std::mem::take({cell}))"), ty),
                    format!("{static_name}.with(|__almide_gc| *{cell} = (__almide_gp{k}).into());"),
                )
            } else {
                (
                    format!("{static_name}.with(|__almide_gc| std::mem::take(&mut {cell}{suffix}))"),
                    format!("{static_name}.with(|__almide_gc| {cell}{suffix} = __almide_gp{k});"),
                )
            };
            take_out.push(format!("let mut __almide_gp{k} = {read};"));
            put_back.push(back);
            format!("&mut __almide_gp{k}")
        }
        None => render_arg(a),
    }).collect();
    Some(format!(
        "({{ {} let __almide_gr = {}({}); {} __almide_gr }})",
        take_out.join(" "),
        callee,
        rendered.join(", "),
        put_back.join(" "),
    ))
}

fn render_call_with_copied_global_places(
    callee: &str,
    args: &[IrExpr],
    places: &[Option<GlobalPlace>],
    render_arg: &dyn Fn(&IrExpr) -> String,
) -> String {
    let mut copy_in: Vec<String> = Vec::new();
    let mut write_back: Vec<String> = Vec::new();
    let rendered: Vec<String> = args.iter().zip(places).map(|(a, place)| match place {
        Some(GlobalPlace::Scalar { name, global }) => {
            let k = copy_in.len();
            copy_in.push(format!("let mut __almide_gp{k} = {};", GlobalPlace::scalar_read(name, *global)));
            write_back.push(GlobalPlace::scalar_set(name, *global, &format!("__almide_gp{k}")));
            format!("&mut __almide_gp{k}")
        }
        Some(GlobalPlace::Shared { name, suffix }) => {
            let k = copy_in.len();
            copy_in.push(format!("let mut __almide_gp{k} = (*{name}.borrow()){suffix}.clone();"));
            write_back.push(format!("(*{name}.borrow_mut()){suffix} = __almide_gp{k};"));
            format!("&mut __almide_gp{k}")
        }
        Some(GlobalPlace::Block { static_name, suffix }) => {
            let k = copy_in.len();
            let ty = match &a.kind {
                IrExprKind::Borrow { expr: inner, .. } => &inner.ty,
                _ => &a.ty,
            };
            let read = format!("{static_name}.with(|__almide_gc| (**__almide_gc.borrow()){suffix}.clone())");
            let read = if suffix.is_empty() { rc_cow_result_glue(read, ty) } else { read };
            copy_in.push(format!("let mut __almide_gp{k} = {read};"));
            write_back.push(if suffix.is_empty() {
                format!("{static_name}.with(|__almide_gc| *__almide_gc.borrow_mut() = std::rc::Rc::new((__almide_gp{k}).into()));")
            } else {
                format!("{static_name}.with(|__almide_gc| std::rc::Rc::make_mut(&mut *__almide_gc.borrow_mut()){suffix} = __almide_gp{k});")
            });
            format!("&mut __almide_gp{k}")
        }
        None => render_arg(a),
    }).collect();
    format!(
        "({{ {} let __almide_gr = {}({}); {} __almide_gr }})",
        copy_in.join(" "),
        callee,
        rendered.join(", "),
        write_back.join(" "),
    )
}

fn try_render_mutating_runtime_call(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> Option<String> {
    if args.is_empty() { return None; }
    if !crate::pass_licm::is_inplace_mutator(symbol.as_str()) { return None; }
    let (IrExprKind::Borrow { expr: inner, .. } | IrExprKind::Clone { expr: inner }) = &args[0].kind else { return None; };
    let IrExprKind::Var { id } = &inner.kind else { return None; };
    let name = ctx.var_name(*id).to_string();
    match ctx.ann.get_var_storage(id) {
        VarStorage::RcCow => {
            let rest_args = args[1..].iter().map(|a| render_expr(ctx, a))
                .collect::<Vec<_>>().join(", ");
            let call_args = if rest_args.is_empty() {
                format!("{}.make_mut()", name)
            } else {
                format!("{}.make_mut(), {}", name, rest_args)
            };
            Some(format!("{}({})", symbol.as_str(), call_args))
        }
        _ => None,
    }
}

fn render_runtime_call_args_owned(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> String {
    args
        .iter()
        .map(|a| render_runtime_call_arg_owned(ctx, symbol, a))
        .collect::<Vec<_>>()
        .join(", ")
}

fn render_module_call(ctx: &RenderContext, module: &str, symbol: &str, args: &[IrExpr]) -> String {
    let stdlib = almide_lang::stdlib_info::is_stdlib_module(module);
    let sym = almide_base::intern::sym(symbol);
    let render_arg = |a: &IrExpr| if stdlib { render_runtime_call_arg_owned(ctx, &sym, a) } else { render_user_call_arg(ctx, a) };
    let callee = if stdlib { runtime_symbol_callee(symbol, args) } else { GlobalPlaceCallee::User };
    let allow_clone = stdlib && crate::pass_licm::is_inplace_mutator(symbol);
    render_call_through_global_places(ctx, symbol, args, allow_clone, callee, &render_arg)
        .unwrap_or_else(|| format!("{symbol}({})", args.iter().map(render_arg).collect::<Vec<_>>().join(", ")))
}

fn render_runtime_call_arg_owned(ctx: &RenderContext, symbol: &almide_base::intern::Sym, a: &IrExpr) -> String {
    if !rc_cow_symbol_is_native_runtime(symbol.as_str()) {
        return render_user_call_arg(ctx, a);
    }
    if let IrExprKind::Borrow { expr: inner, as_str: false, mutable: false } = &a.kind
        && let IrExprKind::IndexAccess { object, .. } = &inner.kind
        && let IrExprKind::Var { id } = &object.kind
        && ctx.ann.global(*id).is_none()
        && matches!(inner.ty, Ty::Bytes | Ty::Matrix | Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _))
    {
        return format!("(&*{})", render_expr(ctx, inner));
    }
    if let IrExprKind::Borrow { expr: inner, as_str: false, mutable: false } = &a.kind
        && let IrExprKind::Unwrap { expr: call } | IrExprKind::Try { expr: call } = &inner.kind
        && let IrExprKind::RuntimeCall { symbol: callee, .. } = &call.kind
        && !rc_cow_symbol_is_native_runtime(callee.as_str())
        && matches!(inner.ty, Ty::Bytes | Ty::Matrix | Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Matrix, _))
    {
        return format!("(&*{})", render_expr(ctx, inner));
    }
    if rc_cow_arg_needs_raw_elems(symbol.as_str()) && rc_cow_needs_glue(&a.ty) {
        let src = match &a.kind {
            IrExprKind::Borrow { expr: inner, as_str: false, .. } => inner.as_ref(),
            _ => a,
        };
        let s = render_expr(ctx, src);
        let elem = match &a.ty {
            Ty::Applied(almide_lang::types::constructor::TypeConstructorId::List, es)
                if es.len() == 1 =>
            {
                render_type(ctx, &es[0])
            }
            _ => "_".to_string(),
        };
        format!("&({s}).iter().map(|__e: &{elem}| (**__e).clone()).collect::<AlmideList<_>>()")
    } else {
        render_expr_owned(ctx, a)
    }
}

fn render_runtime_call(ctx: &RenderContext, symbol: &almide_base::intern::Sym, args: &[IrExpr]) -> String {
    if let Some(rendered) = try_render_numeric_cast(ctx, symbol, args) {
        return rendered;
    }
    let allow_clone = crate::pass_licm::is_inplace_mutator(symbol.as_str());
    if let Some(rendered) = render_call_through_global_places(ctx, symbol.as_str(), args, allow_clone,
        runtime_symbol_callee(symbol.as_str(), args), &|a| render_runtime_call_arg_owned(ctx, symbol, a))
    {
        return rendered;
    }
    if let Some(rendered) = try_render_mutating_runtime_call(ctx, symbol, args) {
        return rendered;
    }
    if symbol.as_str().ends_with('!') {
        let args_str = args.iter().map(|a| render_expr(ctx, a)).collect::<Vec<_>>().join(", ");
        return format!("{}({})", symbol.as_str(), args_str);
    }
    if symbol.as_str() == "almide_rt_value_field_ref_at" {
        let rendered: Vec<String> = args.iter().enumerate().map(|(i, a)| match &a.kind {
            IrExprKind::LitInt { value } if i == 2 => value.to_string(),
            _ => render_expr_owned(ctx, a),
        }).collect();
        return format!("{}({})", symbol.as_str(), rendered.join(", "));
    }
    let args_str = render_runtime_call_args_owned(ctx, symbol, args);
    format!("{}({})", symbol.as_str(), args_str)
}

fn render_map_type_arg(ctx: &RenderContext, ty: &Ty) -> String {
    let ty = if ty_has_named_typevar(ty) { erase_named_typevars(ty.clone()) } else { ty.clone() };
    render_type(ctx, &ty)
}

fn peel_newtypes(ctx: &RenderContext, ty: &Ty) -> (usize, Ty) {
    let mut depth = 0;
    let mut cur = ty.clone();
    while depth < 64 {
        let Ty::Named(name, _) = &cur else { break };
        let Some(target) = ctx.newtype_ctors.get(name) else { break };
        cur = target.clone();
        depth += 1;
    }
    (depth, cur)
}

fn ty_needs_repr(ctx: &RenderContext, ty: &Ty) -> bool {
    use TypeConstructorId::{List, Map, Set, Option as OptionId, Result as ResultId};
    match ty {
        Ty::Applied(id, _) => matches!(id, List | Map | Set | OptionId | ResultId),
        Ty::Tuple(..) => true,
        Ty::Record { .. } | Ty::OpenRecord { .. } => true,
        Ty::Named(..) if peel_newtypes(ctx, ty).0 > 0 => ty_needs_repr(ctx, &peel_newtypes(ctx, ty).1),
        Ty::Named(name, _) => {
            let bare = name.as_str().rsplit('.').next().unwrap_or(name.as_str());
            ctx.repr_named_types.contains(name)
                || ctx.repr_named_types.contains(&almide_base::intern::sym(bare))
                || (ctx.ann.runtime_owned_types.contains_key(bare)
                    && super::runtime_owned::has_runtime_repr(bare))
        }
        _ => false,
    }
}

#[cfg(test)]
mod runtime_symbol_declaration_tests {
    use almide_lang::ast::Decl;

    #[test]
    fn a_declared_intrinsic_is_native_whatever_its_spelling_decodes_to() {
        assert!(
            almide_ir::mut_args::stdlib_fn_has_almide_body("regex", "find"),
            "the precondition moved: regex.find no longer has an Almide body"
        );
        assert!(almide_ir::mut_args::is_bundled_intrinsic_symbol("almide_regex_find"));
        assert!(super::rc_cow_symbol_is_native_runtime("almide_regex_find"));
    }

    #[test]
    fn no_intrinsic_symbol_is_the_mangled_name_of_an_almide_bodied_fn() {
        let mut collisions = Vec::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(program) = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached) else {
                continue;
            };
            let ident = almide_base::names::module_ident(module);
            for d in &program.decls {
                let Decl::Fn { name, attrs, generics, .. } = d else { continue };
                let intrinsic = attrs.iter().any(|a| a.name.as_str() == "intrinsic");
                let generic = generics.as_ref().is_some_and(|g| !g.is_empty());
                if intrinsic || generic {
                    continue;
                }
                let mangled = format!("almide_rt_{}_{}", ident, name.as_str());
                if almide_ir::mut_args::is_bundled_intrinsic_symbol(&mangled) {
                    collisions.push(format!("{module}.{}", name.as_str()));
                }
            }
        }
        assert!(
            collisions.is_empty(),
            "an @intrinsic symbol equals the mangled name of these Almide-bodied fns: {collisions:?} — name the leaf `almide_rt_<module>___<leaf>`"
        );
    }
}

include!("expressions_control.rs");
