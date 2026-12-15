fn call_target_key(target: &CallTarget) -> Option<Sym> {
    match target {
        CallTarget::Module { module, func, .. } => {
            Some(almide_base::intern::sym(&format!("{}.{}", module, func)))
        }
        CallTarget::Named { name } => Some(*name),
        CallTarget::Method { .. } | CallTarget::Computed { .. } => None,
    }
}

fn call_target_is_pure(target: &CallTarget, pure_fns: &HashSet<Sym>) -> bool {
    call_target_key(target).is_some_and(|key| pure_fns.contains(&key))
}

fn binop_may_trap(op: BinOp, right: &IrExpr) -> bool {
    almide_ir::speculation::binop_may_trap(op, right)
}

fn is_pure(expr: &IrExpr, pure_fns: &HashSet<Sym>) -> bool {
    let pure = |e: &IrExpr| is_pure(e, pure_fns);
    match &expr.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::OptionNone
        | IrExprKind::Var { .. } | IrExprKind::FnRef { .. } | IrExprKind::Hole
        | IrExprKind::Break | IrExprKind::Continue | IrExprKind::EmptyMap => true,

        IrExprKind::Call { target, args, .. } => {
            call_target_is_pure(target, pure_fns) && args.iter().all(pure)
        }
        IrExprKind::RustMacro { .. } | IrExprKind::RenderedCall { .. } => false,

        IrExprKind::UnOp { operand: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
        | IrExprKind::ResultErr { expr: e } | IrExprKind::Clone { expr: e }
        | IrExprKind::Deref { expr: e } | IrExprKind::Borrow { expr: e, .. }
        | IrExprKind::BoxNew { expr: e } | IrExprKind::ToVec { expr: e } => pure(e),

        IrExprKind::BinOp { op, left: a, right: b } => {
            !binop_may_trap(*op, b) && pure(a) && pure(b)
        }
        IrExprKind::UnwrapOr { expr: a, fallback: b }
        | IrExprKind::Range { start: a, end: b, .. } => pure(a) && pure(b),

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs } => {
            xs.iter().all(pure)
        }

        IrExprKind::Record { fields, .. } => fields.iter().all(|(_, v)| pure(v)),
        IrExprKind::SpreadRecord { base, fields } => {
            pure(base) && fields.iter().all(|(_, v)| pure(v))
        }

        IrExprKind::MapLiteral { entries } => {
            entries.iter().all(|(k, v)| pure(k) && pure(v))
        }
        IrExprKind::StringInterp { parts } => parts.iter().all(|p| match p {
            IrStringPart::Expr { expr } => pure(expr),
            IrStringPart::Lit { .. } => true,
        }),

        IrExprKind::If { .. } | IrExprKind::Match { .. }
        | IrExprKind::Block { .. } | IrExprKind::Fan { .. }
        | IrExprKind::ForIn { .. } | IrExprKind::While { .. }
        | IrExprKind::TailCall { .. } | IrExprKind::RuntimeCall { .. }
        | IrExprKind::Lambda { .. } | IrExprKind::Try { .. }
        | IrExprKind::Unwrap { .. } | IrExprKind::ToOption { .. }
        | IrExprKind::OptionalChain { .. }
        | IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }
        | IrExprKind::RcWrap { .. } | IrExprKind::InlineRust { .. }
        | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
        | IrExprKind::IterChain { .. } | IrExprKind::Todo { .. } => false,
    }
}

