use almide_ir::*;
use almide_base::intern::{Sym, sym};
use almide_lang::types::Ty;
use almide_lang::types::constructor::TypeConstructorId as TC;

fn collect_effect_fn_names(program: &IrProgram) -> std::collections::HashSet<Sym> {
    let mut effect_fns: std::collections::HashSet<Sym> = std::collections::HashSet::new();
    for func in &program.functions {
        if func.is_effect {
            effect_fns.insert(func.name);
        }
    }
    for module in &program.modules {
        let mod_ident = almide_base::names::module_ident(&module.versioned_name
            .map(|v| v.to_string())
            .unwrap_or_else(|| module.name.to_string()));
        for func in &module.functions {
            if func.is_effect {
                effect_fns.insert(sym(&format!("{}.{}", module.name, func.name)));
                effect_fns.insert(sym(&format!(
                    "almide_rt_{}_{}",
                    mod_ident,
                    func.name.as_str().replace('.', "_")
                )));
            }
        }
    }
    effect_fns
}

fn collect_mutable_var_ids(program: &IrProgram) -> std::collections::HashSet<VarId> {
    let mut mutable_vars = std::collections::HashSet::new();
    for i in 0..program.var_table.len() {
        let id = VarId(i as u32);
        if program.var_table.get(id).mutability == Mutability::Var {
            mutable_vars.insert(id);
        }
    }
    mutable_vars
}

/// Route every qualifying `fan.map` / under-fan list op in `program` to its
/// parallel twin. Rust target only (the caller, RustLoweringPass, is). Returns
/// whether any call was rewritten.
pub fn route_fan_parallel(program: &mut IrProgram) -> bool {
    route(program, false)
}

pub fn route_fan_parallel_with_owned_bytes(program: &mut IrProgram) -> bool {
    route(program, true)
}

fn route(program: &mut IrProgram, bytes_cross: bool) -> bool {
    let purity = super::pass_stream_fusion::Purity::for_fan(program);
    let snapshot = has_fan(program).then(|| program.clone());
    let reach = snapshot.as_ref().map(super::pass_fan_lowering::WaitReach::new);
    let mut effect_fns = collect_effect_fn_names(program);
    effect_fns.retain(|name| !purity.proves(*name));
    let mutable_vars = collect_mutable_var_ids(program);
    let type_decls: Vec<IrTypeDecl> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .cloned()
        .collect();
    let IrProgram { functions, top_lets, modules, var_table, .. } = program;
    let changed = std::cell::Cell::new(false);
    let mut ctx = ParCtx { bytes_cross, reach: reach.as_ref(), module: None, purity: &purity, effect_fns: &effect_fns, mutable_vars: &mutable_vars, var_table, type_decls: &type_decls, changed: &changed };

    for func in functions.iter_mut() {
        func.body = rewrite_expr(std::mem::take(&mut func.body), &ctx, false);
    }
    for tl in top_lets.iter_mut() {
        tl.value = rewrite_expr(std::mem::take(&mut tl.value), &ctx, false);
    }
    for module in modules.iter_mut() {
        ctx.module = Some(module.name);
        for func in &mut module.functions {
            func.body = rewrite_expr(std::mem::take(&mut func.body), &ctx, false);
        }
        for tl in &mut module.top_lets {
            tl.value = rewrite_expr(std::mem::take(&mut tl.value), &ctx, false);
        }
    }
    changed.get()
}

pub const LIST_WAIT_MAP: &str = "almide_rt_list_wait_map";

fn has_fan(program: &IrProgram) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Find(bool);
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 = self.0 || matches!(&e.kind, IrExprKind::Fan { .. }) || matches!(&e.kind, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
                if module.as_str() == "fan" && func.as_str() == "map");
            if !self.0 { walk_expr(self, e); }
        }
    }
    let mut find = Find(false);
    let modules = program.modules.iter();
    let bodies = program.functions.iter().chain(modules.clone().flat_map(|m| m.functions.iter())).map(|f| &f.body)
        .chain(program.top_lets.iter().chain(modules.flat_map(|m| m.top_lets.iter())).map(|t| &t.value));
    for body in bodies { find.visit_expr(body); }
    find.0
}

