thread_local! {
    static EXPR_COMMENTS: std::cell::RefCell<std::collections::HashMap<ExprId, ExprComments>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
}

pub(crate) fn with_expr_comments<R>(map: &std::collections::HashMap<ExprId, ExprComments>, f: impl FnOnce() -> R) -> R {
    let prev = EXPR_COMMENTS.with(|c| c.replace(map.clone()));
    let r = f();
    EXPR_COMMENTS.with(|c| *c.borrow_mut() = prev);
    r
}

fn comments_for(id: ExprId) -> Option<ExprComments> {
    EXPR_COMMENTS.with(|c| c.borrow().get(&id).cloned())
}

fn has_continuation_comments(id: ExprId) -> bool {
    comments_for(id).is_some_and(|a| !a.line_trailing.is_empty() || !a.line_between.is_empty())
}

fn fmt_continuation_break(out: &mut String, id: ExprId, depth: usize) {
    let Some(a) = comments_for(id) else { return };
    for c in &a.line_trailing {
        out.push(' ');
        out.push_str(c);
    }
    out.push('\n');
    let i = ind(depth + 1);
    for c in &a.line_between {
        out.push_str(&i);
        out.push_str(c);
        out.push('\n');
    }
    out.push_str(&i);
}

fn fmt_expr(out: &mut String, expr: &Expr, depth: usize) {
    let attached = comments_for(expr.id);
    if let Some(a) = &attached {
        for c in &a.leading {
            out.push_str(c);
            out.push(' ');
        }
    }
    fmt_expr_inner(out, expr, depth);
    if let Some(a) = &attached {
        for c in &a.trailing {
            out.push(' ');
            out.push_str(c);
        }
    }
}

fn fmt_expr_inner(out: &mut String, expr: &Expr, depth: usize) {
    let handled = fmt_expr_leaf(out, expr)
        || fmt_expr_wrapper(out, expr, depth)
        || fmt_expr_infix(out, expr, depth)
        || fmt_expr_compound(out, expr, depth)
        || fmt_expr_blocklike(out, expr, depth);
    debug_assert!(handled, "fmt_expr: no rendering for {:?}", std::mem::discriminant(&expr.kind));
    if !handled {
        out.push_str("/* unformatted */");
    }
}

fn fmt_expr_leaf(out: &mut String, expr: &Expr) -> bool {
    match &expr.kind {
        ExprKind::Int { raw, .. } => out.push_str(raw),
        ExprKind::Float { value, raw } => match raw {
            Some(r) => out.push_str(r),
            None => fmt_expr_float(out, *value),
        },
        ExprKind::String { value, raw } => match raw {
            Some(r) => out.push_str(r),
            None => fmt_expr_string(out, value),
        },
        ExprKind::Bool { value, .. } => out.push_str(if *value { "true" } else { "false" }),
        ExprKind::Unit => out.push_str("()"),
        ExprKind::None => out.push_str("none"),
        ExprKind::Hole | ExprKind::Placeholder => out.push('_'),
        ExprKind::Error => out.push_str("/* error */"),
        ExprKind::EmptyMap => out.push_str("[:]"),
        ExprKind::Break => out.push_str("break"),
        ExprKind::Continue => out.push_str("continue"),
        ExprKind::Ident { name, .. } | ExprKind::TypeName { name, .. } => out.push_str(&crate::fmt::name(name)),
        ExprKind::Todo { message, .. } => fmt_expr_todo(out, message),
        _ => return false,
    }
    true
}

fn fmt_expr_float(out: &mut String, value: f64) {
    let s = format!("{value}");
    out.push_str(&s);
    if !s.contains('.') { out.push_str(".0"); }
}

fn fmt_expr_todo(out: &mut String, message: &str) {
    if message.is_empty() {
        out.push_str("todo");
    } else {
        w!(out, "todo(\"{}\")", crate::fmt::escape_dquoted(message));
    }
}

fn fmt_expr_wrapper(out: &mut String, expr: &Expr, depth: usize) -> bool {
    let mut around = |pre: &str, e: &Expr, post: &str| {
        out.push_str(pre);
        fmt_expr(out, e, depth);
        out.push_str(post);
    };
    match &expr.kind {
        ExprKind::Some { expr: e, .. } => around("some(", e, ")"),
        ExprKind::Ok { expr: e, .. } => around("ok(", e, ")"),
        ExprKind::Err { expr: e, .. } => around("err(", e, ")"),
        ExprKind::Paren { expr: e, .. } => around("(", e, ")"),
        ExprKind::Try { expr: e, .. } => around("try ", e, ""),
        ExprKind::Unwrap { expr: e, .. } => around("", e, "!"),
        ExprKind::ToOption { expr: e, .. } => around("", e, "?"),
        ExprKind::Unary { op, operand, .. } => {
            out.push_str(op);
            if op == "not" { out.push(' '); }
            fmt_expr(out, operand, depth);
        }
        ExprKind::Member { object, field, .. } => {
            match &object.kind {
                ExprKind::Ident { name, .. } if almide_lang::parser::keyword_reads_as_member_head(name) => out.push_str(name),
                _ => fmt_expr(out, object, depth),
            }
            if has_continuation_comments(object.id) {
                fmt_continuation_break(out, object.id, depth);
            }
            w!(out, ".{}", crate::fmt::field_name(field));
        }
        ExprKind::TupleIndex { object, index, .. } => {
            fmt_expr(out, object, depth);
            w!(out, ".{index}");
        }
        ExprKind::OptionalChain { expr: e, field, .. } => {
            fmt_expr(out, e, depth);
            out.push_str("?.");
            out.push_str(field);
        }
        ExprKind::IndexAccess { object, index, .. } => {
            fmt_expr(out, object, depth);
            out.push('[');
            fmt_expr(out, index, depth);
            out.push(']');
        }
        _ => return false,
    }
    true
}

