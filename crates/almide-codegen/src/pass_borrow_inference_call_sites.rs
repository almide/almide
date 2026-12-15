pub fn insert_borrows_at_call_sites(program: &mut IrProgram, sigs: &HashMap<String, Vec<ParamBorrow>>) {
    for func in &mut program.functions {
        func.body = rewrite_calls(std::mem::take(&mut func.body), sigs, None);
    }
    for tl in &mut program.top_lets {
        tl.value = rewrite_calls(std::mem::take(&mut tl.value), sigs, None);
    }
    for module in &mut program.modules {
        let mod_name = module.name.to_string();
        for func in &mut module.functions {
            func.body = rewrite_calls(std::mem::take(&mut func.body), sigs, Some(&mod_name));
        }
        for tl in &mut module.top_lets {
            tl.value = rewrite_calls(std::mem::take(&mut tl.value), sigs, Some(&mod_name));
        }
    }
}

fn wrap_borrowed_arg(arg: IrExpr, borrow: Option<&ParamBorrow>) -> IrExpr {
    match borrow {
        Some(ParamBorrow::Ref | ParamBorrow::RefSlice) => {
            let t = arg.ty.clone(); let s = arg.span;
            IrExpr { kind: IrExprKind::Borrow { expr: Box::new(arg), as_str: false, mutable: false }, ty: t, span: s, def_id: None }
        }
        Some(ParamBorrow::RefMut) => {
            let t = arg.ty.clone(); let s = arg.span;
            IrExpr { kind: IrExprKind::Borrow { expr: Box::new(arg), as_str: false, mutable: true }, ty: t, span: s, def_id: None }
        }
        Some(ParamBorrow::RefStr) => {
            let t = arg.ty.clone(); let s = arg.span;
            IrExpr { kind: IrExprKind::Borrow { expr: Box::new(arg), as_str: true, mutable: false }, ty: t, span: s, def_id: None }
        }
        _ => arg,
    }
}

fn wrap_call_args_for_target(args: Vec<IrExpr>, target: &CallTarget, sigs: &HashMap<String, Vec<ParamBorrow>>, mod_scope: Option<&str>) -> Vec<IrExpr> {
    let (callee_name, is_method_with_self) = match target {
        CallTarget::Named { name } => (Some(name.to_string()), false),
        CallTarget::Module { module, func, .. } => (Some(format!("{}::{}", module, func)), false),
        CallTarget::Method { method, .. } if method.contains('.') => (Some(method.to_string()), true),
        _ => (None, false),
    };
    let Some(name) = callee_name else { return args; };
    if let Some(filter) = almide_base::env::var("ALMIDE_DBG_BORROW")
        && name.contains(&filter)
    {
        let direct = sigs.get(&name).cloned();
        let scoped = mod_scope.and_then(|m| sigs.get(&format!("{}::{}", m, name))).cloned();
        eprintln!("[borrow callsite] name={name} scope={mod_scope:?} scoped={scoped:?} direct={direct:?}");
    }
    let borrows = mod_scope
        .and_then(|m| sigs.get(&format!("{}::{}", m, name)))
        .or_else(|| sigs.get(&name));
    let Some(borrows) = borrows else { return args; };
    let arg_offset = if is_method_with_self { 1 } else { 0 };
    args.into_iter().enumerate()
        .map(|(i, arg)| wrap_borrowed_arg(arg, borrows.get(i + arg_offset)))
        .collect()
}

