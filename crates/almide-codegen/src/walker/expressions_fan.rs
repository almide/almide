fn render_fan(ctx: &RenderContext, span: Option<almide_base::span::Span>, exprs: &[IrExpr]) -> String {
    let settled = |e: &IrExpr| crate::pass_fan_lowering::settled_arm(e).is_some();
    let rendered: Vec<String> = exprs.iter().map(|e| {
        let e = crate::pass_fan_lowering::settled_arm(e).unwrap_or(e);
        let mut body = match e.ty.result_err_ty() {
            Some(err) => render_expr(&super::with_fn_err_ty(ctx, Some(err)), e),
            None => render_expr(ctx, e),
        };
        if e.ty.is_result() && body.ends_with('?') { body.pop(); }
        body
    }).collect();
    if let ([e], [body]) = (exprs, rendered.as_slice()) {
        return render_fan_single(ctx, e, body);
    }
    if ctx.ann.is_inline_fan(span) {
        return render_fan_inline(ctx, exprs, &rendered);
    }
    let exprs_s = rendered.join(", ");
    let count_s = format!("{}", exprs.len());
    let handles: Vec<String> = (0..exprs.len()).map(|i| format!("__almide_fan_h{}", i)).collect();
    let spawn = if ctx.ann.is_waiting_fan(span) { "almide_fan_spawn_wait" } else { "almide_fan_spawn" };
    let spawns: Vec<String> = rendered.iter().enumerate()
        .map(|(i, body)| format!("let {} = {spawn}(__almide_s, move || {{ let __almide_fan_e = almide_fan_enter(__almide_fan_g, {}); {} }});", handles[i], i, body))
        .collect();
    let any_result = exprs.iter().any(|e| e.ty.is_result() && !settled(e));
    let joins: Vec<String> = exprs.iter().enumerate()
        .map(|(i, e)| fan_join_tail(ctx, e, format!("almide_fan_take({})", handles[i])))
        .collect();
    let join_expr = if joins.len() == 1 { joins[0].clone() }
        else { format!("({})", joins.join(", ")) };
    let spawns_s = spawns.join(" ");
    let construct = if any_result && ctx.auto_unwrap { "fan_effect" } else { "fan_expr" };
    let err_s = render_type(ctx, &fan_err_ty(ctx));
    ctx.templates.render_with(construct, None, &[], &[("exprs", exprs_s.as_str()), ("count", count_s.as_str()), ("spawns", spawns_s.as_str()), ("join_expr", join_expr.as_str()), ("err_ty", err_s.as_str())])
        .unwrap_or_else(|| format!("fan({})", rendered.join(", ")))
}

fn fan_err_ty(ctx: &RenderContext) -> Ty {
    ctx.fn_err_ty.clone().unwrap_or(Ty::String)
}

fn fan_join_suffix(ctx: &RenderContext, e: &IrExpr) -> &'static str {
    if crate::pass_fan_lowering::settled_arm(e).is_some() { return ""; }
    match (e.ty.result_err_ty(), ctx.auto_unwrap) {
        (Some(err), true) if err != fan_err_ty(ctx) && fan_err_ty(ctx) == Ty::String => {
            if matches!(&err, Ty::Applied(TypeConstructorId::List, a) if matches!(a.as_slice(), [Ty::String])) {
                ".map_err(|errs| errs.join(\", \"))?"
            } else {
                ".map_err(|e| almide_repr(&e))?"
            }
        }
        (Some(_), true) => "?",
        (Some(_), false) => ".unwrap()",
        _ => "",
    }
}

fn fan_join_tail(ctx: &RenderContext, e: &IrExpr, settled: String) -> String {
    format!("{settled}{}", fan_join_suffix(ctx, e))
}

fn render_fan_single(ctx: &RenderContext, e: &IrExpr, body: &str) -> String {
    let tail = fan_join_suffix(ctx, e);
    let body = if tail.is_empty() { body.to_string() } else { format!("({body}){tail}") };
    ctx.templates.render_with("fan_single", None, &[], &[("body", body.as_str())]).unwrap_or(body)
}

fn render_fan_inline(ctx: &RenderContext, exprs: &[IrExpr], rendered: &[String]) -> String {
    let arms: Vec<String> = rendered.iter().enumerate()
        .map(|(i, body)| format!("let __almide_fan_r{i} = (move || {{ {body} }})();"))
        .collect();
    let joins: Vec<String> = exprs.iter().enumerate()
        .map(|(i, e)| fan_join_tail(ctx, e, format!("__almide_fan_r{i}")))
        .collect();
    let join_expr = format!("({})", joins.join(", "));
    let arms_s = arms.join(" ");
    ctx.templates.render_with("fan_inline", None, &[], &[("arms", arms_s.as_str()), ("join_expr", join_expr.as_str())])
        .unwrap_or_else(|| format!("{{ {arms_s} {join_expr} }}"))
}
