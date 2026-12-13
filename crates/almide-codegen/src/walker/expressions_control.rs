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
                // A heap global (or a part of one) formats in place: the
                // format arguments only borrow it (#4562).
                let rendered = global_read_place(ctx, expr).unwrap_or_else(|| render_expr(ctx, expr));
                // A COMPOUND part (List/Map/Set/Tuple/Option/Result/record/variant)
                // has no `Display`; route it through the `AlmideRepr` trait so it
                // renders to its Almide-literal form (`[1, 2, 3]`, `["a": 1]`, …).
                // Bare String/Int/Float/Bool keep the plain `{}` Display path so
                // existing programs' emitted code is byte-identical. `almide_repr`
                // takes `&T` and has ref-forwarding impls, so `&(...)` is correct
                // whether the part renders to an owned value or an existing borrow.
                if ty_needs_repr(ctx, &expr.ty) {
                    arg_parts.push(format!("almide_repr(&({rendered}))"));
                } else if let (depth @ 1.., _) = peel_newtypes(ctx, &expr.ty) {
                    // An opaque newtype over a Display type (`mod type Id =
                    // Int`) prints its payload, as the wasm leg and the interp
                    // do (#2860): the struct has no `Display`, so read the
                    // tuple field, once per layer.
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

// ── render_expr arm extraction (cog>100 decomposition, pattern 2) ──
//
// The following helpers are 1:1 text-moves of the largest `render_expr`
// match arms. Each re-narrows `expr.kind` via `let-else` and returns the
// exact String the inline arm used to produce — no behavior change.

fn render_expr_var(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Var { id } = &expr.kind else { unreachable!() };
    let raw_name = ctx.var_name(*id).to_string();
    // Shared-mut local (`Rc<Cell<T>>`): read the cell. (Closure v2, P3.)
    if ctx.ann.is_shared_mut(id) {
        return format!("{}.get()", raw_name);
    }
    // §4 Stage 2: a module global is decided by ONE alias-resolved
    // lookup — storage class AND emitted name come from the same
    // GlobalInfo the agreement verifier checks. This replaces the
    // former five-predicate chain (storage-by-name, lazy_vars,
    // lazy_top_let_names, const_top_let_vars, module_origin
    // prefixing), whose per-use re-derivation was the #486/#500
    // drift surface. It also removes the lazy_vars mid-emission
    // ordering hazard: a Lazy global ALWAYS derefs, regardless of
    // declaration/use render order.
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
        // #617: a STATIC stores the RAW Bytes/Matrix shape (an `Rc` inside a
        // shared static is not Sync, and fan threads read globals). A BARE
        // read stays raw — borrow positions coerce against the raw runtime
        // signatures directly; OWNING positions go through `Clone{Var}` nodes
        // (CloneInsertion), whose render re-wraps into the AlmideRcCow shape.
        return read;
    }
    raw_name
}

