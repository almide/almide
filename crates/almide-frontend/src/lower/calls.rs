// ── Call lowering ───────────────────────────────────────────────

use almide_lang::ast;
use almide_ir::*;
use crate::types::{Ty, TypeConstructorId};
use almide_base::intern::{sym, Sym};
use super::LowerCtx;
use super::expressions::lower_expr;
use super::types::resolve_type_expr_env;

/// The argument list of the call being lowered.
///
/// Positional args, named args and explicit type args are three slices that
/// always travel together and are meaningless apart, so they travel as one
/// value. That also stops `args` and `named_args` — adjacent slices whose
/// element types differ only in the tuple wrapper — from being transposed.
pub(super) struct CallArgs<'a> {
    pub args: &'a [ast::Expr],
    pub named_args: &'a [(almide_base::intern::Sym, ast::Expr)],
    pub type_args: Option<&'a Vec<ast::TypeExpr>>,
}

pub(super) fn lower_call(ctx: &mut LowerCtx, callee: &ast::Expr, call: CallArgs<'_>, ty: Ty, span: Option<ast::Span>) -> IrExpr {
    let CallArgs { args, named_args, type_args } = call;
    if let Some(converted) = lower_call_json_convenience(ctx, callee, args, type_args, ty.clone(), span) {
        return converted;
    }
    // ADR-0001 time constructors ERASE here: `compute.ms(n)` / `duration.s(n)`
    // become `n * <ns factor>` typed Int. The nominal Compute/Duration types
    // exist only in the checker (the clock firewall); MIR and both renderers
    // see a plain i64 of nanoseconds.
    if let Some(cmp) = lower_time_compare_call(ctx, callee, args, span) {
        return cmp;
    }
    if let Some(erased) = lower_time_ctor(ctx, callee, args, span) {
        return erased;
    }
    // ADR-0029: the closure is lowered as a program body, so this runs before
    // the arguments are lowered in the test's mode below.
    if let Some(lifted) = lower_assert_aborts(ctx, callee, args, span) {
        return lifted;
    }

    let mut ir_args: Vec<IrExpr> = Vec::new();
    let ta_raw: Vec<Ty> = type_args.map(|tas| tas.iter().map(|t| resolve_type_expr_env(ctx, t)).collect()).unwrap_or_default();
    let ta = split_const_value_type_args(ctx, &ta_raw, &mut ir_args, span);

    ir_args.extend(args.iter().map(|a| lower_expr(ctx, a)));
    let mut target = lower_call_target(ctx, callee);
    // #1055: calling an `effect (A) -> B` VALUE produces the effect carrier
    // `Result[B, String]` at runtime. The type_map sometimes lags at the
    // declared B for this call node (the constraint-solver path stores the
    // slot's ret, not the carrier), which would erase a following `!` as a
    // no-op (#1049) and mis-wrap the value — retype the call from the
    // CALLEE's own type, the single source of truth for its calling
    // convention.

    // Wave 1 block forms: the parser synthesizes fan.__any_block/__settle_block
    // (so the checker can tombstone the public thunk-list spelling); normalize
    // back here so the MIR inliner sees the names it has always desugared.
    if let CallTarget::Module { module, func, .. } = &mut target {
        if module.as_str() == "fan" {
            if func.as_str() == "__any_block" {
                // `fan.any { }` is E027 since dialect epoch 14 (ADR-0028); the
                // checker has already refused the program, so this is the
                // recovery path only.
                *func = sym("any");
            } else if func.as_str() == "__settle_block" {
                *func = sym("settle");
            } else if func.as_str() == "settle" && ir_args.len() == 2 {
                // T2-3: settle's mapper IS list.map (apply in order, collect
                // every Result — Errs captured) — desugar to it outright, so
                // both legs ride list.map's proven paths and limits.
                *module = sym("list");
                *func = sym("map");
            }
        }
    }
    rewrite_crossmodule_ufcs(ctx, &mut target, &mut ir_args);
    rewrite_local_ufcs(ctx, &mut target, &mut ir_args);

    if named_args.is_empty() {
        // Default args for a plain positional call.
        lower_call_fill_defaults(ctx, &mut ir_args, args, &target);
    } else {
        fill_named_args(ctx, &mut ir_args, named_args, &target);
    }
    fill_ufcs_defaults(ctx, &mut ir_args, &target);

    // Stage 1b: retype Int/Float literal args that flow into sized
    // numeric params (`Int32`, `UInt8`, `Float32`, ...).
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

/// Split resolved type arguments into the generic ones and the const VALUES.
///
/// A const value type arg is a positional argument in disguise:
/// `make_list[3]("hello")` becomes `make_list(3, "hello")` at IR level, so the
/// value is pushed onto `ir_args` and only the remaining type args are returned.
/// Values are pushed BEFORE the call's own arguments, matching the declaration
/// order the callee's signature was registered with.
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

/// Rewrite a cross-module UFCS call: `Method { object, "module.func" }` becomes
/// `Module { module, func }` with the object prepended to the arguments.
///
/// The rewrite is what lets module-level monomorphization discover and rename
/// the callee. A capitalised prefix is a convention method (`Dog.repr`), not a
/// module, and is left alone.
fn rewrite_crossmodule_ufcs(ctx: &LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>) {
    let CallTarget::Method { object, method } = &*target else { return };
    let Some((mod_str, func_str)) = method.as_str().split_once('.') else { return };
    if !mod_str.chars().next().is_some_and(|c| c.is_lowercase()) {
        return;
    }
    // #4886: a module type's DERIVED method in its qualified spelling
    // (`oth.User.encode`, emitted when the bare slot is another type's) is
    // defined under that full name, not as the module member `User.encode`:
    // it stays a convention call, which `rewrite_local_ufcs` makes `Named`.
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

/// Rewrite UFCS on a LOCAL user function: `Method { object, "up" }` becomes
/// `Named { "up" }` with the object prepended to the arguments — the exact IR
/// the canonical spelling `up(object)` produces.
///
/// `f(x, y)` and `x.f(y)` are documented as equivalent, but the `Method` form
/// carried the receiver OUTSIDE `args`, so every downstream pass keyed on a
/// callee signature silently skipped it. Borrow inference was the visible one:
/// it wraps a call's args per the callee's `ParamBorrow` decisions and looks
/// callees up by name, and a dot-free `Method` matched no name at all — so a
/// `String`/`List[T]` parameter, which the signature pass renders as `&str` /
/// `&[T]`, received an owned value and rustc rejected the generated code after
/// `almide check` had passed (#898). Scalar params were unaffected because they
/// are never borrowed, and stdlib UFCS was unaffected because it resolves to a
/// `Module` target earlier in the guard chain.
///
/// Only a dot-free method that names a real top-level function is rewritten. A
/// dotted key is a convention/protocol method (`Dog.repr`, `T.show`) or the
/// cross-module form the rewrite above already handled, and a method that names
/// no function is the checker's error to report — inventing a `Named` call for
/// it would turn a diagnostic into a link failure.
fn rewrite_local_ufcs(ctx: &LowerCtx, target: &mut CallTarget, ir_args: &mut Vec<IrExpr>) {
    let CallTarget::Method { object, method } = &*target else { return };
    // A dotted CONVENTION key (`P.encode`) is rewritten too, not just a
    // dot-free one. Left as a `Method`, the emitter flattens it to `P_encode`
    // with no module, while the definition a derived method links to is
    // `almide_rt_lib_P_encode` — the `Named` path is the one that re-attaches
    // the module, and it is already what `lib.P.encode(x)` lowers to (#1087).
    // A lowercase-prefixed dotted method is a module call and was rewritten by
    // `rewrite_crossmodule_ufcs` above; anything still unknown here is the
    // checker's error to report.
    if !ctx.env.functions.contains_key(method) && !is_convention_method_of(ctx, &object.ty, method) {
        return;
    }
    ir_args.insert(0, (**object).clone());
    *target = CallTarget::Named { name: *method };
}

/// True when `method` (a dotted `Type.name` key) is a convention method of
/// the receiver's type under EITHER registration spelling.
///
/// An explicit `fn Color.repr` inside a module is registered prefixed
/// (`lib.Color.repr`), so the bare emit key `Color.repr` is absent from
/// `env.functions` and the plain existence test above missed it — leaving the
/// call a `Method`, which the emitter flattens with no module (#1087).
fn is_convention_method_of(ctx: &LowerCtx, obj_ty: &Ty, method: &Sym) -> bool {
    let Some((_, name)) = method.as_str().rsplit_once('.') else { return false };
    let Ty::Named(type_name, _) = obj_ty else { return false };
    crate::canonicalize::registration::convention_fn_key(ctx.env, &type_name.to_string(), name).is_some()
}

/// The `env.functions` / `env.fn_defaults` key for a call target, when the
/// target names a statically-known function. A `Module` target is keyed by the
/// same `module.func` string registration used, so an imported callee is
/// looked up exactly like a local one.
fn target_fn_key(target: &CallTarget) -> Option<Sym> {
    match target {
        CallTarget::Named { name } => Some(*name),
        CallTarget::Module { module, func, .. } => sym(&format!("{}.{}", module, func)).into(),
        _ => None,
    }
}

/// Default parameter expressions for a call target.
///
/// The per-file map answers first for a local call; `env.fn_defaults` carries
/// the prefixed entries, which is what lets a call into an imported module
/// fill its defaults at all — lowering runs once per module and never sees the
/// callee's program (#1088).
fn target_defaults(ctx: &LowerCtx, target: &CallTarget) -> Option<Vec<Option<ast::Expr>>> {
    if let CallTarget::Named { name } = target {
        if let Some(d) = ctx.fn_defaults.get(name) {
            return Some(d.clone());
        }
    }
    let mut defaults = ctx.env.fn_defaults.get(&target_fn_key(target)?).cloned()?;
    // A default from ANOTHER module is written in that module's scope, so its
    // names are qualified before it is lowered here (#1088).
    if let CallTarget::Module { module, .. } = target {
        for d in defaults.iter_mut().flatten() {
            qualify_callee_module_idents(d, *module, ctx.env);
        }
    }
    Some(defaults)
}

/// Place named arguments into their positional slots, filling any gap from the
/// callee's defaults.
///
/// Named args arrive in SOURCE order, which need not be parameter order, so each
/// remaining parameter is matched by name. A parameter with neither a named
/// argument nor a default contributes nothing — the arity error is the checker's
/// to report, and inventing a placeholder here would hide it.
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
                    // The same node-id caveat as the positional fill: the
                    // default was parsed in the callee's program.
                    let mut filled = lower_expr(ctx, default_expr);
                    retype_filled_default(&mut filled, param_tys.get(slot));
                    filled
                }))
    }));
}

