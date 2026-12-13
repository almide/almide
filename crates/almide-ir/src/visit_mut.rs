use super::*;

/// Mutable visitor for IR trees.
///
/// Override `visit_expr_mut` / `visit_stmt_mut` / `visit_pattern_mut` to add
/// custom logic. Call the corresponding `walk_*_mut` function to recurse.
pub trait IrMutVisitor: Sized {
    fn visit_expr_mut(&mut self, expr: &mut IrExpr) { walk_expr_mut(self, expr); }
    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) { walk_stmt_mut(self, stmt); }
    fn visit_pattern_mut(&mut self, pat: &mut IrPattern) { walk_pattern_mut(self, pat); }
}

/// Walk into all child expressions/statements/patterns of an expression.
///
/// Mirrors [`crate::visit::walk_expr`] arm for arm: grouped by CHILD SHAPE
/// (no children / one / two / three / sequence / name-tagged / bespoke),
/// exhaustive with no wildcard so a new `IrExprKind` variant fails to
/// compile here until its shape is declared.
pub fn walk_expr_mut<V: IrMutVisitor>(v: &mut V, expr: &mut IrExpr) {
    match &mut expr.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::Var { .. }
        | IrExprKind::FnRef { .. } | IrExprKind::EmptyMap | IrExprKind::OptionNone
        | IrExprKind::Break | IrExprKind::Continue | IrExprKind::Hole
        | IrExprKind::Todo { .. } | IrExprKind::RenderedCall { .. }
        | IrExprKind::EnvLoad { .. } | IrExprKind::ClosureCreate { .. } => {}

        IrExprKind::UnOp { operand: e, .. } | IrExprKind::Lambda { body: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
        | IrExprKind::OptionalChain { expr: e, .. }
        | IrExprKind::ResultOk { expr: e } | IrExprKind::ResultErr { expr: e }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::Try { expr: e }
        | IrExprKind::Unwrap { expr: e } | IrExprKind::ToOption { expr: e }
        | IrExprKind::Clone { expr: e } | IrExprKind::Deref { expr: e }
        | IrExprKind::Borrow { expr: e, .. } | IrExprKind::BoxNew { expr: e }
        | IrExprKind::RcWrap { expr: e, .. } | IrExprKind::ToVec { expr: e } => {
            v.visit_expr_mut(e);
        }

        IrExprKind::BinOp { left: a, right: b, .. }
        | IrExprKind::Range { start: a, end: b, .. }
        | IrExprKind::IndexAccess { object: a, index: b }
        | IrExprKind::MapAccess { object: a, key: b }
        | IrExprKind::UnwrapOr { expr: a, fallback: b } => {
            v.visit_expr_mut(a);
            v.visit_expr_mut(b);
        }

        IrExprKind::If { cond, then, else_ } => {
            v.visit_expr_mut(cond);
            v.visit_expr_mut(then);
            v.visit_expr_mut(else_);
        }

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs }
        | IrExprKind::Fan { exprs: xs } | IrExprKind::RuntimeCall { args: xs, .. }
        | IrExprKind::RustMacro { args: xs, .. } => walk_expr_mut_each(v, xs),

        IrExprKind::Record { fields, .. } | IrExprKind::InlineRust { args: fields, .. } => {
            walk_expr_mut_fields(v, fields)
        }
        IrExprKind::SpreadRecord { base, fields } => {
            v.visit_expr_mut(base);
            walk_expr_mut_fields(v, fields);
        }

        IrExprKind::Match { subject, arms } => walk_expr_mut_match(v, subject, arms),
        IrExprKind::Block { stmts, expr } => walk_expr_mut_block(v, stmts, expr.as_deref_mut()),
        IrExprKind::ForIn { iterable: lead, body, .. }
        | IrExprKind::While { cond: lead, body } => walk_expr_mut_loop_body(v, lead, body),
        IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => {
            walk_expr_mut_call(v, target, args)
        }
        IrExprKind::MapLiteral { entries } => walk_expr_mut_map_entries(v, entries),
        IrExprKind::StringInterp { parts } => walk_expr_mut_string_interp(v, parts),
        IrExprKind::IterChain { source, steps, collector, .. } => {
            walk_expr_mut_iter_chain(v, source, steps, collector)
        }
    }
}

fn walk_expr_mut_each<V: IrMutVisitor>(v: &mut V, exprs: &mut [IrExpr]) {
    for e in exprs { v.visit_expr_mut(e); }
}

fn walk_expr_mut_block<V: IrMutVisitor>(v: &mut V, stmts: &mut [IrStmt], tail: Option<&mut IrExpr>) {
    for s in stmts { v.visit_stmt_mut(s); }
    if let Some(e) = tail { v.visit_expr_mut(e); }
}

fn walk_expr_mut_map_entries<V: IrMutVisitor>(v: &mut V, entries: &mut [(IrExpr, IrExpr)]) {
    for (k, val) in entries { v.visit_expr_mut(k); v.visit_expr_mut(val); }
}

