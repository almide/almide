use almide_ir::*;
use almide_ir::effect::Effect;
use almide_base::Sym;

/// Strip Try nodes from inside Fan expressions and fan.* call arguments.
pub fn strip_fan_auto_try(program: &mut IrProgram) {
    for func in &mut program.functions {
        adapt_var_thunk_lists(&mut func.body);
        func.body = rewrite_expr(std::mem::take(&mut func.body), false);
    }
    for module in &mut program.modules {
        for func in &mut module.functions {
            adapt_var_thunk_lists(&mut func.body);
            func.body = rewrite_expr(std::mem::take(&mut func.body), false);
        }
    }
}

pub fn open_settle_fans(program: &mut IrProgram) {
    use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
    struct Open;
    impl IrMutVisitor for Open {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            let IrExprKind::Fan { exprs } = &mut e.kind else { return };
            let [IrExpr { kind: IrExprKind::Tuple { elements }, .. }] = exprs.as_mut_slice() else { return };
            if elements.len() < 2 || !elements.iter().all(|a| a.ty.is_result()) { return; }
            *exprs = std::mem::take(elements).into_iter().map(|a| {
                let ty = almide_lang::types::Ty::result(a.ty.clone(), almide_lang::types::Ty::String);
                IrExpr { span: a.span, def_id: None, ty, kind: IrExprKind::ResultOk { expr: Box::new(a) } }
            }).collect();
        }
    }
    for f in program.functions.iter_mut().chain(program.modules.iter_mut().flat_map(|m| m.functions.iter_mut())) {
        Open.visit_expr_mut(&mut f.body);
    }
}

pub(super) fn settled_arm(arm: &IrExpr) -> Option<&IrExpr> {
    match &arm.kind {
        IrExprKind::ResultOk { expr } if expr.ty.is_result() => Some(expr),
        _ => None,
    }
}

fn adapt_var_thunk_lists(body: &mut IrExpr) {
    use almide_ir::visit::{IrVisitor, walk_expr};
    use almide_ir::visit_mut::{IrMutVisitor, walk_stmt_mut};
    use std::collections::HashSet;

    struct Collect { vars: HashSet<u32> }
    impl IrVisitor for Collect {
        fn visit_expr(&mut self, e: &IrExpr) {
            let (is_fan_list, arg0) = match &e.kind {
                IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
                    if module.as_str() == "fan" && thunk_list_method(func.as_str()) => (true, args.first()),
                IrExprKind::Call { target: CallTarget::Named { name }, args, .. }
                    if name.as_str().starts_with("almide_rt_fan_")
                        && thunk_list_method(name.as_str().trim_start_matches("almide_rt_fan_")) => (true, args.first()),
                _ => (false, None),
            };
            if is_fan_list {
                if let Some(IrExpr { kind: IrExprKind::Var { id }, .. }) = arg0 {
                    self.vars.insert(id.0);
                }
            }
            walk_expr(self, e);
        }
    }
    let mut c = Collect { vars: HashSet::new() };
    c.visit_expr(body);
    if c.vars.is_empty() { return; }

    struct Adapt { vars: HashSet<u32> }
    impl IrMutVisitor for Adapt {
        fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
            if let IrStmtKind::Bind { var, value, .. } = &mut stmt.kind {
                if self.vars.contains(&var.0) && matches!(&value.kind, IrExprKind::List { .. }) {
                    let taken = std::mem::replace(value, unit_placeholder());
                    *value = ok_adapt_thunk_list(taken);
                }
            }
            walk_stmt_mut(self, stmt);
        }
    }
    let mut a = Adapt { vars: c.vars };
    a.visit_expr_mut(body);
}

fn unit_placeholder() -> IrExpr {
    IrExpr { kind: IrExprKind::Unit, ty: almide_lang::types::Ty::Unit, span: None, def_id: None }
}

/// #3459: publish the `fan { … }` blocks whose arms must run inline
/// (`CodegenAnnotations::inline_fans`). An arm that captures an `Rc`-backed
/// value — a closure (`Rc<dyn Fn>`, or a borrowed `&dyn Fn` param), a `Bytes`
/// / `Matrix` (`AlmideRcCow`), or a container or user type holding one —
/// cannot move onto a spawned thread: the value is neither `Send` nor `Sync`
/// and rustc refuses the spawn (E0277). Such a fan runs its arms in arm order
/// on the calling thread, the sequential evaluation the threaded form
/// reproduces. A one-arm fan already runs inline (#3341).
///
/// The second reason is ADR-0024 D3 (#3780): an arm whose executable closure
/// reaches an `@ordered` stdlib fn — `env.set`, an `fs` write, a stdin read,
/// a `process` spawn — could leave process-local state a sibling arm reads,
/// so the order of the arms is observable. Such a fan runs inline, in arm
/// order, on every target: wasm already evaluates arms in order, and this is
/// what makes native agree with it (C-004).
pub fn mark_inline_fans(program: &mut IrProgram) {
    mark(program, true)
}