fn fmt_expr_infix(out: &mut String, expr: &Expr, depth: usize) -> bool {
    let mut joined = |l: &Expr, sep: &str, r: &Expr, op_leads: bool| {
        fmt_expr(out, l, depth);
        if !has_continuation_comments(l.id) {
            out.push_str(sep);
        } else if op_leads {
            fmt_continuation_break(out, l.id, depth);
            out.push_str(sep.trim_start());
        } else {
            out.push_str(sep.trim_end());
            fmt_continuation_break(out, l.id, depth);
        }
        fmt_expr(out, r, depth);
    };
    match &expr.kind {
        ExprKind::Pipe { left, right, .. } => joined(left, " |> ", right, true),
        ExprKind::Compose { left, right, .. } => joined(left, " >> ", right, true),
        ExprKind::UnwrapOr { expr: e, fallback, .. } => joined(e, " ?? ", fallback, true),
        ExprKind::Range { start, end, inclusive, .. } => {
            joined(start, if *inclusive { "..." } else { "..<" }, end, !*inclusive)
        }
        ExprKind::Binary { op, left, right, .. } => joined(left, &format!(" {op} "), right, true),
        _ => return false,
    }
    true
}

fn fmt_expr_compound(out: &mut String, expr: &Expr, depth: usize) -> bool {
    match &expr.kind {
        ExprKind::InterpolatedString { parts, raw } => match raw {
            Some(r) => fmt_istring_raw(out, r, parts, depth),
            None => fmt_istring_parts(out, parts, depth),
        },
        ExprKind::Tuple { elements, .. } => {
            out.push('(');
            let members: Vec<_> = elements.iter().map(|e| (None, e)).collect();
            if fmt_commented_members(out, &members, ')', depth) { return true; }
            comma_sep(out, elements, |out, e| fmt_expr(out, e, depth));
            if elements.len() == 1 {
                out.push(',');
            }
            out.push(')');
        }
        ExprKind::List { elements, .. } => fmt_list(out, elements, depth),
        ExprKind::MapLiteral { entries, .. } => fmt_map(out, entries, depth),
        ExprKind::Record { .. } => fmt_expr_record(out, expr, depth),
        ExprKind::SpreadRecord { .. } => fmt_expr_spread_record(out, expr, depth),
        ExprKind::Call { .. } => fmt_expr_call(out, expr, depth),
        ExprKind::Lambda { .. } => fmt_expr_lambda(out, expr, depth),
        ExprKind::TypeAscription { .. } => fmt_expr_type_ascription(out, expr, depth),
        _ => return false,
    }
    true
}

fn fmt_expr_blocklike(out: &mut String, expr: &Expr, depth: usize) -> bool {
    match &expr.kind {
        ExprKind::If { .. } => fmt_expr_if(out, expr, depth),
        ExprKind::IfLet { .. } => fmt_expr_iflet(out, expr, depth),
        ExprKind::Match { .. } => fmt_expr_match(out, expr, depth),
        ExprKind::Block { .. } => fmt_expr_block(out, expr, depth),
        ExprKind::Scoped { body, .. } => {
            out.push_str("scoped ");
            fmt_expr(out, body, depth);
        }
        ExprKind::Fan { .. } => fmt_expr_fan(out, expr, depth),
        ExprKind::FanBounded { .. } => fmt_expr_fan_bounded(out, expr, depth),
        ExprKind::FanRace { .. } => fmt_expr_fan_race(out, expr, depth),
        ExprKind::FanRaceMap { .. } => fmt_expr_fan_race_map(out, expr, depth),
        ExprKind::FanSettle { .. } => fmt_expr_fan_settle(out, expr, depth),
        ExprKind::FanTimeout { .. } => fmt_expr_fan_timeout(out, expr, depth),
        ExprKind::ForIn { .. } => fmt_expr_forin(out, expr, depth),
        ExprKind::While { .. } => fmt_expr_while(out, expr, depth),
        _ => return false,
    }
    true
}

