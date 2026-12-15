fn render_expr_for_in(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::ForIn { var, var_tuple, iterable, body } = &expr.kind else { unreachable!() };
    let metered = ctx.ann.metered_loop_vars.contains(var);
    if let IrExprKind::List { elements } = &iterable.kind {
        if elements.is_empty() && !metered {
            return "{}".to_string();
        }
    }
    let var_name = if let Some(tuple_vars) = var_tuple {
        let names: Vec<String> = tuple_vars.iter().map(|id| ctx.var_name(*id).to_string()).collect();
        let vars_s = super::helpers::tuple_elems_join(&names);
        ctx.templates.render_with("for_tuple_destructure", None, &[], &[("vars", vars_s.as_str())])
            .unwrap_or_else(|| format!("({})", vars_s))
    } else {
        ctx.var_name(*var).to_string()
    };
    let iter = match &iterable.kind {
        IrExprKind::Range { start, end, inclusive } => {
            let s = render_expr(ctx, start);
            let e = render_expr(ctx, end);
            let op = if *inclusive { "..=" } else { ".." };
            format!("{}{}{}", s, op, e)
        }
        _ if let Some((s, e)) = list_range_bounds(ctx, iterable) => format!("{s}..{e}"),
        IrExprKind::Var { id } if ctx.ann.range_counting_vars.contains(id) => {
            format!("{}.clone()", ctx.var_name(*id))
        }
        _ => {
            let in_place = matches!(&iterable.ty, Ty::Applied(TypeConstructorId::List, _))
                && !ctx.ann.consumed_loop_vars.contains(var);
            let base = match global_read_place(ctx, iterable) {
                Some(place) if in_place => place,
                _ => render_expr(ctx, iterable),
            };
            match &iterable.ty {
                Ty::Applied(TypeConstructorId::List, _) if ctx.ann.borrowed_loop_vars.contains(var) => format!("{}.iter()", base),
                Ty::Applied(TypeConstructorId::List, _) if ctx.ann.consumed_loop_vars.contains(var) => format!("{}.into_iter()", base),
                Ty::Applied(TypeConstructorId::List, _) => format!("{}.iter().cloned()", base),
                _ => base,
            }
        }
    };
    let iter = super::helpers::paren_head(iter);
    let iter = if metered {
        ctx.templates.render_with("metered_iter", None, &[], &[("iter", iter.as_str())]).unwrap_or(iter)
    } else {
        iter
    };
    let body_raw = render_stmts(ctx, body).join("\n");
    let body_str = indent_lines(&body_raw, 4);
    let rendered = ctx.templates.render_with("for_loop", None, &[], &[("var", var_name.as_str()), ("iter", iter.as_str()), ("body", body_str.as_str())])
        .unwrap_or_else(|| format!("for _ in _ {{ }}"));
    super::loop_appender::with_appender(ctx, iterable, rendered)
}

fn list_range_bounds(ctx: &RenderContext, e: &IrExpr) -> Option<(String, String)> {
    let IrExprKind::RuntimeCall { symbol, args } = &e.kind else { return None };
    let [start, end] = args.as_slice() else { return None };
    (symbol.as_str() == "almide_rt_list_range").then(|| (render_expr(ctx, start), render_expr(ctx, end)))
}

fn range_literal_fold_bounds(ctx: &RenderContext, e: &IrExpr, collector: &IterCollector) -> Option<(String, String)> {
    if matches!(collector, IterCollector::Collect) {
        return None;
    }
    let IrExprKind::Range { start, end, inclusive: false } = &e.kind else { return None };
    Some((render_expr(ctx, start), render_expr(ctx, end)))
}