pub(crate) fn mark_inline_fans_with_shared_bytes(program: &mut IrProgram) {
    mark(program, false)
}

fn mark(program: &mut IrProgram, owned_bytes: bool) {
    use almide_ir::visit::{IrVisitor, walk_expr};
    struct Scan<'a> {
        decls: Vec<&'a IrTypeDecl>,
        vt: &'a VarTable,
        owned_bytes: bool,
        reach: OrderedReach<'a>,
        waits: OrderedReach<'a>,
        module: Option<Sym>,
        out: std::collections::HashSet<(usize, usize, usize)>,
        waiting: std::collections::HashSet<(usize, usize, usize)>,
    }
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let (IrExprKind::Fan { exprs }, Some(span)) = (&e.kind, e.span)
                && exprs.len() > 1
            {
                let key = almide_ir::annotations::CodegenAnnotations::fan_key(span);
                if exprs.iter().any(|arm| self.arm_holds_rc(arm))
                    || exprs.iter().any(|arm| self.reach.expr_reaches_ordered(arm, self.module))
                {
                    self.out.insert(key);
                } else if exprs.iter().any(|arm| self.waits.expr_reaches_ordered(arm, self.module)) {
                    self.waiting.insert(key);
                }
            }
            walk_expr(self, e);
        }
    }
    impl Scan<'_> {
        fn arm_holds_rc(&self, arm: &IrExpr) -> bool {
            (!self.owned_bytes && ty_holds_rc(&arm.ty, &self.decls, &mut Vec::new())) || almide_ir::free_vars::free_vars(arm, &std::collections::HashSet::new())
                .into_iter()
                .any(|v| ty_holds_rc(&self.vt.get(v).ty, &self.decls, &mut Vec::new()))
        }
    }
    let decls: Vec<&IrTypeDecl> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .collect();
    let mut scan = Scan {
        decls,
        vt: &program.var_table,
        owned_bytes,
        reach: OrderedReach::new(program),
        waits: OrderedReach::asking(program, Reach::Waiting),
        module: None,
        out: std::collections::HashSet::new(),
        waiting: std::collections::HashSet::new(),
    };
    for func in &program.functions {
        scan.module = None;
        scan.visit_expr(&func.body);
    }
    for m in &program.modules {
        scan.module = Some(m.name);
        for func in &m.functions {
            scan.visit_expr(&func.body);
        }
    }
    let Scan { out, waiting, .. } = scan;
    program.codegen_annotations.inline_fans = out;
    program.codegen_annotations.waiting_fans = waiting;
}

pub(super) struct WaitReach<'a> {
    ordered: OrderedReach<'a>,
    waiting: OrderedReach<'a>,
}

impl<'a> WaitReach<'a> {
    pub(super) fn new(program: &'a IrProgram) -> Self {
        Self { ordered: OrderedReach::new(program), waiting: OrderedReach::asking(program, Reach::Waiting) }
    }

    pub(super) fn overlaps(&self, body: &IrExpr, module: Option<Sym>) -> bool {
        !self.ordered.expr_reaches_ordered(body, module) && self.waiting.expr_reaches_ordered(body, module)
    }
}

