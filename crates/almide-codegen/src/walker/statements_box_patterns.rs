fn needs_unbox(p: &IrPattern) -> bool {
    match p {
        IrPattern::Wildcard | IrPattern::Bind { .. } | IrPattern::As { .. } => false,
        IrPattern::Tuple { elements } => elements.iter().any(needs_unbox),
        _ => true,
    }
}

fn fresh_box_var(counter: &mut usize) -> String {
    let v = format!("__bx{}", *counter);
    *counter += 1;
    v
}

fn qualify_ctor(ctx: &RenderContext, name: &str, subject: Option<&Ty>) -> String {
    match super::ctor_enum_for(ctx, name, subject) {
        Some(en) => ctx.templates.render_with("ctor_qualify", None, &[],
            &[("enum_name", en.as_str()), ("ctor_name", name)])
            .unwrap_or_else(|| format!("{}::{}", en, name)),
        None => name.to_string(),
    }
}

fn sub_pattern_ty(ty: Option<&Ty>, i: usize) -> Option<Ty> {
    match ty? {
        Ty::Applied(_, args) => args.get(i).cloned(),
        Ty::Tuple(elems) => elems.get(i).cloned(),
        _ => None,
    }
}

fn case_field_ty(ctx: &RenderContext, ty: Option<&Ty>, ctor: &str, field: &str) -> Option<Ty> {
    let owner = match ty {
        Some(Ty::Named(n, _)) if ctx.ann.case_fields.contains_key(&(n.to_string(), ctor.to_string())) => n.to_string(),
        _ => super::ctor_enum_for(ctx, ctor, ty)?,
    };
    ctx.ann.case_fields.get(&(owner, ctor.to_string()))?
        .iter().find(|(f, _)| f == field).map(|(_, t)| t.clone())
}

fn is_boxed_field(ctx: &RenderContext, ty: Option<&Ty>, ctor: &str, field: &str) -> bool {
    super::case_field_is_boxed(ctx, ty, ctor, field)
}

fn box_shape_guard(ctx: &RenderContext, pat: &IrPattern, ty: Option<&Ty>, access: &str, counter: &mut usize) -> String {
    let mut subs = Vec::new();
    let shape = guard_shape(ctx, pat, ty, counter, &mut subs);
    if subs.is_empty() {
        format!("matches!({}, {})", access, shape)
    } else {
        format!("matches!({}, {} if {})", access, shape, subs.join(" && "))
    }
}

fn guard_shape(ctx: &RenderContext, pat: &IrPattern, ty: Option<&Ty>, counter: &mut usize, subs: &mut Vec<String>) -> String {
    match pat {
        IrPattern::Wildcard | IrPattern::Bind { .. } => "_".to_string(),
        IrPattern::As { inner, .. } => guard_shape(ctx, inner, ty, counter, subs),
        IrPattern::Literal { .. } => render_pattern_hinted(ctx, pat, None),
        IrPattern::Some { inner } => format!("Some({})", guard_shape(ctx, inner, sub_pattern_ty(ty, 0).as_ref(), counter, subs)),
        IrPattern::None => "None".to_string(),
        IrPattern::Ok { inner } => format!("Ok({})", guard_shape(ctx, inner, sub_pattern_ty(ty, 0).as_ref(), counter, subs)),
        IrPattern::Err { inner } => format!("Err({})", guard_shape(ctx, inner, sub_pattern_ty(ty, 1).as_ref(), counter, subs)),
        IrPattern::Tuple { elements } => {
            let shapes: Vec<String> = elements.iter().enumerate()
                .map(|(i, p)| guard_shape(ctx, p, sub_pattern_ty(ty, i).as_ref(), counter, subs)).collect();
            format!("({})", super::helpers::tuple_elems_join(&shapes))
        }
        IrPattern::Constructor { name, args } => {
            let qualified = qualify_ctor(ctx, name.as_str(), ty);
            if args.is_empty() {
                return qualified;
            }
            let shapes: Vec<String> = args.iter().enumerate()
                .map(|(i, arg)| guard_slot(ctx, arg, slot_of(ctx, ty, name.as_str(), &i.to_string()), counter, subs))
                .collect();
            format!("{}({})", qualified, shapes.join(", "))
        }
        IrPattern::RecordPattern { name, fields, .. } => {
            let qualified = qualify_ctor(ctx, name.as_str(), ty);
            let shapes: Vec<String> = fields.iter()
                .map(|fp| match &fp.pattern {
                    Some(p) => format!("{}: {}", ctx.field_ident(fp.name.as_str()),
                        guard_slot(ctx, p, slot_of(ctx, ty, name.as_str(), fp.name.as_str()), counter, subs)),
                    None => format!("{}: _", ctx.field_ident(fp.name.as_str())),
                })
                .collect();
            format!("{} {{ {}, .. }}", qualified, shapes.join(", "))
        }
        IrPattern::List { .. } => "_".to_string(),
    }
}

