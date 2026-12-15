struct HoistCtx<'a> {
    loop_defined: &'a HashSet<VarId>,
    vt: &'a mut VarTable,
    hoisted: &'a mut Vec<IrStmt>,
    pure_fns: &'a HashSet<Sym>,
    mm: &'a MutationMap,
}

fn extract_invariants_from_stmt(
    stmt: &mut IrStmt,
    loop_defined: &HashSet<VarId>,
    vt: &mut VarTable,
    hoisted: &mut Vec<IrStmt>,
    pure_fns: &HashSet<Sym>,
    mm: &MutationMap,
) {
    let mut ctx = HoistCtx { loop_defined, vt, hoisted, pure_fns, mm };
    match &mut stmt.kind {
        IrStmtKind::Bind { value, .. } => {
            try_hoist_expr(value, &mut ctx);
        }
        IrStmtKind::Expr { expr } => {
            try_hoist_expr(expr, &mut ctx);
        }
        IrStmtKind::Assign { value, .. } => {
            try_hoist_expr(value, &mut ctx);
        }
        IrStmtKind::Guard { cond, .. } => {
            try_hoist_expr(cond, &mut ctx);
        }
        IrStmtKind::BindDestructure { .. } | IrStmtKind::FieldAssign { .. }
        | IrStmtKind::IndexAssign { .. } | IrStmtKind::MapInsert { .. }
        | IrStmtKind::ListSwap { .. } | IrStmtKind::ListReverse { .. }
        | IrStmtKind::ListRotateLeft { .. } | IrStmtKind::ListCopySlice { .. }
        | IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. }
        | IrStmtKind::Comment { .. } => {}
    }
}

fn try_hoist_expr(expr: &mut IrExpr, ctx: &mut HoistCtx) {
    if is_hoistable(expr, ctx.loop_defined, ctx.pure_fns) {
        let ty = expr.ty.clone();
        let var_name = almide_base::intern::sym(&format!("__licm_{}", ctx.vt.len()));
        let var = ctx.vt.alloc(var_name, ty.clone(), Mutability::Let, None);
        let original = std::mem::replace(expr, IrExpr {
            kind: IrExprKind::Var { id: var },
            ty: ty.clone(),
            span: expr.span, def_id: None,
        });
        ctx.hoisted.push(IrStmt {
            kind: IrStmtKind::Bind {
                var,
                mutability: Mutability::Let,
                ty,
                value: original,
            },
            span: None,
        });
        return;
    }

    match &mut expr.kind {
        IrExprKind::UnOp { operand: e, .. }
        | IrExprKind::Member { object: e, .. } | IrExprKind::OptionalChain { expr: e, .. }
        | IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
        | IrExprKind::ResultErr { expr: e } => try_hoist_expr(e, ctx),

        IrExprKind::BinOp { left: a, right: b, .. }
        | IrExprKind::IndexAccess { object: a, index: b }
        | IrExprKind::MapAccess { object: a, key: b }
        | IrExprKind::Range { start: a, end: b, .. } => {
            try_hoist_expr(a, ctx);
            try_hoist_expr(b, ctx);
        }

        IrExprKind::If { cond, then, else_ } => {
            try_hoist_expr(cond, ctx);
            try_hoist_expr(then, ctx);
            try_hoist_expr(else_, ctx);
        }

        IrExprKind::List { elements: xs } | IrExprKind::Tuple { elements: xs }
        | IrExprKind::RuntimeCall { args: xs, .. } => {
            for e in xs {
                try_hoist_expr(e, ctx);
            }
        }

        IrExprKind::Record { fields, .. } => {
            for (_, v) in fields {
                try_hoist_expr(v, ctx);
            }
        }

        IrExprKind::Call { target, args, .. } => try_hoist_call(target, args, ctx),
        IrExprKind::StringInterp { parts } => try_hoist_string_interp(parts, ctx),
        IrExprKind::ForIn { var, var_tuple, iterable, body } => {
            try_hoist_for_in(*var, var_tuple, iterable, body, ctx)
        }
        IrExprKind::While { cond, body } => try_hoist_while(cond, body, ctx),

        IrExprKind::Var { .. } | IrExprKind::TailCall { .. }
        | IrExprKind::Block { .. } | IrExprKind::Match { .. }
        | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::FnRef { .. }
        | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::MapLiteral { .. } | IrExprKind::EmptyMap
        | IrExprKind::SpreadRecord { .. } | IrExprKind::TupleIndex { .. }
        | IrExprKind::Lambda { .. } | IrExprKind::OptionNone
        | IrExprKind::Try { .. } | IrExprKind::Unwrap { .. }
        | IrExprKind::UnwrapOr { .. } | IrExprKind::ToOption { .. }
        | IrExprKind::Clone { .. } | IrExprKind::Deref { .. }
        | IrExprKind::Borrow { .. } | IrExprKind::BoxNew { .. }
        | IrExprKind::RcWrap { .. } | IrExprKind::RustMacro { .. }
        | IrExprKind::ToVec { .. } | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. } | IrExprKind::ClosureCreate { .. }
        | IrExprKind::EnvLoad { .. } | IrExprKind::IterChain { .. }
        | IrExprKind::Fan { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. } => {}
    }
}