/// Whether a fan that reaches `module.func` runs its elements in list order
/// (ADR-0024 D3): the one answer the native and the wasm fan both read.
pub fn orders_a_fan(module: &str, func: &str) -> bool {
    Reach::Ordered.stdlib_fn(module, func)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Reach { Ordered, Waiting }

impl Reach {
    fn stdlib_fn(self, module: &str, func: &str) -> bool {
        match self {
            Reach::Ordered => almide_lang::stdlib_info::is_ordered_stdlib_fn(module, func),
            Reach::Waiting => waits(&super::pass_effect_inference::module_to_effect(module, func)),
        }
    }

    fn runtime_symbol(self, symbol: &str) -> bool {
        match self {
            Reach::Ordered => almide_lang::stdlib_info::is_ordered_runtime_symbol(symbol),
            Reach::Waiting => waits(&super::pass_effect_inference::runtime_name_to_effect(symbol)),
        }
    }
}

fn waits(effects: &[Effect]) -> bool {
    effects != Effect::ALL && effects.iter().any(|e| matches!(e, Effect::NetFetch | Effect::NetListen | Effect::FsRead | Effect::Time))
}

struct OrderedReach<'a> {
    asks: Reach,
    fns: std::collections::HashMap<(Option<Sym>, Sym), &'a IrFunction>,
    modules: std::collections::HashSet<Sym>,
    memo: std::cell::RefCell<std::collections::HashMap<(Option<Sym>, Sym), bool>>,
    minted: &'a std::collections::HashMap<Sym, (Sym, Sym)>,
}

impl<'a> OrderedReach<'a> {
    fn new(program: &'a IrProgram) -> Self {
        Self::asking(program, Reach::Ordered)
    }

    fn asking(program: &'a IrProgram, asks: Reach) -> Self {
        let mut fns = std::collections::HashMap::new();
        for f in &program.functions {
            fns.insert((None, f.name), f);
        }
        for m in &program.modules {
            for f in &m.functions {
                fns.insert((Some(m.name), f.name), f);
            }
        }
        let modules = program.modules.iter().map(|m| m.name).collect();
        Self {
            asks,
            fns,
            modules,
            memo: std::cell::RefCell::new(std::collections::HashMap::new()),
            minted: &program.codegen_annotations.minted_call_symbols,
        }
    }

    fn expr_reaches_ordered(&self, e: &IrExpr, module: Option<Sym>) -> bool {
        use almide_ir::visit::{IrVisitor, walk_expr};
        struct Walk<'r, 'a> { reach: &'r OrderedReach<'a>, module: Option<Sym>, hit: bool }
        impl IrVisitor for Walk<'_, '_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                if self.hit {
                    return;
                }
                let target = match &e.kind {
                    IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => Some(target),
                    _ => None,
                };
                match (target, &e.kind) {
                    (_, IrExprKind::RuntimeCall { symbol, .. }) => {
                        if self.reach.asks.runtime_symbol(symbol.as_str()) {
                            self.hit = true;
                        }
                    }
                    (Some(CallTarget::Named { name }), _) | (_, IrExprKind::FnRef { name }) => {
                        if self.reach.minted_reaches_ordered(*name) || self.reach.fn_reaches_ordered(self.module, *name) {
                            self.hit = true;
                        }
                    }
                    (Some(CallTarget::Module { module, func, .. }), _) => {
                        if self.reach.asks.stdlib_fn(module.as_str(), func.as_str())
                            || (self.reach.modules.contains(module) && self.reach.fn_reaches_ordered(Some(*module), *func))
                        {
                            self.hit = true;
                        }
                    }
                    (Some(CallTarget::Computed { callee }), _)
                        if !matches!(callee.kind, IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. }) =>
                    {
                        self.hit = self.reach.asks == Reach::Ordered;
                    }
                    (Some(CallTarget::Method { .. }), _) => self.hit = self.reach.asks == Reach::Ordered,
                    _ => {}
                }
                if !self.hit {
                    walk_expr(self, e);
                }
            }
        }
        let mut w = Walk { reach: self, module, hit: false };
        w.visit_expr(e);
        w.hit
    }

    fn fn_reaches_ordered(&self, module: Option<Sym>, name: Sym) -> bool {
        let key = if self.fns.contains_key(&(module, name)) { (module, name) } else { (None, name) };
        self.body_reaches_ordered(key)
    }

    fn minted_reaches_ordered(&self, symbol: Sym) -> bool {
        let Some(&(module, func)) = self.minted.get(&symbol) else { return false };
        self.asks.stdlib_fn(module.as_str(), func.as_str()) || self.body_reaches_ordered((Some(module), func))
    }

    fn body_reaches_ordered(&self, key: (Option<Sym>, Sym)) -> bool {
        let Some(f) = self.fns.get(&key) else { return false };
        if let Some(&b) = self.memo.borrow().get(&key) {
            return b;
        }
        self.memo.borrow_mut().insert(key, false);
        let b = self.expr_reaches_ordered(&f.body, key.0);
        self.memo.borrow_mut().insert(key, b);
        b
    }
}