/// Source declarations associated with the existing parallel runtime pairs.
/// Rows are (module, function, sequential symbol, parallel symbol).
pub fn parallel_declarations() -> &'static [(&'static str, String, String, &'static str)] {
    use almide_lang::ast::{Decl, AttrValue};
    static ROWS: std::sync::OnceLock<Vec<(&'static str, String, String, &'static str)>> = std::sync::OnceLock::new();
    ROWS.get_or_init(|| {
        let mut rows = Vec::new();
        for &module in almide_lang::stdlib_info::BUNDLED_MODULES {
            let Some(program) = almide_lang::stdlib_info::bundled_source(module).and_then(almide_lang::parse_cached) else { continue };
            for decl in &program.decls {
                let Decl::Fn { name, attrs, .. } = decl else { continue };
                let symbol = attrs.iter().find(|a| a.name.as_str() == "intrinsic")
                    .and_then(|a| a.args.first()).and_then(|a| match &a.value {
                        AttrValue::String { value } => Some(value.as_str()), _ => None,
                    });
                if let Some((symbol, parallel)) = symbol.and_then(|s| parallel_name(s).map(|p| (s, p))) {
                    rows.push((module, name.to_string(), symbol.to_string(), parallel));
                }
            }
        }
        rows
    })
}

struct ParCtx<'a> {
    bytes_cross: bool,
    reach: Option<&'a super::pass_fan_lowering::WaitReach<'a>>,
    module: Option<Sym>,
    purity: &'a super::pass_stream_fusion::Purity,
    effect_fns: &'a std::collections::HashSet<Sym>,
    mutable_vars: &'a std::collections::HashSet<VarId>,
    var_table: &'a VarTable,
    type_decls: &'a [IrTypeDecl],
    changed: &'a std::cell::Cell<bool>,
}

fn parallel_name(name: &str) -> Option<&'static str> {
    match name {
        "almide_rt_list_map" => Some("almide_rt_list_par_map"),
        "almide_rt_list_filter" => Some("almide_rt_list_par_filter"),
        "almide_rt_list_any" => Some("almide_rt_list_par_any"),
        "almide_rt_list_all" => Some("almide_rt_list_par_all"),
        _ => None,
    }
}

fn is_send_safe_ty(ty: &Ty, decls: &[IrTypeDecl], bytes_cross: bool, seen: &mut Vec<Sym>) -> bool {
    match ty {
        Ty::Int | Ty::Float | Ty::Bool | Ty::Unit
        | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64
        | Ty::UInt8 | Ty::UInt16 | Ty::UInt32 | Ty::UInt64
        | Ty::Float32 | Ty::Float64 | Ty::String => true,
        Ty::Bytes => bytes_cross,
        Ty::Applied(TC::List | TC::Set | TC::Map | TC::Result | TC::Option | TC::Tuple, args) =>
            args.iter().all(|t| is_send_safe_ty(t, decls, bytes_cross, seen)),
        Ty::Tuple(elems) => elems.iter().all(|t| is_send_safe_ty(t, decls, bytes_cross, seen)),
        Ty::Record { fields } | Ty::OpenRecord { fields } =>
            fields.iter().all(|(_, t)| is_send_safe_ty(t, decls, bytes_cross, seen)),
        Ty::Named(name, args) if args.is_empty() => {
            if seen.contains(name) { return true; }
            let Some(decl) = decls.iter().find(|d| d.name == *name) else { return false };
            seen.push(*name);
            let mut safe = |t: &Ty| is_send_safe_ty(t, decls, bytes_cross, seen);
            let ok = match &decl.kind {
                IrTypeDeclKind::Record { fields } => fields.iter().all(|f| safe(&f.ty)),
                IrTypeDeclKind::Alias { target } => safe(target),
                IrTypeDeclKind::Variant { cases, .. } => cases.iter().all(|c| match &c.kind {
                    IrVariantKind::Unit => true,
                    IrVariantKind::Tuple { fields } => fields.iter().all(&mut safe),
                    IrVariantKind::Record { fields } => fields.iter().all(|f| safe(&f.ty)),
                }),
            };
            seen.pop();
            ok
        }
        _ => false,
    }
}