fn refs_are_outside_loop(expr: &IrExpr, loop_defined: &HashSet<VarId>) -> bool {
    let outside = |e: &IrExpr| refs_are_outside_loop(e, loop_defined);
    match &expr.kind {
        IrExprKind::Var { id } => !loop_defined.contains(id),

        IrExprKind::UnOp { operand: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
        | IrExprKind::OptionalChain { expr: e, .. }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
        | IrExprKind::ResultErr { expr: e } | IrExprKind::Try { expr: e }
        | IrExprKind::Unwrap { expr: e } | IrExprKind::ToOption { expr: e }
        | IrExprKind::Clone { expr: e } | IrExprKind::Deref { expr: e }
        | IrExprKind::Borrow { expr: e, .. } | IrExprKind::BoxNew { expr: e }
        | IrExprKind::ToVec { expr: e } => outside(e),

        IrExprKind::BinOp { left: a, right: b, .. }
        | IrExprKind::UnwrapOr { expr: a, fallback: b }
        | IrExprKind::IndexAccess { object: a, index: b }
        | IrExprKind::MapAccess { object: a, key: b }
        | IrExprKind::Range { start: a, end: b, .. } => outside(a) && outside(b),

        IrExprKind::If { cond, then, else_ } => {
            outside(cond) && outside(then) && outside(else_)
        }

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs } => {
            xs.iter().all(outside)
        }

        IrExprKind::Record { fields, .. } => fields.iter().all(|(_, v)| outside(v)),
        IrExprKind::SpreadRecord { base, fields } => {
            outside(base) && fields.iter().all(|(_, v)| outside(v))
        }

        IrExprKind::Call { .. } | IrExprKind::Block { .. } | IrExprKind::MapLiteral { .. }
        | IrExprKind::StringInterp { .. } | IrExprKind::Match { .. }
        | IrExprKind::Lambda { .. } => refs_are_outside_loop_nested(expr, loop_defined),

        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::FnRef { .. } | IrExprKind::Fan { .. }
        | IrExprKind::ForIn { .. } | IrExprKind::While { .. }
        | IrExprKind::Break | IrExprKind::Continue | IrExprKind::TailCall { .. }
        | IrExprKind::RuntimeCall { .. } | IrExprKind::EmptyMap
        | IrExprKind::OptionNone
        | IrExprKind::RcWrap { .. } | IrExprKind::RustMacro { .. }
        | IrExprKind::RenderedCall { .. } | IrExprKind::InlineRust { .. }
        | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
        | IrExprKind::IterChain { .. } | IrExprKind::Hole
        | IrExprKind::Todo { .. } => true,
    }
}

fn refs_are_outside_loop_nested(expr: &IrExpr, loop_defined: &HashSet<VarId>) -> bool {
    let outside = |e: &IrExpr| refs_are_outside_loop(e, loop_defined);
    match &expr.kind {
        IrExprKind::Call { target, args, .. } => {
            let target_ok = match target {
                CallTarget::Method { object, .. } => outside(object),
                CallTarget::Computed { callee } => outside(callee),
                CallTarget::Named { .. } | CallTarget::Module { .. } => true,
            };
            target_ok && args.iter().all(outside)
        }
        IrExprKind::Block { stmts, expr } => {
            stmts.iter().all(|s| refs_are_outside_loop_stmt(s, loop_defined))
                && expr.as_ref().is_none_or(|e| outside(e))
        }
        IrExprKind::MapLiteral { entries } => {
            entries.iter().all(|(k, v)| outside(k) && outside(v))
        }
        IrExprKind::StringInterp { parts } => parts.iter().all(|p| match p {
            IrStringPart::Expr { expr } => outside(expr),
            IrStringPart::Lit { .. } => true,
        }),
        IrExprKind::Match { subject, arms } => {
            outside(subject)
                && arms.iter().all(|a| {
                    a.guard.as_ref().is_none_or(|g| outside(g)) && outside(&a.body)
                })
        }
        IrExprKind::Lambda { body, params, .. } => {
            let mut extended = loop_defined.clone();
            for (v, _) in params {
                extended.remove(v);
            }
            refs_are_outside_loop(body, &extended)
        }
        _ => unreachable!("dispatched by refs_are_outside_loop's own arm list"),
    }
}