/// #3649: route a call to a threaded runtime helper (a `Send` bound) to its
/// `Send`-free `_seq` twin when an argument holds an `Rc`: a Matrix / Bytes /
/// closure-valued argument, or a closure literal capturing one. The stdlib
/// signature (`fs.fold_lines_chunked[A]`) bounds nothing, so the checker admits
/// these, and the threaded form is rustc E0277. The pairs are derived from the
/// runtime signatures (`runtime_fn_modes::send_free_twin`). Runs in
/// RustLowering before boxing, so the twin's `Rc<dyn Fn>` slot is boxed.
pub fn route_send_free_twins(program: &mut IrProgram) -> bool {
    use almide_ir::visit_mut::{IrMutVisitor, walk_expr_mut};
    struct Route<'a> { decls: Vec<&'a IrTypeDecl>, vt: &'a VarTable, changed: bool }
    impl IrMutVisitor for Route<'_> {
        fn visit_expr_mut(&mut self, expr: &mut IrExpr) {
            walk_expr_mut(self, expr);
            let IrExprKind::RuntimeCall { symbol, args } = &mut expr.kind else { return };
            let Some(twin) = crate::generated::runtime_fn_modes::send_free_twin(symbol.as_str()) else { return };
            if args.iter().any(|a| self.arg_holds_rc(a)) {
                *symbol = almide_base::intern::sym(twin);
                self.changed = true;
            }
        }
    }
    impl Route<'_> {
        fn arg_holds_rc(&self, arg: &IrExpr) -> bool {
            if !super::pass_rust_lowering::is_closure_literal(arg) {
                return ty_holds_rc(&arg.ty, &self.decls, &mut Vec::new());
            }
            almide_ir::free_vars::free_vars(arg, &std::collections::HashSet::new())
                .into_iter()
                .any(|v| ty_holds_rc(&self.vt.get(v).ty, &self.decls, &mut Vec::new()))
        }
    }
    let decls: Vec<IrTypeDecl> = program.type_decls.iter()
        .chain(program.modules.iter().flat_map(|m| m.type_decls.iter()))
        .cloned()
        .collect();
    let IrProgram { functions, top_lets, modules, var_table, .. } = program;
    let mut r = Route { decls: decls.iter().collect(), vt: var_table, changed: false };
    for f in functions.iter_mut() { r.visit_expr_mut(&mut f.body); }
    for tl in top_lets.iter_mut() { r.visit_expr_mut(&mut tl.value); }
    for m in modules.iter_mut() {
        for f in m.functions.iter_mut() { r.visit_expr_mut(&mut f.body); }
        for tl in m.top_lets.iter_mut() { r.visit_expr_mut(&mut tl.value); }
    }
    r.changed
}

fn ty_holds_rc(ty: &almide_lang::types::Ty, decls: &[&IrTypeDecl], seen: &mut Vec<almide_base::intern::Sym>) -> bool {
    use almide_lang::types::{Ty, constructor::TypeConstructorId as TC};
    match ty {
        Ty::Fn { .. } | Ty::Bytes | Ty::Matrix | Ty::Applied(TC::Matrix, _) => true,
        Ty::Tuple(args) | Ty::Applied(_, args) => args.iter().any(|t| ty_holds_rc(t, decls, seen)),
        Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| ty_holds_rc(t, decls, seen)),
        Ty::Named(name, args) => {
            if args.iter().any(|t| ty_holds_rc(t, decls, seen)) { return true; }
            if seen.contains(name) { return false; }
            seen.push(*name);
            let found = decls.iter().filter(|d| d.name == *name).any(|d| decl_holds_rc(&d.kind, decls, seen));
            seen.pop();
            found
        }
        _ => false,
    }
}

fn decl_holds_rc(kind: &IrTypeDeclKind, decls: &[&IrTypeDecl], seen: &mut Vec<almide_base::intern::Sym>) -> bool {
    match kind {
        IrTypeDeclKind::Record { fields } => fields.iter().any(|f| ty_holds_rc(&f.ty, decls, seen)),
        IrTypeDeclKind::Alias { target } => ty_holds_rc(target, decls, seen),
        IrTypeDeclKind::Variant { cases, .. } => cases.iter().any(|c| match &c.kind {
            IrVariantKind::Unit => false,
            IrVariantKind::Tuple { fields } => fields.iter().any(|t| ty_holds_rc(t, decls, seen)),
            IrVariantKind::Record { fields } => fields.iter().any(|f| ty_holds_rc(&f.ty, decls, seen)),
        }),
    }
}

