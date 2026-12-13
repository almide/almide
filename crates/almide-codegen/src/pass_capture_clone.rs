use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_lang::types::Ty;
use almide_base::intern::Sym;
use super::pass::{NanoPass, PassResult, Target};
use super::use_kind::{written_vars, ExplicitBorrows, Site, UseSites};

#[path = "pass_capture_clone_bindings.rs"]
mod bindings;
#[path = "pass_capture_clone_mut_param.rs"]
mod mut_param;
use bindings::{capture_bindings, wrap_fan_with_clones};

#[derive(Debug)]
pub struct CaptureClonePass;

impl NanoPass for CaptureClonePass {
    fn name(&self) -> &str { "CaptureClone" }

    fn targets(&self) -> Option<Vec<Target>> {
        Some(vec![Target::Rust])
    }

    fn depends_on(&self) -> Vec<&'static str> { vec!["BorrowInsertion", "TailCallOpt"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["CloneInsertion"] }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let mut_param_cells = mut_param::cell_mut_params(&mut program);
        let rebound = !mut_param_cells.is_empty();
        program.codegen_annotations.mut_param_cells.extend(mut_param_cells);
        let vt_start = program.var_table.len();
        let shared_mut = detect_shared_mut(&program);
        for v in &shared_mut { program.codegen_annotations.shared_mut_vars.insert(*v); }
        let box_binders = program.codegen_annotations.box_binders.clone();
        let mut facts = Facts { param_borrows: HashMap::new(), shared_mut, capture_uses: bindings::CaptureUses::default(), box_binders };

        let mut changed = rebound;
        let IrProgram { functions, modules, var_table, codegen_annotations, .. } = &mut program;
        let module_fns = modules.iter_mut().flat_map(|m| m.functions.iter_mut());
        for func in functions.iter_mut().chain(module_fns) {
            let param_vars: HashSet<VarId> = func.params.iter().map(|p| p.var).collect();
            facts.param_borrows = func.params.iter().map(|p| (p.var, p.borrow)).collect();
            facts.capture_uses = bindings::capture_uses(&func.body);
            let mut cx = Cx { vt: var_table, facts: &mut facts };
            if transform_expr(&mut func.body, &mut cx, &param_vars) {
                changed = true;
            }
        }
        codegen_annotations.shared_mut_vars.extend(facts.shared_mut);
        for i in vt_start..program.var_table.len() {
            program.codegen_annotations.always_clone_vars.insert(VarId(i as u32));
        }
        PassResult { program, changed }
    }
}

struct Facts {
    param_borrows: HashMap<VarId, ParamBorrow>,
    shared_mut: HashSet<VarId>,
    capture_uses: bindings::CaptureUses,
    box_binders: HashSet<VarId>,
}

struct Cx<'a> {
    vt: &'a mut VarTable,
    facts: &'a mut Facts,
}

