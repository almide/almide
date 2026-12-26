use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::call_writes::{call_mut_positions, mut_positions};
use almide_ir::exit_anf::Written;
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrMatchArm, IrStmt, IrStmtKind};
use almide_lang::types::Ty;

const MAX_LIFTED_NODES: usize = 200_000;

/// Run the lift over every fn of the program (the certified native render;
/// the other render's lowering and its ledgers are unchanged, but for a fn
/// that holds a `guard let` exit nested in a value, #4678, which every render
/// must leave the fn from — [`super::nested_exit::holds_value_exit`]).
pub fn lift_stmt_arm_exits(program: &mut almide_ir::IrProgram) {
    let every = super::owned_tco_slots();
    let user = mut_positions(program);
    let vt = &mut program.var_table;
    let entry = program.functions.iter_mut().map(|f| (None, f));
    let fns = entry.chain(program.modules.iter_mut().flat_map(|m| { let name = m.name; m.functions.iter_mut().map(move |f| (Some(name), f)) }));
    for (module, func) in fns.filter(|(_, f)| every || super::nested_exit::holds_value_exit(&f.body)) {
        LoopRaises.visit_expr_mut(&mut func.body);
        let written = |t: &CallTarget| call_mut_positions(t, module, &user).unwrap_or_else(|| super::lent_positions(t));
        if let Some(body) = lift_tail(&func.body, vt, &written).filter(|b| node_count(b) <= MAX_LIFTED_NODES) {
            func.body = body;
        }
    }
}

struct LoopRaises;

impl IrMutVisitor for LoopRaises {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        match &mut e.kind {
            IrExprKind::Lambda { .. } => return,
            IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => loop_stmts_raise(body),
            _ => {}
        }
        walk_expr_mut(self, e);
    }
}

fn as_raise(e: &IrExpr) -> Option<IrExpr> {
    use almide_lang::types::constructor::TypeConstructorId;
    match &e.kind {
        IrExprKind::ResultErr { .. } => {
            let Ty::Applied(TypeConstructorId::Result, args) = &e.ty else { return None };
            let bang = IrExpr { kind: IrExprKind::Unwrap { expr: Box::new(e.clone()) }, ty: args.first()?.clone(), span: e.span, def_id: None };
            Some(block(vec![IrStmt { kind: IrStmtKind::Expr { expr: bang }, span: e.span }], None, &Ty::Unit, e))
        }
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let mut all = stmts.clone();
            all.push(IrStmt { kind: IrStmtKind::Expr { expr: as_raise(tail)? }, span: tail.span });
            Some(block(all, None, &Ty::Unit, e))
        }
        IrExprKind::If { cond, then, else_ } => {
            let kind = IrExprKind::If { cond: cond.clone(), then: Box::new(as_raise(then)?), else_: Box::new(as_raise(else_)?) };
            Some(IrExpr { kind, ty: Ty::Unit, span: e.span, def_id: None })
        }
        _ => None,
    }
}

fn loop_stmts_raise(stmts: &mut [IrStmt]) {
    for s in stmts {
        let raised = match &mut s.kind {
            IrStmtKind::Guard { cond, else_ } => as_raise(else_).map(|raise| match cond.kind {
                IrExprKind::LitBool { value: false } => raise,
                _ => {
                    let unit = IrExpr { kind: IrExprKind::Unit, ty: Ty::Unit, span: cond.span, def_id: None };
                    let kind = IrExprKind::If { cond: Box::new(cond.clone()), then: Box::new(unit), else_: Box::new(raise) };
                    IrExpr { kind, ty: Ty::Unit, span: cond.span, def_id: None }
                }
            }),
            IrStmtKind::Expr { expr } => {
                loop_spine_raise(expr, false);
                None
            }
            IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => {
                bound_spine_raise(value);
                None
            }
            _ => None,
        };
        if let Some(expr) = raised {
            s.kind = IrStmtKind::Expr { expr };
        }
    }
}

fn bound_spine_raise(e: &mut IrExpr) {
    match &mut e.kind {
        IrExprKind::Block { stmts, expr } => {
            loop_stmts_raise(stmts);
            if let Some(t) = expr.as_deref_mut() {
                bound_spine_raise(t);
            }
        }
        IrExprKind::If { then, else_, .. } => {
            bound_spine_raise(then);
            bound_spine_raise(else_);
        }
        IrExprKind::Match { arms, .. } => arms.iter_mut().for_each(|a| bound_spine_raise(&mut a.body)),
        _ => {}
    }
}