fn result_ok_ty(ty: &Ty) -> Option<&Ty> {
    match ty {
        Ty::Applied(TC::Result, args) => args.first(),
        _ => None,
    }
}

fn is_pure_lambda(
    body: &IrExpr,
    params: &[(VarId, Ty)],
    effect_fns: &std::collections::HashSet<Sym>,
    mutable_vars: &std::collections::HashSet<VarId>,
) -> bool {
    let param_ids: std::collections::HashSet<VarId> = params.iter().map(|(id, _)| *id).collect();
    is_pure_expr(body, &param_ids, effect_fns, mutable_vars)
}

fn is_pure_call(
    target: &CallTarget,
    args: &[IrExpr],
    local_vars: &std::collections::HashSet<VarId>,
    effect_fns: &std::collections::HashSet<Sym>,
    mutable_vars: &std::collections::HashSet<VarId>,
) -> bool {
    match target {
        CallTarget::Named { name } => {
            if effect_fns.contains(name) { return false; }
            if let Some(rest) = name.strip_prefix("almide_rt_") {
                let module = rest.split('_').next().unwrap_or("");
                if matches!(module, "fs" | "http" | "env" | "process" | "time") {
                    return false;
                }
            }
        }
        CallTarget::Module { module, func, .. } => {
            if matches!(&**module, "fs" | "http" | "env" | "process" | "time") {
                return false;
            }
            if effect_fns.contains(&sym(&format!("{}.{}", module, func))) {
                return false;
            }
        }
        _ => {}
    }
    args.iter().all(|a| is_pure_expr(a, local_vars, effect_fns, mutable_vars))
}

fn is_pure_runtime_call(
    symbol: &Sym,
    args: &[IrExpr],
    local_vars: &std::collections::HashSet<VarId>,
    effect_fns: &std::collections::HashSet<Sym>,
    mutable_vars: &std::collections::HashSet<VarId>,
) -> bool {
    let name = symbol.as_str();
    if let Some(rest) = name.strip_prefix("almide_rt_") {
        let module = rest.split('_').next().unwrap_or("");
        if matches!(module, "fs" | "http" | "env" | "process" | "time") {
            return false;
        }
    }
    args.iter().all(|a| is_pure_expr(a, local_vars, effect_fns, mutable_vars))
}

fn is_pure_match(
    subject: &IrExpr,
    arms: &[IrMatchArm],
    local_vars: &std::collections::HashSet<VarId>,
    effect_fns: &std::collections::HashSet<Sym>,
    mutable_vars: &std::collections::HashSet<VarId>,
) -> bool {
    is_pure_expr(subject, local_vars, effect_fns, mutable_vars) &&
    arms.iter().all(|arm| {
        let mut arm_vars = local_vars.clone();
        collect_pattern_bindings(&arm.pattern, &mut arm_vars);
        arm.guard.as_ref().is_none_or(|g| is_pure_expr(g, &arm_vars, effect_fns, mutable_vars)) &&
        is_pure_expr(&arm.body, &arm_vars, effect_fns, mutable_vars)
    })
}

fn is_pure_block(
    stmts: &[IrStmt],
    expr: &Option<Box<IrExpr>>,
    local_vars: &std::collections::HashSet<VarId>,
    effect_fns: &std::collections::HashSet<Sym>,
    mutable_vars: &std::collections::HashSet<VarId>,
) -> bool {
    let mut block_vars = local_vars.clone();
    for stmt in stmts {
        if !is_pure_stmt(stmt, &block_vars, effect_fns, mutable_vars) {
            return false;
        }
        collect_stmt_bindings(stmt, &mut block_vars);
    }
    expr.as_ref().is_none_or(|e| is_pure_expr(e, &block_vars, effect_fns, mutable_vars))
}