fn try_hoist_call(target: &mut CallTarget, args: &mut [IrExpr], ctx: &mut HoistCtx) {
    match target {
        CallTarget::Method { object, .. } => try_hoist_expr(object, ctx),
        CallTarget::Computed { callee } => try_hoist_expr(callee, ctx),
        other @ (CallTarget::Named { .. } | CallTarget::Module { .. }) => { let _ = other; }
    }
    for arg in args {
        try_hoist_expr(arg, ctx);
    }
}

fn try_hoist_string_interp(parts: &mut [IrStringPart], ctx: &mut HoistCtx) {
    for part in parts {
        if let IrStringPart::Expr { expr: e } = part {
            try_hoist_expr(e, ctx);
        }
    }
}

fn try_hoist_for_in(var: VarId, var_tuple: &mut Option<Vec<VarId>>, iterable: &mut IrExpr, body: &mut [IrStmt], ctx: &mut HoistCtx) {
    try_hoist_expr(iterable, ctx);
    let mut nested_defined = ctx.loop_defined.clone();
    nested_defined.insert(var);
    if let Some(vars) = var_tuple {
        for v in vars { nested_defined.insert(*v); }
    }
    collect_defined_vars_stmts(body, &mut nested_defined, ctx.mm);
    for stmt in body.iter_mut() {
        extract_invariants_from_stmt(stmt, &nested_defined, ctx.vt, ctx.hoisted, ctx.pure_fns, ctx.mm);
    }
}

fn try_hoist_while(cond: &mut IrExpr, body: &mut [IrStmt], ctx: &mut HoistCtx) {
    let mut nested_defined = ctx.loop_defined.clone();
    collect_call_written_vars(cond, &mut nested_defined, ctx.mm);
    try_hoist_expr(cond, ctx);
    collect_defined_vars_stmts(body, &mut nested_defined, ctx.mm);
    for stmt in body.iter_mut() {
        extract_invariants_from_stmt(stmt, &nested_defined, ctx.vt, ctx.hoisted, ctx.pure_fns, ctx.mm);
    }
}

fn is_hoistable(expr: &IrExpr, loop_defined: &HashSet<VarId>, pure_fns: &HashSet<Sym>) -> bool {
    if is_trivial(expr) {
        return false;
    }
    if !is_pure(expr, pure_fns) {
        return false;
    }
    if has_control_flow(expr) {
        return false;
    }
    if has_assignment(expr) {
        return false;
    }
    if is_heap_aliasable(&expr.ty) {
        return false;
    }
    refs_are_outside_loop(expr, loop_defined)
}