fn render_expr_if(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::If { cond, then, else_ } = &expr.kind else { unreachable!() };
    let cond_s = render_expr(ctx, cond);
    let then_content = render_body_content(ctx, then);
    let else_content = render_body_content(ctx, else_);

    // Coerce bare Var branches to `String` when the If's type is
    // String. Function params of type String are emitted as `&str`
    // in Rust, so `if ... { "lit".to_string() } else { param }` would
    // mix `String` and `&str`. `.to_string()` unifies both.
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
        // Multi-line: indent branch bodies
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
        // break/continue are statements — don't wrap in return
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
    // If block contains break/continue, don't wrap in IIFE — use bare block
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

/// Rewrite legacy AlmdRec{N} references to field-name-based names.
/// @inline_rust templates in dependency packages may contain hardcoded
/// AlmdRec0, AlmdRec1 etc. that no longer match the current naming.
/// Extract all AlmdRec{digits} tokens, then resolve each by matching
/// the constructor's field names against the anon_records map. Extracted
/// from `render_expr_inline_rust` (cog>30 decomposition): a `&mut String`
/// output param that's only written to, never read back to change its own
/// branching — safe to thread out.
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
            // Consume trailing digits
            let digit_start = pos;
            while pos < bytes.len() && bytes[pos].is_ascii_digit() { pos += 1; }
            if pos > digit_start {
                let name = std::str::from_utf8(&bytes[start..pos]).unwrap().to_string();
                // Skip names that are already field-based (contain '_' after "AlmdRec")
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

/// Substitute an `InlineRust` template's `{name}` placeholders in ONE PASS over
/// the template.
///
/// The obvious loop — `out = out.replace("{a}", rendered_a)` per arg — re-scans
/// text it has already inserted, so an ARGUMENT whose rendered form contains a
/// later placeholder gets rewritten by the next iteration. That is reachable
/// from ordinary source: `list.flat_map(xs, (s) => ["{e1}", s])` lowers to the
/// array template `[{e0}, {e1}]`, and substituting `{e0}` first inserts the
/// user's string literal `"{e1}"`, which the `{e1}` pass then overwrote with
/// `s` — the program printed `s,A,s,B` instead of `{e1},A,{e1},B`. Silent wrong
/// code, no diagnostic.
///
/// Scanning once and emitting fixes the class rather than the instance: inserted
/// text is never examined again, so no argument can be interpreted as template
/// syntax whatever a string literal happens to contain. A `{...}` with no
/// matching arg is emitted verbatim, as before (templates carry unfilled
/// defaults). Each arg is rendered at most once even when its placeholder
/// appears twice, which the per-arg loop also guaranteed and which matters here
/// — re-rendering nested expressions is how a concat chain once went
/// exponential.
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
            // Not a placeholder we can fill (no `}`, or an unknown name):
            // emit the brace and carry on from just after it.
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

/// Wrap a rendered call (`Call`, `TailCall`, `RuntimeCall`, `InlineRust`)
/// in [`scope_cell_guard`] when one of its arguments borrows a shared cell
/// mutably — whichever spelling the call took by the time it reaches the
/// walker (a stdlib `list.pop` is a `RuntimeCall`, a user fn's `mut` param a
/// `Call`, an `@inline_rust` body an `InlineRust`).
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

/// An argument rendered through a shared cell's `borrow_mut()` — the `&mut`
/// slot of a closure-captured `var` (`&mut *xs.borrow_mut()`) or of a field /
/// tuple slot under one (`&mut (*h.borrow_mut()).f`). The `RefMut` guard is
/// a temporary of the call expression.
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

/// A call that takes a shared cell's `RefMut` is bound in its own block
/// (#3754). The guard is a temporary of the call, and Rust keeps a
/// temporary alive to the end of the enclosing STATEMENT, so in
/// `list.map(option.to_list(list.pop(xs)), (x) => xs)` the `pop`'s guard
/// was still held when `map` ran the closure, whose read of `xs` then
/// panicked with "RefCell already mutably borrowed". Every other leg ends
/// the mutation when the call returns; the `let` drops the guard at its
/// `;`, so the cell is free again before the call's result is used.
fn scope_cell_guard(call: String) -> String {
    format!("{{ let __almide_cell_call = {call}; __almide_cell_call }}")
}

fn render_expr_call(ctx: &RenderContext, expr: &IrExpr) -> String {
    let (IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args }) = &expr.kind else { unreachable!() };
    match target {
        CallTarget::Module { module, func, .. } => {
            // Module calls: use template (TS/JS) or runtime function (Rust)
            let mod_ident = almide_base::names::module_ident(module.as_str());
            let func_ident = func.replace('.', "_");
            let args_str = render_module_call_args(ctx, module.as_str(), &format!("almide_rt_{mod_ident}_{func_ident}"), args);
            let call = ctx.templates.render_with("module_call", None, &[], &[("module", mod_ident.as_str()), ("func", func_ident.as_str()), ("args", args_str.as_str())])
                .unwrap_or_else(|| {
                    format!("almide_rt_{}_{}({})", mod_ident, func_ident, args_str)
                });
            // #617: same raw-runtime-result → AlmideRcCow boundary as RuntimeCall —
            // but ONLY for STDLIB modules (native runtime signatures). A USER
            // module fn's generated signature already carries the mapped AlmideRcCow
            // types, so gluing it would double-wrap (E0283 in the nn repo).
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
    // Empty list: use typed template (Rust needs Vec::<T>::new(), TS uses [])
    if elements.is_empty() {
        let inner_ty = match &expr.ty {
            Ty::Applied(TypeConstructorId::List, args) if args.len() == 1 => {
                let inner = &args[0];
                let ty = if ty_has_named_typevar(inner) {
                    erase_named_typevars(inner.clone())
                } else {
                    inner.clone()
                };
                // A `List[Fn]` empty literal must not render
                // `Vec::<impl Fn>::new()` (E0562: impl Trait in path).
                // Closures stored in a list are boxed to `Rc<dyn Fn>`
                // (see the closure-boxing pass), so the turbofish element
                // type must match.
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

/// The field defaults of the record-payload case `ctor` a literal typed `ty`
/// builds, when `ty` names an enum with that case (#3176). None for a struct
/// literal, which keeps the `default_fields` lookup.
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

/// Is field `field` of the record literal `expr` an `AlmideBox`? A case or
/// struct literal that spells its name reads the name-keyed `boxed_fields`; a
/// recursive record's fields are also boxed by the literal's TYPE, so an
/// unnamed literal the checker typed by its annotation (`let n: Node =
/// { .. }`) boxes them too, as the spread literal does (#4251).
fn literal_field_is_boxed(ctx: &RenderContext, expr: &IrExpr, name: Option<&Sym>, field: &str) -> bool {
    name.is_some_and(|cn| super::case_field_is_boxed(ctx, Some(&expr.ty), cn.as_str(), field))
        || super::record_field_is_boxed(ctx, &expr.ty, field)
}

fn render_expr_record(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Record { name, fields } = &expr.kind else { unreachable!() };
    // Build field strings (explicit + defaults for missing)
    let ctor_name_str = name.as_ref().map(|s| s.as_str()).unwrap_or("");
    let explicit_names: std::collections::HashSet<&str> = fields.iter().map(|(k, _)| &**k).collect();
    let mut field_strs: Vec<String> = Vec::new();
    // Render explicit fields (owned: AlmideRcCow vars unwrapped to T)
    for (k, v) in fields.iter() {
        let mut val_str = render_expr_owned(ctx, v);
        // Box recursive fields (annotation is target-aware — empty for non-Rust)
        if literal_field_is_boxed(ctx, expr, name.as_ref(), k.as_str()) {
            val_str = format!("AlmideBox::new({})", val_str);
        }
        // A closure stored in a struct field is `Rc<dyn Fn>`; the
        // box-by-default pass already boxed the field value, so no
        // field-side `Rc::new` — that double-boxed it (this site had no
        // `RcWrap` guard at all).
        let fname = ctx.field_ident(k.as_str());
        field_strs.push(ctx.templates.render_with("record_field", None, &[], &[("name", fname.as_str()), ("value", val_str.as_str())])
            .unwrap_or_else(|| format!("{}: {}", fname, val_str)));
    }
    // Fill in default fields that were not explicitly provided.
    // default_fields is keyed by both bare name ("Msg") and module-qualified
    // name ("dep_pkg.Msg"), so we try the exact ctor_name_str first. A
    // variant case's literal reads its OWN enum's defaults: the bare case
    // name is shared by every enum declaring it (#3176).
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
    // `default_fields` is a HashMap, so `.keys()` iteration order is
    // per-process (RandomState). Sort the default fields we append so
    // the emitted struct literal is host-deterministic. Explicit fields
    // are already in IR order; defaults follow in (ctor, field) order.
    // Determinism Belt — Rust-target emit.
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
    // Resolve type name: explicit name, or from expr.ty
    // For record literals, use bare struct name (no generics — Rust infers them)
    // Strip module qualifier from names like "module.TypeName" → "TypeName"
    // since all modules are flattened into one file in generated Rust.
    let mut type_name = name.map(|n| {
        let s = n.as_str();
        s.rsplit('.').next().unwrap_or(s).to_string()
    }).unwrap_or_else(|| {
        match &expr.ty {
            Ty::Named(n, _) => n.to_string(),
            Ty::Record { fields: ty_fields } | Ty::OpenRecord { fields: ty_fields } => {
                let mut names: Vec<String> = ty_fields.iter().map(|(n, _)| n.to_string()).collect();
                names.sort();
                if let Some(n) = ctx.ann.named_records.label_for(ty_fields) {
                    n
                } else if let Some(n) = ctx.ann.anon_records.get(&names) {
                    n.clone() // bare name, no generics
                } else {
                    names.join("_")
                }
            }
            _ => render_type(ctx, &expr.ty),
        }
    });
    // A runtime-owned struct (`FileStat`, #1821) constructs under the
    // runtime's reserved spelling.
    if let Some(reserved) = ctx.ann.runtime_owned_types.get(&type_name) {
        type_name = reserved.clone();
    }
    // Qualify enum variant constructors via template. A literal of a struct
    // the program declares under this bare name is that struct, not another
    // module's same-spelled case (`type Stop = { .. }` beside a dependency's
    // `| Stop`, #2636): `ctor_to_enum` is keyed by the bare case name
    // program-wide, so it answers only when the literal is not the struct.
    if let Some(enum_name) = super::ctor_enum_for(ctx, &type_name, Some(&expr.ty))
        .filter(|_| !super::literal_is_declared_struct(ctx, &type_name, &expr.ty))
    {
        // Try ctor_record template first (TS: function call), fallback to record_literal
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
    // Spread requires an owned value; a borrowed base (a by-reference
    // param, a lazy global, a cross-module accessor read) arrives wrapped
    // in the `Clone` `BorrowLowering` spelled for it.
    let base_str = render_expr(ctx, base);
    // #4242: no override is a copy of the base — the (owned) base value
    // itself. The update form would render `T { , ..base }`.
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
            ctx.ann.named_records.label_for(ty_fields)
                .or_else(|| ctx.ann.anon_records.get(&names).cloned())
                .unwrap_or_else(|| names.join("_"))
        }
        _ => render_type(ctx, &expr.ty),
    };
    ctx.templates.render_with("spread_record", None, &[], &[("type_name", type_name.as_str()), ("fields", fields_str.as_str()), ("base", base_str.as_str())])
        .unwrap_or_else(|| "{ ...spread }".into())
}

/// `render_expr_unwrap`'s error-coercion-template-attr computation,
/// extracted verbatim (cog>30 decomposition) — `Option<&'static str>`
/// return, no state, safe to hoist out of the surrounding function.
/// For Result with a non-String error, choose the `map_err` variant the
/// template needs (the template decides whether/how to coerce —
/// target-agnostic). `None` for `Option` unwraps (no error to coerce).
fn unwrap_err_coerce_attr(ctx: &RenderContext, inner_ty: &Ty) -> Option<&'static str> {
    if inner_ty.is_option() { return None; }
    let (_, err_ty) = inner_ty.inner2()?;
    // When the source error type already matches the enclosing fn's
    // propagated error type, `?` carries it through unchanged — no
    // coercion. This preserves a custom variant error (e.g.
    // `Result[_, AppErr]` !-ed inside a fn that also returns
    // `Result[_, AppErr]`) instead of stringifying it via Debug (which
    // would need `From<String>` and fail to compile). #630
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

/// `e?` / `e!`. A `Never`-typed one is `bail(c)!` on an `effect fn … -> Never`
/// (#3144): its ok payload renders `()`, which fits no value slot, and the
/// callee never returns ok — so past the propagation it is spelled as `!`.
fn render_expr_try_or_unwrap(ctx: &RenderContext, expr: &IrExpr) -> String {
    let rendered = match &expr.kind {
        IrExprKind::Try { expr: inner } => render_expr_try(ctx, inner),
        _ => render_expr_unwrap(ctx, expr),
    };
    if expr.ty == Ty::Never { format!("{{ {rendered}; unreachable!() }}") } else { rendered }
}

fn render_expr_unwrap(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Unwrap { expr: inner } = &expr.kind else { unreachable!() };
    // Short-circuit: ok(x)! = x, some(x)! = x — the unwrap is a no-op.
    if matches!(&inner.kind, IrExprKind::ResultOk { .. } | IrExprKind::OptionSome { .. }) {
        let inner_expr = match &inner.kind {
            IrExprKind::ResultOk { expr } | IrExprKind::OptionSome { expr } => expr,
            _ => unreachable!(),
        };
        return render_expr(ctx, inner_expr);
    }
    // #1296: a NATIVE-runtime call returning `Result[Bytes/Matrix, String]`
    // unwrapped in place (`bytes.len(zlib.compress_level(d, 9)!)`): the #617
    // glue wraps the Ok side BEFORE `?` (`(call.map(|__e| AlmideRcCow::from(__e)))?`),
    // so in call-ARGUMENT position rustc back-infers `?`'s source from the
    // consuming `&Vec<u8>` parameter and E0308s on the AlmideRcCow. Emit the RAW
    // call, unwrap FIRST, then glue the Ok value — `AlmideRcCow::from((raw)?)` is
    // concretely typed end to end, and the arg-position `&` deref-coerces.
    // Narrow by construction: String-err only (the template's map_err
    // variants keep their path), a propagating `!` (a test body uses .unwrap()).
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
    // In test functions, ? cannot be used (return type is ()).
    // Use .unwrap() instead.
    if ctx.bang_unwraps {
        format!("({}).unwrap()", s)
    } else {
        // An Option operand in a fn that does NOT return Result can only have
        // passed the checker in an OPTION-returning pure fn (#1067): there the
        // Rust `?` propagates the none directly — the ok_or template variant
        // would build a Result inside an Option fn (E0277).
        if inner.ty.is_option() && ctx.fn_err_ty.is_none() && !ctx.auto_unwrap {
            return format!("({})?", s);
        }
        // Determine the right template variant based on inner type.
        // For Result with non-String error, use map_err variants
        // (the template decides whether/how to coerce — target-agnostic).
        let when_type = if inner.ty.is_option() { Some("Option") } else { None };
        let err_coerce_attr = unwrap_err_coerce_attr(ctx, &inner.ty);
        let attrs: Vec<&str> = err_coerce_attr.into_iter().collect();
        ctx.templates.render_with("unwrap_expr", when_type, &attrs, &[("inner", s.as_str())])
            .unwrap_or_else(|| format!("({})?", s))
    }
}

fn render_expr_clone(ctx: &RenderContext, expr: &IrExpr) -> String {
    let IrExprKind::Clone { expr: inner } = &expr.kind else { unreachable!() };
    // Val-wrapped var: deref then clone to get T. Bind handler re-wraps in AlmideRcCow::new().
    if let IrExprKind::Var { id } = &inner.kind {
        if ctx.ann.is_rc_cow(id) {
            let var_name = ctx.var_name(*id).to_string();
            return format!("(*{}).clone()", var_name);
        }
        // #617: cloning a GLOBAL out of its raw static (Bytes/Matrix shapes)
        // produces the raw value — re-wrap into the AlmideRcCow value shape the
        // surrounding code stores. Locals are already AlmideRcCow (their clone is
        // the O(1) Rc bump) — no glue.
        if ctx.ann.global(*id).is_some() && rc_cow_needs_glue(&inner.ty) {
            let read = render_expr(ctx, inner);
            return rc_cow_result_glue(format!("{read}.clone()"), &inner.ty);
        }
        // A heap global's read is already an owned copy (#4562): a second
        // `.clone()` copied the whole global twice.
        if global_rc_snapshot(ctx, *id).is_some() {
            return render_expr(ctx, inner);
        }
    }
    // A part of a heap global (`g.f`): clone that part, not the global (#4562).
    if let Some(place) = global_snapshot_place(ctx, inner)
        && !matches!(inner.kind, IrExprKind::Var { .. })
    {
        return format!("{place}.clone()");
    }
    // The clone pass models `xs[i]` / `m[k]` as PLACES and wraps them in
    // `Clone` to take an owned value out — but their templates already hand
    // back an owned value (`almide_index!` clones the element, `map_get`
    // ends in `.cloned()`). A second `.clone()` copied every element twice:
    // one allocation per String read, freed on the spot (`let w = vocab[i]`
    // in a 2M-draw loop paid 2 allocations instead of 1).
    if matches!(inner.kind, IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }) {
        return render_expr(ctx, inner);
    }
    let expr_s = render_expr(ctx, inner);
    ctx.templates.render_with("clone_expr", None, &[], &[("expr", expr_s.as_str())])
        .unwrap_or_else(|| format!("{}.clone()", expr_s))
}

/// Shared-mut non-Copy var (`AlmideSharedMut`, Closure v2 P6): borrow through the
/// `RefCell` rather than the `.get()` clone a bare Var read would emit, so a
/// mutating call (`list.push(acc, …)` → `&mut *acc.borrow_mut()`) writes the
/// ONE shared cell the closure also holds. A shared read uses `&*acc.borrow()`
/// (no clone). Copy shared-mut vars stay on the `Cell` `.get()` path below.
/// Extracted from `render_expr_borrow` (cog>30 decomposition): `Some`
/// mirrors the original's early `return`, `None` falls through.
fn try_render_borrow_shared_mut(ctx: &RenderContext, inner: &IrExpr, mutable: bool, as_str: bool) -> Option<String> {
    // `as_str` (a `&str` slot — an ordering comparison against a literal, a
    // runtime `&str` param) derefs once more, past the cell's `AlmideStr`
    // to `str`: `&a.get() > "q"` compares `&AlmideStr` with `&str`, which
    // rustc refuses (#4780).
    let deref = if as_str { "*" } else { "" };
    // #1143 marker: `Borrow(Deref(Var cell))` — SharedCellBorrowPass proved
    // this read can borrow the cell in place (every use in its statement is
    // a shared call-arg read), so skip the `.get()` whole-value clone. The
    // shape cannot occur otherwise on a AlmideSharedMut var (the cell has no
    // Deref impl, so the generic `&*v` render would not compile). The read
    // goes through `borrow_proven(<almide name>)` (#2186): a `RefCell` panic
    // here is a wrong proof, and the message says whose.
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
        // In-place mutation writes the one shared cell.
        format!("&mut *{}.borrow_mut()", var_name)
    } else {
        // A shared read borrows an owned snapshot (`.get()` clones the
        // cell's value). Unlike `&*x.borrow()`, this owned temporary has
        // no lifetime tie to `x`, so it is also safe in tail position
        // where `x` is a block-local (`let outer = () => { var a = …; …; a })`.
        format!("&{deref}{}.get()", var_name)
    })
}

/// `&mut` to a field or tuple slot of a shared-mut var (`AlmideSharedMut`,
/// a C-319 cell): the place is reached through the cell's `borrow_mut()`,
/// `&mut (*h.borrow_mut()).xs`, so a closure's `list.push(h.xs, 1)` writes
/// the one value the enclosing scope also reads (#2961). Rendered as an
/// ordinary expression the root read was `h.get()` — a clone — and the
/// write landed on a discarded temporary (inside a closure, rustc's E0525
/// before that). `BorrowInsertion`'s hoist has already moved out any
/// sibling argument that reads the root, so the cell is not re-borrowed
/// while this borrow is held.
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

/// The Almide-source name behind a var: a closure capture is renamed
/// `__cap_<origin VarId>` by `capture_bindings`, so the origin's name is
/// recovered by following that suffix (chained captures included); any
/// other var already carries its source name.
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

/// The place under a `&mut` borrow, with the `Clone` that clone insertion
/// spells over a projection's object removed (`t.clone().0` → `t.0`, #2946):
/// under `&mut` the clone makes the write land on a discarded temporary.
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
    // `&(lambda)` — a lambda literal at a callee's `&dyn Fn` slot (#2288,
    // spelled by `BorrowInsertion`): a scope that borrows what it reads,
    // rendered as the plain closure `&|params| body` — never `move`, which
    // would move a captured value out of the enclosing closure on every call.
    if !*mutable && let IrExprKind::Lambda { params, body, .. } = &inner.kind {
        return format!("&{}", super::expressions::render_lambda_with(ctx, params, body, false, true));
    }
    if !*mutable && matches!(inner.kind, IrExprKind::IndexAccess { .. }) {
        // Keep a following field projection outside the borrow: (&value).field.
        return format!("(&{})", render_expr(ctx, inner));
    }
    if let Some(rendered) = try_render_borrow_shared_mut(ctx, inner, *mutable, *as_str) {
        return rendered;
    }
    // A read-only borrow of a heap global place reads it in place (#4562).
    if let Some(rendered) = render_global_snapshot_borrow(ctx, expr) {
        return rendered;
    }
    if *mutable {
        // Val-wrapped var: .make_mut() for COW semantics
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
        // String literal → bare &str in Rust, skip .to_string() allocation
        if let IrExprKind::LitStr { value } = &inner.kind {
            return format!("\"{}\"", super::helpers::escape_rust_str(value));
        }
        format!("&*{}", render_expr(ctx, inner))
    } else {
        // `&*(rvalue)`: a deref the pass spelled over a propagating
        // expression (`BorrowLowering`, #1210) — the parenthesised spelling.
        if let IrExprKind::Deref { expr: value } = &inner.kind
            && !matches!(value.kind, IrExprKind::Var { .. })
            && !matches!(&value.kind, IrExprKind::Member { object, field } if super::record_field_is_boxed(ctx, &object.ty, field.as_str()))
        {
            return format!("&*({})", render_expr(ctx, value));
        }
        format!("&{}", render_expr(ctx, inner))
    }
}

include!("expressions_fan.rs");
