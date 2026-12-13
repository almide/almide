fn guard_else_ends_its_path(else_: &IrExpr) -> bool {
    let raise = |e: &IrExpr| matches!(e.kind, IrExprKind::ResultErr { .. });
    raise(else_)
        || matches!(&else_.kind, IrExprKind::Unwrap { expr } if raise(expr))
        || loop_exit_else(else_.clone()).is_some()
        || almide_ir::diverge::diverges(else_)
}

#[derive(Clone, Copy)]
struct GuardPos {
    stmt: bool,
    ret: bool,
    falls_to: Option<VarId>,
}

const RET_POS: GuardPos = GuardPos { stmt: false, ret: true, falls_to: None };
const VALUE_POS: GuardPos = GuardPos { stmt: false, ret: false, falls_to: None };
const STMT_POS: GuardPos = GuardPos { stmt: true, ret: false, falls_to: None };

impl GuardPos {
    fn restructures(self, else_: &IrExpr) -> bool {
        self.ret
            || guard_else_ends_its_path(else_)
            || matches!(else_.kind, IrExprKind::Var { id } if self.falls_to == Some(id))
    }
}

fn map_stmt_positions(
    stmts: Vec<almide_ir::IrStmt>,
    last: GuardPos,
    f: &mut impl FnMut(IrExpr, GuardPos) -> IrExpr,
) -> Vec<almide_ir::IrStmt> {
    let n = stmts.len();
    stmts
        .into_iter()
        .enumerate()
        .map(|(i, s)| match s.kind {
            IrStmtKind::Expr { expr } => {
                let at = if i + 1 == n { last } else { STMT_POS };
                almide_ir::IrStmt { kind: IrStmtKind::Expr { expr: f(expr, at) }, span: s.span }
            }
            _ => s.map_exprs(&mut |c| f(c, VALUE_POS)),
        })
        .collect()
}

fn map_guard_positions(e: IrExpr, at: GuardPos, f: &mut impl FnMut(IrExpr, GuardPos) -> IrExpr) -> IrExpr {
    let IrExpr { kind, ty, span, def_id } = e;
    let kind = match kind {
        IrExprKind::Block { stmts, expr } => {
            let last = match expr.as_deref().map(|t| &t.kind) {
                None => at,
                Some(IrExprKind::Var { id }) if !at.stmt => GuardPos { stmt: true, ret: false, falls_to: Some(*id) },
                Some(_) => STMT_POS,
            };
            let stmts = map_stmt_positions(stmts, last, f);
            IrExprKind::Block { stmts, expr: expr.map(|t| Box::new(f(*t, at))) }
        }
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: Box::new(f(*cond, VALUE_POS)),
            then: Box::new(f(*then, at)),
            else_: Box::new(f(*else_, at)),
        },
        IrExprKind::Match { subject, arms } => IrExprKind::Match {
            subject: Box::new(f(*subject, VALUE_POS)),
            arms: arms
                .into_iter()
                .map(|a| almide_ir::IrMatchArm {
                    pattern: a.pattern,
                    guard: a.guard.map(|g| f(g, VALUE_POS)),
                    body: f(a.body, at),
                })
                .collect(),
        },
        IrExprKind::ForIn { var, var_tuple, iterable, body } => IrExprKind::ForIn {
            var,
            var_tuple,
            iterable: Box::new(f(*iterable, VALUE_POS)),
            body: map_stmt_positions(body, STMT_POS, f),
        },
        IrExprKind::While { cond, body } => {
            IrExprKind::While { cond: Box::new(f(*cond, VALUE_POS)), body: map_stmt_positions(body, STMT_POS, f) }
        }
        IrExprKind::Lambda { params, body, lambda_id } => {
            IrExprKind::Lambda { params, body: Box::new(f(*body, RET_POS)), lambda_id }
        }
        other => {
            return IrExpr { kind: other, ty, span, def_id }.map_children(&mut |c| f(c, VALUE_POS));
        }
    };
    IrExpr { kind, ty, span, def_id }
}