fn fmt_expr_string(out: &mut String, value: &str) {
    let has_dquote = value.contains('"');
    let has_squote = value.contains('\'');
    let use_single = has_dquote && !has_squote;
    let quote = if use_single { '\'' } else { '"' };
    out.push(quote);
    let chars: Vec<char> = value.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        i += push_escaped_char(out, &chars, i, quote, use_single);
    }
    out.push(quote);
}

fn push_escaped_char(out: &mut String, chars: &[char], i: usize, quote: char, use_single: bool) -> usize {
    let ch = chars[i];
    let interp_open = !use_single && ch == '$' && chars.get(i + 1) == Some(&'{');
    if interp_open {
        out.push_str("\\${");
        return 2;
    }
    match ch {
        '\n' => out.push_str("\\n"),
        '\t' => out.push_str("\\t"),
        '\r' => out.push_str("\\r"),
        '\\' => out.push_str("\\\\"),
        c if c == quote => { out.push('\\'); out.push(c); }
        c if crate::fmt::push_hidden_escape(out, c) => {}
        c => out.push(c),
    }
    1
}

fn fmt_expr_record(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::Record { name, fields, .. } = &expr.kind else { unreachable!() };
    if let Some(n) = name { w!(out, "{} ", crate::fmt::name(n)); }
    let names: Vec<String> = fields.iter().map(|f| crate::fmt::field_name(&f.name).into_owned()).collect();
    let members: Vec<_> = fields.iter().zip(&names).map(|(f, n)| (Some(n.as_str()), &f.value)).collect();
    if members.iter().any(|(_, e)| has_own_line_leading_comments(e.id) || has_continuation_comments(e.id)) {
        out.push('{');
        fmt_commented_members(out, &members, '}', depth);
        return;
    }
    if fields.is_empty() { out.push_str("{}"); return; }
    let mut one = String::from("{ ");
    comma_sep(&mut one, &members, |out, (n, e)| { w!(out, "{}: ", n.unwrap_or_default()); fmt_expr(out, e, depth); });
    one.push_str(" }");
    if stack_members(out, expr.span, &members, &one) {
        out.push('{');
        fmt_members_expanded(out, &members, '}', depth);
    } else {
        out.push_str(&one);
    }
}

fn fmt_expr_spread_record(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::SpreadRecord { base, fields, .. } = &expr.kind else { unreachable!() };
    let names: Vec<String> = fields.iter().map(|f| crate::fmt::field_name(&f.name).into_owned()).collect();
    let members: Vec<_> = std::iter::once((Some("..."), base.as_ref()))
        .chain(fields.iter().zip(&names).map(|(f, n)| (Some(n.as_str()), &f.value))).collect();
    if members.iter().any(|(_, e)| has_own_line_leading_comments(e.id) || has_continuation_comments(e.id)) {
        out.push('{');
        fmt_commented_members(out, &members, '}', depth);
        return;
    }
    out.push_str("{ ..."); fmt_expr(out, base, depth);
    for (f, n) in fields.iter().zip(&names) { w!(out, ", {n}: "); fmt_expr(out, &f.value, depth); }
    out.push_str(" }");
}

/// #2161: line width. `almide fmt` had no limit — argument lists and record
/// literals the author had split across lines were folded back onto one
/// line regardless of length (394 characters in a real file). Two rules,
/// either of which lays a container out one member per line:
///
/// - the author already split it — its members sit on different source
///   lines — so the split is kept (idempotent: the expanded form is itself
///   split, and stays that way);
/// - the one-line form would run past `MAX_WIDTH` from where it starts.
///
/// Single-member containers never expand (there is nothing to stack), and a
/// container carrying comments keeps the comment layout that already knows
/// how to place them.
pub const MAX_WIDTH: usize = 100;

fn current_col(out: &str) -> usize {
    out.rsplit('\n').next().map_or(0, |l| l.chars().count())
}

fn leading_expr(expr: &Expr) -> &Expr {
    match &expr.kind {
        ExprKind::Call { callee: head, .. }
        | ExprKind::Member { object: head, .. }
        | ExprKind::TupleIndex { object: head, .. }
        | ExprKind::IndexAccess { object: head, .. }
        | ExprKind::OptionalChain { expr: head, .. }
        | ExprKind::Unwrap { expr: head }
        | ExprKind::Try { expr: head }
        | ExprKind::ToOption { expr: head }
        | ExprKind::UnwrapOr { expr: head, .. }
        | ExprKind::Binary { left: head, .. }
        | ExprKind::Pipe { left: head, .. } => leading_expr(head),
        _ => expr,
    }
}

fn members_span_lines(opener: Option<Span>, members: &[(Option<&str>, &Expr)]) -> bool {
    match (opener, members.first().and_then(|(_, e)| leading_expr(e).span)) {
        (Some(open), Some(first)) => first.line > open.line,
        _ => false,
    }
}

