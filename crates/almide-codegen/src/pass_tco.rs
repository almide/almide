use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_lang::types::Ty;
use almide_lang::types::constructor::TypeConstructorId;
use super::pass::{NanoPass, PassResult, Target};

#[derive(Debug)]
pub struct TailCallOptPass;

impl NanoPass for TailCallOptPass {
    fn name(&self) -> &str { "TailCallOpt" }

    fn targets(&self) -> Option<Vec<Target>> {
        None
    }

    fn depends_on(&self) -> Vec<&'static str> { vec!["BorrowInsertion"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["CaptureClone", "CloneInsertion"] }

    fn run(&self, mut program: IrProgram, target: Target) -> PassResult {
        let mut reverted: HashMap<almide_base::intern::Sym, HashSet<usize>> = HashMap::new();
        let self_inline = target == Target::Rust
            && !almide_ir::meter_plan::program_has_regions(&program)
            && !almide_base::env::flag("ALMIDE_SELF_INLINE_OFF");
        let IrProgram { functions, modules, var_table, codegen_annotations, .. } = &mut program;
        let almide_ir::annotations::CodegenAnnotations { infer_binding_tys, deferred_init, tco_owned_params, always_clone_vars, .. } = codegen_annotations;
        let mut run = TcoRun {
            reverted: &mut reverted,
            infer_bindings: infer_binding_tys,
            deferred_init,
            tco_owned_params,
            always_clone_vars,
            self_inline,
        };
        run_tco(functions, var_table, &mut run);
        for module in modules.iter_mut() {
            run_tco(&mut module.functions, var_table, &mut run);
        }
        if !reverted.is_empty() {
            strip_borrows_at_tco_calls(&mut program, &reverted);
        }
        PassResult { program, changed: true }
    }
}

struct TcoRun<'a> {
    reverted: &'a mut HashMap<almide_base::intern::Sym, HashSet<usize>>,
    infer_bindings: &'a mut std::collections::BTreeSet<VarId>,
    deferred_init: &'a mut std::collections::BTreeSet<VarId>,
    tco_owned_params: &'a mut HashSet<VarId>,
    always_clone_vars: &'a HashSet<VarId>,
    self_inline: bool,
}

fn run_tco(functions: &mut [IrFunction], var_table: &mut VarTable, run: &mut TcoRun<'_>) {
    for func in functions.iter_mut() {
        if is_tco_candidate(func) {
            let fn_name = func.name.clone();
            let reverted_here = rewrite_to_loop(
                func,
                var_table,
                run.infer_bindings,
                run.deferred_init,
                run.tco_owned_params,
                run.always_clone_vars,
            );
            if !reverted_here.is_empty() {
                run.reverted.insert(fn_name, reverted_here);
            }
        } else {
            if !(run.self_inline && almide_ir::self_inline::rewrite(func, var_table)) {
                almide_ir::accum_tre::rewrite(func, var_table);
            }
        }
    }
}

struct TcoCallStripper<'a> {
    reverted: &'a HashMap<almide_base::intern::Sym, HashSet<usize>>,
}

impl<'a> IrMutVisitor for TcoCallStripper<'a> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
            | IrExprKind::TailCall { target: CallTarget::Named { name }, args } = &mut expr.kind
        {
            if let Some(positions) = self.reverted.get(name) {
                for (i, arg) in args.iter_mut().enumerate() {
                    if positions.contains(&i) {
                        if let IrExprKind::Borrow { expr: inner, .. } = &mut arg.kind {
                            let taken = std::mem::replace(inner.as_mut(), IrExpr {
                                kind: IrExprKind::Unit,
                                ty: Ty::Unit,
                                span: None, def_id: None,
                            });
                            *arg = taken;
                        }
                    }
                }
            }
        }
        walk_expr_mut(self, expr);
    }
}

fn strip_borrows_at_tco_calls(
    program: &mut IrProgram,
    reverted: &HashMap<almide_base::intern::Sym, HashSet<usize>>,
) {
    let mut stripper = TcoCallStripper { reverted };
    for func in &mut program.functions {
        stripper.visit_expr_mut(&mut func.body);
    }
    for module in &mut program.modules {
        for func in &mut module.functions {
            stripper.visit_expr_mut(&mut func.body);
        }
    }
}

/// Returns true if the function is eligible for TCO:
/// - Has at least one self-recursive call
/// - ALL self-recursive calls are in tail position
/// - Not a test block (`is_test`; #3483: not its name)
/// - Every `mut` parameter is one the loop can keep borrowed
///
/// `pub` so borrow inference can pre-bake the owned-param signature these
/// functions will get (their params become loop state → owned), keeping callers'
/// inferred borrows consistent with the post-TCO signature.
pub fn is_tco_candidate(func: &IrFunction) -> bool {
    if func.is_test {
        return false;
    }
    let (has_any, all_in_tail) = all_self_calls_in_tail_pos(&func.body, &func.name, func.is_effect);
    if !(has_any && all_in_tail) {
        return false;
    }
    if !func.params.iter().any(|p| p.is_mut) {
        return true;
    }
    let kept = tco_kept_borrows(func, |_, p| p.is_mut || !matches!(p.borrow, ParamBorrow::Own));
    !func.params.iter().enumerate()
        .any(|(i, p)| p.is_mut && !kept.get(i).copied().unwrap_or(false))
}