fn rewrite_calls_method_target(object: IrExpr, method: Sym, sigs: &HashMap<String, Vec<ParamBorrow>>, mod_scope: Option<&str>) -> CallTarget {
    let mut obj = rewrite_calls(object, sigs, mod_scope);
    if method.contains('.') {
        if let Some(borrows) = sigs.get(method.as_str()) {
            if let Some(b) = borrows.first() {
                match b {
                    ParamBorrow::Ref | ParamBorrow::RefSlice => {
                        let t = obj.ty.clone(); let s = obj.span;
                        obj = IrExpr { kind: IrExprKind::Borrow { expr: Box::new(obj), as_str: false, mutable: false }, ty: t, span: s, def_id: None };
                    }
                    ParamBorrow::RefStr => {
                        let t = obj.ty.clone(); let s = obj.span;
                        obj = IrExpr { kind: IrExprKind::Borrow { expr: Box::new(obj), as_str: true, mutable: false }, ty: t, span: s, def_id: None };
                    }
                    _ => {}
                }
            }
        }
    }
    CallTarget::Method { object: Box::new(obj), method }
}

fn rewrite_calls_call(target: CallTarget, args: Vec<IrExpr>, type_args: Vec<Ty>, sigs: &HashMap<String, Vec<ParamBorrow>>, mod_scope: Option<&str>) -> IrExprKind {
    let args: Vec<IrExpr> = args.into_iter().map(|a| rewrite_calls(a, sigs, mod_scope)).collect();
    let args = wrap_call_args_for_target(args, &target, sigs, mod_scope);
    let target = match target {
        CallTarget::Method { object, method } => rewrite_calls_method_target(*object, method, sigs, mod_scope),
        CallTarget::Computed { callee } => CallTarget::Computed {
            callee: Box::new(rewrite_calls(*callee, sigs, mod_scope)),
        },
        other => other,
    };
    IrExprKind::Call { target, args, type_args }
}

fn rewrite_calls_runtime_call(symbol: Sym, args: Vec<IrExpr>, sigs: &HashMap<String, Vec<ParamBorrow>>, mod_scope: Option<&str>) -> IrExprKind {
    let args: Vec<IrExpr> = args.into_iter()
        .map(|a| rewrite_calls(a, sigs, mod_scope))
        .collect();
    let args = if let Some(borrows) = sigs.get(symbol.as_str()) {
        args.into_iter().enumerate()
            .map(|(i, arg)| wrap_borrowed_arg(arg, borrows.get(i)))
            .collect()
    } else { args };
    IrExprKind::RuntimeCall { symbol, args }
}

fn rewrite_calls(expr: IrExpr, sigs: &HashMap<String, Vec<ParamBorrow>>, mod_scope: Option<&str>) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;
    let rebuild = |kind| IrExpr { kind, ty: ty.clone(), span, def_id: None };

    let kind = match expr.kind {
        IrExprKind::Call { target, args, type_args } => {
            rewrite_calls_call(target, args, type_args, sigs, mod_scope)
        }
        IrExprKind::RuntimeCall { symbol, args } => {
            rewrite_calls_runtime_call(symbol, args, sigs, mod_scope)
        }

        kind @ (IrExprKind::TailCall { .. }
        | IrExprKind::RcWrap { .. }) => kind,
        IrExprKind::InlineRust { template, args } => IrExprKind::InlineRust {
            template,
            args: args.into_iter().map(|(n, a)| (n, rewrite_calls(a, sigs, mod_scope))).collect(),
        },
        IrExprKind::IterChain { source, consume, steps, collector } => IrExprKind::IterChain {
            source: Box::new(rewrite_calls(*source, sigs, mod_scope)),
            consume,
            steps: steps.into_iter().map(|s| map_step(s, &mut |e| rewrite_calls(e, sigs, mod_scope))).collect(),
            collector: map_collector(collector, &mut |e| rewrite_calls(e, sigs, mod_scope)),
        },

        IrExprKind::Block { stmts, expr } => IrExprKind::Block {
            stmts: stmts.into_iter().map(|s| rewrite_calls_stmt(s, sigs, mod_scope)).collect(),
            expr: expr.map(|e| Box::new(rewrite_calls(*e, sigs, mod_scope))),
        },
        IrExprKind::ForIn { var, var_tuple, iterable, body } => IrExprKind::ForIn {
            var,
            var_tuple,
            iterable: Box::new(rewrite_calls(*iterable, sigs, mod_scope)),
            body: body.into_iter().map(|s| rewrite_calls_stmt(s, sigs, mod_scope)).collect(),
        },
        IrExprKind::While { cond, body } => IrExprKind::While {
            cond: Box::new(rewrite_calls(*cond, sigs, mod_scope)),
            body: body.into_iter().map(|s| rewrite_calls_stmt(s, sigs, mod_scope)).collect(),
        },

        kind => {
            return rebuild(kind).map_children(&mut |e| rewrite_calls(e, sigs, mod_scope));
        }
    };

    rebuild(kind)
}