fn loop_spine_raise(e: &mut IrExpr, is_arm: bool) {
    let unit = e.ty == Ty::Unit;
    match &mut e.kind {
        IrExprKind::ResultErr { .. } if is_arm => {
            if let Some(raise) = as_raise(e) {
                *e = raise;
            }
        }
        IrExprKind::Block { stmts, expr } => {
            loop_stmts_raise(stmts);
            if let Some(t) = expr.as_deref_mut() {
                loop_spine_raise(t, false);
            }
        }
        IrExprKind::If { then, else_, .. } if unit => {
            loop_spine_raise(then, true);
            loop_spine_raise(else_, true);
        }
        IrExprKind::Match { arms, .. } if unit => arms.iter_mut().for_each(|a| loop_spine_raise(&mut a.body, true)),
        _ => {}
    }
}

fn node_count(e: &IrExpr) -> usize {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct C(usize);
    impl IrVisitor for C {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 += 1;
            walk_expr(self, e);
        }
    }
    let mut c = C(0);
    c.visit_expr(e);
    c.0
}

fn is_unit_branch(e: &IrExpr) -> bool {
    e.ty == Ty::Unit && matches!(e.kind, IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. })
}

fn spine_leaves_fn(e: &IrExpr, is_arm: bool) -> bool {
    match &e.kind {
        IrExprKind::ResultErr { .. } => is_arm,
        IrExprKind::Block { stmts, expr } => {
            stmts.iter().any(|s| match &s.kind {
                IrStmtKind::Guard { .. } => true,
                IrStmtKind::Expr { expr } => spine_leaves_fn(expr, false),
                _ => false,
            }) || expr.as_deref().is_some_and(|t| spine_leaves_fn(t, false))
        }
        IrExprKind::If { then, else_, .. } => spine_leaves_fn(then, true) || spine_leaves_fn(else_, true),
        IrExprKind::Match { arms, .. } => arms.iter().any(|a| spine_leaves_fn(&a.body, true)),
        IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => body.iter().any(loop_stmt_exits),
        _ => false,
    }
}

fn loop_stmt_exits(s: &IrStmt) -> bool {
    fn spine(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Block { stmts, expr } => stmts.iter().any(loop_stmt_exits) || expr.as_deref().is_some_and(spine),
            IrExprKind::If { then, else_, .. } => spine(then) || spine(else_),
            IrExprKind::Match { arms, .. } => arms.iter().any(|a| spine(&a.body)),
            IrExprKind::ForIn { body, .. } | IrExprKind::While { body, .. } => body.iter().any(loop_stmt_exits),
            _ => false,
        }
    }
    match &s.kind {
        IrStmtKind::Guard { .. } => true,
        IrStmtKind::Expr { expr } => spine(expr),
        _ => false,
    }
}

fn yields_only_ok(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::ResultOk { .. } => true,
        IrExprKind::Block { expr: Some(tail), .. } => yields_only_ok(tail),
        IrExprKind::If { then, else_, .. } => yields_only_ok(then) && yields_only_ok(else_),
        IrExprKind::Match { arms, .. } => arms.iter().any(|_| true) && arms.iter().all(|a| yields_only_ok(&a.body)),
        _ => false,
    }
}

fn raw_ok_value(e: &IrExpr, ty: &Ty) -> Option<IrExpr> {
    let rebuilt = |kind: IrExprKind| IrExpr { kind, ty: ty.clone(), span: e.span, def_id: e.def_id };
    match &e.kind {
        IrExprKind::ResultOk { expr } if e.ty != *ty && expr.ty == *ty => Some((**expr).clone()),
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let tail = raw_ok_value(tail, ty)?;
            Some(rebuilt(IrExprKind::Block { stmts: stmts.clone(), expr: Some(Box::new(tail)) }))
        }
        IrExprKind::If { cond, then, else_ } => {
            let (t, f) = (raw_ok_value(then, ty), raw_ok_value(else_, ty));
            if t.is_none() && f.is_none() {
                return None;
            }
            Some(rebuilt(IrExprKind::If {
                cond: cond.clone(),
                then: Box::new(t.unwrap_or_else(|| (**then).clone())),
                else_: Box::new(f.unwrap_or_else(|| (**else_).clone())),
            }))
        }
        _ => None,
    }
}

fn block(stmts: Vec<IrStmt>, expr: Option<IrExpr>, ty: &Ty, like: &IrExpr) -> IrExpr {
    IrExpr { kind: IrExprKind::Block { stmts, expr: expr.map(Box::new) }, ty: ty.clone(), span: like.span, def_id: None }
}

