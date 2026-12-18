use almide_lang::ast;
use almide_ir::*;
use crate::types::{Ty, TypeConstructorId};
use almide_base::intern::{sym, Sym};
use super::LowerCtx;
use super::expressions::lower_expr;
use super::types::resolve_type_expr_env;

pub(super) struct CallArgs<'a> {
    pub args: &'a [ast::Expr],
    pub named_args: &'a [(almide_base::intern::Sym, ast::Expr)],
    pub type_args: Option<&'a Vec<ast::TypeExpr>>,
}

pub(super) fn lower_call(ctx: &mut LowerCtx, callee: &ast::Expr, call: CallArgs<'_>, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let CallArgs { args, named_args, type_args } = call;
    if let Some(read) = super::span_cut::lower_cut_read(ctx, callee, args, span) {
        return read;
    }
    if let Some(converted) = lower_call_json_convenience(ctx, callee, args, type_args, ty.clone(), span) {
        return converted;
    }
    if let Some(cmp) = lower_time_compare_call(ctx, callee, args, span) {
        return cmp;
    }
    if let Some(erased) = lower_time_ctor(ctx, callee, args, span) {
        return erased;
    }
    if let Some(lifted) = lower_assert_aborts(ctx, callee, args, span) {
        return lifted;
    }

    let mut ir_args: Vec<IrExpr> = Vec::new();
    let ta_raw: Vec<Ty> = type_args.map(|tas| tas.iter().map(|t| resolve_type_expr_env(ctx, t)).collect()).unwrap_or_default();
    let ta = split_const_value_type_args(ctx, &ta_raw, &mut ir_args, span);

    ir_args.extend(args.iter().map(|a| lower_expr(ctx, a)));
    let mut target = lower_call_target(ctx, callee);
    hand_back_final_results(&target, &mut ir_args);

    if let CallTarget::Module { module, func, .. } = &mut target {
        if module.as_str() == "fan" {
            if func.as_str() == "__any_block" {
                *func = sym("any");
            } else if func.as_str() == "__settle_block" {
                *func = sym("settle");
            } else if func.as_str() == "settle" && ir_args.len() == 2 {
                *module = sym("list");
                *func = sym("map");
            }
        }
    }
    specialize_byte_form(ctx, &mut target, &mut ir_args);
    if let Some(fresh) = thaw_of_fresh(&target, &mut ir_args) {
        return fresh;
    }
    rewrite_crossmodule_ufcs(ctx, &mut target, &mut ir_args);
    rewrite_local_ufcs(ctx, &mut target, &mut ir_args);

    if named_args.is_empty() {
        lower_call_fill_defaults(ctx, &mut ir_args, args, &target);
    } else {
        fill_named_args(ctx, &mut ir_args, named_args, &target);
    }
    fill_ufcs_defaults(ctx, &mut ir_args, &target);

    lower_call_coerce_args(ctx, &mut ir_args, &target);

    if let Some(desugared) = desugar_assert_outside_test(ctx, &target, &ir_args, span) {
        return desugared;
    }
    if let Some(desugared) = desugar_snapshot_assert(ctx, &target, &ir_args, span) {
        return desugared;
    }
    if let Some(desugared) = desugar_testing_assert_outside_test(ctx, &target, &ir_args, span) {
        return desugared;
    }

    scope_to_caller_package(ctx, &mut target, &mut ir_args, span);
    let spread = spread_record_param(ctx, &mut target, &mut ir_args, span);
    let ty = call_result_ty(&target, ty);
    let target = ctx.ir_call_target(target);
    let Some(bound) = spread else {
        return ctx.mk(IrExprKind::Call { target, args: ir_args, type_args: ta }, ty, span);
    };
    spread_call(ctx, IrExprKind::Call { target, args: ir_args, type_args: ta }, bound, ty, span)
}

pub(super) fn hand_back_final_results(target: &CallTarget, args: &mut [IrExpr]) {
    let CallTarget::Module { func, .. } = target else { return };
    if !func.as_str().starts_with("__fallible_") {
        return;
    }
    for arg in args {
        if let IrExprKind::Lambda { body, .. } = &mut arg.kind {
            hand_back_final_result(body);
        }
    }
}