fn rewrite_calls_stmt(stmt: IrStmt, sigs: &HashMap<String, Vec<ParamBorrow>>, mod_scope: Option<&str>) -> IrStmt {
    let kind = match stmt.kind {
        IrStmtKind::Bind { var, mutability, ty, value } => IrStmtKind::Bind {
            var, mutability, ty, value: rewrite_calls(value, sigs, mod_scope),
        },
        IrStmtKind::Assign { var, value } => IrStmtKind::Assign { var, value: rewrite_calls(value, sigs, mod_scope) },
        IrStmtKind::Expr { expr } => IrStmtKind::Expr { expr: rewrite_calls(expr, sigs, mod_scope) },
        IrStmtKind::Guard { cond, else_ } => IrStmtKind::Guard {
            cond: rewrite_calls(cond, sigs, mod_scope), else_: rewrite_calls(else_, sigs, mod_scope),
        },
        IrStmtKind::BindDestructure { pattern, value } => IrStmtKind::BindDestructure {
            pattern, value: rewrite_calls(value, sigs, mod_scope),
        },
        IrStmtKind::IndexAssign { target, index, value } => IrStmtKind::IndexAssign {
            target, index: rewrite_calls(index, sigs, mod_scope), value: rewrite_calls(value, sigs, mod_scope),
        },
        IrStmtKind::MapInsert { target, key, value } => IrStmtKind::MapInsert {
            target, key: rewrite_calls(key, sigs, mod_scope), value: rewrite_calls(value, sigs, mod_scope),
        },
        IrStmtKind::FieldAssign { target, field, value } => IrStmtKind::FieldAssign {
            target, field, value: rewrite_calls(value, sigs, mod_scope),
        },
        kind @ (IrStmtKind::Comment { .. }
            | IrStmtKind::RcInc { .. } | IrStmtKind::RcDec { .. }
            | IrStmtKind::ListSwap { .. } | IrStmtKind::ListReverse { .. }
            | IrStmtKind::ListRotateLeft { .. } | IrStmtKind::ListCopySlice { .. }) => kind,
    };
    IrStmt { kind, span: stmt.span }
}

/// When a call has `&mut var_x` (or `&mut var_x.field…`) as one arg and
/// another arg reads `var_x`, Rust's borrow checker rejects the overlapping
/// borrows. This phase hoists the conflicting read args into
/// `let __hoist = <expr>` bindings before the call, replacing them with
/// `Var(__hoist)`.
///
/// A `var` GLOBAL root is stricter (#2946): the walker renders the call
/// inside `G.with(|c| … c.borrow_mut() …)`, so ANY sibling that can run
/// user code — a user fn call, which may read `G` through its own body —
/// would re-borrow the cell while it is mutably borrowed and panic. Those
/// siblings are hoisted too, so they evaluate before the borrow is taken.
/// A `var` a closure captures lives in a cell of its own, and a call of that
/// closure is a sibling that reaches it (#5300): the same rule.
pub fn hoist_conflicting_reads(program: &mut IrProgram) {
    let cells: HashSet<VarId> = program.top_lets.iter()
        .chain(program.modules.iter().flat_map(|m| m.top_lets.iter()))
        .filter(|tl| tl.mutable)
        .map(|tl| tl.var)
        .chain(program.var_table.entries.iter().enumerate()
            .filter(|(_, vi)| vi.module_origin.is_some())
            .map(|(i, _)| VarId(i as u32)))
        .chain(captured_vars(program))
        .collect();
    let IrProgram { functions, modules, var_table, .. } = program;
    let mut cx = HoistCx { vt: var_table, cells: &cells };
    for func in functions.iter_mut() {
        func.body = hoist_expr(std::mem::take(&mut func.body), &mut cx);
    }
    for module in modules.iter_mut() {
        for func in module.functions.iter_mut() {
            func.body = hoist_expr(std::mem::take(&mut func.body), &mut cx);
        }
    }
}