fn slot_of(ctx: &RenderContext, ty: Option<&Ty>, ctor: &str, field: &str) -> (bool, Option<Ty>) {
    (is_boxed_field(ctx, ty, ctor, field), case_field_ty(ctx, ty, ctor, field))
}

fn guard_slot(ctx: &RenderContext, arg: &IrPattern, (boxed, arg_ty): (bool, Option<Ty>), counter: &mut usize, subs: &mut Vec<String>) -> String {
    if boxed && needs_unbox(arg) {
        let g = fresh_box_var(counter);
        subs.push(box_shape_guard(ctx, arg, arg_ty.as_ref(), &format!("&**{}", g), counter));
        g
    } else {
        guard_shape(ctx, arg, arg_ty.as_ref(), counter, subs)
    }
}

fn has_box_nest(ctx: &RenderContext, pat: &IrPattern, ty: Option<&Ty>) -> bool {
    let slot = |ctor: &str, field: &str, p: &IrPattern| {
        (is_boxed_field(ctx, ty, ctor, field) && needs_unbox(p))
            || has_box_nest(ctx, p, case_field_ty(ctx, ty, ctor, field).as_ref())
    };
    match pat {
        IrPattern::Constructor { name, args } => args.iter().enumerate()
            .any(|(i, a)| slot(name.as_str(), &i.to_string(), a)),
        IrPattern::RecordPattern { name, fields, .. } => fields.iter()
            .any(|fp| fp.pattern.as_ref().is_some_and(|p| slot(name.as_str(), fp.name.as_str(), p))),
        IrPattern::Some { inner } | IrPattern::Ok { inner } => has_box_nest(ctx, inner, sub_pattern_ty(ty, 0).as_ref()),
        IrPattern::Err { inner } => has_box_nest(ctx, inner, sub_pattern_ty(ty, 1).as_ref()),
        IrPattern::As { inner, .. } => has_box_nest(ctx, inner, ty),
        IrPattern::Tuple { elements } => elements.iter().enumerate()
            .any(|(i, e)| has_box_nest(ctx, e, sub_pattern_ty(ty, i).as_ref())),
        _ => false,
    }
}

#[derive(Default)]
struct UnboxState {
    counter: usize,
    guards: Vec<String>,
    binds: Vec<String>,
    borrowed: bool,
}

impl UnboxState {
    fn through_box(&self, v: &str) -> String {
        if self.borrowed { format!("&**{v}") } else { format!("&*{v}") }
    }
    fn out_of_box(&self, v: &str) -> String {
        if self.borrowed { format!("&**{v}") } else { format!("almide_box_take({v})") }
    }
}

type Deferred<'p> = Vec<(String, &'p IrPattern, Option<Ty>)>;