fn hand_back_final_result(tail: &mut IrExpr) {
    if let IrExprKind::Block { stmts, expr: Some(inner) } = &mut tail.kind
        && stmts.iter().all(|s| matches!(s.kind, IrStmtKind::BindDestructure { .. }))
    {
        hand_back_final_result(inner);
        return;
    }
    let IrExprKind::ResultOk { expr } = &mut tail.kind else { return };
    let (IrExprKind::Unwrap { expr: carrier } | IrExprKind::Try { expr: carrier }) = &mut expr.kind else { return };
    if carrier.ty == tail.ty {
        let carrier = std::mem::take(&mut **carrier);
        *tail = carrier;
    }
}

fn split_const_value_type_args(
    ctx: &mut LowerCtx,
    ta_raw: &[Ty],
    ir_args: &mut Vec<IrExpr>,
    span: Option<ast::Span>,
) -> Vec<Ty> {
    let mut ta = Vec::new();
    for t in ta_raw {
        if let Ty::ConstValue { value, ty: vty } = t {
            ir_args.push(ctx.mk(IrExprKind::LitInt { value: *value }, *vty.clone(), span));
        } else {
            ta.push(t.clone());
        }
    }
    ta
}

fn rewrite_crossmodule_ufcs(ctx: &LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>) {
    let CallTarget::Method { object, method } = &*target else { return };
    let Some((mod_str, func_str)) = method.as_str().split_once('.') else { return };
    if !mod_str.chars().next().is_some_and(|c| c.is_lowercase()) {
        return;
    }
    if matches!(&object.ty, Ty::Named(t, _) if func_str.rsplit_once('.').is_some_and(|(ty, _)| format!("{mod_str}.{ty}") == t.as_str()))
        && !ctx.env.explicit_convention_fns.contains(method)
    {
        return;
    }
    ir_args.insert(0, (**object).clone());
    *target = CallTarget::Module {
        module: sym(mod_str),
        func: sym(func_str),
        def_id: ctx.def_map.get(&sym(&format!("{}.{}", mod_str, func_str))).copied(),
    };
}

fn rewrite_local_ufcs(ctx: &LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>) {
    let CallTarget::Method { object, method } = &*target else { return };
    if !ctx.env.functions.contains_key(method) && !is_convention_method_of(ctx, &object.ty, method) {
        return;
    }
    ir_args.insert(0, (**object).clone());
    *target = CallTarget::Named { name: *method };
}

fn is_convention_method_of(ctx: &LowerCtx, obj_ty: &Ty, method: &Sym) -> bool {
    let Some((_, name)) = method.as_str().rsplit_once('.') else { return false };
    let Ty::Named(type_name, _) = obj_ty else { return false };
    crate::canonicalize::registration::convention_fn_key(ctx.env, &type_name.to_string(), name).is_some()
}

fn target_fn_key(target: &CallTarget) -> Option<Sym> {
    match target {
        CallTarget::Named { name } => Some(*name),
        CallTarget::Module { module, func, .. } => sym(&format!("{}.{}", module, func)).into(),
        _ => None,
    }
}

fn target_defaults(ctx: &LowerCtx, target: &CallTarget) -> Option<Vec<Option<ast::Expr>>> {
    if let CallTarget::Named { name } = target {
        if let Some(d) = ctx.fn_defaults.get(name) {
            return Some(d.clone());
        }
    }
    let mut defaults = ctx.env.fn_defaults.get(&target_fn_key(target)?).cloned()?;
    if let CallTarget::Module { module, .. } = target {
        for d in defaults.iter_mut().flatten() {
            qualify_callee_module_idents(d, *module, ctx.env);
        }
    }
    Some(defaults)
}

fn fill_named_args(
    ctx: &mut LowerCtx,
    ir_args: &mut Vec<IrExpr>,
    named_args: &[(almide_base::intern::Sym, ast::Expr)],
    target: &CallTarget,
) {
    let Some(key) = target_fn_key(target) else { return };
    let (param_names, param_tys): (Vec<String>, Vec<Ty>) = ctx.env.functions.get(&key)
        .map(|sig| sig.params.iter().map(|(n, t)| (n.to_string(), t.clone())).unzip())
        .unwrap_or_default();
    let defaults = target_defaults(ctx, target);
    let positional_count = ir_args.len();
    if positional_count > param_names.len() {
        return;
    }
    let remaining = &param_names[positional_count..];
    ir_args.extend(remaining.iter().enumerate().filter_map(|(k, param_name)| {
        let slot = positional_count + k;
        named_args.iter()
            .find(|(n, _)| n == param_name)
            .map(|(_, expr)| lower_expr(ctx, expr))
            .or_else(|| defaults.as_ref()
                .and_then(|defs| defs.get(slot))
                .and_then(|d| d.as_ref())
                .map(|default_expr| {
                    let mut filled = lower_expr(ctx, default_expr);
                    retype_filled_default(&mut filled, param_tys.get(slot));
                    filled
                }))
    }));
}