fn all_self_calls_in_tail_pos(expr: &IrExpr, fn_name: &str, is_effect: bool) -> (bool, bool) {
    match &expr.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, .. } if name == fn_name => {
            (true, true)
        }

        IrExprKind::If { cond, then, else_ } => {
            let cond_part = scan_non_tail(cond, fn_name);
            if disqualifies(cond_part) {
                return (true, false);
            }
            let branches = merge_tail(
                all_self_calls_in_tail_pos(then, fn_name, is_effect),
                all_self_calls_in_tail_pos(else_, fn_name, is_effect),
            );
            merge_tail(cond_part, branches)
        }

        IrExprKind::Match { subject, arms } => {
            let subj_part = scan_non_tail(subject, fn_name);
            if disqualifies(subj_part) {
                return (true, false);
            }
            arms.iter().fold(subj_part, |acc, arm| {
                let body = all_self_calls_in_tail_pos(&arm.body, fn_name, is_effect);
                let guard = arm
                    .guard
                    .as_ref()
                    .map_or((false, true), |g| scan_non_tail(g, fn_name));
                merge_tail(merge_tail(acc, body), guard)
            })
        }

        IrExprKind::Block { stmts, expr } => {
            let stmt_part = stmts.iter().fold((false, true), |acc, stmt| {
                merge_tail(acc, scan_non_tail_stmt(stmt, fn_name))
            });
            expr.as_ref().map_or(stmt_part, |tail| {
                merge_tail(stmt_part, all_self_calls_in_tail_pos(tail, fn_name, is_effect))
            })
        }

        IrExprKind::Try { expr: inner } | IrExprKind::Unwrap { expr: inner } => {
            match &inner.kind {
                IrExprKind::Call { target: CallTarget::Named { name }, .. } if name == fn_name => (true, true),
                _ => scan_non_tail(inner, fn_name),
            }
        }

        IrExprKind::ResultOk { expr: inner } if is_effect => {
            all_self_calls_in_tail_pos(inner, fn_name, is_effect)
        }

        IrExprKind::Call { .. }
        | IrExprKind::TailCall { .. } | IrExprKind::RuntimeCall { .. }
        | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::FnRef { .. }
        | IrExprKind::BinOp { .. } | IrExprKind::UnOp { .. }
        | IrExprKind::Fan { .. } | IrExprKind::ForIn { .. }
        | IrExprKind::While { .. } | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::List { .. } | IrExprKind::MapLiteral { .. }
        | IrExprKind::EmptyMap | IrExprKind::Record { .. }
        | IrExprKind::SpreadRecord { .. } | IrExprKind::Tuple { .. }
        | IrExprKind::Range { .. } | IrExprKind::Member { .. }
        | IrExprKind::TupleIndex { .. } | IrExprKind::IndexAccess { .. }
        | IrExprKind::MapAccess { .. } | IrExprKind::Lambda { .. }
        | IrExprKind::StringInterp { .. }
        | IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
        | IrExprKind::OptionSome { .. } | IrExprKind::OptionNone
        | IrExprKind::UnwrapOr { .. } | IrExprKind::ToOption { .. }
        | IrExprKind::OptionalChain { .. }
        | IrExprKind::Clone { .. } | IrExprKind::Deref { .. }
        | IrExprKind::Borrow { .. } | IrExprKind::BoxNew { .. }
        | IrExprKind::RcWrap { .. } | IrExprKind::RustMacro { .. }
        | IrExprKind::ToVec { .. } | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. } | IrExprKind::ClosureCreate { .. }
        | IrExprKind::EnvLoad { .. } | IrExprKind::IterChain { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. }
            => scan_non_tail(expr, fn_name),
    }
}

fn merge_tail(acc: (bool, bool), part: (bool, bool)) -> (bool, bool) {
    let (has, all) = acc;
    let (h, a) = part;
    (has || h, all && (!h || a))
}

fn disqualifies(part: (bool, bool)) -> bool {
    let (has, all) = part;
    has && !all
}

fn scan_non_tail(expr: &IrExpr, fn_name: &str) -> (bool, bool) {
    let has = non_tail_self_call(expr, fn_name);
    (has, !has)
}