fn fmt_members_expanded(out: &mut String, members: &[(Option<&str>, &Expr)], close: char, depth: usize) {
    out.push('\n');
    for (name, expr) in members {
        emit_leading_comment_lines(out, expr.id, depth + 1);
        out.push_str(&ind(depth + 1));
        match name {
            Some("...") => out.push_str("..."),
            Some(name) => w!(out, "{name}: "),
            None => {}
        }
        fmt_expr_sans_leading(out, expr, depth + 1);
        out.push(',');
        out.push('\n');
    }
    out.push_str(&ind(depth));
    out.push(close);
}

fn stack_members(out: &str, opener: Option<Span>, members: &[(Option<&str>, &Expr)], one: &str) -> bool {
    members.len() >= 2 && (members_span_lines(opener, members) || current_col(out) + one.chars().count() > MAX_WIDTH)
}

fn fmt_expr_call(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::Call { callee, args, type_args, named_args, .. } = &expr.kind else { unreachable!() };
    if try_fmt_fan_block_resugar(out, callee, args, depth) {
        return;
    }
    fmt_expr(out, callee, depth);
    if let Some(ta) = type_args { out.push('['); comma_sep(out, ta, |out, t| fmt_type(out, t, depth)); out.push(']'); }
    out.push('(');
    let names: Vec<String> = named_args.iter().map(|(n, _)| crate::fmt::name(n).into_owned()).collect();
    let members: Vec<_> = args.iter().map(|e| (None, e))
        .chain(named_args.iter().zip(&names).map(|((_, e), n)| (Some(n.as_str()), e))).collect();
    if fmt_commented_members(out, &members, ')', depth) { return; }
    let mut one = String::new();
    comma_sep(&mut one, args, |out, a| fmt_expr(out, a, depth));
    if !named_args.is_empty() {
        if !args.is_empty() { one.push_str(", "); }
        comma_sep(&mut one, &members[args.len()..], |out, (name, expr)| {
            w!(out, "{}: ", name.unwrap_or_default());
            fmt_expr(out, expr, depth);
        });
    }
    one.push(')');
    if stack_members(out, callee.span, &members, &one) {
        fmt_members_expanded(out, &members, ')', depth);
    } else {
        out.push_str(&one);
    }
}

fn try_fmt_fan_block_resugar(out: &mut String, callee: &Expr, args: &[Expr], depth: usize) -> bool {
    let ExprKind::Member { object, field } = &callee.kind else { return false };
    let ExprKind::Ident { name, .. } = &object.kind else { return false };
    if name.as_str() != "fan" || !matches!(field.as_str(), "__any_block" | "__settle_block") {
        return false;
    }
    let [arg] = args else { return false };
    let ExprKind::List { elements } = &arg.kind else { return false };
    let head = if field.as_str() == "__settle_block" { "settle" } else { "any" };
    w!(out, "fan.{head} {{\n");
    for el in elements {
        let body: &Expr = match &el.kind {
            ExprKind::Lambda { params, body } if params.is_empty() => body,
            _ => el,
        };
        out.push_str(&ind(depth + 1));
        fmt_expr(out, body, depth + 1);
        out.push('\n');
    }
    out.push_str(&ind(depth));
    out.push('}');
    true
}

fn fmt_expr_if(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::If { cond, then, else_, .. } = &expr.kind else { unreachable!() };
    out.push_str("if "); fmt_expr(out, cond, depth); out.push_str(" then ");
    let then_start = out.len();
    fmt_expr(out, then, depth);
    let then_lines = out[then_start..].matches('\n').count();
    if out.ends_with('}') || (is_short(then) && is_short(else_) && !else_on_own_line(then, then_lines, else_)) {
        out.push(' ');
    } else {
        out.push('\n'); out.push_str(&ind(depth));
    }
    out.push_str("else "); fmt_expr(out, else_, depth);
}

fn else_on_own_line(then: &Expr, then_lines: usize, else_: &Expr) -> bool {
    matches!((then.span, else_.span), (Some(t), Some(e)) if e.line > t.line + then_lines)
}

fn fmt_expr_iflet(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::IfLet { name, scrutinee, then, else_ } = &expr.kind else { unreachable!() };
    out.push_str("if let "); out.push_str(name.as_str());
    out.push_str(" = "); fmt_expr(out, scrutinee, depth);
    out.push(' '); fmt_expr(out, then, depth);
    out.push_str(" else "); fmt_expr(out, else_, depth);
}

fn fmt_expr_match(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::Match { subject, arms, .. } = &expr.kind else { unreachable!() };
    out.push_str("match "); fmt_expr(out, subject, depth); out.push_str(" {\n");
    let ai = ind(depth + 1);
    for arm in arms {
        for c in &arm.comments { wln!(out, "{ai}{c}"); }
        out.push_str(&ai); fmt_pattern(out, &arm.pattern);
        if let Some(ref g) = arm.guard { out.push_str(" if "); fmt_expr(out, g, depth + 1); }
        out.push_str(" => "); fmt_expr(out, &arm.body, depth + 1);
        if arms.len() > 1 { out.push(','); }
        out.push('\n');
    }
    w!(out, "{}}}", ind(depth));
}