fn rewrite_arm(arm: IrExpr) -> IrExpr {
    let arm = strip_try_top(arm);
    if is_arm_thunk(&arm) { rewrite_expr(peel_arm_thunk(arm), false) }
    else { strip_try_top(rewrite_expr(arm, true)) }
}

fn rewrite_expr(expr: IrExpr, inside_fan: bool) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;

    let kind = match expr.kind {
        IrExprKind::Fan { exprs } => IrExprKind::Fan {
            exprs: exprs.into_iter().map(|e| match e.kind {
                IrExprKind::ResultOk { expr } if expr.ty.is_result() =>
                    IrExpr { kind: IrExprKind::ResultOk { expr: Box::new(rewrite_arm(*expr)) }, ..e },
                _ => rewrite_arm(e),
            }).collect(),
        },
        IrExprKind::Lambda { params, body, lambda_id } => IrExprKind::Lambda {
            params, body: Box::new(rewrite_expr(*body, false)), lambda_id,
        },

        IrExprKind::Call { target: CallTarget::Module { ref module, ref func, .. }, .. }
            if module == "fan" =>
        {
            let adapt = thunk_list_method(func.as_str());
            let IrExprKind::Call { target, args, type_args } = expr.kind else { unreachable!() };
            IrExprKind::Call {
                target,
                args: args.into_iter().enumerate()
                    .map(|(i, a)| {
                        let a = rewrite_fan_arg(a);
                        if adapt && i == 0 { ok_adapt_thunk_list(a) } else { a }
                    })
                    .collect(),
                type_args,
            }
        }
        IrExprKind::Call { target: CallTarget::Named { ref name }, .. }
            if name.starts_with("almide_rt_fan_") =>
        {
            let adapt = thunk_list_method(name.as_str().trim_start_matches("almide_rt_fan_"));
            let IrExprKind::Call { target, args, type_args } = expr.kind else { unreachable!() };
            IrExprKind::Call {
                target,
                args: args.into_iter().enumerate()
                    .map(|(i, a)| {
                        let a = rewrite_fan_arg(a);
                        if adapt && i == 0 { ok_adapt_thunk_list(a) } else { a }
                    })
                    .collect(),
                type_args,
            }
        }

        IrExprKind::Try { expr: inner } if inside_fan => {
            return rewrite_expr(*inner, true);
        }
        IrExprKind::Unwrap { expr: inner } if inside_fan => {
            return rewrite_expr(*inner, true);
        }
        IrExprKind::ToOption { expr: inner } if inside_fan => {
            return rewrite_expr(*inner, true);
        }

        IrExprKind::Call { target, args, type_args } => IrExprKind::Call {
            target: rewrite_target(target, inside_fan),
            args: args.into_iter().map(|a| rewrite_expr(a, inside_fan)).collect(),
            type_args,
        },

        other => return IrExpr { kind: other, ty, span, def_id: None }
            .map_children(&mut |e| rewrite_expr(e, inside_fan)),
    };

    IrExpr { kind, ty, span, def_id: None }
}


fn rewrite_target(target: CallTarget, inside_fan: bool) -> CallTarget {
    match target {
        CallTarget::Method { object, method } => CallTarget::Method {
            object: Box::new(rewrite_expr(*object, inside_fan)), method,
        },
        CallTarget::Computed { callee } => CallTarget::Computed {
            callee: Box::new(rewrite_expr(*callee, inside_fan)),
        },
        other @ (CallTarget::Named { .. } | CallTarget::Module { .. }) => other,
    }
}

fn is_arm_thunk(arm: &IrExpr) -> bool {
    matches!(&arm.kind, IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. }
        if args.is_empty() && thunk_body(callee).is_some())
}

fn peel_arm_thunk(arm: IrExpr) -> IrExpr {
    match arm.kind {
        IrExprKind::Call { target: CallTarget::Computed { callee }, .. } => peel_thunk(*callee),
        kind => IrExpr { kind, ..arm },
    }
}

fn thunk_body(callee: &IrExpr) -> Option<&IrExpr> {
    match &callee.kind {
        IrExprKind::Lambda { params, body, .. } if params.is_empty() => Some(body),
        IrExprKind::RcWrap { expr, .. } => thunk_body(expr),
        IrExprKind::Block { expr: Some(tail), .. } => thunk_body(tail),
        _ => None,
    }
}