/// #558: fill a UFCS call's missing default arguments.
///
/// A bare `x.foo()` lowers to a `Method` target whose object the EMITTER
/// prepends as argument 0, so the `Named` paths above never fire and a free fn
/// with defaults (`fn foo(a, b = 10)` called as `x.foo()`) reached codegen one
/// argument short — invalid Rust natively, a wasm stack underflow on the other
/// leg. The object counts as argument 0 here even though it is not in `ir_args`
/// yet.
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

/// ALS-T18: desugar the assert family OUTSIDE a test block into the normalized
/// abort form.
///
/// Desugaring ONCE here means every consumer (the native walker, the v1 MIR leg,
/// the interp oracle) inherits identical observables: one stderr line and exit
/// 1 — never a raw Rust panic (exit 101) or a bare wasm trap (exit 134). Fuzz
/// seed-20260718 index 10: `assert_eq` in `main` leaked the native panic banner
/// with exit 101 while wasm printed a value-less line with exit 1.
///
/// Test blocks keep the harness assertion forms, because cargo and the wasm test
/// runner are what report those.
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
        // Inside a test the harness forms report the assert, so the test
        // fails alone and the run goes on. An `assert_eq` / `assert_ne` becomes
        // the harness `assert(cond, msg)` with its operands shown as every
        // other route shows them (`assert_shown`): through a declared repr
        // (#4107), escaped by C-418 (#4262). Left to the leg, native's
        // `assert_eq!` printed Rust `Debug` (quoted, and not C-418's escape)
        // while the wasm test lane printed the operands raw
        // (`test_report::repr_assert` reads the harness form back).
        if matches!(n, "assert_eq" | "assert_ne") {
            return Some(declared_repr_test_assert(ctx, n, ir_args.to_vec(), span));
        }
        return None;
    }
    Some(desugar_assert_abort(ctx, n, ir_args.to_vec(), span))
}