fn is_pure_expr(
    expr: &IrExpr,
    local_vars: &std::collections::HashSet<VarId>,
    effect_fns: &std::collections::HashSet<Sym>,
    mutable_vars: &std::collections::HashSet<VarId>,
) -> bool {
    let pure = |e: &IrExpr| is_pure_expr(e, local_vars, effect_fns, mutable_vars);
    match &expr.kind {
        IrExprKind::Var { id } => local_vars.contains(id) || !mutable_vars.contains(id),

        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::Hole | IrExprKind::OptionNone
        | IrExprKind::FnRef { .. } | IrExprKind::EmptyMap
        | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
        | IrExprKind::IterChain { .. } => true,

        IrExprKind::RustMacro { .. } | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. } | IrExprKind::ForIn { .. }
        | IrExprKind::While { .. } | IrExprKind::Fan { .. }
        | IrExprKind::Todo { .. } => false,

        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
            is_pure_call(target, args, local_vars, effect_fns, mutable_vars)
        }
        IrExprKind::RuntimeCall { symbol, args } => {
            is_pure_runtime_call(symbol, args, local_vars, effect_fns, mutable_vars)
        }

        IrExprKind::UnOp { operand: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
        | IrExprKind::OptionalChain { expr: e, .. }
        | IrExprKind::ResultOk { expr: e } | IrExprKind::ResultErr { expr: e }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::Clone { expr: e }
        | IrExprKind::Deref { expr: e } | IrExprKind::Borrow { expr: e, .. }
        | IrExprKind::BoxNew { expr: e } | IrExprKind::RcWrap { expr: e, .. }
        | IrExprKind::ToVec { expr: e } | IrExprKind::Try { expr: e }
        | IrExprKind::Unwrap { expr: e } | IrExprKind::ToOption { expr: e } => pure(e),

        IrExprKind::BinOp { left: a, right: b, .. }
        | IrExprKind::UnwrapOr { expr: a, fallback: b }
        | IrExprKind::IndexAccess { object: a, index: b }
        | IrExprKind::MapAccess { object: a, key: b }
        | IrExprKind::Range { start: a, end: b, .. } => pure(a) && pure(b),

        IrExprKind::If { cond, then, else_ } => pure(cond) && pure(then) && pure(else_),

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs } => {
            xs.iter().all(pure)
        }

        IrExprKind::Record { fields, .. } => fields.iter().all(|(_, e)| pure(e)),
        IrExprKind::SpreadRecord { base, fields } => {
            pure(base) && fields.iter().all(|(_, e)| pure(e))
        }

        IrExprKind::Match { subject, arms } => {
            is_pure_match(subject, arms, local_vars, effect_fns, mutable_vars)
        }
        IrExprKind::Block { stmts, expr } => {
            is_pure_block(stmts, expr, local_vars, effect_fns, mutable_vars)
        }
        IrExprKind::MapLiteral { entries } => {
            entries.iter().all(|(k, v)| pure(k) && pure(v))
        }
        IrExprKind::StringInterp { parts } => parts.iter().all(|p| match p {
            IrStringPart::Lit { .. } => true,
            IrStringPart::Expr { expr } => pure(expr),
        }),
        IrExprKind::Lambda { params, body, .. } => {
            let mut inner_vars = local_vars.clone();
            for (id, _) in params {
                inner_vars.insert(*id);
            }
            is_pure_expr(body, &inner_vars, effect_fns, mutable_vars)
        }
    }
}

fn is_pure_stmt(
    stmt: &IrStmt,
    local_vars: &std::collections::HashSet<VarId>,
    effect_fns: &std::collections::HashSet<Sym>,
    mutable_vars: &std::collections::HashSet<VarId>,
) -> bool {
    match &stmt.kind {
        IrStmtKind::Bind { value, .. } => is_pure_expr(value, local_vars, effect_fns, mutable_vars),
        IrStmtKind::BindDestructure { value, .. } => is_pure_expr(value, local_vars, effect_fns, mutable_vars),
        IrStmtKind::Assign { .. } | IrStmtKind::IndexAssign { .. } |
        IrStmtKind::MapInsert { .. } | IrStmtKind::FieldAssign { .. } |
        IrStmtKind::ListSwap { .. } | IrStmtKind::ListReverse { .. } |
        IrStmtKind::ListRotateLeft { .. } | IrStmtKind::ListCopySlice { .. } => false,
        IrStmtKind::Expr { expr } => is_pure_expr(expr, local_vars, effect_fns, mutable_vars),
        IrStmtKind::Guard { cond, else_ } => {
            is_pure_expr(cond, local_vars, effect_fns, mutable_vars) &&
            is_pure_expr(else_, local_vars, effect_fns, mutable_vars)
        }
        IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => true,
        IrStmtKind::Comment { .. } => true,
    }
}