fn non_tail_self_call(expr: &IrExpr, fn_name: &str) -> bool {
    let has = |e: &IrExpr| non_tail_self_call(e, fn_name);
    match &expr.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, .. } if name == fn_name => true,

        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::FnRef { .. }
        | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::OptionNone | IrExprKind::EmptyMap
        | IrExprKind::TailCall { .. } | IrExprKind::RuntimeCall { .. }
        | IrExprKind::RcWrap { .. } | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. } | IrExprKind::ClosureCreate { .. }
        | IrExprKind::EnvLoad { .. } | IrExprKind::IterChain { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. } => false,

        IrExprKind::UnOp { operand: e, .. } | IrExprKind::Lambda { body: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
        | IrExprKind::OptionalChain { expr: e, .. }
        | IrExprKind::ResultOk { expr: e } | IrExprKind::ResultErr { expr: e }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::Try { expr: e }
        | IrExprKind::Unwrap { expr: e } | IrExprKind::ToOption { expr: e }
        | IrExprKind::Clone { expr: e } | IrExprKind::Deref { expr: e }
        | IrExprKind::Borrow { expr: e, .. } | IrExprKind::BoxNew { expr: e }
        | IrExprKind::ToVec { expr: e } => has(e),

        IrExprKind::BinOp { left: a, right: b, .. }
        | IrExprKind::UnwrapOr { expr: a, fallback: b }
        | IrExprKind::IndexAccess { object: a, index: b }
        | IrExprKind::MapAccess { object: a, key: b }
        | IrExprKind::Range { start: a, end: b, .. } => has(a) || has(b),

        IrExprKind::If { cond, then, else_ } => has(cond) || has(then) || has(else_),

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs }
        | IrExprKind::Fan { exprs: xs } | IrExprKind::RustMacro { args: xs, .. } => {
            xs.iter().any(has)
        }

        IrExprKind::Record { fields, .. } => fields.iter().any(|(_, v)| has(v)),
        IrExprKind::SpreadRecord { base, fields } => {
            has(base) || fields.iter().any(|(_, v)| has(v))
        }

        _ => non_tail_self_call_nested(expr, fn_name),
    }
}

fn non_tail_self_call_nested(expr: &IrExpr, fn_name: &str) -> bool {
    let has = |e: &IrExpr| non_tail_self_call(e, fn_name);
    match &expr.kind {
        IrExprKind::Call { target, args, .. } => {
            let target_has = match target {
                CallTarget::Computed { callee } => has(callee),
                CallTarget::Method { object, .. } => has(object),
                _ => false,
            };
            target_has || args.iter().any(has)
        }
        IrExprKind::Match { subject, arms } => {
            has(subject)
                || arms.iter().any(|arm| {
                    has(&arm.body) || arm.guard.as_ref().is_some_and(|g| has(g))
                })
        }
        IrExprKind::Block { stmts, expr } => {
            stmts.iter().any(|stmt| scan_non_tail_stmt(stmt, fn_name).0)
                || expr.as_ref().is_some_and(|e| has(e))
        }
        IrExprKind::MapLiteral { entries } => {
            entries.iter().any(|(k, v)| has(k) || has(v))
        }
        IrExprKind::StringInterp { parts } => parts.iter().any(|p| match p {
            IrStringPart::Expr { expr } => has(expr),
            _ => false,
        }),
        IrExprKind::ForIn { iterable: lead, body, .. }
        | IrExprKind::While { cond: lead, body } => {
            has(lead) || body.iter().any(|stmt| scan_non_tail_stmt(stmt, fn_name).0)
        }
        _ => false,
    }
}

fn scan_non_tail_stmt(stmt: &IrStmt, fn_name: &str) -> (bool, bool) {
    match &stmt.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } => {
            scan_non_tail(value, fn_name)
        }
        IrStmtKind::BindDestructure { value, .. } => {
            scan_non_tail(value, fn_name)
        }
        IrStmtKind::Expr { expr } => {
            scan_non_tail(expr, fn_name)
        }
        IrStmtKind::Guard { cond, else_ } => {
            let (c_has, _) = scan_non_tail(cond, fn_name);
            let (e_has, _) = scan_non_tail(else_, fn_name);
            let has = c_has || e_has;
            (has, !has)
        }
        IrStmtKind::IndexAssign { index, value, .. } => {
            let (i_has, _) = scan_non_tail(index, fn_name);
            let (v_has, _) = scan_non_tail(value, fn_name);
            let has = i_has || v_has;
            (has, !has)
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            let (k_has, _) = scan_non_tail(key, fn_name);
            let (v_has, _) = scan_non_tail(value, fn_name);
            let has = k_has || v_has;
            (has, !has)
        }
        IrStmtKind::FieldAssign { value, .. } => {
            scan_non_tail(value, fn_name)
        }
        IrStmtKind::ListSwap { a, b, .. } => {
            let (a_has, _) = scan_non_tail(a, fn_name);
            let (b_has, _) = scan_non_tail(b, fn_name);
            let has = a_has || b_has;
            (has, !has)
        }
        IrStmtKind::ListReverse { end, .. } | IrStmtKind::ListRotateLeft { end, .. } => {
            scan_non_tail(end, fn_name)
        }
        IrStmtKind::ListCopySlice { len, .. } => {
            scan_non_tail(len, fn_name)
        }
        IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => (false, true),
        IrStmtKind::Comment { .. } => (false, true),
    }
}


include!("pass_tco_loop_rewrite.rs");