fn fill_ufcs_defaults(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, target: &CallTarget) {
    let CallTarget::Method { method, .. } = target else { return };
    if method.as_str().contains('.') {
        return;
    }
    let Some(defaults) = ctx.fn_defaults.get(method).cloned() else { return };
    let provided = 1 + ir_args.len();
    ir_args.extend(
        defaults.iter().skip(provided)
            .filter_map(|d| d.as_ref().map(|expr| lower_expr(ctx, expr)))
    );
}

fn desugar_assert_outside_test(
    ctx: &mut LowerCtx,
    target: &CallTarget,
    ir_args: &[IrExpr],
    span: Option<ast::Span>,
) -> Option<IrExpr> {
    let CallTarget::Named { name } = target else { return None };
    let n = name.as_str();
    let is_assert = (matches!(n, "assert_eq" | "assert_ne") && ir_args.len() == 2)
        || (n == "assert" && !ir_args.is_empty());
    if !is_assert {
        return None;
    }
    if ctx.in_test {
        if matches!(n, "assert_eq" | "assert_ne") {
            return Some(declared_repr_test_assert(ctx, n, ir_args.to_vec(), span));
        }
        return None;
    }
    Some(desugar_assert_abort(ctx, n, ir_args.to_vec(), span))
}

fn desugar_snapshot_assert(
    ctx: &mut LowerCtx,
    target: &CallTarget,
    ir_args: &[IrExpr],
    span: Option<ast::Span>,
) -> Option<IrExpr> {
    let CallTarget::Module { module, func, .. } = target else { return None };
    if module.as_str() != "testing" || func.as_str() != "assert_snapshot" || ir_args.len() != 2 {
        return None;
    }
    Some(desugar_assert_abort(ctx, "assert_snapshot", ir_args.to_vec(), span))
}

fn call_result_ty(target: &CallTarget, ty: Ty) -> Ty {
    let CallTarget::Computed { callee } = target else { return ty };
    match &callee.ty {
        Ty::Fn { ret, is_effect: true, .. } if !ret.has_unresolved_deep() => {
            Ty::result((**ret).clone(), Ty::String)
        }
        Ty::Fn { ret, is_effect: false, .. } if !ret.has_unresolved_deep() => (**ret).clone(),
        _ => ty,
    }
}

fn lower_call_json_convenience(
    ctx: &mut LowerCtx,
    callee: &ast::Expr,
    args: &[ast::Expr],
    type_args: Option<&Vec<ast::TypeExpr>>,
    ty: Ty,
    span: Option<ast::Span>,
) -> Option<IrExpr> {
    let ast::ExprKind::Member { object, field, .. } = &callee.kind else { return None };
    let ast::ExprKind::Ident { name: written, .. } = &object.kind else { return None };
    if ctx.lookup_var(written).is_some() || !ctx.env.import_table.resolves_to_stdlib(written, "json") {
        return None;
    }
    let module = "json";
    if field == "encode" && args.len() == 1 {
        let arg_ty = ctx.expr_ty(&args[0]);
        if let Some(encode_fn) = ctx.find_convention_fn(&arg_ty, "encode") {
            let ir_arg = lower_expr(ctx, &args[0]);
            let encoded = ctx.mk(IrExprKind::Call {
                target: CallTarget::Named { name: encode_fn },
                args: vec![ir_arg], type_args: vec![],
            }, Ty::Named("Value".into(), Default::default()), span);
            return Some(ctx.mk(IrExprKind::Call {
                target: CallTarget::Module { module: sym(module), func: sym("stringify"), def_id: ctx.def_map.get(&sym(&format!("{}.stringify", module))).copied() },
                args: vec![encoded], type_args: vec![],
            }, Ty::String, span));
        }
    }
    if field == "decode" && args.len() == 1
        && let Some(type_args) = type_args
        && let Some(ast::TypeExpr::Simple { name: type_name }) = type_args.first()
    {
        let ir_arg = lower_expr(ctx, &args[0]);
        let parsed = ctx.mk(IrExprKind::Try { expr: Box::new(ctx.mk(IrExprKind::Call {
            target: CallTarget::Module { module: sym(module), func: sym("parse"), def_id: ctx.def_map.get(&sym(&format!("{}.parse", module))).copied() },
            args: vec![ir_arg], type_args: vec![],
        }, Ty::result(Ty::Named("Value".into(), Default::default()), Ty::String), span)) },
        Ty::Named("Value".into(), Default::default()), span);
        let decode_fn = sym(&format!("{}.decode", type_name));
        return Some(ctx.mk(IrExprKind::Call {
            target: CallTarget::Named { name: decode_fn },
            args: vec![parsed], type_args: vec![],
        }, ty, span));
    }
    None
}