fn flatten<'p>(ctx: &RenderContext, pat: &'p IrPattern, ty: Option<&Ty>, st: &mut UnboxState, deferred: &mut Deferred<'p>) -> String {
    if !has_box_nest(ctx, pat, ty) {
        return render_pattern_hinted(ctx, pat, ty);
    }
    let mut slot = |boxed: bool, p: &'p IrPattern, sub_ty: Option<Ty>, st: &mut UnboxState| {
        if boxed && needs_unbox(p) {
            let v = fresh_box_var(&mut st.counter);
            deferred.push((v.clone(), p, sub_ty));
            v
        } else {
            flatten(ctx, p, sub_ty.as_ref(), st, deferred)
        }
    };
    match pat {
        IrPattern::Constructor { name, args } => {
            let parts: Vec<String> = args.iter().enumerate().map(|(i, a)| {
                let f = i.to_string();
                slot(is_boxed_field(ctx, ty, name.as_str(), &f), a, case_field_ty(ctx, ty, name.as_str(), &f), st)
            }).collect();
            format!("{}({})", qualify_ctor(ctx, name.as_str(), ty), parts.join(", "))
        }
        IrPattern::RecordPattern { name, fields, rest } => {
            let parts: Vec<String> = fields.iter().map(|fp| match &fp.pattern {
                Some(p) => {
                    let (boxed, fty) = (is_boxed_field(ctx, ty, name.as_str(), fp.name.as_str()),
                        case_field_ty(ctx, ty, name.as_str(), fp.name.as_str()));
                    format!("{}: {}", ctx.field_ident(fp.name.as_str()), slot(boxed, p, fty, st))
                }
                None => ctx.field_ident(fp.name.as_str()),
            }).collect();
            let dots = if *rest { ", .." } else { "" };
            format!("{} {{ {}{} }}", qualify_ctor(ctx, name.as_str(), ty), parts.join(", "), dots)
        }
        IrPattern::Some { inner } => format!("Some({})", slot(false, inner, sub_pattern_ty(ty, 0), st)),
        IrPattern::Ok { inner } => format!("Ok({})", slot(false, inner, sub_pattern_ty(ty, 0), st)),
        IrPattern::Err { inner } => format!("Err({})", slot(false, inner, sub_pattern_ty(ty, 1), st)),
        IrPattern::As { var, inner, .. } => format!("{} @ {}", ctx.var_name(*var), slot(false, inner, ty.cloned(), st)),
        IrPattern::Tuple { elements } => {
            let parts: Vec<String> = elements.iter().enumerate()
                .map(|(i, e)| slot(false, e, sub_pattern_ty(ty, i), st)).collect();
            format!("({})", super::helpers::tuple_elems_join(&parts))
        }
        _ => render_pattern_hinted(ctx, pat, ty),
    }
}

fn box_extract(ctx: &RenderContext, pat: &IrPattern, ty: Option<&Ty>, move_expr: &str, st: &mut UnboxState) {
    let mut deferred = Vec::new();
    let flat = flatten(ctx, pat, ty, st, &mut deferred);
    st.binds.push(format!("let {} = {} else {{ unreachable!() }};", flat, move_expr));
    for (e, sub, sub_ty) in deferred {
        let deeper = st.out_of_box(&e);
        box_extract(ctx, sub, sub_ty.as_ref(), &deeper, st);
    }
}

struct UnboxedArm {
    flat: String,
    guards: Vec<String>,
    binds: Vec<String>,
    guard_binds: Vec<String>,
}

fn binder_vars(pat: &IrPattern, out: &mut Vec<VarId>) {
    match pat {
        IrPattern::Bind { var, .. } => out.push(*var),
        IrPattern::As { var, inner, .. } => { out.push(*var); binder_vars(inner, out); }
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => binder_vars(inner, out),
        IrPattern::Constructor { args, .. } => args.iter().for_each(|a| binder_vars(a, out)),
        IrPattern::Tuple { elements } => elements.iter().for_each(|e| binder_vars(e, out)),
        IrPattern::List { elements, rest } => {
            elements.iter().for_each(|e| binder_vars(e, out));
            if let Some(r) = rest { binder_vars(r, out); }
        }
        IrPattern::RecordPattern { fields, .. } => fields.iter()
            .filter_map(|f| f.pattern.as_ref()).for_each(|p| binder_vars(p, out)),
        IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => {}
    }
}