/// `testing.assert_snapshot(actual, expected)` (#1314) desugars to the T18
/// abort form — INSIDE test blocks too, unlike the assert family above.
///
/// The accept step (`almide test --update-snapshots`) is CLI-side: it reads
/// the abort block back, rewrites the `expected` literal at `at: line <N>`,
/// and re-runs. That only works when every lane prints the same block with
/// the found value in it — libtest's `assert_eq!` payload carries the
/// operands as Rust `Debug` (lossy for the rewrite), and the wasm test
/// runner's `prim.die` carries no values at all. Desugaring here once, before
/// any lane, is what makes the accept step lane-independent (the T18 lesson,
/// C-153). The header is `Error: snapshot mismatch` so the reporter can tell
/// the two apart and print the accept hint only for this one.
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

/// The type of the call node.
///
/// A call to a closure VALUE (a `Computed` target) has, by definition, the
/// callee's RETURN type — even when the inferred `ty` came back as the whole
/// `Fn` type, which happens for a HOF lambda parameter whose concrete type is
/// only fixed by the enclosing call's unification, after the body was checked.
/// Leaving the node typed `fn(..) -> T` makes a later `acc + f(x)` trip the IR
/// verifier with an `AddInt` over a function value.
fn call_result_ty(target: &CallTarget, ty: Ty) -> Ty {
    let CallTarget::Computed { callee } = target else { return ty };
    match &callee.ty {
        // #1055: calling an `effect (A) -> B` VALUE yields the effect carrier
        // `Result[B, String]` — the callee's own type is the single source of
        // truth for its calling convention, and typing the call at the bare B
        // here erased a following `!` as a no-op (#1049) and mis-wrapped the
        // value tail.
        Ty::Fn { ret, is_effect: true, .. } if !ret.has_unresolved_deep() => {
            Ty::result((**ret).clone(), Ty::String)
        }
        Ty::Fn { ret, is_effect: false, .. } if !ret.has_unresolved_deep() => (**ret).clone(),
        _ => ty,
    }
}