struct HoistCx<'a> {
    vt: &'a mut VarTable,
    cells: &'a HashSet<VarId>,
}

impl HoistCx<'_> {
    fn must_hoist(&self, arg: &IrExpr, root: VarId) -> bool {
        reads_var(arg, root) || (self.cells.contains(&root) && may_run_user_code(arg))
    }
}

fn captured_vars(program: &IrProgram) -> HashSet<VarId> {
    struct Captures(HashSet<VarId>);
    impl IrVisitor for Captures {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Lambda { params, body, .. } = &e.kind {
                let own: HashSet<VarId> = params.iter().map(|(v, _)| *v).collect();
                self.0.extend(almide_ir::free_vars::free_vars(body, &own));
            }
            walk_expr(self, e);
        }
    }
    let mut c = Captures(HashSet::new());
    for f in program.functions.iter().chain(program.modules.iter().flat_map(|m| m.functions.iter())) {
        c.visit_expr(&f.body);
    }
    c.0
}

fn may_run_user_code(arg: &IrExpr) -> bool {
    struct Finder(bool);
    impl IrVisitor for Finder {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.0 { return; }
            if matches!(e.kind, IrExprKind::Call { .. } | IrExprKind::Lambda { .. } | IrExprKind::ClosureCreate { .. }) {
                self.0 = true;
                return;
            }
            walk_expr(self, e);
        }
    }
    if matches!(arg.kind, IrExprKind::Lambda { .. } | IrExprKind::ClosureCreate { .. }) {
        return false;
    }
    let mut f = Finder(false);
    f.visit_expr(arg);
    f.0
}

fn reads_var(arg: &IrExpr, var: VarId) -> bool {
    UseSites::of_expr(arg, Site::Operand, &super::use_kind::ExplicitBorrows).occurs(var)
}

fn find_mut_borrow_var(arg: &IrExpr) -> Option<VarId> {
    let IrExprKind::Borrow { expr, mutable: true, .. } = &arg.kind else { return None };
    let mut cur: &IrExpr = expr;
    loop {
        match &cur.kind {
            IrExprKind::Var { id } => return Some(*id),
            IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => cur = object,
            IrExprKind::Clone { expr: object } => cur = object,
            _ => return None,
        }
    }
}

fn hoist_one_arg(arg: IrExpr, hoisted: &mut Vec<IrStmt>, cx: &mut HoistCx<'_>) -> IrExpr {
    let arg_ty = arg.ty.clone();
    let (inner, rewrap) = match arg.kind {
        IrExprKind::Borrow { expr, as_str, mutable: false } => (*expr, Some(as_str)),
        kind => (IrExpr { kind, ty: arg_ty.clone(), span: arg.span, def_id: arg.def_id }, None),
    };
    let tmp_ty = inner.ty.clone();
    let tmp = cx.vt.alloc_fresh("__hoist", tmp_ty.clone(), Mutability::Let, None);
    hoisted.push(IrStmt {
        kind: IrStmtKind::Bind { var: tmp, mutability: Mutability::Let, ty: tmp_ty.clone(), value: inner },
        span: None,
    });
    let var = IrExpr { kind: IrExprKind::Var { id: tmp }, ty: tmp_ty, span: None, def_id: None };
    match rewrap {
        Some(as_str) => IrExpr {
            kind: IrExprKind::Borrow { expr: Box::new(var), as_str, mutable: false },
            ty: arg_ty, span: None, def_id: None,
        },
        None => var,
    }
}