fn peel_thunk(callee: IrExpr) -> IrExpr {
    match callee.kind {
        IrExprKind::Lambda { body, .. } => *body,
        IrExprKind::RcWrap { expr, .. } => peel_thunk(*expr),
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let tail = peel_thunk(*tail);
            IrExpr { ty: tail.ty.clone(), kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, ..callee }
        }
        kind => IrExpr { kind, ..callee },
    }
}

fn strip_try_top(expr: IrExpr) -> IrExpr {
    match expr.kind {
        IrExprKind::Try { expr: inner }
        | IrExprKind::Unwrap { expr: inner }
        | IrExprKind::ToOption { expr: inner } => *inner,
        _ => expr,
    }
}

fn rewrite_fan_arg(arg: IrExpr) -> IrExpr {
    let ty = arg.ty.clone();
    let span = arg.span;
    match arg.kind {
        IrExprKind::Lambda { params, body, lambda_id } if params.is_empty() => IrExpr {
            kind: IrExprKind::Lambda {
                params,
                body: Box::new(rewrite_expr(*body, true)),
                lambda_id,
            },
            ty, span, def_id: None,
        },
        IrExprKind::List { elements } => IrExpr {
            kind: IrExprKind::List {
                elements: elements.into_iter().map(rewrite_fan_arg).collect(),
            },
            ty, span, def_id: None,
        },
        _ => rewrite_expr(arg, false),
    }
}

fn thunk_list_method(name: &str) -> bool {
    matches!(name, "race" | "any" | "settle")
}

fn ok_adapt_thunk_list(arg: IrExpr) -> IrExpr {
    let ty = arg.ty.clone();
    let span = arg.span;
    match arg.kind {
        IrExprKind::List { elements } => IrExpr {
            kind: IrExprKind::List {
                elements: elements.into_iter().map(ok_adapt_thunk).collect(),
            },
            ty, span, def_id: None,
        },
        _ => IrExpr { kind: arg.kind, ty, span, def_id: arg.def_id },
    }
}

fn ok_adapt_thunk(el: IrExpr) -> IrExpr {
    use almide_lang::types::Ty;
    let Ty::Fn { is_effect: _, params, ret } = &el.ty else { return el };
    if !params.is_empty() || ret.is_result() {
        return el;
    }
    let span = el.span;
    let ok_ty = Ty::result((**ret).clone(), Ty::String);
    let fn_ty = Ty::Fn { is_effect: false, params: vec![], ret: Box::new(ok_ty.clone()) };
    match el.kind {
        IrExprKind::Lambda { params: ps, body, lambda_id } => IrExpr {
            kind: IrExprKind::Lambda {
                params: ps,
                body: Box::new(IrExpr {
                    ty: ok_ty,
                    span: body.span,
                    kind: IrExprKind::ResultOk { expr: body },
                    def_id: None,
                }),
                lambda_id,
            },
            ty: fn_ty, span, def_id: None,
        },
        _ => {
            let ret_ty = (**ret).clone();
            let call = IrExpr {
                kind: IrExprKind::Call {
                    target: CallTarget::Computed { callee: Box::new(el) },
                    args: vec![],
                    type_args: vec![],
                },
                ty: ret_ty,
                span,
                def_id: None,
            };
            IrExpr {
                kind: IrExprKind::Lambda {
                    params: vec![],
                    body: Box::new(IrExpr {
                        ty: ok_ty,
                        span,
                        kind: IrExprKind::ResultOk { expr: Box::new(call) },
                        def_id: None,
                    }),
                    lambda_id: None,
                },
                ty: fn_ty,
                span,
                def_id: None,
            }
        }
    }
}

#[cfg(test)]
mod waiting_tests {
    use super::Reach;

    #[test]
    fn a_waiting_fn_declares_a_wait_and_an_unknown_symbol_is_not_one() {
        for (m, f) in [("env", "sleep_ms"), ("http", "get"), ("net", "tcp_connect"), ("unix", "connect"), ("fs", "read_text")] {
            assert!(Reach::Waiting.stdlib_fn(m, f), "{m}.{f}");
        }
        for (m, f) in [("env", "get"), ("random", "int"), ("string", "len"), ("list", "map")] {
            assert!(!Reach::Waiting.stdlib_fn(m, f), "{m}.{f}");
        }
        assert!(Reach::Waiting.runtime_symbol("almide_rt_env_sleep_ms"));
        assert!(Reach::Waiting.runtime_symbol("almide_rt_fs_read_text"));
        assert!(!Reach::Waiting.runtime_symbol("println"));
    }
}