/// The json Codec convenience prefix of [`lower_call`]: `json.encode(expr)` →
/// `json.stringify(T.encode(expr))` and `json.decode[T](text)` →
/// `T.decode(json.parse(text)?)`, when `expr`/`T` has a Codec-derived
/// convention fn. Verbatim text move — an independent guard chain that reads
/// only its own params and returns `Some(IrExpr)` on match, `None` (fall
/// through to the ordinary call-lowering path) otherwise.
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
    // By RESOLUTION, not spelling (#3493): a local binding, a user module or
    // a value's field named `encode`/`decode` is an ordinary call.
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
        // json.decode[T](text) → T.decode(json.parse(text)?)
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

/// The default-args fill stage of [`lower_call`], for calls WITHOUT named
/// args to a `Named` target. A default value that references an EARLIER
/// parameter (`fn rect(w, h: Int = w)`) must be filled with that parameter's
/// actual argument — the callee-local name does not exist at the call site
/// (rustc E0425) (#664). Build a param→value map from the provided args and
/// each already-filled default, then substitute before lowering. Guarded on
/// a 1:1 arg/param alignment so prepended const-type-args / UFCS objects
/// don't desync the mapping. Verbatim text move; mutates `ir_args` in place.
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

/// A default's AST is cloned from the CALLEE's declaration, so its node ids
/// index the callee's parse, not this program's TypeMap: `expr_ty` on it reads
/// whichever node of THIS program shares the id — `string.slice(s, 2)`'s
/// filled `end` bound came out `Unit`-typed, and the #2184 router gate refused
/// the call for it. The checker never saw the cloned node, so the declared
/// parameter type is the only authority for it; a concrete declaration wins,
/// a generic one leaves the lowered type alone.
fn retype_filled_default(filled: &mut IrExpr, declared: Option<&Ty>) {
    if let Some(t) = declared
        && *t != Ty::Unknown
        && !almide_lang::types::contains_typevar(t)
    {
        filled.ty = t.clone();
    }
}

/// Stage 1b of [`lower_call`]: retype Int/Float literal args that flow into
/// sized numeric params (`Int32`, `UInt8`, `Float32`, ...). Mirrors the
/// let-binding coercion in `statements.rs::override_record_literal_ty` so
/// `f(42)` where `f(x: UInt32)` emits `f(42u32)` instead of an `i64` / `u32`
/// codegen mismatch. Verbatim text move; mutates `ir_args` in place.
fn lower_call_coerce_args(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, target: &CallTarget) {
    if let CallTarget::Named { name } = target {
        lower_call_coerce_args_named(ctx, ir_args, name);
    } else if let CallTarget::Module { module, func, .. } = target {
        lower_call_coerce_args_module(ctx, ir_args, module, func);
    }
}