fn hoist_expr(expr: IrExpr, cx: &mut HoistCx<'_>) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;
    let def_id = expr.def_id;

    let kind = match expr.kind {
        IrExprKind::Call { target, args, type_args } => {
            return hoist_call(target, args, type_args, ty, span, cx)
        }
        IrExprKind::RuntimeCall { symbol, args } => {
            return hoist_runtime_call(symbol, args, ty, span, cx)
        }

        IrExprKind::Block { stmts, expr } => IrExprKind::Block {
            stmts: stmts.into_iter().map(|s| hoist_stmt(s, cx)).collect(),
            expr: expr.map(|e| Box::new(hoist_expr(*e, cx))),
        },
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: Box::new(hoist_expr(*cond, cx)),
            then: Box::new(hoist_expr(*then, cx)),
            else_: Box::new(hoist_expr(*else_, cx)),
        },
        IrExprKind::Match { subject, arms } => IrExprKind::Match {
            subject: Box::new(hoist_expr(*subject, cx)),
            arms: arms.into_iter().map(|a| IrMatchArm {
                pattern: a.pattern,
                guard: a.guard.map(|g| hoist_expr(g, cx)),
                body: hoist_expr(a.body, cx),
            }).collect(),
        },
        IrExprKind::ForIn { var, var_tuple, iterable, body } => IrExprKind::ForIn {
            var, var_tuple,
            iterable: Box::new(hoist_expr(*iterable, cx)),
            body: body.into_iter().map(|s| hoist_stmt(s, cx)).collect(),
        },
        IrExprKind::While { cond, body } => IrExprKind::While {
            cond: Box::new(hoist_expr(*cond, cx)),
            body: body.into_iter().map(|s| hoist_stmt(s, cx)).collect(),
        },
        IrExprKind::Lambda { params, body, lambda_id } => IrExprKind::Lambda {
            params, body: Box::new(hoist_expr(*body, cx)), lambda_id,
        },
        IrExprKind::BinOp { op, left, right } => IrExprKind::BinOp {
            op, left: Box::new(hoist_expr(*left, cx)), right: Box::new(hoist_expr(*right, cx)),
        },
        IrExprKind::UnOp { op, operand } => IrExprKind::UnOp {
            op, operand: Box::new(hoist_expr(*operand, cx)),
        },
        IrExprKind::ResultOk { expr } => IrExprKind::ResultOk { expr: Box::new(hoist_expr(*expr, cx)) },
        IrExprKind::ResultErr { expr } => IrExprKind::ResultErr { expr: Box::new(hoist_expr(*expr, cx)) },
        IrExprKind::OptionSome { expr } => IrExprKind::OptionSome { expr: Box::new(hoist_expr(*expr, cx)) },
        IrExprKind::Try { expr } => IrExprKind::Try { expr: Box::new(hoist_expr(*expr, cx)) },
        IrExprKind::Unwrap { expr } => IrExprKind::Unwrap { expr: Box::new(hoist_expr(*expr, cx)) },
        IrExprKind::UnwrapOr { expr, fallback } => IrExprKind::UnwrapOr {
            expr: Box::new(hoist_expr(*expr, cx)), fallback: Box::new(hoist_expr(*fallback, cx)),
        },
        kind @ (IrExprKind::List { .. } | IrExprKind::MapLiteral { .. }
            | IrExprKind::Record { .. } | IrExprKind::SpreadRecord { .. }
            | IrExprKind::Tuple { .. } | IrExprKind::Range { .. }
            | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. }
            | IrExprKind::IndexAccess { .. } | IrExprKind::MapAccess { .. }
            | IrExprKind::StringInterp { .. }
            | IrExprKind::ToOption { .. } | IrExprKind::OptionalChain { .. }
            | IrExprKind::Clone { .. } | IrExprKind::Deref { .. } | IrExprKind::Borrow { .. }
            | IrExprKind::BoxNew { .. } | IrExprKind::RcWrap { .. } | IrExprKind::ToVec { .. }) => {
            let node = IrExpr { kind, ty, span, def_id }.map_children(&mut |e| hoist_expr(e, cx));
            return hoist_index_operands(hoist_interp_parts(node, cx), cx);
        }
        kind @ (IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
            | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
            | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::FnRef { .. }
            | IrExprKind::Fan { .. } | IrExprKind::Break | IrExprKind::Continue
            | IrExprKind::TailCall { .. } | IrExprKind::EmptyMap
            | IrExprKind::OptionNone
            | IrExprKind::RustMacro { .. }
            | IrExprKind::RenderedCall { .. } | IrExprKind::InlineRust { .. }
            | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
            | IrExprKind::Hole
            | IrExprKind::Todo { .. }) => kind,
        IrExprKind::IterChain { source, consume, steps, collector } => IrExprKind::IterChain {
            source: Box::new(hoist_expr(*source, cx)),
            consume,
            steps: steps.into_iter().map(|s| map_step(s, &mut |e| hoist_expr(e, cx))).collect(),
            collector: map_collector(collector, &mut |e| hoist_expr(e, cx)),
        },
    };

    IrExpr { kind, ty, span, def_id: None }
}