fn lower_call_fill_defaults(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, args: &[ast::Expr], target: &CallTarget) {
    let Some(key) = target_fn_key(target) else { return };
    let Some(defaults) = target_defaults(ctx, target) else { return };
    let (param_names, param_tys): (Vec<Sym>, Vec<Ty>) = ctx.env.functions.get(&key)
        .map(|sig| sig.params.iter().map(|(n, t)| (almide_base::intern::sym(&n.to_string()), t.clone())).unzip())
        .unwrap_or_default();
    let n_provided = ir_args.len();
    let aligned = n_provided == args.len() && !param_names.is_empty();
    let mut param_values: std::collections::HashMap<Sym, ast::Expr> = std::collections::HashMap::new();
    if aligned {
        for (j, arg) in args.iter().enumerate() {
            if let Some(pn) = param_names.get(j) { param_values.insert(*pn, arg.clone()); }
        }
    }
    for j in n_provided..defaults.len() {
        if let Some(default_expr) = defaults.get(j).and_then(|d| d.as_ref()) {
            let mut filled = if aligned {
                let mut d = default_expr.clone();
                substitute_call_params(&mut d, &param_values);
                if let Some(pn) = param_names.get(j) { param_values.insert(*pn, d.clone()); }
                lower_expr(ctx, &d)
            } else {
                lower_expr(ctx, default_expr)
            };
            retype_filled_default(&mut filled, param_tys.get(j));
            ir_args.push(filled);
        }
    }
}

fn retype_filled_default(filled: &mut IrExpr, declared: Option<&Ty>) {
    if let Some(t) = declared
        && *t != Ty::Unknown
        && !almide_lang::types::contains_typevar(t)
    {
        filled.ty = t.clone();
    }
}

fn lower_call_coerce_args(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, target: &CallTarget) {
    if let CallTarget::Named { name } = target {
        lower_call_coerce_args_named(ctx, ir_args, name);
    } else if let CallTarget::Module { module, func, .. } = target {
        lower_call_coerce_args_module(ctx, ir_args, module, func);
    }
}

fn lower_call_coerce_args_named(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, name: &Sym) {
    lower_call_coerce_assert_macro(ctx, ir_args, name);
    let own = || ctx.current_module
        .and_then(|m| ctx.env.functions.get(&almide_base::intern::sym(&format!("{}.{}", m, name))));
    if let Some(sig) = ctx.env.functions.get(name).or_else(own).cloned() {
        lower_call_coerce_from_sig(ctx, ir_args, &sig);
    } else if let Some((_, case)) = ctx.env.lookup_ctor_in(&almide_base::intern::sym(name), ctx.current_module.map(|s| s.as_str())) {
        lower_call_coerce_from_ctor(ctx, ir_args, &case);
    } else if let Some((module, func)) = name.as_str().split_once('.') {
        if let Some(sig) = crate::stdlib::lookup_sig(module, func) {
            lower_call_coerce_from_sig(ctx, ir_args, &sig);
        }
    }
}

fn lower_call_coerce_assert_macro(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, name: &Sym) {
    if matches!(name.as_str(), "assert_eq" | "assert_ne") && ir_args.len() == 2 {
        let l_ty = ir_args[0].ty.clone();
        let r_ty = ir_args[1].ty.clone();
        super::statements::coerce_literal_to_sized(&mut ir_args[1], &l_ty, ctx.env);
        super::statements::coerce_literal_to_sized(&mut ir_args[0], &r_ty, ctx.env);
    }
}

fn lower_call_coerce_from_sig(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, sig: &crate::types::FnSig) {
    for (i, (_, param_ty)) in sig.params.iter().enumerate() {
        if let Some(arg) = ir_args.get_mut(i) {
            super::statements::coerce_literal_to_sized(arg, param_ty, ctx.env);
            if matches!(ctx.env.resolve_named(param_ty), Ty::Fn { is_effect: true, .. }) {
                let owned = arg.clone();
                *arg = super::expressions::adapt_fn_value_to_effect_slot(ctx, owned, param_ty);
            }
        }
    }
}