fn exit_arm(pre: Vec<IrStmt>, guard: &IrStmt, else_: &IrExpr, ty: &Ty, like: &IrExpr) -> IrExpr {
    let as_value = *ty != Ty::Unit
        || else_.ty == Ty::Unit
        || matches!(else_.kind, IrExprKind::ResultErr { .. })
        || yields_only_ok(else_);
    if !as_value {
        let mut stmts = pre;
        stmts.push(guard.clone());
        return block(stmts, None, ty, like);
    }
    let stripped = raw_ok_value(else_, ty);
    let else_ = stripped.as_ref().unwrap_or(else_);
    if pre.is_empty() {
        return else_.clone();
    }
    match &else_.kind {
        IrExprKind::Block { stmts, expr } => {
            let mut all = pre;
            all.extend(stmts.iter().cloned());
            block(all, expr.as_deref().cloned(), ty, like)
        }
        _ => block(pre, Some(else_.clone()), ty, like),
    }
}

fn arm_with_rest(arm: &IrExpr, rest: &[IrStmt], tail: Option<&IrExpr>, ty: &Ty) -> IrExpr {
    if matches!(arm.kind, IrExprKind::ResultErr { .. }) {
        return arm.clone();
    }
    let mut stmts: Vec<IrStmt> = Vec::new();
    match &arm.kind {
        IrExprKind::Block { stmts: own, expr } => {
            for (i, s) in own.iter().enumerate() {
                if let IrStmtKind::Guard { cond, else_ } = &s.kind {
                    if matches!(cond.kind, IrExprKind::LitBool { value: false }) {
                        return exit_arm(own[..i].to_vec(), s, else_, ty, arm);
                    }
                }
            }
            stmts.extend(own.iter().cloned());
            if let Some(t) = expr.as_deref().filter(|t| !matches!(t.kind, IrExprKind::Unit)) {
                stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: t.clone() }, span: t.span });
            }
        }
        IrExprKind::Unit => {}
        _ => stmts.push(IrStmt { kind: IrStmtKind::Expr { expr: arm.clone() }, span: arm.span }),
    }
    stmts.extend(rest.iter().cloned());
    block(stmts, tail.cloned(), ty, arm)
}

fn branch_with_rest(s: &IrExpr, rest: &[IrStmt], tail: Option<&IrExpr>, ty: &Ty) -> IrExpr {
    let kind = match &s.kind {
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: cond.clone(),
            then: Box::new(arm_with_rest(then, rest, tail, ty)),
            else_: Box::new(arm_with_rest(else_, rest, tail, ty)),
        },
        IrExprKind::Match { subject, arms } => IrExprKind::Match {
            subject: subject.clone(),
            arms: arms
                .iter()
                .map(|a| IrMatchArm {
                    pattern: a.pattern.clone(),
                    guard: a.guard.clone(),
                    body: arm_with_rest(&a.body, rest, tail, ty),
                })
                .collect(),
        },
        _ => return arm_with_rest(s, rest, tail, ty),
    };
    IrExpr { kind, ty: ty.clone(), span: s.span, def_id: s.def_id }
}

pub(super) fn bound_branch_exits(value: &IrExpr) -> bool {
    let exits = almide_ir::exit_anf::spine_exits;
    let yields = |a: &IrExpr| !matches!(&a.kind, IrExprKind::Block { expr: None, .. });
    match &value.kind {
        IrExprKind::If { then, else_, .. } => (exits(then) || exits(else_)) && yields(then) && yields(else_),
        IrExprKind::Match { arms, .. } => {
            arms.iter().any(|a| exits(&a.body)) && arms.iter().all(|a| yields(&a.body))
        }
        _ => false,
    }
}

fn bound_arm_with_rest(arm: &IrExpr, bind: &IrStmt, rest: &[IrStmt], tail: Option<&IrExpr>, ty: &Ty) -> Option<IrExpr> {
    let IrStmtKind::Bind { var, mutability, ty: bound_ty, .. } = &bind.kind else { return None };
    if let IrExprKind::Block { stmts: own, .. } = &arm.kind {
        let exit = own.iter().position(|s| {
            matches!(&s.kind, IrStmtKind::Guard { cond, .. } if matches!(cond.kind, IrExprKind::LitBool { value: false }))
        });
        if let Some(i) = exit {
            let IrStmtKind::Guard { else_, .. } = &own[i].kind else { return None };
            return Some(exit_arm(own[..i].to_vec(), &own[i], else_, ty, arm));
        }
    }
    let (mut stmts, value) = match &arm.kind {
        IrExprKind::Block { stmts: own, expr } => (own.clone(), expr.as_deref()?.clone()),
        _ => (Vec::new(), arm.clone()),
    };
    let kind = IrStmtKind::Bind { var: *var, mutability: *mutability, ty: bound_ty.clone(), value };
    stmts.push(IrStmt { kind, span: bind.span });
    stmts.extend(rest.iter().cloned());
    Some(block(stmts, tail.cloned(), ty, arm))
}