fn fmt_expr_block(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::Block { stmts, expr, .. } = &expr.kind else { unreachable!() };
    if stmts.is_empty() { if let Some(e) = expr { if is_short(e) && depth > 0 { out.push_str("{ "); fmt_expr(out, e, depth); out.push_str(" }"); return; } } }
    fmt_block(out, stmts, expr, depth);
}

fn fmt_expr_fan(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::Fan { exprs, names } = &expr.kind else { unreachable!() };
    out.push_str("fan {\n");
    for (i, e) in exprs.iter().enumerate() {
        out.push_str(&ind(depth + 1));
        if let Some(name) = names.get(i) {
            w!(out, "{}: ", crate::fmt::field_name(name.as_str()));
        }
        fmt_expr(out, e, depth + 1); out.push('\n');
    }
    out.push_str(&ind(depth)); out.push('}');
}

fn fmt_expr_fan_bounded(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::FanBounded { budget, body } = &expr.kind else { unreachable!() };
    out.push_str("fan.bounded(");
    fmt_expr(out, budget, depth);
    out.push_str(") ");
    match &body.kind {
        ExprKind::Block { .. } => fmt_expr(out, body, depth),
        _ => {
            out.push_str("{ ");
            fmt_expr(out, body, depth);
            out.push_str(" }");
        }
    }
}

fn fmt_expr_fan_race(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::FanRace { budget, arms } = &expr.kind else { unreachable!() };
    out.push_str("fan.min");
    if let Some(b) = budget {
        out.push('(');
        fmt_expr(out, b, depth);
        out.push(')');
    }
    out.push_str(" {
");
    for e in arms {
        out.push_str(&ind(depth + 1)); fmt_expr(out, e, depth + 1); out.push('\n');
    }
    out.push_str(&ind(depth)); out.push('}');
}

fn fmt_expr_fan_race_map(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::FanRaceMap { budget, list, mapper } = &expr.kind else { unreachable!() };
    out.push_str("fan.min(");
    if let Some(b) = budget {
        fmt_expr(out, b, depth);
        out.push_str(", ");
    }
    fmt_expr(out, list, depth);
    out.push_str(", ");
    fmt_expr(out, mapper, depth);
    out.push(')');
}

fn fmt_expr_fan_timeout(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::FanTimeout { deadline, body } = &expr.kind else { unreachable!() };
    out.push_str("fan.timeout(");
    fmt_expr(out, deadline, depth);
    out.push_str(") ");
    match &body.kind {
        ExprKind::Block { .. } => fmt_expr(out, body, depth),
        _ => {
            out.push_str("{ ");
            fmt_expr(out, body, depth);
            out.push_str(" }");
        }
    }
}

fn fmt_expr_fan_settle(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::FanSettle { arms } = &expr.kind else { unreachable!() };
    out.push_str("fan.settle {\n");
    for e in arms {
        out.push_str(&ind(depth + 1)); fmt_expr(out, e, depth + 1); out.push('\n');
    }
    out.push_str(&ind(depth)); out.push('}');
}

fn fmt_tuple_slots<'a>(out: &mut String, names: &[Sym], body: &'a [Stmt]) -> &'a [Stmt] {
    let (patterns, rest) = almide_lang::ast::tuple_slot_patterns(names, body);
    let slots: Vec<_> = names.iter().zip(patterns).collect();
    out.push('(');
    comma_sep(out, &slots, |out, (name, pattern)| match pattern {
        Some(pattern) => fmt_dpat(out, pattern),
        None => out.push_str(&crate::fmt::name(name)),
    });
    out.push(')');
    rest
}

fn fmt_expr_forin(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::ForIn { var, var_tuple, iterable, body, .. } = &expr.kind else { unreachable!() };
    out.push_str("for ");
    let mut body = body.as_slice();
    match var_tuple {
        Some(names) => body = fmt_tuple_slots(out, names, body),
        None => out.push_str(var),
    }
    out.push_str(" in "); fmt_expr(out, iterable, depth); out.push_str(" {\n");
    for s in body { fmt_stmt(out, s, depth + 1); }
    w!(out, "{}}}", ind(depth));
}

fn fmt_expr_while(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::While { cond, body, .. } = &expr.kind else { unreachable!() };
    out.push_str("while "); fmt_expr(out, cond, depth); out.push_str(" {\n");
    for s in body { fmt_stmt(out, s, depth + 1); }
    w!(out, "{}}}", ind(depth));
}