fn lower_call_coerce_from_ctor(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, case: &crate::types::VariantCase) {
    if let crate::types::VariantPayload::Tuple(param_tys) = &case.payload {
        for (i, param_ty) in param_tys.iter().enumerate() {
            if let Some(arg) = ir_args.get_mut(i) {
                super::statements::coerce_literal_to_sized(arg, param_ty, ctx.env);
            }
        }
    }
}

fn lower_call_coerce_args_module(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, module: &Sym, func: &Sym) {
    if let Some(sig) = crate::stdlib::lookup_sig(module.as_str(), func.as_str()) {
        lower_call_coerce_from_sig(ctx, ir_args, &sig);
    } else if let Some(sig) = ctx.env.functions.get(&almide_base::intern::sym(&format!("{}.{}", module, func))).cloned() {
        lower_call_coerce_from_sig(ctx, ir_args, &sig);
    }
}

fn strip_result_ok(ty: &Ty) -> Ty {
    match ty {
        Ty::Applied(TypeConstructorId::Result, args) if !args.is_empty() => args[0].clone(),
        _ => ty.clone(),
    }
}

fn declared_repr_test_assert(
    ctx: &mut LowerCtx,
    name: &str,
    ir_args: Vec<IrExpr>,
    span: Option<ast::Span>,
) -> IrExpr {
    let (mut stmts, vars) = bind_assert_operands(ctx, ir_args, span);
    let negate = name == "assert_ne";
    let cond = ctx.lower_secret_eq(vars[0].clone(), vars[1].clone(), negate).unwrap_or_else(|| ctx.mk(
        IrExprKind::BinOp {
            op: if negate { BinOp::Neq } else { BinOp::Eq },
            left: Box::new(vars[0].clone()),
            right: Box::new(vars[1].clone()),
        },
        Ty::Bool,
        span,
    ));
    let (expected, found) = if negate { (vars[0].clone(), vars[0].clone()) } else { (vars[1].clone(), vars[0].clone()) };
    let own = if ctx.find_explicit_convention_fn(&vars[0].ty, "repr").is_some() { " (declared repr)" } else { "" };
    let parts = vec![
        IrStringPart::Lit { value: format!("{name}{own}\n  expected: {}", if negate { "!= " } else { "" }) },
        IrStringPart::Expr { expr: assert_shown(ctx, expected, span) },
        IrStringPart::Lit { value: "\n  found: ".into() },
        IrStringPart::Expr { expr: assert_shown(ctx, found, span) },
    ];
    let msg = ctx.mk(IrExprKind::StringInterp { parts }, Ty::String, span);
    let call = ctx.mk(
        IrExprKind::Call { target: CallTarget::Named { name: sym("assert") }, args: vec![cond, msg], type_args: vec![] },
        Ty::Unit,
        span,
    );
    stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: call }, span: None });
    ctx.mk(IrExprKind::Block { stmts, expr: Some(Box::new(ctx.mk(IrExprKind::Unit, Ty::Unit, span))) }, Ty::Unit, span)
}