fn guard_binds(ctx: &RenderContext, deferred: &Deferred<'_>, st: &UnboxState) -> Vec<String> {
    let mut inner = Vec::new();
    deferred.iter().for_each(|(_, sub, _)| binder_vars(sub, &mut inner));
    inner.retain(|v| ctx.ann.guard_read_vars.contains(v));
    inner.sort_by_key(|v| v.0);
    inner.dedup();
    let read: Vec<String> = inner.into_iter().map(|v| ctx.var_name(v)).collect();
    if read.is_empty() {
        return Vec::new();
    }
    let mut gst = UnboxState { borrowed: true, counter: st.counter, ..UnboxState::default() };
    for (v, sub, sub_ty) in deferred {
        let access = st.through_box(v);
        box_extract(ctx, sub, sub_ty.as_ref(), &access, &mut gst);
    }
    let mut out = gst.binds;
    if !st.borrowed {
        out.extend(read.iter().map(|n| format!("let {n} = ::std::clone::Clone::clone({n});")));
    }
    out
}

fn unbox_arm_pattern(ctx: &RenderContext, pat: &IrPattern, subject: Option<&Ty>, borrowed: bool, guard: Option<&IrExpr>)
    -> Option<UnboxedArm>
{
    if !has_box_nest(ctx, pat, subject) {
        return None;
    }
    let mut st = UnboxState { borrowed, ..UnboxState::default() };
    let mut deferred = Vec::new();
    let flat = flatten(ctx, pat, subject, &mut st, &mut deferred);
    for (v, sub, sub_ty) in &deferred {
        let access = st.through_box(v);
        let guard = box_shape_guard(ctx, sub, sub_ty.as_ref(), &access, &mut st.counter);
        st.guards.push(guard);
        let mv = st.out_of_box(v);
        box_extract(ctx, sub, sub_ty.as_ref(), &mv, &mut st);
    }
    let guard_binds = if guard.is_some() { guard_binds(ctx, &deferred, &st) } else { Vec::new() };
    Some(UnboxedArm { flat, guards: st.guards, binds: st.binds, guard_binds })
}

/// True when this match needs the refinement BACKSTOP arm: some arm was
/// guard-lowered by the #610 box-pattern rewrite — a `matches!` shape-guard
/// no longer counts toward rustc's exhaustiveness — and no remaining arm is
/// an unguarded irrefutable row. The checker already proved the SOURCE match
/// exhaustive, so the appended `_ => unreachable!()` is dead by construction;
/// without it a TOTAL nested pattern (e.g. through a single-constructor
/// payload type, `FCons(Node(s, _), _)`) died at the native build as rustc
/// E0004 (grain/koka port findings, 2026-08-17).
pub fn match_needs_unreachable_backstop(
    ctx: &RenderContext,
    arms: &[IrMatchArm],
    subject_ty: &almide_lang::types::Ty,
) -> bool {
    if !arms.iter().any(|a| unbox_arm_pattern(ctx, &a.pattern, Some(subject_ty), false, None).is_some()) {
        return false;
    }
    let has_irrefutable = arms.iter().any(|a| {
        a.guard.is_none()
            && matches!(a.pattern, IrPattern::Wildcard | IrPattern::Bind { .. })
    });
    !has_irrefutable
}

/// Is a match on `subject` a match by REFERENCE — a variable `BorrowLowering`
/// recorded as a reference binding (`ref_binders`: a by-reference param it
/// matched on, or a binder such a match bound), or an explicit borrow? Its
/// payloads then bind `&T`, and a boxed-nested pattern's guards and move-outs
/// read through the reference.
pub fn subject_is_borrowed(ctx: &RenderContext, subject: &IrExpr) -> bool {
    match &subject.kind {
        IrExprKind::Var { id } => ctx.ann.ref_binders.contains(id),
        IrExprKind::Borrow { mutable: false, .. } => true,
        _ => false,
    }
}

fn str_view_rebind(ctx: &RenderContext, arm: &IrMatchArm) -> Option<String> {
    let var = match &arm.pattern {
        IrPattern::Bind { var, .. } | IrPattern::As { var, .. } => *var,
        _ => return None,
    };
    if !ctx.ann.str_view_owned_binders.contains(&var) {
        return None;
    }
    let name = ctx.var_name(var);
    Some(format!("let {name}: AlmideString = {name}.to_almide();"))
}