fn fmt_expr_lambda(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::Lambda { params, body, .. } = &expr.kind else { unreachable!() };
    if let Some(ctor) = expr.bare_ctor_word() {
        out.push_str(ctor);
        return;
    }
    let mut opened: &[Stmt] = &[];
    let mut body: &Expr = body;
    if let ExprKind::Block { stmts, expr: Some(value) } = &body.kind
        && params.iter().flat_map(|p| p.tuple_names.iter().flatten()).any(|n| n.as_str().starts_with(almide_lang::ast::TUPLE_SLOT))
    {
        opened = stmts;
        body = value;
    }
    out.push('(');
    for (i, p) in params.iter().enumerate() {
        if i > 0 { out.push_str(", "); }
        if let Some(n) = &p.tuple_names { opened = fmt_tuple_slots(out, n, opened); } else { out.push_str(&crate::fmt::name(&p.name)); }
        if let Some(ref ty) = p.ty { out.push_str(": "); fmt_type(out, ty, depth); }
    }
    out.push_str(") => "); fmt_expr(out, body, depth);
}

fn fmt_expr_type_ascription(out: &mut String, expr: &Expr, depth: usize) {
    let ExprKind::TypeAscription { expr, ty } = &expr.kind else { unreachable!() };
    out.push('(');
    fmt_expr(out, expr, depth);
    out.push_str(": ");
    fmt_type(out, ty, depth);
    out.push(')');
}

fn fmt_block(out: &mut String, stmts: &[Stmt], expr: &Option<Box<Expr>>, depth: usize) {
    out.push_str("{\n");
    for s in stmts { fmt_stmt(out, s, depth + 1); }
    if let Some(e) = expr { out.push_str(&ind(depth + 1)); fmt_expr(out, e, depth + 1); out.push('\n'); }
    w!(out, "{}}}", ind(depth));
}

fn needs_own_line(comment: &str) -> bool {
    comment.starts_with("//") || comment.contains('\n')
}

fn has_own_line_leading_comments(id: ExprId) -> bool {
    comments_for(id).is_some_and(|a| a.leading.iter().any(|c| needs_own_line(c)))
}

fn emit_leading_comment_lines(out: &mut String, id: ExprId, depth: usize) {
    if let Some(a) = comments_for(id) {
        for c in a.leading.iter().filter(|c| needs_own_line(c)) {
            out.push_str(&ind(depth));
            out.push_str(c);
            out.push('\n');
        }
    }
}

fn fmt_expr_sans_leading(out: &mut String, expr: &Expr, depth: usize) {
    if let Some(a) = comments_for(expr.id) {
        for c in a.leading.iter().filter(|c| !needs_own_line(c)) {
            out.push_str(c);
            out.push(' ');
        }
    }
    fmt_expr_inner(out, expr, depth);
    if let Some(a) = comments_for(expr.id) {
        for c in &a.trailing {
            out.push(' ');
            out.push_str(c);
        }
    }
}

fn fmt_list(out: &mut String, elements: &[Expr], depth: usize) {
    if elements.is_empty() { out.push_str("[]"); return; }
    let any_leading = elements.iter().any(|e| has_own_line_leading_comments(e.id));
    if !any_leading && elements.len() <= 5 && elements.iter().all(is_short) {
        out.push('['); comma_sep(out, elements, |out, e| fmt_expr(out, e, depth)); out.push(']');
    } else {
        out.push_str("[\n");
        for (i, e) in elements.iter().enumerate() {
            emit_leading_comment_lines(out, e.id, depth + 1);
            out.push_str(&ind(depth + 1)); fmt_expr_sans_leading(out, e, depth + 1);
            if i < elements.len() - 1 { out.push(','); } out.push('\n');
        }
        w!(out, "{}]", ind(depth));
    }
}

fn fmt_map(out: &mut String, entries: &[(Expr, Expr)], depth: usize) {
    let any_leading = entries.iter().any(|(k, _)| has_own_line_leading_comments(k.id));
    let short = !any_leading && entries.len() <= 3 && entries.iter().all(|(k, v)| is_short(k) && is_short(v));
    let (open, close, d) = if short { ("[", "]", depth) } else { ("[\n", "]", depth + 1) };
    out.push_str(open);
    for (i, (k, v)) in entries.iter().enumerate() {
        if short { if i > 0 { out.push_str(", "); } }
        else {
            emit_leading_comment_lines(out, k.id, d);
            out.push_str(&ind(d));
        }
        if short { fmt_expr(out, k, d); } else { fmt_expr_sans_leading(out, k, d); }
        out.push_str(": "); fmt_expr(out, v, d);
        if !short { if i < entries.len() - 1 { out.push(','); } out.push('\n'); }
    }
    if !short { out.push_str(&ind(depth)); }
    out.push_str(close);
}

fn push_escaped_lit(out: &mut String, value: &str, quote: char) {
    let mut it = value.chars().peekable();
    while let Some(ch) = it.next() {
        match ch {
            '\n' => out.push_str("\\n"),
            '\t' => out.push_str("\\t"),
            '\r' => out.push_str("\\r"),
            '\\' => out.push_str("\\\\"),
            '$' if quote == '"' && it.peek() == Some(&'{') => out.push_str("\\$"),
            c if c == quote => { out.push('\\'); out.push(c); }
            c if crate::fmt::push_hidden_escape(out, c) => {}
            c => out.push(c),
        }
    }
}