fn detect_shared_mut(program: &IrProgram) -> HashSet<VarId> {
    let globals: HashSet<VarId> = program.top_lets.iter().map(|t| t.var)
        .chain(program.modules.iter().flat_map(|m| m.top_lets.iter().map(|t| t.var)))
        .collect();
    let params: HashSet<VarId> = program.functions.iter().flat_map(|f| f.params.iter().map(|p| p.var))
        .chain(program.modules.iter().flat_map(|m| m.functions.iter().flat_map(|f| f.params.iter().map(|p| p.var))))
        .collect();
    struct LambdaWalker<'a> { vt: &'a VarTable, globals: &'a HashSet<VarId>, params: &'a HashSet<VarId>, out: HashSet<VarId> }
    impl LambdaWalker<'_> {
        fn scan_lambda(&mut self, params: &[(VarId, Ty)], body: &IrExpr, chain_scope: bool) {
            let param_set: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
            let mutated = written_vars(body);
            for v in almide_ir::free_vars::free_vars(body, &param_set) {
                let info = self.vt.get(v);
                if self.globals.contains(&v) || info.module_origin.is_some() { continue; }
                let needs_cell = if self.params.contains(&v) {
                    !chain_scope && mutated.contains(&v)
                } else {
                    matches!(info.mutability, Mutability::Var) || mutated.contains(&v)
                };
                if needs_cell {
                    self.out.insert(v);
                }
            }
        }
        fn visit_chain_lambda(&mut self, l: &IrExpr) {
            use almide_ir::visit::IrVisitor;
            if let IrExprKind::Lambda { params, body, .. } = &l.kind {
                self.scan_lambda(params, body, true);
                self.visit_expr(body);
            } else {
                self.visit_expr(l);
            }
        }
    }
    impl almide_ir::visit::IrVisitor for LambdaWalker<'_> {
        fn visit_expr(&mut self, expr: &IrExpr) {
            match &expr.kind {
                IrExprKind::Lambda { params, body, .. } => {
                    self.scan_lambda(params, body, false);
                    almide_ir::visit::walk_expr(self, expr);
                }
                IrExprKind::IterChain { source, steps, collector, .. } => {
                    self.visit_expr(source);
                    for step in steps {
                        match step {
                            IterStep::Take { n } => self.visit_expr(n),
                            IterStep::Enumerate => {}
                            other => if let Some(l) = other.lambda() { self.visit_chain_lambda(l) },
                        }
                    }
                    if let IterCollector::Fold { init, .. } = collector {
                        self.visit_expr(init);
                    }
                    if let Some(l) = collector.lambda() {
                        self.visit_chain_lambda(l);
                    }
                }
                _ => almide_ir::visit::walk_expr(self, expr),
            }
        }
    }
    use almide_ir::visit::IrVisitor;
    let mut w = LambdaWalker { vt: &program.var_table, globals: &globals, params: &params, out: HashSet::new() };
    for f in &program.functions { w.visit_expr(&f.body); }
    for m in &program.modules { for f in &m.functions { w.visit_expr(&f.body); } }
    w.out
}

fn collect_stmt_bindings(stmt: &IrStmt, out: &mut HashSet<VarId>) {
    match &stmt.kind {
        IrStmtKind::Bind { var, .. } => { out.insert(*var); }
        IrStmtKind::BindDestructure { pattern, .. } => collect_pattern_bindings_into(pattern, out),
        _ => {}
    }
}

fn collect_pattern_bindings_into(pattern: &IrPattern, out: &mut HashSet<VarId>) {
    match pattern {
        IrPattern::Bind { var, .. } => { out.insert(*var); }
        IrPattern::Constructor { args, .. } => {
            for a in args { collect_pattern_bindings_into(a, out); }
        }
        IrPattern::Tuple { elements } => {
            for e in elements { collect_pattern_bindings_into(e, out); }
        }
        IrPattern::Some { inner, .. } | IrPattern::Ok { inner, .. } | IrPattern::Err { inner, .. } => {
            collect_pattern_bindings_into(inner, out);
        }
        IrPattern::RecordPattern { fields, .. } => {
            for f in fields {
                if let Some(p) = &f.pattern { collect_pattern_bindings_into(p, out); }
            }
        }
        _ => {}
    }
}

fn transform_expr_list(exprs: &mut [IrExpr], cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let mut changed = false;
    for e in exprs { changed |= transform_expr(e, cx, scope_vars); }
    changed
}

fn transform_expr_pairs(pairs: &mut [(Sym, IrExpr)], cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let mut changed = false;
    for (_, e) in pairs { changed |= transform_expr(e, cx, scope_vars); }
    changed
}

fn transform_expr_kv_pairs(entries: &mut [(IrExpr, IrExpr)], cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let mut changed = false;
    for (k, v) in entries {
        changed |= transform_expr(k, cx, scope_vars);
        changed |= transform_expr(v, cx, scope_vars);
    }
    changed
}

fn transform_call_target(target: &mut CallTarget, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    match target {
        CallTarget::Method { object, .. } => transform_expr(object, cx, scope_vars),
        CallTarget::Computed { callee } => transform_expr(callee, cx, scope_vars),
        CallTarget::Named { .. } | CallTarget::Module { .. } => false,
    }
}

fn transform_expr_block(expr: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let IrExprKind::Block { stmts, expr: tail } = &mut expr.kind else { unreachable!() };
    let mut local_scope = scope_vars.clone();
    for stmt in stmts.iter() {
        collect_stmt_bindings(stmt, &mut local_scope);
    }
    let mut changed = false;
    for stmt in stmts.iter_mut() {
        changed |= transform_stmt(stmt, cx, &local_scope);
    }
    if let Some(e) = tail {
        changed |= transform_expr(e, cx, &local_scope);
    }
    changed
}