fn map_step(step: IterStep, f: &mut dyn FnMut(IrExpr) -> IrExpr) -> IterStep {
    match step {
        IterStep::Map { lambda } => IterStep::Map { lambda: Box::new(f(*lambda)) },
        IterStep::Filter { lambda } => IterStep::Filter { lambda: Box::new(f(*lambda)) },
        IterStep::FlatMap { lambda } => IterStep::FlatMap { lambda: Box::new(f(*lambda)) },
        IterStep::FilterMap { lambda } => IterStep::FilterMap { lambda: Box::new(f(*lambda)) },
        IterStep::Take { n } => IterStep::Take { n: Box::new(f(*n)) },
        IterStep::Enumerate => IterStep::Enumerate,
    }
}

fn map_collector(collector: IterCollector, f: &mut dyn FnMut(IrExpr) -> IrExpr) -> IterCollector {
    match collector {
        IterCollector::Fold { init, lambda } => IterCollector::Fold { init: Box::new(f(*init)), lambda: Box::new(f(*lambda)) },
        IterCollector::Any { lambda } => IterCollector::Any { lambda: Box::new(f(*lambda)) },
        IterCollector::All { lambda } => IterCollector::All { lambda: Box::new(f(*lambda)) },
        IterCollector::Find { lambda } => IterCollector::Find { lambda: Box::new(f(*lambda)) },
        IterCollector::FindIndex { lambda } => IterCollector::FindIndex { lambda: Box::new(f(*lambda)) },
        IterCollector::FindMap { lambda } => IterCollector::FindMap { lambda: Box::new(f(*lambda)) },
        IterCollector::Count { lambda } => IterCollector::Count { lambda: Box::new(f(*lambda)) },
        IterCollector::Collect => IterCollector::Collect,
        IterCollector::Sum { float } => IterCollector::Sum { float },
        IterCollector::Len => IterCollector::Len,
    }
}

