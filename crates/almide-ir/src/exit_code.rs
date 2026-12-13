use crate::visit_mut::{walk_expr_mut, IrMutVisitor};
use crate::{
    BinOp, CallTarget, IrExpr, IrExprKind, IrProgram, IrStmt, IrStmtKind, Mutability, VarTable,
};
use almide_lang::types::Ty;

/// The inclusive upper bound of the exit status. 0 is the lower one.
pub const MAX_EXIT_CODE: i64 = 255;

/// The one-line stderr message an out-of-range code aborts with.
pub const OUT_OF_RANGE_MSG: &str = "Error: exit code must be in 0..=255";

/// The last code a WASI preview-1 `proc_exit` delivers on a stock runtime.
pub const PREVIEW1_MAX_EXIT_CODE: i64 = 125;

/// The one-line stderr message a preview-1 build walls 126..=255 with. The
/// `to_wasi` exit shim writes the same bytes (plus the newline `eprintln`
/// adds); `tests/exit_code_range_test.rs` holds the two spellings equal.
pub const PREVIEW1_WALL_MSG: &str = "Error: a WASI preview-1 build cannot exit with a code in 126..=255";

/// Rewrite every `process.exit(code)` whose code is not a literal already in
/// range into the guarded form above. Returns the number of sites rewritten.
/// Every module owns its own [`VarTable`], so the slot has to be allocated in
/// the table that owns the body being rewritten — not in the program's
/// (#2374). Minting the entry program's next id and planting it in a module's
/// body produced a `VarId` with no row: `VarId(262)` against a 92-row table,
/// which the IR verifier reports and `use_count` reaches first as an
/// unchecked index panic. When the borrowed id happens to be IN range for the
/// module's table it does not panic — it binds over whatever row already lives
/// at that index, which is the quiet half of the same defect.
pub fn guard_exit_codes(program: &mut IrProgram) -> usize {
    rewrite_exits(program, Rule::DOMAIN)
}

/// The program without the guards [`guard_exit_codes`] put in: each is the
/// `process.exit` of its in-range arm alone. What a program is ALLOWED to do is
/// judged on this: the guard's line says why an abort ends the program, as a
/// panic's does, and is not an output the author wrote (#5225).
pub fn without_exit_guards(program: &IrProgram) -> IrProgram {
    let mut out = program.clone();
    out.functions.iter_mut().for_each(|f| Unguard.visit_expr_mut(&mut f.body));
    out.top_lets.iter_mut().for_each(|tl| Unguard.visit_expr_mut(&mut tl.value));
    for m in out.modules.iter_mut() {
        m.functions.iter_mut().for_each(|f| Unguard.visit_expr_mut(&mut f.body));
        m.top_lets.iter_mut().for_each(|tl| Unguard.visit_expr_mut(&mut tl.value));
    }
    out
}

struct Unguard;

impl IrMutVisitor for Unguard {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        if let IrExprKind::If { then, else_, .. } = &mut expr.kind
            && is_domain_refusal(then)
        {
            *expr = std::mem::take(&mut **else_);
        }
    }
}

fn is_domain_refusal(arm: &IrExpr) -> bool {
    let IrExprKind::Block { stmts, expr: Some(tail) } = &arm.kind else { return false };
    let [IrStmt { kind: IrStmtKind::Expr { expr: complain }, .. }] = stmts.as_slice() else { return false };
    let IrExprKind::Call { args, .. } = &complain.kind else { return false };
    let exits = matches!(&tail.kind, IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. }
        if module.as_str() == "process" && func.as_str() == "exit");
    exits && matches!(args.as_slice(), [IrExpr { kind: IrExprKind::LitStr { value }, .. }] if value == OUT_OF_RANGE_MSG)
}

/// The WASI preview-1 wall: rewrite every `process.exit(code)` whose code is
/// not a literal in 0..=125 so that 126..=255 prints [`PREVIEW1_WALL_MSG`] and
/// exits 1. Runs on the incumbent wasm renderer's IR only, after
/// [`guard_exit_codes`] has already refused everything outside 0..=255 — the
/// incumbent's artifact always calls `proc_exit` directly. The structural leg
/// does NOT take this pass: its module is also run by the embedded host, which
/// carries the whole domain, so its wall lives in the `to_wasi` exit shim,
/// the one step that turns it into a preview-1 command.
pub fn wall_preview1_exit_codes(program: &mut IrProgram) -> usize {
    rewrite_exits(program, Rule::PREVIEW1)
}

#[derive(Clone, Copy)]
struct Rule {
    lo: Option<i64>,
    hi: i64,
    msg: &'static str,
}