/// `CallTarget::Named` branch of [`lower_call_coerce_args`]: the
/// assert_eq/assert_ne width-matching special case, then coercion sourced
/// from a user fn's signature, a variant constructor's tuple payload, or a
/// dotted stdlib fn's signature. Verbatim text move.
fn lower_call_coerce_args_named(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, name: &Sym) {
    lower_call_coerce_assert_macro(ctx, ir_args, name);
    // A call to a sibling fn of the same module is keyed `mod.f` (#3283).
    let own = || ctx.current_module
        .and_then(|m| ctx.env.functions.get(&almide_base::intern::sym(&format!("{}.{}", m, name))));
    if let Some(sig) = ctx.env.functions.get(name).or_else(own).cloned() {
        lower_call_coerce_from_sig(ctx, ir_args, &sig);
    } else if let Some((_, case)) = ctx.env.lookup_ctor_in(&almide_base::intern::sym(name), ctx.current_module.map(|s| s.as_str())) {
        // Owned-first (#1426): mirror the checker's candidate choice so the
        // coerced payload is the same case the checker validated.
        lower_call_coerce_from_ctor(ctx, ir_args, &case);
    } else if let Some((module, func)) = name.as_str().split_once('.') {
        if let Some(sig) = crate::stdlib::lookup_sig(module, func) {
            lower_call_coerce_from_sig(ctx, ir_args, &sig);
        }
    }
}

/// Builtin comparison macros (assert_eq / assert_ne) aren't registered in
/// env.functions, but their semantics demand width-matched operands on
/// both targets. Coerce literal-side args toward their typed peer here,
/// before the target-specific lowering picks up a Macro / RustMacro /
/// direct-emit path. Verbatim text move out of [`lower_call_coerce_args_named`].
fn lower_call_coerce_assert_macro(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, name: &Sym) {
    if matches!(name.as_str(), "assert_eq" | "assert_ne") && ir_args.len() == 2 {
        let l_ty = ir_args[0].ty.clone();
        let r_ty = ir_args[1].ty.clone();
        super::statements::coerce_literal_to_sized(&mut ir_args[1], &l_ty, ctx.env);
        super::statements::coerce_literal_to_sized(&mut ir_args[0], &r_ty, ctx.env);
    }
}

/// Coerce each arg to its corresponding declared param type from a fn
/// signature. Shared by the by-name and dotted-stdlib branches of
/// [`lower_call_coerce_args_named`] (identical logic, two lookup sources)
/// and by [`lower_call_coerce_args_module`]. Verbatim text move.
fn lower_call_coerce_from_sig(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, sig: &crate::types::FnSig) {
    for (i, (_, param_ty)) in sig.params.iter().enumerate() {
        if let Some(arg) = ir_args.get_mut(i) {
            super::statements::coerce_literal_to_sized(arg, param_ty, ctx.env);
            // A PURE fn value into an `effect (A) -> B` param slot gets the
            // ok(...) wrap here, same as the let-annotation site (#1148). The
            // slot is read through its alias (a stdlib sig keeps `HttpHandler`
            // as written), and a value reached through an `if`/`match`/block
            // is adapted arm by arm — only its pure arms get the wrap.
            if matches!(ctx.env.resolve_named(param_ty), Ty::Fn { is_effect: true, .. }) {
                let owned = arg.clone();
                *arg = super::expressions::adapt_fn_value_to_effect_slot(ctx, owned, param_ty);
            }
        }
    }
}

/// Tuple-payload variant constructor (`Click(Int32, Int)`): narrow each
/// bare-literal arg to its declared payload type so `Click(42, 9)` emits
/// `Click(42i32, 9i64)` — without this the `42` stays `i64`, which native
/// rustc rejects (E0308) and WASM writes at the wrong byte width,
/// corrupting the next payload field. Mirrors the record-construction
/// coercion in `expressions.rs` (`declared_record_ty` path). Verbatim text
/// move out of [`lower_call_coerce_args_named`].
fn lower_call_coerce_from_ctor(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, case: &crate::types::VariantCase) {
    if let crate::types::VariantPayload::Tuple(param_tys) = &case.payload {
        for (i, param_ty) in param_tys.iter().enumerate() {
            if let Some(arg) = ir_args.get_mut(i) {
                super::statements::coerce_literal_to_sized(arg, param_ty, ctx.env);
            }
        }
    }
}