fn has_assignment(expr: &IrExpr) -> bool {
    match &expr.kind {
        IrExprKind::Block { stmts, expr: tail } => {
            stmts.iter().any(|s| matches!(&s.kind, IrStmtKind::Assign { .. } | IrStmtKind::FieldAssign { .. } | IrStmtKind::IndexAssign { .. }) || has_assignment_stmt(s))
                || tail.as_ref().map_or(false, |e| has_assignment(e))
        }
        IrExprKind::If { cond, then, else_ } => has_assignment(cond) || has_assignment(then) || has_assignment(else_),
        IrExprKind::Match { subject, arms } => has_assignment(subject) || arms.iter().any(|a| has_assignment(&a.body)),
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::FnRef { .. }
        | IrExprKind::BinOp { .. } | IrExprKind::UnOp { .. }
        | IrExprKind::Fan { .. } | IrExprKind::ForIn { .. }
        | IrExprKind::While { .. } | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::Call { .. } | IrExprKind::TailCall { .. }
        | IrExprKind::RuntimeCall { .. } | IrExprKind::List { .. }
        | IrExprKind::MapLiteral { .. } | IrExprKind::EmptyMap
        | IrExprKind::Record { .. } | IrExprKind::SpreadRecord { .. }
        | IrExprKind::Tuple { .. } | IrExprKind::Range { .. }
        | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
        | IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }
        | IrExprKind::Lambda { .. } | IrExprKind::StringInterp { .. }
        | IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. }
        | IrExprKind::OptionSome { .. } | IrExprKind::OptionNone
        | IrExprKind::Try { .. } | IrExprKind::Unwrap { .. }
        | IrExprKind::UnwrapOr { .. } | IrExprKind::ToOption { .. }
        | IrExprKind::OptionalChain { .. }
        | IrExprKind::Clone { .. } | IrExprKind::Deref { .. }
        | IrExprKind::Borrow { .. } | IrExprKind::BoxNew { .. }
        | IrExprKind::RcWrap { .. } | IrExprKind::RustMacro { .. }
        | IrExprKind::ToVec { .. } | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. } | IrExprKind::ClosureCreate { .. }
        | IrExprKind::EnvLoad { .. } | IrExprKind::IterChain { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. } => false,
    }
}

fn has_assignment_stmt(stmt: &IrStmt) -> bool {
    match &stmt.kind {
        IrStmtKind::Assign { .. } | IrStmtKind::FieldAssign { .. } | IrStmtKind::IndexAssign { .. } => true,
        IrStmtKind::Expr { expr } => has_assignment(expr),
        IrStmtKind::Bind { value, .. } => has_assignment(value),
        IrStmtKind::BindDestructure { .. } | IrStmtKind::MapInsert { .. }
        | IrStmtKind::ListSwap { .. } | IrStmtKind::ListReverse { .. }
        | IrStmtKind::ListRotateLeft { .. } | IrStmtKind::ListCopySlice { .. }
        | IrStmtKind::Guard { .. } | IrStmtKind::RcInc { .. }
        | IrStmtKind::RcDec { .. } | IrStmtKind::Comment { .. } => false,
    }
}