fn collect_pattern_bindings(pattern: &IrPattern, vars: &mut std::collections::HashSet<VarId>) {
    match pattern {
        IrPattern::Bind { var, .. } => { vars.insert(*var); }
        IrPattern::As { var, inner, .. } => {
            vars.insert(*var);
            collect_pattern_bindings(inner, vars);
        }
        IrPattern::Constructor { args, .. } => {
            for p in args { collect_pattern_bindings(p, vars); }
        }
        IrPattern::RecordPattern { fields, .. } => {
            for f in fields {
                if let Some(p) = &f.pattern { collect_pattern_bindings(p, vars); }
            }
        }
        IrPattern::Tuple { elements } | IrPattern::List { elements, .. } => {
            for p in elements { collect_pattern_bindings(p, vars); }
        }
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
            collect_pattern_bindings(inner, vars);
        }
        IrPattern::Wildcard | IrPattern::Literal { .. } | IrPattern::None => {}
    }
}

fn collect_stmt_bindings(stmt: &IrStmt, vars: &mut std::collections::HashSet<VarId>) {
    match &stmt.kind {
        IrStmtKind::Bind { var, .. } => { vars.insert(*var); }
        IrStmtKind::BindDestructure { pattern, .. } => {
            collect_pattern_bindings(pattern, vars);
        }
        _ => {}
    }
}

fn rewrite_expr(expr: IrExpr, ctx: &ParCtx, in_fan: bool) -> IrExpr {
    let IrExpr { kind, ty, span, .. } = expr;
    match kind {
        IrExprKind::Fan { exprs } => IrExpr {
            kind: IrExprKind::Fan { exprs: exprs.into_iter().map(|e| rewrite_expr(e, ctx, true)).collect() },
            ty, span, def_id: None,
        },
        IrExprKind::Lambda { params, body, lambda_id } => IrExpr {
            kind: IrExprKind::Lambda { params, body: Box::new(rewrite_expr(*body, ctx, false)), lambda_id },
            ty, span, def_id: None,
        },
        IrExprKind::Call { target: CallTarget::Module { module, func, def_id }, args, type_args }
            if module.as_str() == "fan" && func.as_str() == "map" =>
        {
            let args: Vec<IrExpr> = args.into_iter().map(|a| rewrite_expr(a, ctx, false)).collect();
            let elem_ok = args.get(1).and_then(|f| result_ok_ty(lambda_ret_ty(f)?));
            let func = if fan_qualifies(args.get(1), elem_ok, ctx) { ctx.changed.set(true); sym("map_par") }
                else if fan_overlaps(args.get(1), elem_ok, ctx) { ctx.changed.set(true); sym("map_wait") }
                else { func };
            IrExpr {
                kind: IrExprKind::Call { target: CallTarget::Module { module, func, def_id }, args, type_args },
                ty, span, def_id: None,
            }
        }
        IrExprKind::Call { target: CallTarget::Module { module, func, def_id }, args, type_args }
            if in_fan && parallel_declarations().iter().any(|(m, f, _, _)| *m == module.as_str() && f == func.as_str()) =>
        {
            let (_, _, sequential, _) = parallel_declarations().iter()
                .find(|(m, f, _, _)| *m == module.as_str() && f == func.as_str()).unwrap();
            let (symbol, args) = rewrite_list_op(sym(sequential), args, ctx);
            let kind = if symbol.as_str() == sequential {
                IrExprKind::Call { target: CallTarget::Module { module, func, def_id }, args, type_args }
            } else { IrExprKind::RuntimeCall { symbol, args } };
            IrExpr { kind, ty, span, def_id: None }
        }
        IrExprKind::RuntimeCall { symbol, args } if in_fan && parallel_name(&symbol).is_some() => {
            let (symbol, args) = rewrite_list_op(symbol, args, ctx);
            IrExpr { kind: IrExprKind::RuntimeCall { symbol, args }, ty, span, def_id: None }
        }
        IrExprKind::Call { target: CallTarget::Named { name }, args, type_args }
            if in_fan && parallel_name(&name).is_some() =>
        {
            let (name, args) = rewrite_list_op(name, args, ctx);
            IrExpr { kind: IrExprKind::Call { target: CallTarget::Named { name }, args, type_args }, ty, span, def_id: None }
        }
        kind => IrExpr { kind, ty, span, def_id: None }
            .map_children(&mut |e| rewrite_expr(e, ctx, in_fan)),
    }
}