/// `CallTarget::Module` branch of [`lower_call_coerce_args`]. Verbatim
/// text move.
fn lower_call_coerce_args_module(ctx: &mut LowerCtx, ir_args: &mut Vec<IrExpr>, module: &Sym, func: &Sym) {
    if let Some(sig) = crate::stdlib::lookup_sig(module.as_str(), func.as_str()) {
        lower_call_coerce_from_sig(ctx, ir_args, &sig);
    } else if let Some(sig) = ctx.env.functions.get(&almide_base::intern::sym(&format!("{}.{}", module, func))).cloned() {
        // A user module's fn: its declared params are the slots the args
        // fill — an anonymous record literal takes the param's nominal type
        // rather than the first same-field struct of the program (#3283), and
        // a pure fn value into an effect param gets the ok(...) adapter.
        lower_call_coerce_from_sig(ctx, ir_args, &sig);
    }
}

/// Unwrap `Result[T, _]` → `T`; any other type is returned unchanged.
/// Mirrors the effect-fn auto-`?` unwrap so a binding whose *stored* type still
/// carries the un-unwrapped `Result` is recognized by its Ok payload.
fn strip_result_ok(ty: &Ty) -> Ty {
    match ty {
        Ty::Applied(TypeConstructorId::Result, args) if !args.is_empty() => args[0].clone(),
        _ => ty.clone(),
    }
}

/// An in-test `assert_eq` / `assert_ne` (#4107, #4262):
/// `assert(<comparison>, "assert_eq\n  expected: <r>\n  found: <l>")`, the
/// operands bound once and shown by `assert_shown` (declared repr, C-418).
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
    // The header says when the operand type ITSELF declares its repr: the
    // report then shows the two renderings as they are, never a field diff
    // (`test_report::repr_assert`).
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

/// Build the ALS-T18 abort form for a non-test assert:
/// ```text
/// { let __a0 = l; let __a1 = r;
///   if <cond> then () else { eprintln("Error: assertion failed\n  …"); process.exit(1) } }
/// ```
/// Operands bind to temps FIRST so each evaluates exactly once (the failure
/// message re-references the temps, never re-runs the operand expressions).
///
/// The message is a STRUCTURED record, one `  key: value` per line — the
/// FeedbackEval shape (structured expected/found beats prose for repair@1),
/// and the form `almide test` parses back into a diff:
/// ```text
/// Error: assertion failed
///   at: line <N>
///   expected: <r>          // `!= <l>` for assert_ne
///   found: <l>
/// ```
/// `assert(c)` carries only the `at:` line; `assert(c, msg)` puts the message
/// on the header (`Error: assertion failed: <msg>`). `expected` precedes
/// `found` so that the one field whose value may span lines without a
/// terminator is LAST. The `at:` line is dropped when the call has no span,
/// which is a property of the shared frontend lowering — never of the target,
/// so both legs stay byte-identical (C-153). Display of the operands is the
/// ALS-R2 interpolation form (the same `${…}` rendering).
fn desugar_assert_abort(
    ctx: &mut LowerCtx,
    name: &str,
    ir_args: Vec<IrExpr>,
    span: Option<ast::Span>,
) -> IrExpr {
    let (mut stmts, vars) = bind_assert_operands(ctx, ir_args, span);
    // #4107: a Secret operand compares in constant time (R-secret-03).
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
    // `  at: line <N>\n` — the assertion's own source line, baked in as a
    // literal at desugar time so every consumer (native, v0/v1 wasm, interp)
    // inherits the same bytes.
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
        // The snapshot block (#1314): same field order as assert_eq — `found`
        // LAST so the accept step can take it verbatim to the end of the
        // output, blank lines and all (the reporter's block-end rule is too
        // coarse for a value that is about to be written back into source).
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
            // A Unit tail: bound to a `let`, a tail-less block is no value
            // the wasm leg lowers (E082 `expr:Block-no-tail`).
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