fn fmt_istring_raw(out: &mut String, raw: &str, parts: &[StringPart], depth: usize) {
    if raw.starts_with("\"\"\"") || raw.starts_with('r') {
        out.push_str(raw);
        return;
    }
    let exprs: Vec<&Expr> = parts
        .iter()
        .filter_map(|p| match p {
            StringPart::Expr { expr } => Some(&**expr),
            StringPart::Lit { .. } => None,
        })
        .collect();
    let chars: Vec<char> = raw.chars().collect();
    let mut buf = String::new();
    let mut i = 0usize;
    let mut next = 0usize;
    while i < chars.len() {
        if chars[i] == '\\' && i + 1 < chars.len() && (chars[i + 1] == '\\' || chars[i + 1] == '$') {
            buf.push(chars[i]);
            buf.push(chars[i + 1]);
            i += 2;
        } else if chars[i] == '$' && i + 1 < chars.len() && chars[i + 1] == '{' {
            let Some(expr) = exprs.get(next) else { out.push_str(raw); return };
            next += 1;
            i = skip_interpolation_hole(&chars, i);
            buf.push_str("${");
            fmt_expr(&mut buf, expr, depth);
            buf.push('}');
        } else {
            buf.push(chars[i]);
            i += 1;
        }
    }
    if next == exprs.len() { out.push_str(&buf); } else { out.push_str(raw); }
}

fn skip_interpolation_hole(chars: &[char], start: usize) -> usize {
    let mut i = start + 2;
    let mut depth = 1usize;
    let mut scratch = String::new();
    while i < chars.len() && depth > 0 {
        if chars[i] == '\\' && i + 1 < chars.len() {
            i += 2;
            continue;
        }
        if chars[i] == '"' || chars[i] == '\'' {
            i = almide_lang::lexer::scan_nested_string_literal(chars, i, &mut scratch);
            continue;
        }
        if chars[i] == '{' { depth += 1; }
        if chars[i] == '}' {
            depth -= 1;
            if depth == 0 { break; }
        }
        i += 1;
    }
    i + 1
}

fn fmt_istring_parts(out: &mut String, parts: &[StringPart], depth: usize) {
    let has_interp = parts.iter().any(|p| matches!(p, StringPart::Expr { .. }));
    let has_dquote = parts.iter().any(|p| matches!(p, StringPart::Lit { value } if value.contains('"')));
    let has_squote = parts.iter().any(|p| matches!(p, StringPart::Lit { value } if value.contains('\'')));
    let use_single = !has_interp && has_dquote && !has_squote;

    let quote = if use_single { '\'' } else { '"' };
    out.push(quote);
    for part in parts {
        match part {
            StringPart::Lit { value } => push_escaped_lit(out, value, quote),
            StringPart::Expr { expr } => {
                out.push_str("${");
                fmt_expr(out, expr, depth);
                out.push('}');
            }
        }
    }
    out.push(quote);
}

fn fmt_stmt(out: &mut String, stmt: &Stmt, depth: usize) {
    let i = ind(depth);
    match stmt {
        Stmt::Let { name, ty, value, .. } => {
            w!(out, "{i}let {}", crate::fmt::name(name));
            if let Some(t) = ty { out.push_str(": "); fmt_type(out, t, depth); }
            out.push_str(" = "); fmt_expr(out, value, depth);
        }
        Stmt::LetDestructure { pattern, value, mutable, .. } => { out.push_str(&i); out.push_str(if *mutable { "var " } else { "let " }); fmt_dpat(out, pattern); out.push_str(" = "); fmt_expr(out, value, depth); }
        Stmt::Var { name, ty, value, .. } => {
            w!(out, "{i}var {}", crate::fmt::name(name));
            if let Some(t) = ty { out.push_str(": "); fmt_type(out, t, depth); }
            out.push_str(" = "); fmt_expr(out, value, depth);
        }
        Stmt::Assign { name, value, .. } => { w!(out, "{i}{} = ", crate::fmt::name(name)); fmt_expr(out, value, depth); }
        Stmt::IndexAssign { target, path, index, value, .. } => { w!(out, "{i}{}", crate::fmt::name(target)); fmt_place_path(out, path, depth); out.push('['); fmt_expr(out, index, depth); out.push_str("] = "); fmt_expr(out, value, depth); }
        Stmt::FieldAssign { target, path, field, value, .. } => { w!(out, "{i}{}", crate::fmt::name(target)); fmt_place_path(out, path, depth); w!(out, ".{} = ", crate::fmt::field_name(field)); fmt_expr(out, value, depth); }
        Stmt::Guard { cond, else_, .. } => { out.push_str(&i); out.push_str("guard "); fmt_expr(out, cond, depth); out.push_str(" else "); fmt_expr(out, else_, depth); }
        Stmt::GuardLet { name, scrutinee, else_, mutable, shorthand, fail, .. } => {
            out.push_str(&i); out.push_str(if *mutable { "guard var " } else { "guard let " }); out.push_str(name.as_str());
            if !*shorthand { out.push_str(" = "); fmt_expr(out, scrutinee, depth); }
            out.push_str(" else ");
            if let Some(p @ Pattern::Err { .. }) = fail { fmt_pattern(out, p); out.push_str(" => "); }
            fmt_expr(out, else_, depth);
        }
        Stmt::Expr { expr, .. } => { out.push_str(&i); fmt_expr(out, expr, depth); }
        Stmt::Comment { text } => { wln!(out, "{i}{text}"); return; }
        Stmt::Error { .. } => return,
    }
    out.push('\n');
}

