use std::collections::HashSet;

use almide_ir::*;

pub(super) fn eliminate_dead_code(program: &mut IrProgram) {
    for f in &mut program.functions {
        let mutated = mutation_targets(&f.body);
        dce_expr(&mut f.body, &program.var_table, &mutated);
    }
    for tl in &mut program.top_lets {
        let mutated = mutation_targets(&tl.value);
        dce_expr(&mut tl.value, &program.var_table, &mutated);
    }
    for m in &mut program.modules {
        for f in &mut m.functions {
            let mutated = mutation_targets(&f.body);
            dce_expr(&mut f.body, &m.var_table, &mutated);
        }
        for tl in &mut m.top_lets {
            let mutated = mutation_targets(&tl.value);
            dce_expr(&mut tl.value, &m.var_table, &mutated);
        }
    }
}

fn mutation_targets(body: &IrExpr) -> HashSet<u32> {
    let mut out = HashSet::new();
    collect_assigned_vars(body, &mut out);
    out
}

fn dce_expr(expr: &mut IrExpr, var_table: &VarTable, mutated: &HashSet<u32>) {
    match &mut expr.kind {
        IrExprKind::Block { stmts, expr: tail } => {
            for s in stmts.iter_mut() { dce_stmt(s, var_table, mutated); }
            dce_stmts_keeping(stmts, var_table, mutated);
            if let Some(t) = tail { dce_expr(t, var_table, mutated); }
        }
        IrExprKind::If { cond, then, else_ } => {
            dce_expr(cond, var_table, mutated);
            dce_expr(then, var_table, mutated);
            dce_expr(else_, var_table, mutated);
        }
        IrExprKind::Match { subject, arms } => {
            dce_expr(subject, var_table, mutated);
            for a in arms { dce_expr(&mut a.body, var_table, mutated); }
        }
        IrExprKind::Lambda { body, .. } => dce_expr(body, var_table, mutated),
        IrExprKind::ForIn { body, .. } => {
            for s in body.iter_mut() { dce_stmt(s, var_table, mutated); }
            dce_stmts_keeping(body, var_table, mutated);
        }
        IrExprKind::While { body, .. } => {
            for s in body.iter_mut() { dce_stmt(s, var_table, mutated); }
            dce_stmts_keeping(body, var_table, mutated);
        }
        _ => {}
    }
}

fn dce_stmt(stmt: &mut IrStmt, var_table: &VarTable, mutated: &HashSet<u32>) {
    match &mut stmt.kind {
        IrStmtKind::Bind { value, .. } => dce_expr(value, var_table, mutated),
        IrStmtKind::Expr { expr } => dce_expr(expr, var_table, mutated),
        IrStmtKind::Guard { cond, else_ } => {
            dce_expr(cond, var_table, mutated);
            dce_expr(else_, var_table, mutated);
        }
        _ => {}
    }
}

#[cfg(test)]
pub(crate) fn dce_stmts(stmts: &mut Vec<IrStmt>, var_table: &VarTable) {
    let mut mutated = HashSet::new();
    for stmt in stmts.iter() {
        if let IrStmtKind::Bind { value, .. } = &stmt.kind {
            collect_assigned_vars(value, &mut mutated);
        }
        if let IrStmtKind::Expr { expr } = &stmt.kind {
            collect_assigned_vars(expr, &mut mutated);
        }
        match &stmt.kind {
            IrStmtKind::Assign { var, .. }
            | IrStmtKind::IndexAssign { target: var, .. }
            | IrStmtKind::MapInsert { target: var, .. }
            | IrStmtKind::FieldAssign { target: var, .. }
            | IrStmtKind::ListSwap { target: var, .. }
            | IrStmtKind::ListReverse { target: var, .. }
            | IrStmtKind::ListRotateLeft { target: var, .. } => { mutated.insert(var.0); }
            IrStmtKind::ListCopySlice { dst, .. } => { mutated.insert(dst.0); }
            _ => {}
        }
    }
    dce_stmts_keeping(stmts, var_table, &mutated);
}

fn dce_stmts_keeping(stmts: &mut Vec<IrStmt>, var_table: &VarTable, mutated: &HashSet<u32>) {
    stmts.retain(|stmt| {
        match &stmt.kind {
            IrStmtKind::Bind { var, value, .. } => {
                if var_table.use_count(*var) == 0
                    && !mutated.contains(&var.0)
                    && is_pure(value)
                    && !contains_call(value)
                {
                    return false;
                }
                true
            }
            IrStmtKind::Expr { .. } => true,
            _ => true,
        }
    });
}

fn contains_call(expr: &IrExpr) -> bool {
    match &expr.kind {
        IrExprKind::Call { .. } | IrExprKind::TailCall { .. } => true,
        IrExprKind::Block { stmts, expr: tail } => {
            stmts.iter().any(|s| match &s.kind {
                IrStmtKind::Bind { value, .. } => contains_call(value),
                IrStmtKind::Expr { expr } => contains_call(expr),
                _ => false,
            }) || tail.as_ref().map_or(false, |e| contains_call(e))
        }
        IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } | IrExprKind::Try { expr }
        | IrExprKind::Unwrap { expr } => contains_call(expr),
        IrExprKind::If { cond, then, else_ } => {
            contains_call(cond) || contains_call(then) || contains_call(else_)
        }
        _ => false,
    }
}

fn is_pure(expr: &IrExpr) -> bool {
    match &expr.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::OptionNone | IrExprKind::EmptyMap => true,

        IrExprKind::Var { .. } => true,

        IrExprKind::BinOp { left, right, .. } => is_pure(left) && is_pure(right),
        IrExprKind::UnOp { operand, .. } => is_pure(operand),

        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => {
            elements.iter().all(is_pure)
        }
        IrExprKind::Record { fields, .. } => fields.iter().all(|(_, v)| is_pure(v)),
        IrExprKind::Range { start, end, .. } => is_pure(start) && is_pure(end),

        IrExprKind::ResultOk { expr } | IrExprKind::ResultErr { expr }
        | IrExprKind::OptionSome { expr } => is_pure(expr),

        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => is_pure(object),

        IrExprKind::Lambda { .. } => true,

        IrExprKind::StringInterp { parts } => {
            parts.iter().all(|p| match p {
                IrStringPart::Lit { .. } => true,
                IrStringPart::Expr { expr } => is_pure(expr),
            })
        }

        _ => false,
    }
}