fn refs_are_outside_loop_stmt(stmt: &IrStmt, loop_defined: &HashSet<VarId>) -> bool {
    match &stmt.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. }
        | IrStmtKind::Assign { value, .. } | IrStmtKind::FieldAssign { value, .. } => {
            refs_are_outside_loop(value, loop_defined)
        }
        IrStmtKind::IndexAssign { index, value, .. } => {
            refs_are_outside_loop(index, loop_defined) && refs_are_outside_loop(value, loop_defined)
        }
        IrStmtKind::MapInsert { key, value, .. } => {
            refs_are_outside_loop(key, loop_defined) && refs_are_outside_loop(value, loop_defined)
        }
        IrStmtKind::ListSwap { a, b, .. } => {
            refs_are_outside_loop(a, loop_defined) && refs_are_outside_loop(b, loop_defined)
        }
        IrStmtKind::ListReverse { end, .. } | IrStmtKind::ListRotateLeft { end, .. } => {
            refs_are_outside_loop(end, loop_defined)
        }
        IrStmtKind::ListCopySlice { len, .. } => {
            refs_are_outside_loop(len, loop_defined)
        }
        IrStmtKind::Guard { cond, else_ } => {
            refs_are_outside_loop(cond, loop_defined) && refs_are_outside_loop(else_, loop_defined)
        }
        IrStmtKind::Expr { expr } => refs_are_outside_loop(expr, loop_defined),
        IrStmtKind::RcInc { var } | IrStmtKind::RcDec { var } => !loop_defined.contains(var),
        IrStmtKind::Comment { .. } => true,
    }
}

fn has_mut_in_inline_rust(attrs: &[almide_lang::ast::Attribute]) -> bool {
    attrs.iter().any(|a| {
        a.name.as_str() == "inline_rust"
            && a.args.first().map_or(false, |arg| {
                matches!(&arg.value, almide_lang::ast::AttrValue::String { value } if value.contains("&mut "))
            })
    })
}

fn mutable_globals(program: &IrProgram) -> HashSet<VarId> {
    program
        .top_lets
        .iter()
        .chain(program.modules.iter().flat_map(|m| m.top_lets.iter()))
        .filter(|t| t.mutable || program.var_table.get(t.var).mutability == Mutability::Var)
        .map(|t| t.var)
        .collect()
}

fn analyze_pure_functions(program: &IrProgram, mutable_globals: &HashSet<VarId>) -> HashSet<Sym> {
    let fn_bodies: Vec<(Sym, &IrExpr)> = program
        .functions
        .iter()
        .chain(program.modules.iter().flat_map(|m| m.functions.iter()))
        .filter(|f| f.extern_attrs.is_empty())
        .map(|f| (f.name, &f.body))
        .collect();

    let mut pure_set: HashSet<Sym> = fn_bodies.iter().map(|(name, _)| *name).collect();
    let mut callers: HashMap<Sym, Vec<usize>> = HashMap::new();
    let mut worklist: Vec<Sym> = Vec::new();

    for (i, &(name, body)) in fn_bodies.iter().enumerate() {
        let (pure, callees) = PurityQuery::judge(body, &pure_set, mutable_globals);
        if pure {
            for callee in callees {
                callers.entry(callee).or_default().push(i);
            }
        } else if pure_set.remove(&name) {
            worklist.push(name);
        }
    }

    while let Some(removed) = worklist.pop() {
        let Some(dependents) = callers.get(&removed) else { continue };
        for &i in dependents {
            let (name, body) = fn_bodies[i];
            if !pure_set.contains(&name) {
                continue;
            }
            if !PurityQuery::judge(body, &pure_set, mutable_globals).0 && pure_set.remove(&name) {
                worklist.push(name);
            }
        }
    }

    pure_set
}

struct PurityQuery<'a> {
    pure_fns: &'a HashSet<Sym>,
    mutable_globals: &'a HashSet<VarId>,
    callees: HashSet<Sym>,
}