pub(super) fn bound_branch_with_rest(value: &IrExpr, bind: &IrStmt, rest: &[IrStmt], tail: Option<&IrExpr>, ty: &Ty) -> Option<IrExpr> {
    let kind = match &value.kind {
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: cond.clone(),
            then: Box::new(bound_arm_with_rest(then, bind, rest, tail, ty)?),
            else_: Box::new(bound_arm_with_rest(else_, bind, rest, tail, ty)?),
        },
        IrExprKind::Match { subject, arms } => IrExprKind::Match {
            subject: subject.clone(),
            arms: arms
                .iter()
                .map(|a| {
                    let body = bound_arm_with_rest(&a.body, bind, rest, tail, ty)?;
                    Some(IrMatchArm { pattern: a.pattern.clone(), guard: a.guard.clone(), body })
                })
                .collect::<Option<Vec<_>>>()?,
        },
        _ => return None,
    };
    Some(IrExpr { kind, ty: ty.clone(), span: value.span, def_id: value.def_id })
}

fn lift_tail(e: &IrExpr, vt: &mut almide_ir::VarTable, written: Written) -> Option<IrExpr> {
    let rebuilt = |kind: IrExprKind| IrExpr { kind, ty: e.ty.clone(), span: e.span, def_id: e.def_id };
    match &e.kind {
        IrExprKind::Block { stmts, expr } => {
            let exiting = stmts.iter().position(|s| match &s.kind {
                IrStmtKind::Expr { expr } => is_unit_branch(expr) && spine_leaves_fn(expr, false),
                IrStmtKind::Bind { value, .. } => bound_branch_exits(value),
                _ => false,
            });
            let upto = exiting.unwrap_or(stmts.len());
            let hoist_tail = if exiting.is_none() { expr.as_deref() } else { None };
            if let Some((mut hoisted, new_tail)) = super::nested_exit::hoist_nested_exit(&stmts[..upto], hoist_tail, vt, written) {
                hoisted.extend(stmts[upto..].iter().cloned());
                let tail = if exiting.is_none() { new_tail } else { expr.as_deref().cloned() };
                let b = rebuilt(IrExprKind::Block { stmts: hoisted, expr: tail.map(Box::new) });
                return Some(lift_tail(&b, vt, written).unwrap_or(b));
            }
            if let Some(i) = exiting {
                let (rest, tail) = (&stmts[i + 1..], expr.as_deref());
                let lifted = match &stmts[i].kind {
                    IrStmtKind::Expr { expr: s } => branch_with_rest(s, rest, tail, &e.ty),
                    IrStmtKind::Bind { value, .. } => bound_branch_with_rest(value, &stmts[i], rest, tail, &e.ty)?,
                    _ => return None,
                };
                let lifted = lift_tail(&lifted, vt, written).unwrap_or(lifted);
                return Some(rebuilt(IrExprKind::Block { stmts: stmts[..i].to_vec(), expr: Some(Box::new(lifted)) }));
            }
            let tail = lift_tail(expr.as_deref()?, vt, written)?;
            Some(rebuilt(IrExprKind::Block { stmts: stmts.clone(), expr: Some(Box::new(tail)) }))
        }
        IrExprKind::If { cond, then, else_ } => {
            let (t, f) = (lift_tail(then, vt, written), lift_tail(else_, vt, written));
            if t.is_none() && f.is_none() {
                return None;
            }
            Some(rebuilt(IrExprKind::If {
                cond: cond.clone(),
                then: Box::new(t.unwrap_or_else(|| (**then).clone())),
                else_: Box::new(f.unwrap_or_else(|| (**else_).clone())),
            }))
        }
        IrExprKind::Match { subject, arms } => {
            let bodies: Vec<Option<IrExpr>> = arms.iter().map(|a| lift_tail(&a.body, vt, written)).collect();
            if bodies.iter().all(Option::is_none) {
                return None;
            }
            let arms = arms
                .iter()
                .zip(bodies)
                .map(|(a, b)| IrMatchArm { pattern: a.pattern.clone(), guard: a.guard.clone(), body: b.unwrap_or_else(|| a.body.clone()) })
                .collect();
            Some(rebuilt(IrExprKind::Match { subject: subject.clone(), arms }))
        }
        _ => None,
    }
}