pub fn render_match_arm(ctx: &RenderContext, arm: &IrMatchArm, match_ty: &almide_lang::types::Ty, subject_ty: &almide_lang::types::Ty, borrowed: bool) -> String {
    let (pattern, shape_guards, box_binds, guard_binds) = match unbox_arm_pattern(ctx, &arm.pattern, Some(subject_ty), borrowed, arm.guard.as_ref()) {
        Some(u) => (u.flat, u.guards, u.binds, u.guard_binds),
        None => (render_pattern_hinted(ctx, &arm.pattern, Some(subject_ty)), Vec::new(), Vec::new(), Vec::new()),
    };
    let raw_body = if matches!(&arm.body.kind, IrExprKind::ResultErr { .. }) && !match_ty.is_result() {
        format!("return {}", render_expr(ctx, &arm.body))
    } else if matches!(&arm.body.kind, IrExprKind::Continue) {
        "continue".to_string()
    } else if matches!(&arm.body.kind, IrExprKind::Break) {
        "break".to_string()
    } else {
        super::expressions::render_expr_owned(ctx, &arm.body)
    };
    let rebind = str_view_rebind(ctx, arm);
    let body = if let Some(rebind) = rebind {
        format!("{{ {} {} }}", rebind, raw_body)
    } else if box_binds.is_empty() {
        raw_body
    } else {
        format!("{{ {} {} }}", box_binds.join(" "), raw_body)
    };
    let mut guard_conds = shape_guards;
    if let Some(ref guard) = arm.guard {
        let g = render_expr(ctx, guard);
        guard_conds.push(if guard_binds.is_empty() { g } else { format!("{{ {} {} }}", guard_binds.join(" "), g) });
    }
    let full_pattern = if guard_conds.is_empty() {
        pattern
    } else {
        format!("{} if {}", pattern, guard_conds.join(" && "))
    };
    ctx.templates.render_with("match_arm_inline", None, &[], &[("pattern", full_pattern.as_str()), ("body", body.as_str())])
        .unwrap_or_else(|| format!("_ => _,"))
}

pub fn render_pattern(ctx: &RenderContext, pat: &IrPattern) -> String {
    render_pattern_hinted(ctx, pat, None)
}

fn render_pattern_literal(ctx: &RenderContext, expr: &IrExpr) -> String {
    match &expr.kind {
        IrExprKind::LitStr { value } => {
            format!("\"{}\"", super::helpers::escape_rust_str(value))
        }
        IrExprKind::LitInt { value } => format!("{}", value),
        IrExprKind::LitFloat { value } if value.is_finite() => format!("{:?}", value),
        IrExprKind::LitBool { value } => format!("{}", value),
        _ => render_expr(ctx, expr),
    }
}

fn render_pattern_constructor(ctx: &RenderContext, name: &str, args: &[IrPattern], subject: Option<&Ty>) -> String {
    let qualified = qualify_ctor(ctx, name, subject);
    if args.is_empty() {
        qualified
    } else {
        let args_str = args.iter().enumerate()
            .map(|(i, a)| render_pattern_hinted(ctx, a, case_field_ty(ctx, subject, name, &i.to_string()).as_ref()))
            .collect::<Vec<_>>().join(", ");
        format!("{}({})", qualified, args_str)
    }
}