fn transform_expr_match(expr: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let IrExprKind::Match { subject, arms } = &mut expr.kind else { unreachable!() };
    let mut changed = transform_expr(subject, cx, scope_vars);
    for arm in arms {
        let mut arm_scope = scope_vars.clone();
        collect_pattern_bindings_into(&arm.pattern, &mut arm_scope);
        if let Some(g) = &mut arm.guard {
            changed |= transform_expr(g, cx, &arm_scope);
        }
        changed |= transform_expr(&mut arm.body, cx, &arm_scope);
    }
    changed
}

fn transform_expr_for_in(expr: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let IrExprKind::ForIn { iterable, body, var, var_tuple, .. } = &mut expr.kind else { unreachable!() };
    let mut changed = transform_expr(iterable, cx, scope_vars);
    let mut loop_scope = scope_vars.clone();
    loop_scope.insert(*var);
    if let Some(vt_) = var_tuple { for v in vt_.iter() { loop_scope.insert(*v); } }
    for s in body.iter() { collect_stmt_bindings(s, &mut loop_scope); }
    for s in body.iter_mut() { changed |= transform_stmt(s, cx, &loop_scope); }
    changed
}

fn transform_expr_while(expr: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let IrExprKind::While { cond, body } = &mut expr.kind else { unreachable!() };
    let mut changed = transform_expr(cond, cx, scope_vars);
    let mut loop_scope = scope_vars.clone();
    for s in body.iter() { collect_stmt_bindings(s, &mut loop_scope); }
    for s in body.iter_mut() { changed |= transform_stmt(s, cx, &loop_scope); }
    changed
}

fn transform_string_parts(parts: &mut [IrStringPart], cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let mut changed = false;
    for p in parts {
        if let IrStringPart::Expr { expr: e } = p {
            changed |= transform_expr(e, cx, scope_vars);
        }
    }
    changed
}

fn transform_expr_iter_chain(expr: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let IrExprKind::IterChain { source, steps, collector, .. } = &mut expr.kind else { unreachable!() };
    let mut changed = transform_expr(source, cx, scope_vars);
    for step in steps.iter_mut() {
        match step {
            IterStep::Map { lambda } | IterStep::Filter { lambda }
            | IterStep::FlatMap { lambda } | IterStep::FilterMap { lambda } => {
                changed |= transform_chain_lambda(lambda, cx, scope_vars);
            }
            IterStep::Take { n } => changed |= transform_expr(n, cx, scope_vars),
            IterStep::Enumerate => {}
        }
    }
    match collector {
        IterCollector::Collect | IterCollector::Sum { .. } | IterCollector::Len => {}
        IterCollector::Fold { init, lambda } => {
            changed |= transform_expr(init, cx, scope_vars);
            changed |= transform_chain_lambda(lambda, cx, scope_vars);
        }
        IterCollector::Any { lambda } | IterCollector::All { lambda }
        | IterCollector::Find { lambda } | IterCollector::Count { lambda }
        | IterCollector::FindIndex { lambda } | IterCollector::FindMap { lambda } => {
            changed |= transform_chain_lambda(lambda, cx, scope_vars);
        }
    }
    changed
}

fn transform_chain_lambda(lambda: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    match &mut lambda.kind {
        IrExprKind::Lambda { .. } => transform_expr_scoped(lambda, cx, scope_vars),
        _ => transform_expr(lambda, cx, scope_vars),
    }
}

fn transform_expr_scoped(expr: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    match &mut expr.kind {
        IrExprKind::Lambda { body, params, .. } => {
            let mut inner_scope = scope_vars.clone();
            for (v, _) in params.iter() { inner_scope.insert(*v); }
            transform_expr(body, cx, &inner_scope)
        }
        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
            transform_call_target(target, cx, scope_vars) | transform_expr_list(args, cx, scope_vars)
        }
        IrExprKind::MapLiteral { entries } => transform_expr_kv_pairs(entries, cx, scope_vars),
        IrExprKind::StringInterp { parts } => transform_string_parts(parts, cx, scope_vars),
        IrExprKind::Block { .. } => transform_expr_block(expr, cx, scope_vars),
        IrExprKind::Match { .. } => transform_expr_match(expr, cx, scope_vars),
        IrExprKind::ForIn { .. } => transform_expr_for_in(expr, cx, scope_vars),
        IrExprKind::While { .. } => transform_expr_while(expr, cx, scope_vars),
        IrExprKind::IterChain { .. } => transform_expr_iter_chain(expr, cx, scope_vars),
        _ => false,
    }
}