impl PurityQuery<'_> {
    fn judge(body: &IrExpr, pure_fns: &HashSet<Sym>, mutable_globals: &HashSet<VarId>) -> (bool, HashSet<Sym>) {
        let mut q = PurityQuery { pure_fns, mutable_globals, callees: HashSet::new() };
        let pure = q.expr(body);
        (pure, q.callees)
    }

    fn call(&mut self, target: &CallTarget) -> bool {
        let Some(key) = call_target_key(target) else { return false };
        self.callees.insert(key);
        self.pure_fns.contains(&key)
    }

    fn expr(&mut self, expr: &IrExpr) -> bool {
        match &expr.kind {
            IrExprKind::Var { id } => !self.mutable_globals.contains(id),
            IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
            | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::OptionNone
            | IrExprKind::FnRef { .. } | IrExprKind::Hole
            | IrExprKind::Break | IrExprKind::Continue | IrExprKind::EmptyMap => true,

            IrExprKind::Call { target, args, .. } => {
                self.call(target) && args.iter().all(|a| self.expr(a))
            }
            IrExprKind::RustMacro { .. } | IrExprKind::RenderedCall { .. } => false,

            IrExprKind::UnOp { operand: e, .. } | IrExprKind::Lambda { body: e, .. }
            | IrExprKind::Member { object: e, .. } | IrExprKind::TupleIndex { object: e, .. }
            | IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
            | IrExprKind::ResultErr { expr: e } | IrExprKind::Clone { expr: e }
            | IrExprKind::Deref { expr: e } | IrExprKind::Borrow { expr: e, .. }
            | IrExprKind::BoxNew { expr: e } | IrExprKind::ToVec { expr: e } => self.expr(e),

            IrExprKind::BinOp { op, left: a, right: b } => {
                !binop_may_trap(*op, b) && self.expr(a) && self.expr(b)
            }
            IrExprKind::UnwrapOr { expr: a, fallback: b }
            | IrExprKind::Range { start: a, end: b, .. } => self.expr(a) && self.expr(b),

            IrExprKind::If { cond, then, else_ } => {
                self.expr(cond) && self.expr(then) && self.expr(else_)
            }

            IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs } => {
                xs.iter().all(|e| self.expr(e))
            }

            IrExprKind::Record { fields, .. } => fields.iter().all(|(_, v)| self.expr(v)),

            IrExprKind::Match { subject, arms } => {
                self.expr(subject) && arms.iter().all(|a| self.expr(&a.body))
            }
            IrExprKind::Block { stmts, expr } => {
                stmts.iter().all(|s| self.stmt(s))
                    && expr.as_ref().is_none_or(|e| self.expr(e))
            }
            IrExprKind::StringInterp { parts } => parts.iter().all(|p| match p {
                IrStringPart::Expr { expr } => self.expr(expr),
                IrStringPart::Lit { .. } => true,
            }),

            IrExprKind::Fan { .. } | IrExprKind::ForIn { .. }
            | IrExprKind::While { .. } | IrExprKind::TailCall { .. }
            | IrExprKind::RuntimeCall { .. } | IrExprKind::MapLiteral { .. }
            | IrExprKind::SpreadRecord { .. } | IrExprKind::MapAccess { .. }
            | IrExprKind::IndexAccess { .. }
            | IrExprKind::Try { .. } | IrExprKind::Unwrap { .. }
            | IrExprKind::ToOption { .. } | IrExprKind::OptionalChain { .. }
            | IrExprKind::RcWrap { .. }
            | IrExprKind::InlineRust { .. } | IrExprKind::ClosureCreate { .. }
            | IrExprKind::EnvLoad { .. } | IrExprKind::IterChain { .. }
            | IrExprKind::Todo { .. } => false,
        }
    }

    fn stmt(&mut self, stmt: &IrStmt) -> bool {
        match &stmt.kind {
            IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => {
                self.expr(value)
            }
            IrStmtKind::Assign { .. } | IrStmtKind::IndexAssign { .. }
            | IrStmtKind::FieldAssign { .. } | IrStmtKind::MapInsert { .. }
            | IrStmtKind::ListSwap { .. } | IrStmtKind::ListReverse { .. }
            | IrStmtKind::ListRotateLeft { .. } | IrStmtKind::ListCopySlice { .. } => false,
            IrStmtKind::Expr { expr } => self.expr(expr),
            IrStmtKind::Guard { cond, else_ } => {
                self.expr(cond) && self.expr(else_)
            }
            IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. } => false,
            IrStmtKind::Comment { .. } => true,
        }
    }
}