fn walk_expr_mut_match<V: IrMutVisitor>(v: &mut V, subject: &mut IrExpr, arms: &mut [IrMatchArm]) {
    v.visit_expr_mut(subject);
    for arm in arms {
        v.visit_pattern_mut(&mut arm.pattern);
        if let Some(g) = &mut arm.guard { v.visit_expr_mut(g); }
        v.visit_expr_mut(&mut arm.body);
    }
}

fn walk_expr_mut_call<V: IrMutVisitor>(v: &mut V, target: &mut CallTarget, args: &mut [IrExpr]) {
    match target {
        CallTarget::Method { object, .. } => v.visit_expr_mut(object),
        CallTarget::Computed { callee } => v.visit_expr_mut(callee),
        _ => {}
    }
    for a in args { v.visit_expr_mut(a); }
}

fn walk_expr_mut_iter_chain<V: IrMutVisitor>(
    v: &mut V,
    source: &mut IrExpr,
    steps: &mut [IterStep],
    collector: &mut IterCollector,
) {
    v.visit_expr_mut(source);
    for step in steps {
        match step {
            IterStep::Map { lambda } | IterStep::Filter { lambda }
            | IterStep::FlatMap { lambda } | IterStep::FilterMap { lambda } => {
                v.visit_expr_mut(lambda);
            }
            IterStep::Take { n } => v.visit_expr_mut(n),
            IterStep::Enumerate => {}
        }
    }
    match collector {
        IterCollector::Collect | IterCollector::Sum { .. } | IterCollector::Len => {}
        IterCollector::Fold { init, lambda } => { v.visit_expr_mut(init); v.visit_expr_mut(lambda); }
        IterCollector::Any { lambda } | IterCollector::All { lambda }
        | IterCollector::Find { lambda } | IterCollector::Count { lambda }
        | IterCollector::FindIndex { lambda } | IterCollector::FindMap { lambda } => {
            v.visit_expr_mut(lambda);
        }
    }
}

fn walk_expr_mut_loop_body<V: IrMutVisitor>(v: &mut V, lead: &mut IrExpr, body: &mut [IrStmt]) {
    v.visit_expr_mut(lead);
    for s in body { v.visit_stmt_mut(s); }
}

fn walk_expr_mut_fields<V: IrMutVisitor>(v: &mut V, fields: &mut [(Sym, IrExpr)]) {
    for (_, val) in fields { v.visit_expr_mut(val); }
}

fn walk_expr_mut_string_interp<V: IrMutVisitor>(v: &mut V, parts: &mut [IrStringPart]) {
    for p in parts {
        if let IrStringPart::Expr { expr } = p { v.visit_expr_mut(expr); }
    }
}

/// Walk into all child expressions/patterns of a statement.
pub fn walk_stmt_mut<V: IrMutVisitor>(v: &mut V, stmt: &mut IrStmt) {
    match &mut stmt.kind {
        IrStmtKind::Bind { value, .. } => {
            v.visit_expr_mut(value);
        }
        IrStmtKind::BindDestructure { pattern, value } => {
            v.visit_pattern_mut(pattern);
            v.visit_expr_mut(value);
        }
        IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. } => {
            v.visit_expr_mut(value);
        }
        IrStmtKind::IndexAssign { index, value, .. } => {
            v.visit_expr_mut(index);
            v.visit_expr_mut(value);
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            v.visit_expr_mut(key);
            v.visit_expr_mut(value);
        }
        IrStmtKind::Guard { cond, else_ } => {
            v.visit_expr_mut(cond);
            v.visit_expr_mut(else_);
        }
        IrStmtKind::ListSwap { a, b, .. } => {
            v.visit_expr_mut(a);
            v.visit_expr_mut(b);
        }
        IrStmtKind::ListReverse { end, .. } | IrStmtKind::ListRotateLeft { end, .. } => {
            v.visit_expr_mut(end);
        }
        IrStmtKind::ListCopySlice { len, .. } => {
            v.visit_expr_mut(len);
        }
        IrStmtKind::Expr { expr } => {
            v.visit_expr_mut(expr);
        }
        IrStmtKind::Comment { .. } | IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => {}
    }
}

/// Walk into all child patterns of a pattern.
pub fn walk_pattern_mut<V: IrMutVisitor>(v: &mut V, pat: &mut IrPattern) {
    match pat {
        IrPattern::Wildcard | IrPattern::Bind { .. } | IrPattern::None => {}
        IrPattern::Literal { expr } => v.visit_expr_mut(expr),
        IrPattern::Constructor { args, .. } => {
            for a in args { v.visit_pattern_mut(a); }
        }
        IrPattern::RecordPattern { fields, .. } => {
            for f in fields {
                if let Some(p) = &mut f.pattern { v.visit_pattern_mut(p); }
            }
        }
        IrPattern::Tuple { elements } => {
            for e in elements { v.visit_pattern_mut(e); }
        }
        IrPattern::List { elements, rest } => {
            for e in elements { v.visit_pattern_mut(e); }
            if let Some(r) = rest { v.visit_pattern_mut(r); }
        }
        IrPattern::As { inner, .. } => v.visit_pattern_mut(inner),
        IrPattern::Some { inner } | IrPattern::Ok { inner } | IrPattern::Err { inner } => {
            v.visit_pattern_mut(inner);
        }
    }
}