fn rewrite_list_op(name: Sym, args: Vec<IrExpr>, ctx: &ParCtx) -> (Sym, Vec<IrExpr>) {
    let par_name = parallel_name(&name).expect("caller checked parallel_name");
    let args: Vec<IrExpr> = args.into_iter().map(|a| rewrite_expr(a, ctx, false)).collect();
    let lambda = args.last();
    let ret = lambda.and_then(lambda_ret_ty);
    let name = if fan_qualifies(lambda, ret, ctx) { ctx.changed.set(true); sym(par_name) }
        else if name.as_str() == "almide_rt_list_map" && fan_overlaps(lambda, ret, ctx) { ctx.changed.set(true); sym(LIST_WAIT_MAP) }
        else { name };
    (name, args)
}

fn lambda_literal(arg: &IrExpr) -> Option<(&[(VarId, Ty)], &IrExpr)> {
    match &arg.kind {
        IrExprKind::Clone { expr } => lambda_literal(expr),
        IrExprKind::Lambda { params, body, .. } => Some((params, body)),
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.iter().all(is_capture_bind) => lambda_literal(tail),
        _ => None,
    }
}

fn is_capture_bind(stmt: &IrStmt) -> bool {
    let IrStmtKind::Bind { value, mutability: Mutability::Let, .. } = &stmt.kind else { return false };
    match &value.kind {
        IrExprKind::Var { .. } => true,
        IrExprKind::Clone { expr } | IrExprKind::Borrow { expr, .. } => matches!(expr.kind, IrExprKind::Var { .. }),
        _ => false,
    }
}

fn lambda_ret_ty(arg: &IrExpr) -> Option<&Ty> {
    lambda_literal(arg).map(|(_, body)| &body.ty)
}

fn fan_qualifies(arg: Option<&IrExpr>, result_elem: Option<&Ty>, ctx: &ParCtx) -> bool {
    let Some((params, body)) = arg.and_then(lambda_literal) else { return false };
    ctx.purity.pure(body) && is_pure_lambda(body, params, ctx.effect_fns, ctx.mutable_vars)
        && callback_moves(params, body, result_elem, ctx)
}

fn fan_overlaps(arg: Option<&IrExpr>, result_elem: Option<&Ty>, ctx: &ParCtx) -> bool {
    let Some((params, body)) = arg.and_then(lambda_literal) else { return false };
    ctx.reach.is_some_and(|r| r.overlaps(body, ctx.module)) && callback_moves(params, body, result_elem, ctx)
}

fn callback_moves(params: &[(VarId, Ty)], body: &IrExpr, result_elem: Option<&Ty>, ctx: &ParCtx) -> bool {
    let safe = |t: &Ty| is_send_safe_ty(t, ctx.type_decls, ctx.bytes_cross, &mut Vec::new());
    let param_ids: std::collections::HashSet<VarId> = params.iter().map(|(id, _)| *id).collect();
    result_elem.is_some_and(safe)
        && params.iter().all(|(_, t)| safe(t))
        && free_vars::free_vars(body, &param_ids).iter().all(|id| {
            (id.0 as usize) < ctx.var_table.len()
                && !ctx.mutable_vars.contains(id)
                && safe(&ctx.var_table.get(*id).ty)
        })
}