impl Rule {
    const DOMAIN: Rule = Rule { lo: Some(0), hi: MAX_EXIT_CODE, msg: OUT_OF_RANGE_MSG };
    const PREVIEW1: Rule = Rule { lo: None, hi: PREVIEW1_MAX_EXIT_CODE, msg: PREVIEW1_WALL_MSG };
}

fn rewrite_exits(program: &mut IrProgram, rule: Rule) -> usize {
    let IrProgram { functions, modules, top_lets, var_table, .. } = program;
    let mut rewritten = 0;
    let mut g = Guard { var_table, rewritten: 0, rule };
    for f in functions.iter_mut() {
        g.visit_expr_mut(&mut f.body);
    }
    for tl in top_lets.iter_mut() {
        g.visit_expr_mut(&mut tl.value);
    }
    rewritten += g.rewritten;
    for m in modules.iter_mut() {
        let mut g = Guard { var_table: &mut m.var_table, rewritten: 0, rule };
        for f in m.functions.iter_mut() {
            g.visit_expr_mut(&mut f.body);
        }
        for tl in m.top_lets.iter_mut() {
            g.visit_expr_mut(&mut tl.value);
        }
        rewritten += g.rewritten;
    }
    rewritten
}

struct Guard<'a> {
    var_table: &'a mut VarTable,
    rewritten: usize,
    rule: Rule,
}

impl IrMutVisitor for Guard<'_> {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
        walk_expr_mut(self, expr);
        if !needs_guard(expr, self.rule.hi) {
            return;
        }
        let IrExprKind::Call { target, args, .. } = &mut expr.kind else { return };
        let code = args.remove(0);
        let slot = self.var_table.alloc(
            almide_base::intern::sym(&format!("__exit_code_{}", self.var_table.len())),
            Ty::Int,
            Mutability::Let,
            code.span,
        );
        *expr = guarded_exit(expr.ty.clone(), expr.span, target.clone(), slot, code, self.rule);
        self.rewritten += 1;
    }
}

fn needs_guard(expr: &IrExpr, hi: i64) -> bool {
    let IrExprKind::Call { target, args, .. } = &expr.kind else { return false };
    let CallTarget::Module { module, func, .. } = target else { return false };
    if module.as_str() != "process" || func.as_str() != "exit" || args.len() != 1 {
        return false;
    }
    !matches!(&args[0].kind, IrExprKind::LitInt { value } if (0..=hi).contains(value))
}

fn guarded_exit(
    ty: Ty,
    span: Option<almide_base::span::Span>,
    target: CallTarget,
    slot: crate::VarId,
    code: IrExpr,
    rule: Rule,
) -> IrExpr {
    let at = |kind: IrExprKind, ty: Ty| IrExpr { kind, ty, span, def_id: None };
    let slot_ref = || at(IrExprKind::Var { id: slot }, Ty::Int);
    let int = |value: i64| at(IrExprKind::LitInt { value }, Ty::Int);
    let cmp = |op: BinOp, left: IrExpr, right: IrExpr| {
        at(IrExprKind::BinOp { op, left: Box::new(left), right: Box::new(right) }, Ty::Bool)
    };
    let exit = |arg: IrExpr| {
        at(
            IrExprKind::Call { target: target.clone(), args: vec![arg], type_args: vec![] },
            Ty::Never,
        )
    };
    let above = cmp(BinOp::Gt, slot_ref(), int(rule.hi));
    let out_of_range = match rule.lo {
        Some(lo) => cmp(BinOp::Or, cmp(BinOp::Lt, slot_ref(), int(lo)), above),
        None => above,
    };
    let complain = at(
        IrExprKind::Call {
            target: CallTarget::Named { name: almide_base::intern::sym("eprintln") },
            args: vec![at(
                IrExprKind::LitStr { value: rule.msg.to_string() },
                Ty::String,
            )],
            type_args: vec![],
        },
        Ty::Unit,
    );
    let abort = at(
        IrExprKind::Block {
            stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: complain }, span }],
            expr: Some(Box::new(exit(int(1)))),
        },
        Ty::Never,
    );
    let branch = at(
        IrExprKind::If {
            cond: Box::new(out_of_range),
            then: Box::new(abort),
            else_: Box::new(exit(slot_ref())),
        },
        Ty::Never,
    );
    at(
        IrExprKind::Block {
            stmts: vec![IrStmt {
                kind: IrStmtKind::Bind {
                    var: slot,
                    mutability: Mutability::Let,
                    ty: Ty::Int,
                    value: code,
                },
                span,
            }],
            expr: Some(Box::new(branch)),
        },
        ty,
    )
}