fn render_pattern_record(ctx: &RenderContext, name: &str, fields: &[almide_ir::IrFieldPattern], rest: bool, subject: Option<&Ty>) -> String {
    let enum_subject = subject.is_some_and(|t| super::names_enum(ctx, t));
    let struct_pattern = !enum_subject && ctx.ann.record_field_counts.contains_key(name);
    let qualified_name = if let Some(enum_name) = super::ctor_enum_for(ctx, name, subject).filter(|_| !struct_pattern) {
        format!("{}::{}", enum_name, name)
    } else {
        ctx.ann.runtime_owned_types.get(name).cloned().unwrap_or_else(|| name.to_string())
    };
    let fields_str = fields.iter()
        .map(|f| match &f.pattern {
            Some(p) => {
                let fty = case_field_ty(ctx, subject, name, f.name.as_str());
                let field = ctx.field_ident(f.name.as_str());
                let inner = render_pattern_hinted(ctx, p, fty.as_ref());
                if inner == field { field } else { format!("{}: {}", field, inner) }
            }
            None => ctx.field_ident(f.name.as_str()),
        })
        .collect::<Vec<_>>()
        .join(", ");
    if rest {
        let construct = if fields_str.is_empty() { "record_pattern_rest_empty" } else { "record_pattern_rest" };
        ctx.templates.render_with(construct, None, &[], &[("name", qualified_name.as_str()), ("fields", fields_str.as_str())])
            .unwrap_or_else(|| format!("{} {{ {} }}", qualified_name, fields_str))
    } else {
        format!("{} {{ {} }}", qualified_name, fields_str)
    }
}

/// Like `render_pattern`, but `subject` is the type of the value the pattern
/// is matched against, when known. A variant pattern qualifies with the enum
/// that value has, which disambiguates a case name shared across packages
/// (#413) — the global `ctor_to_enum` entry keeps only one of them — and the
/// type is carried into every nested position it determines (#3176): an
/// `Option` / `Result` / `List` argument, a tuple element, a case's payload.
pub fn render_pattern_hinted(ctx: &RenderContext, pat: &IrPattern, subject: Option<&Ty>) -> String {
    let at = |i: usize| sub_pattern_ty(subject, i);
    match pat {
        IrPattern::Wildcard => template_or(ctx, "pattern_wildcard", &[], "_"),
        IrPattern::Bind { var, .. } => ctx.var_name(*var).to_string(),
        IrPattern::As { var, inner, .. } => {
            format!("{} @ {}", ctx.var_name(*var), render_pattern_hinted(ctx, inner, subject))
        }
        IrPattern::Literal { expr } => render_pattern_literal(ctx, expr),
        IrPattern::Some { inner } => {
            let binding_s = render_pattern_hinted(ctx, inner, at(0).as_ref());
            ctx.templates.render_with("pattern_some", None, &[], &[("binding", binding_s.as_str())])
                .unwrap_or_else(|| format!("Some(_)"))
        }
        IrPattern::None => template_or(ctx, "pattern_none", &[], "None"),
        IrPattern::Ok { inner } => {
            let binding_s = render_pattern_hinted(ctx, inner, at(0).as_ref());
            ctx.templates.render_with("pattern_ok", None, &[], &[("binding", binding_s.as_str())])
                .unwrap_or_else(|| format!("Ok(_)"))
        }
        IrPattern::Err { inner } => {
            let binding_s = render_pattern_hinted(ctx, inner, at(1).as_ref());
            ctx.templates.render_with("pattern_err", None, &[], &[("binding", binding_s.as_str())])
                .unwrap_or_else(|| format!("Err(_)"))
        }
        IrPattern::Constructor { name, args } => render_pattern_constructor(ctx, name, args, subject),
        IrPattern::Tuple { elements } => {
            let elems = super::helpers::tuple_elems_join(
                &elements.iter().enumerate().map(|(i, e)| render_pattern_hinted(ctx, e, at(i).as_ref())).collect::<Vec<_>>(),
            );
            ctx.templates.render_with("tuple_literal", None, &[], &[("elements", elems.as_str())])
                .unwrap_or_else(|| "tuple(...)".into())
        }
        IrPattern::List { elements, .. } => {
            if elements.is_empty() {
                "[]".to_string()
            } else {
                let elems = elements.iter().map(|e| render_pattern_hinted(ctx, e, at(0).as_ref())).collect::<Vec<_>>().join(", ");
                format!("[{}]", elems)
            }
        }
        IrPattern::RecordPattern { name, fields, rest } => render_pattern_record(ctx, name, fields, *rest, subject),
    }
}