fn desugar_assert_abort(
    ctx: &mut LowerCtx,
    name: &str,
    ir_args: Vec<IrExpr>,
    span: Option<ast::Span>,
) -> IrExpr {
    let (mut stmts, vars) = bind_assert_operands(ctx, ir_args, span);
    let secret_cmp = |ctx: &mut LowerCtx, negate: bool| {
        ctx.lower_secret_eq(vars[0].clone(), vars[1].clone(), negate)
    };
    let cond = match name {
        "assert_eq" | "assert_snapshot" => secret_cmp(ctx, false).unwrap_or_else(|| ctx.mk(
            IrExprKind::BinOp {
                op: BinOp::Eq,
                left: Box::new(vars[0].clone()),
                right: Box::new(vars[1].clone()),
            },
            Ty::Bool,
            span,
        )),
        "assert_ne" => secret_cmp(ctx, true).unwrap_or_else(|| ctx.mk(
            IrExprKind::BinOp {
                op: BinOp::Neq,
                left: Box::new(vars[0].clone()),
                right: Box::new(vars[1].clone()),
            },
            Ty::Bool,
            span,
        )),
        _ => vars[0].clone(),
    };
    let at = span
        .as_ref()
        .map(|s| format!("\n  at: line {}", s.line))
        .unwrap_or_default();
    let parts: Vec<IrStringPart> = match name {
        "assert_eq" => vec![
            IrStringPart::Lit { value: format!("Error: assertion failed{at}\n  expected: ") },
            IrStringPart::Expr { expr: assert_shown(ctx, vars[1].clone(), span) },
            IrStringPart::Lit { value: "\n  found: ".into() },
            IrStringPart::Expr { expr: assert_shown(ctx, vars[0].clone(), span) },
        ],
        "assert_snapshot" => vec![
            IrStringPart::Lit { value: format!("Error: snapshot mismatch{at}\n  expected: ") },
            IrStringPart::Expr { expr: ctx.render_declared(vars[1].clone()) },
            IrStringPart::Lit { value: "\n  found: ".into() },
            IrStringPart::Expr { expr: ctx.render_declared(vars[0].clone()) },
        ],
        "assert_ne" => vec![
            IrStringPart::Lit { value: format!("Error: assertion failed{at}\n  expected: != ") },
            IrStringPart::Expr { expr: assert_shown(ctx, vars[0].clone(), span) },
            IrStringPart::Lit { value: "\n  found: ".into() },
            IrStringPart::Expr { expr: assert_shown(ctx, vars[0].clone(), span) },
        ],
        _ if vars.len() >= 2 => {
            let mut p = vec![
                IrStringPart::Lit { value: "Error: assertion failed: ".into() },
                IrStringPart::Expr { expr: ctx.render_declared(vars[1].clone()) },
            ];
            if !at.is_empty() {
                p.push(IrStringPart::Lit { value: at.clone() });
            }
            p
        }
        _ => vec![IrStringPart::Lit { value: format!("Error: assertion failed{at}") }],
    };
    let fail = t18_abort_block(ctx, parts, span);
    let ok = ctx.mk(IrExprKind::Block { stmts: vec![], expr: None }, Ty::Unit, span);
    let guard = ctx.mk(
        IrExprKind::If { cond: Box::new(cond), then: Box::new(ok), else_: Box::new(fail) },
        Ty::Unit,
        span,
    );
    ctx.mk(
        IrExprKind::Block {
            stmts: {
                stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: guard }, span: None });
                stmts
            },
            expr: Some(Box::new(ctx.mk(IrExprKind::Unit, Ty::Unit, span))),
        },
        Ty::Unit,
        span,
    )
}

include!("calls_target.rs");

include!("calls_time.rs");

include!("calls_time_compare.rs");

include!("calls_testing_assert.rs");

include!("calls_abort_site.rs");
include!("calls_caller_package.rs");
include!("calls_spread_record.rs");

/// `bytes.get_int(b, at, U32Le)` is `bytes.get_u32_le(b, at)`: a call that
/// takes a form names it as a constant (the checker refuses any other, E139),
/// and becomes the function for that form, so no form is chosen at run time
/// (#5509).
pub(super) fn specialize_byte_form(ctx: &LowerCtx, target: &mut CallTarget, args: &mut Vec<IrExpr>) {
    let CallTarget::Module { module, func, def_id } = target else { return };
    if module.as_str() != "bytes" || crate::bytes_forms::form_fn(func.as_str()).is_none() {
        return;
    }
    let Some(IrExpr { kind: IrExprKind::Call { target: CallTarget::Named { name }, args: ctor_args, .. }, .. }) = args.last() else { return };
    if !ctor_args.is_empty() {
        return;
    }
    let Some(new) = crate::bytes_forms::specialized(func.as_str(), name.as_str()) else { return };
    args.pop();
    *def_id = ctx.def_map.get(&sym(&format!("bytes.{new}"))).copied();
    *func = sym(&new);
}

/// `bytes.thaw(x)` copies `x` into a buffer nothing else holds. When `x` is a
/// call that always answers a new block (`bytes.slice`, `bytes.zeros`,
/// `bytes.from_list`), that block is already held by nothing else, so it is
/// the buffer: the second copy is not made (#5509).
pub(super) fn thaw_of_fresh(target: &CallTarget, args: &mut Vec<IrExpr>) -> Option<IrExpr> {
    let CallTarget::Module { module, func, .. } = target else { return None };
    if module.as_str() != "bytes" || func.as_str() != "thaw" || args.len() != 1 {
        return None;
    }
    let IrExprKind::Call { target: CallTarget::Module { module: m, func: f, .. }, .. } = &args[0].kind else { return None };
    if m.as_str() != "bytes" || !matches!(f.as_str(), "slice" | "zeros" | "from_list") {
        return None;
    }
    args.pop()
}