fn transform_expr(expr: &mut IrExpr, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    let mut changed = match &mut expr.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::Var { .. }
        | IrExprKind::FnRef { .. } | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::EmptyMap | IrExprKind::OptionNone | IrExprKind::RenderedCall { .. }
        | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. } => false,

        IrExprKind::Borrow { expr: e, mutable: false, .. } if matches!(e.kind, IrExprKind::Lambda { .. }) => {
            transform_expr_scoped(e, cx, scope_vars)
        }
        IrExprKind::UnOp { operand: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
        | IrExprKind::OptionalChain { expr: e, .. }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
        | IrExprKind::ResultErr { expr: e } | IrExprKind::Try { expr: e }
        | IrExprKind::Unwrap { expr: e } | IrExprKind::ToOption { expr: e }
        | IrExprKind::Clone { expr: e } | IrExprKind::Deref { expr: e }
        | IrExprKind::Borrow { expr: e, .. } | IrExprKind::BoxNew { expr: e }
        | IrExprKind::RcWrap { expr: e, .. } | IrExprKind::ToVec { expr: e } => {
            transform_expr(e, cx, scope_vars)
        }

        IrExprKind::BinOp { left: a, right: b, .. }
        | IrExprKind::UnwrapOr { expr: a, fallback: b }
        | IrExprKind::IndexAccess { object: a, index: b }
        | IrExprKind::MapAccess { object: a, key: b }
        | IrExprKind::Range { start: a, end: b, .. } => {
            transform_expr(a, cx, scope_vars) | transform_expr(b, cx, scope_vars)
        }

        IrExprKind::If { cond, then, else_ } => {
            transform_expr(cond, cx, scope_vars)
                | transform_expr(then, cx, scope_vars)
                | transform_expr(else_, cx, scope_vars)
        }

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs }
        | IrExprKind::Fan { exprs: xs } | IrExprKind::RuntimeCall { args: xs, .. }
        | IrExprKind::RustMacro { args: xs, .. } => transform_expr_list(xs, cx, scope_vars),

        IrExprKind::Record { fields, .. } | IrExprKind::InlineRust { args: fields, .. } => {
            transform_expr_pairs(fields, cx, scope_vars)
        }
        IrExprKind::SpreadRecord { base, fields } => {
            transform_expr(base, cx, scope_vars) | transform_expr_pairs(fields, cx, scope_vars)
        }

        _ => transform_expr_scoped(expr, cx, scope_vars),
    };

    if let IrExprKind::Lambda { params, body, .. } = &expr.kind {
        let param_set: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
        let captures: Vec<VarId> = almide_ir::free_vars::free_vars(body, &param_set).into_iter()
            .filter(|v| {
                if !scope_vars.contains(v) { return false; }
                needs_clone_type(&cx.vt.get(*v).ty) || cx.facts.shared_mut.contains(v)
            })
            .collect();

        if !captures.is_empty() {
            let lam_mutated = match &expr.kind {
                IrExprKind::Lambda { body, .. } => written_vars(body),
                _ => HashSet::new(),
            };
            wrap_lambda_with_clones(expr, &captures, cx, &lam_mutated);
            changed = true;
        }
    }

    changed |= wrap_fan_with_clones(expr, cx, scope_vars);

    changed
}