fn fmt_test_where(out: &mut String, wc: &TestWhere, depth: usize) {
    if !matches!(wc, TestWhere::Case { .. }) { out.push_str("where "); }
    fmt_test_where_bare(out, wc, depth);
}

fn fmt_test_where_bare(out: &mut String, wc: &TestWhere, depth: usize) {
    match wc {
        TestWhere::Bind { name, value } => {
            w!(out, "{} = ", name);
            fmt_expr(out, value, depth);
        }
        TestWhere::Override { path, value } => {
            w!(out, "{} = ", join_syms(path, "."));
            fmt_expr(out, value, depth);
        }
        TestWhere::CallResponse { target, params, response } => {
            w!(out, "{}(", join_syms(target, "."));
            comma_sep(out, params, |out, p| fmt_pattern(out, p));
            out.push_str(") => ");
            fmt_expr(out, response, depth);
        }
        TestWhere::Case { name, bindings } => {
            w!(out, "\"{}\" [", crate::fmt::escape_dquoted(name));
            comma_sep(out, bindings, |out, b| fmt_test_where_bare(out, b, depth));
            out.push(']');
        }
    }
}

fn fmt_pattern(out: &mut String, pat: &Pattern) {
    match pat {
        Pattern::Wildcard => out.push('_'),
        Pattern::Ident { name } => out.push_str(&crate::fmt::name(name)),
        Pattern::Literal { value } => fmt_expr(out, value, 0),
        Pattern::Constructor { name, args } => {
            out.push_str(&crate::fmt::name(name));
            if !args.is_empty() { out.push('('); comma_sep(out, args, |out, a| fmt_pattern(out, a)); out.push(')'); }
        }
        Pattern::RecordPattern { name, fields, rest } => {
            w!(out, "{} {{ ", crate::fmt::name(name));
            comma_sep(out, fields, |out, f| { out.push_str(&crate::fmt::field_name(&f.name)); if let Some(ref p) = f.pattern { out.push_str(": "); fmt_pattern(out, p); } });
            if *rest { if !fields.is_empty() { out.push_str(", "); } out.push_str(".."); }
            out.push_str(" }");
        }
        Pattern::Or { alts } => {
            for (i, a) in alts.iter().enumerate() {
                if i > 0 { out.push_str(" | "); }
                fmt_pattern(out, a);
            }
        }
        Pattern::Tuple { elements } => { out.push('('); comma_sep(out, elements, |out, e| fmt_pattern(out, e)); out.push(')'); }
        Pattern::As { name, inner } => {
            out.push_str(&crate::fmt::name(name.as_str()));
            out.push_str(" @ ");
            fmt_pattern(out, inner);
        }
        Pattern::List { elements, rest } => {
            out.push('[');
            comma_sep(out, elements, |out, e| fmt_pattern(out, e));
            if let Some(r) = rest {
                if !elements.is_empty() {
                    out.push_str(", ");
                }
                out.push_str("..");
                if let Some(name) = r {
                    out.push_str(&crate::fmt::name(name.as_str()));
                }
            }
            out.push(']');
        }
        Pattern::Some { inner } => { out.push_str("some("); fmt_pattern(out, inner); out.push(')'); }
        Pattern::None => out.push_str("none"),
        Pattern::Ok { inner } => { out.push_str("ok("); fmt_pattern(out, inner); out.push(')'); }
        Pattern::Err { inner } => { out.push_str("err("); fmt_pattern(out, inner); out.push(')'); }
    }
}

fn fmt_dpat(out: &mut String, pat: &Pattern) {
    match pat {
        Pattern::Tuple { elements } => { out.push('('); comma_sep(out, elements, |out, e| fmt_dpat(out, e)); out.push(')'); }
        Pattern::RecordPattern { fields, .. } => { out.push_str("{ "); comma_sep(out, fields, |out, f| out.push_str(&crate::fmt::name(&f.name))); out.push_str(" }"); }
        Pattern::Ident { name } => out.push_str(&crate::fmt::name(name)),
        _ => fmt_pattern(out, pat),
    }
}

fn fmt_place_path(out: &mut String, path: &[PlaceStep], depth: usize) {
    for step in path {
        match step {
            PlaceStep::Field(name) => w!(out, ".{}", crate::fmt::field_name(name)),
            PlaceStep::Index(index) => {
                out.push('[');
                fmt_expr(out, index, depth);
                out.push(']');
            }
        }
    }
}