fn hoist_call(
    target: CallTarget,
    args: Vec<IrExpr>,
    type_args: Vec<almide_lang::types::Ty>,
    ty: almide_lang::types::Ty,
    span: Option<almide_base::span::Span>,
    cx: &mut HoistCx<'_>,
) -> IrExpr {
    let args: Vec<IrExpr> = args.into_iter().map(|a| hoist_expr(a, cx)).collect();
    let target = match target {
        CallTarget::Method { object, method } => {
            CallTarget::Method { object: Box::new(hoist_expr(*object, cx)), method }
        }
        CallTarget::Computed { callee } => {
            CallTarget::Computed { callee: Box::new(hoist_expr(*callee, cx)) }
        }
        other => other,
    };
    hoist_call_if_needed(target, args, type_args, ty, span, cx)
}

fn hoist_runtime_call(
    symbol: almide_base::intern::Sym,
    args: Vec<IrExpr>,
    ty: almide_lang::types::Ty,
    span: Option<almide_base::span::Span>,
    cx: &mut HoistCx<'_>,
) -> IrExpr {
    let args: Vec<IrExpr> = args.into_iter().map(|a| hoist_expr(a, cx)).collect();
    let mut hoisted_stmts: Vec<IrStmt> = Vec::new();
    let new_args = hoist_direct_mut_conflicts(args, &mut hoisted_stmts, cx);
    let new_args = hoist_before_nested_mut(new_args, &mut hoisted_stmts, cx);
    let call = IrExpr {
        kind: IrExprKind::RuntimeCall { symbol, args: new_args },
        ty,
        span,
        def_id: None,
    };
    wrap_hoisted(hoisted_stmts, call)
}

fn hoist_call_if_needed(target: CallTarget, args: Vec<IrExpr>, type_args: Vec<almide_lang::types::Ty>,
    ty: almide_lang::types::Ty, span: Option<almide_base::span::Span>, cx: &mut HoistCx<'_>) -> IrExpr
{
    let mut hoisted_stmts: Vec<IrStmt> = Vec::new();
    let new_args = hoist_direct_mut_conflicts(args, &mut hoisted_stmts, cx);
    let new_args = hoist_before_nested_mut(new_args, &mut hoisted_stmts, cx);
    let call = IrExpr { kind: IrExprKind::Call { target, args: new_args, type_args }, ty, span, def_id: None };
    wrap_hoisted(hoisted_stmts, call)
}

fn hoist_stmt(stmt: IrStmt, cx: &mut HoistCx<'_>) -> IrStmt {
    let kind = match stmt.kind {
        IrStmtKind::Bind { var, mutability, ty, value } => IrStmtKind::Bind {
            var, mutability, ty, value: hoist_expr(value, cx),
        },
        IrStmtKind::Assign { var, value } => IrStmtKind::Assign { var, value: hoist_expr(value, cx) },
        IrStmtKind::Expr { expr } => IrStmtKind::Expr { expr: hoist_expr(expr, cx) },
        IrStmtKind::Guard { cond, else_ } => IrStmtKind::Guard {
            cond: hoist_expr(cond, cx), else_: hoist_expr(else_, cx),
        },
        IrStmtKind::BindDestructure { pattern, value } => IrStmtKind::BindDestructure {
            pattern, value: hoist_expr(value, cx),
        },
        IrStmtKind::IndexAssign { target, index, value } => IrStmtKind::IndexAssign {
            target, index: hoist_expr(index, cx), value: hoist_expr(value, cx),
        },
        IrStmtKind::MapInsert { target, key, value } => IrStmtKind::MapInsert {
            target, key: hoist_expr(key, cx), value: hoist_expr(value, cx),
        },
        IrStmtKind::FieldAssign { target, field, value } => IrStmtKind::FieldAssign {
            target, field, value: hoist_expr(value, cx),
        },
        kind @ (IrStmtKind::Comment { .. } | IrStmtKind::RcInc { .. }
            | IrStmtKind::RcDec { .. } | IrStmtKind::ListSwap { .. }
            | IrStmtKind::ListReverse { .. } | IrStmtKind::ListRotateLeft { .. }
            | IrStmtKind::ListCopySlice { .. }) => kind,
    };
    IrStmt { kind, span: stmt.span }
}