fn transform_stmt(stmt: &mut IrStmt, cx: &mut Cx, scope_vars: &HashSet<VarId>) -> bool {
    match &mut stmt.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. }
        | IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. } => {
            transform_expr(value, cx, scope_vars)
        }
        IrStmtKind::IndexAssign { index, value, .. } => {
            transform_expr(index, cx, scope_vars) | transform_expr(value, cx, scope_vars)
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            transform_expr(key, cx, scope_vars) | transform_expr(value, cx, scope_vars)
        }
        IrStmtKind::ListSwap { a, b, .. } => {
            transform_expr(a, cx, scope_vars) | transform_expr(b, cx, scope_vars)
        }
        IrStmtKind::ListReverse { end, .. } | IrStmtKind::ListRotateLeft { end, .. } => {
            transform_expr(end, cx, scope_vars)
        }
        IrStmtKind::ListCopySlice { len, .. } => {
            transform_expr(len, cx, scope_vars)
        }
        IrStmtKind::Guard { cond, else_ } => {
            transform_expr(cond, cx, scope_vars) | transform_expr(else_, cx, scope_vars)
        }
        IrStmtKind::Expr { expr } => transform_expr(expr, cx, scope_vars),
        IrStmtKind::Comment { .. } | IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => false,
    }
}

fn wrap_lambda_with_clones(
    expr: &mut IrExpr,
    captures: &[VarId],
    cx: &mut Cx,
    lam_mutated: &HashSet<VarId>,
) {
    let lambda_id = match &expr.kind { IrExprKind::Lambda { lambda_id, .. } => *lambda_id, _ => None };
    let move_now: HashSet<VarId> = captures.iter().copied()
        .filter(|v| !lam_mutated.contains(v) && !cx.facts.shared_mut.contains(v))
        .filter(|v| bindings::capture_moves(&cx.facts.capture_uses, *v, lambda_id))
        .collect();
    let (stmts, renames) = capture_bindings(captures, cx, lam_mutated, None, &move_now);

    if let IrExprKind::Lambda { body, .. } = &mut expr.kind {
        replace_vars(body, &renames);
        bindings::unbox_captures(body, &renames, &cx.facts.box_binders);
    }

    let lambda_expr = std::mem::replace(expr, IrExpr {
        kind: IrExprKind::Unit,
        ty: Ty::Unit,
        span: None, def_id: None,
    });
    let ty = lambda_expr.ty.clone();
    let span = lambda_expr.span;
    *expr = IrExpr {
        kind: IrExprKind::Block {
            stmts,
            expr: Some(Box::new(lambda_expr)),
        },
        ty,
        span, def_id: None,
    };
}

type Renames = std::collections::HashMap<VarId, VarId>;

fn replace_vars_list(exprs: &mut [IrExpr], renames: &Renames) {
    for e in exprs { replace_vars(e, renames); }
}

fn replace_vars_pairs(pairs: &mut [(Sym, IrExpr)], renames: &Renames) {
    for (_, e) in pairs { replace_vars(e, renames); }
}

fn replace_vars_kv_pairs(entries: &mut [(IrExpr, IrExpr)], renames: &Renames) {
    for (k, v) in entries { replace_vars(k, renames); replace_vars(v, renames); }
}

fn replace_call_target(target: &mut CallTarget, renames: &Renames) {
    match target {
        CallTarget::Method { object, .. } => replace_vars(object, renames),
        CallTarget::Computed { callee } => replace_vars(callee, renames),
        CallTarget::Named { .. } | CallTarget::Module { .. } => {}
    }
}

fn replace_vars_block(expr: &mut IrExpr, renames: &Renames) {
    let IrExprKind::Block { stmts, expr: tail } = &mut expr.kind else { unreachable!() };
    for s in stmts { replace_vars_stmt(s, renames); }
    if let Some(e) = tail { replace_vars(e, renames); }
}

fn replace_vars_match(expr: &mut IrExpr, renames: &Renames) {
    let IrExprKind::Match { subject, arms } = &mut expr.kind else { unreachable!() };
    replace_vars(subject, renames);
    for arm in arms {
        if let Some(g) = &mut arm.guard { replace_vars(g, renames); }
        replace_vars(&mut arm.body, renames);
    }
}

fn replace_vars_for_in(expr: &mut IrExpr, renames: &Renames) {
    let IrExprKind::ForIn { iterable, body, .. } = &mut expr.kind else { unreachable!() };
    replace_vars(iterable, renames);
    for s in body { replace_vars_stmt(s, renames); }
}

fn replace_vars_while(expr: &mut IrExpr, renames: &Renames) {
    let IrExprKind::While { cond, body } = &mut expr.kind else { unreachable!() };
    replace_vars(cond, renames);
    for s in body { replace_vars_stmt(s, renames); }
}