fn has_control_flow(expr: &IrExpr) -> bool {
    match &expr.kind {
        IrExprKind::ForIn { .. } | IrExprKind::While { .. } => true,
        IrExprKind::Continue | IrExprKind::Break => true,
        IrExprKind::BinOp { left, right, .. } => {
            has_control_flow(left) || has_control_flow(right)
        }
        IrExprKind::UnOp { operand, .. } => has_control_flow(operand),
        IrExprKind::Call { target, args, .. } => {
            let target_cf = match target {
                CallTarget::Method { object, .. } => has_control_flow(object),
                CallTarget::Computed { callee } => has_control_flow(callee),
                CallTarget::Named { .. } | CallTarget::Module { .. } => false,
            };
            target_cf || args.iter().any(|a| has_control_flow(a))
        }
        IrExprKind::RuntimeCall { args, .. } => {
            args.iter().any(|a| has_control_flow(a))
        }
        IrExprKind::If { cond, then, else_ } => {
            has_control_flow(cond) || has_control_flow(then) || has_control_flow(else_)
        }
        IrExprKind::Block { stmts, expr } => {
            stmts.iter().any(|s| has_control_flow_stmt(s))
                || expr.as_ref().is_some_and(|e| has_control_flow(e))
        }
        IrExprKind::List { elements } | IrExprKind::Tuple { elements } => {
            elements.iter().any(|e| has_control_flow(e))
        }
        IrExprKind::OptionSome { expr: e } | IrExprKind::ResultOk { expr: e }
        | IrExprKind::ResultErr { expr: e } | IrExprKind::Try { expr: e }
        | IrExprKind::Unwrap { expr: e } | IrExprKind::ToOption { expr: e }
        | IrExprKind::Clone { expr: e } | IrExprKind::Deref { expr: e }
        | IrExprKind::OptionalChain { expr: e, .. } => {
            has_control_flow(e)
        }
        IrExprKind::UnwrapOr { expr: e, fallback: f } => {
            has_control_flow(e) || has_control_flow(f)
        }
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::FnRef { .. }
        | IrExprKind::Match { .. } | IrExprKind::Fan { .. }
        | IrExprKind::TailCall { .. } | IrExprKind::MapLiteral { .. }
        | IrExprKind::EmptyMap | IrExprKind::Record { .. }
        | IrExprKind::SpreadRecord { .. } | IrExprKind::Range { .. }
        | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
        | IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }
        | IrExprKind::Lambda { .. } | IrExprKind::StringInterp { .. }
        | IrExprKind::OptionNone
        | IrExprKind::Borrow { .. } | IrExprKind::BoxNew { .. }
        | IrExprKind::RcWrap { .. } | IrExprKind::RustMacro { .. }
        | IrExprKind::ToVec { .. } | IrExprKind::RenderedCall { .. }
        | IrExprKind::InlineRust { .. } | IrExprKind::ClosureCreate { .. }
        | IrExprKind::EnvLoad { .. } | IrExprKind::IterChain { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. } => false,
    }
}

fn has_control_flow_stmt(stmt: &IrStmt) -> bool {
    match &stmt.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. }
        | IrStmtKind::FieldAssign { value, .. } => has_control_flow(value),
        IrStmtKind::Expr { expr } => has_control_flow(expr),
        IrStmtKind::Guard { cond, else_ } => has_control_flow(cond) || has_control_flow(else_),
        IrStmtKind::BindDestructure { .. } | IrStmtKind::IndexAssign { .. }
        | IrStmtKind::MapInsert { .. } | IrStmtKind::ListSwap { .. }
        | IrStmtKind::ListReverse { .. } | IrStmtKind::ListRotateLeft { .. }
        | IrStmtKind::ListCopySlice { .. } | IrStmtKind::RcInc { .. }
        | IrStmtKind::RcDec { .. } | IrStmtKind::Comment { .. } => false,
    }
}

fn is_trivial(expr: &IrExpr) -> bool {
    matches!(
        &expr.kind,
        IrExprKind::Var { .. }
        | IrExprKind::LitInt { .. }
        | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. }
        | IrExprKind::LitBool { .. }
        | IrExprKind::Unit
        | IrExprKind::OptionNone
        | IrExprKind::FnRef { .. }
        | IrExprKind::Lambda { .. }
        | IrExprKind::Range { .. }
    )
}

pub(crate) fn is_heap_aliasable(ty: &almide_lang::types::Ty) -> bool {
    use almide_lang::types::Ty;
    use almide_lang::types::TypeConstructorId;
    match ty {
        Ty::String | Ty::Bytes | Ty::Matrix
        | Ty::Record { .. } | Ty::OpenRecord { .. }
        | Ty::Named(_, _) | Ty::Variant { .. } => true,
        Ty::Applied(ctor, _) => matches!(
            ctor,
            TypeConstructorId::List | TypeConstructorId::Map | TypeConstructorId::Set
        ),
        _ => false,
    }
}