fn replace_vars_string_parts(parts: &mut [IrStringPart], renames: &Renames) {
    for p in parts {
        if let IrStringPart::Expr { expr: e } = p { replace_vars(e, renames); }
    }
}

fn replace_vars_iter_chain(expr: &mut IrExpr, renames: &Renames) {
    let IrExprKind::IterChain { source, steps, collector, .. } = &mut expr.kind else { unreachable!() };
    replace_vars(source, renames);
    for step in steps {
        match step {
            IterStep::Map { lambda } | IterStep::Filter { lambda }
            | IterStep::FlatMap { lambda } | IterStep::FilterMap { lambda } => {
                replace_vars(lambda, renames);
            }
            IterStep::Take { n } => replace_vars(n, renames),
            IterStep::Enumerate => {}
        }
    }
    match collector {
        IterCollector::Collect | IterCollector::Sum { .. } | IterCollector::Len => {}
        IterCollector::Fold { init, lambda } => {
            replace_vars(init, renames);
            replace_vars(lambda, renames);
        }
        IterCollector::Any { lambda } | IterCollector::All { lambda }
        | IterCollector::Find { lambda } | IterCollector::Count { lambda }
        | IterCollector::FindIndex { lambda } | IterCollector::FindMap { lambda } => {
            replace_vars(lambda, renames);
        }
    }
}

fn replace_vars(expr: &mut IrExpr, renames: &Renames) {
    match &mut expr.kind {
        IrExprKind::Var { id } => {
            if let Some(&new_id) = renames.get(id) { *id = new_id; }
        }

        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::FnRef { .. }
        | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::EmptyMap | IrExprKind::OptionNone | IrExprKind::RenderedCall { .. }
        | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. } => {}

        IrExprKind::UnOp { operand: e, .. } | IrExprKind::Lambda { body: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
        | IrExprKind::OptionalChain { expr: e, .. }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
        | IrExprKind::ResultErr { expr: e } | IrExprKind::Try { expr: e }
        | IrExprKind::Unwrap { expr: e } | IrExprKind::ToOption { expr: e }
        | IrExprKind::Clone { expr: e } | IrExprKind::Deref { expr: e }
        | IrExprKind::Borrow { expr: e, .. } | IrExprKind::BoxNew { expr: e }
        | IrExprKind::RcWrap { expr: e, .. } | IrExprKind::ToVec { expr: e } => {
            replace_vars(e, renames);
        }

        IrExprKind::BinOp { left: a, right: b, .. }
        | IrExprKind::UnwrapOr { expr: a, fallback: b }
        | IrExprKind::IndexAccess { object: a, index: b }
        | IrExprKind::MapAccess { object: a, key: b }
        | IrExprKind::Range { start: a, end: b, .. } => {
            replace_vars(a, renames);
            replace_vars(b, renames);
        }

        IrExprKind::If { cond, then, else_ } => {
            replace_vars(cond, renames);
            replace_vars(then, renames);
            replace_vars(else_, renames);
        }

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs }
        | IrExprKind::Fan { exprs: xs } | IrExprKind::RuntimeCall { args: xs, .. }
        | IrExprKind::RustMacro { args: xs, .. } => replace_vars_list(xs, renames),

        IrExprKind::Record { fields, .. } | IrExprKind::InlineRust { args: fields, .. } => {
            replace_vars_pairs(fields, renames)
        }
        IrExprKind::SpreadRecord { base, fields } => {
            replace_vars(base, renames);
            replace_vars_pairs(fields, renames);
        }

        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
            replace_call_target(target, renames);
            replace_vars_list(args, renames);
        }
        IrExprKind::MapLiteral { entries } => replace_vars_kv_pairs(entries, renames),
        IrExprKind::StringInterp { parts } => replace_vars_string_parts(parts, renames),
        IrExprKind::Block { .. } => replace_vars_block(expr, renames),
        IrExprKind::Match { .. } => replace_vars_match(expr, renames),
        IrExprKind::ForIn { .. } => replace_vars_for_in(expr, renames),
        IrExprKind::While { .. } => replace_vars_while(expr, renames),
        IrExprKind::IterChain { .. } => replace_vars_iter_chain(expr, renames),
    }
}

include!("pass_capture_clone_stmts.rs");
