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
                let races = exprs.iter().any(races);
                if exprs.iter().any(|arm| self.arm_holds_rc(arm))
                    || !races && exprs.iter().any(|arm| self.reach.expr_reaches_ordered(arm, self.module))
                {
                    self.out.insert(key);
                } else if races || exprs.iter().any(|arm| self.waits.expr_reaches_ordered(arm, self.module)) {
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

/// Whether an element of a fan is an arm of `fan.min` over a duration.
pub(super) fn races(element: &IrExpr) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct Find(bool);
    impl IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 = self.0 || almide_ir::runtime_use::is_race_arm(e);
            if !self.0 { walk_expr(self, e); }
        }
    }
    let mut find = Find(false);
    find.visit_expr(element);
    find.0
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
        races(body) || !self.ordered.expr_reaches_ordered(body, module) && self.waiting.expr_reaches_ordered(body, module)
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

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Ordered {
    pub(super) through: Vec<Sym>,
    pub(super) end: OrderedEnd,
    pub(super) at: Option<almide_ir::Span>,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) enum OrderedEnd {
    Stdlib(String, String),
    Runtime,
    Value(Option<VarId>),
}

impl Ordered {
    fn end(end: OrderedEnd, at: Option<almide_ir::Span>) -> Option<Self> {
        Some(Ordered { through: Vec::new(), end, at })
    }

    fn via(mut self, name: Sym) -> Self {
        self.through.insert(0, name);
        self
    }
}

/// The method a dotted name spells: `keep` for `Box.keep` and for `T.keep`.
pub fn last_name(name: Sym) -> &'static str {
    let name: &'static str = name.as_str();
    name.rsplit_once('.').map_or(name, |(_, last)| last)
}

fn flat(name: Sym) -> Sym {
    almide_base::intern::sym(&name.as_str().replace('.', "_"))
}

fn lowered_name(origin: &str, name: Sym) -> Sym {
    let own = almide_base::names::strip_module_path(name.as_str(), origin).unwrap_or(name.as_str());
    almide_base::intern::sym(&format!("almide_rt_{origin}_{}", own.replace('.', "_")))
}

pub(super) struct OrderedReach<'a> {
    asks: Reach,
    settled: bool,
    fns: std::collections::HashMap<(Option<Sym>, Sym), &'a IrFunction>,
    methods: std::collections::HashMap<&'static str, Vec<(Option<Sym>, Sym)>>,
    lowered: std::collections::HashMap<Sym, (Option<Sym>, Sym)>,
    modules: std::collections::HashSet<Sym>,
    memo: std::cell::RefCell<std::collections::HashMap<(Option<Sym>, Sym), Option<Ordered>>>,
    minted: &'a std::collections::HashMap<Sym, (Sym, Sym)>,
}

impl<'a> OrderedReach<'a> {
    pub(super) fn new(program: &'a IrProgram) -> Self {
        Self::asking(program, Reach::Ordered)
    }

    pub(super) fn before_resolution(program: &'a IrProgram) -> Self {
        Self { settled: false, ..Self::asking(program, Reach::Ordered) }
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
        let mut methods = std::collections::HashMap::<_, Vec<_>>::new();
        let mut lowered = std::collections::HashMap::new();
        for f in &program.functions {
            if f.name.as_str().contains('.') {
                methods.entry(last_name(f.name)).or_default().push((None, f.name));
                lowered.insert(flat(f.name), (None, f.name));
            }
            if let Some(origin) = &f.module_origin {
                lowered.insert(lowered_name(origin, f.name), (None, f.name));
            }
        }
        for m in &program.modules {
            let ident = almide_base::names::module_ident(m.versioned_name.unwrap_or(m.name).as_str());
            for f in &m.functions {
                methods.entry(last_name(f.name)).or_default().push((Some(m.name), f.name));
                lowered.insert(lowered_name(&ident, f.name), (Some(m.name), f.name));
            }
        }
        Self {
            asks,
            settled: true,
            methods,
            lowered,
            fns,
            modules,
            memo: std::cell::RefCell::new(std::collections::HashMap::new()),
            minted: &program.codegen_annotations.minted_call_symbols,
        }
    }

    fn expr_reaches_ordered(&self, e: &IrExpr, module: Option<Sym>) -> bool {
        self.first_ordered(e, module).is_some()
    }

    pub(super) fn first_ordered(&self, e: &IrExpr, module: Option<Sym>) -> Option<Ordered> {
        use almide_ir::visit::{IrVisitor, walk_expr};
        struct Walk<'r, 'a> { reach: &'r OrderedReach<'a>, module: Option<Sym>, hit: Option<Ordered> }
        impl IrVisitor for Walk<'_, '_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                if self.hit.is_none() {
                    self.hit = self.reach.node_ordered(e, self.module);
                }
                if self.hit.is_none() {
                    walk_expr(self, e);
                }
            }
        }
        let mut w = Walk { reach: self, module, hit: None };
        w.visit_expr(e);
        w.hit
    }

    fn node_ordered(&self, e: &IrExpr, module: Option<Sym>) -> Option<Ordered> {
        let target = match &e.kind {
            IrExprKind::Call { target, .. } | IrExprKind::TailCall { target, .. } => target,
            IrExprKind::RuntimeCall { symbol, .. } if self.asks.runtime_symbol(symbol.as_str()) => return Ordered::end(OrderedEnd::Runtime, e.span),
            IrExprKind::FnRef { name } => return self.named_ordered(*name, module, e.span),
            _ => return None,
        };
        match target {
            CallTarget::Named { name } => self.named_ordered(*name, module, e.span),
            CallTarget::Module { module: of, func, .. } => {
                if self.asks.stdlib_fn(of.as_str(), func.as_str()) {
                    return Ordered::end(OrderedEnd::Stdlib(of.to_string(), func.to_string()), e.span);
                }
                self.modules.contains(of).then(|| self.fn_ordered(Some(*of), *func)).flatten()
            }
            CallTarget::Computed { callee } if self.asks == Reach::Ordered => match &callee.kind {
                IrExprKind::Lambda { .. } | IrExprKind::FnRef { .. } => None,
                IrExprKind::Var { id } => Ordered::end(OrderedEnd::Value(Some(*id)), e.span),
                _ if self.settled => Ordered::end(OrderedEnd::Value(None), e.span),
                _ => None,
            },
            CallTarget::Method { method, .. } => self.method_ordered(*method, e.span),
            _ => None,
        }
    }

    fn method_ordered(&self, method: Sym, at: Option<almide_ir::Span>) -> Option<Ordered> {
        let Some(any) = self.methods.get(last_name(method)) else {
            return (self.settled && self.asks == Reach::Ordered).then(|| Ordered::end(OrderedEnd::Value(None), at)).flatten();
        };
        any.iter().find_map(|&(of, name)| {
            let stdlib = of.filter(|m| self.asks.stdlib_fn(m.as_str(), name.as_str()));
            stdlib.and_then(|m| Ordered::end(OrderedEnd::Stdlib(m.to_string(), name.to_string()), at)).or_else(|| self.fn_ordered(of, name))
        })
    }

    fn named_ordered(&self, name: Sym, module: Option<Sym>, at: Option<almide_ir::Span>) -> Option<Ordered> {
        let minted = self.minted.get(&name).and_then(|&(of, func)| {
            if self.asks.stdlib_fn(of.as_str(), func.as_str()) {
                return Ordered::end(OrderedEnd::Stdlib(of.to_string(), func.to_string()), at);
            }
            self.body_ordered((Some(of), func))
        });
        minted.or_else(|| match self.declared(module, name) {
            Some(key) => self.body_ordered(key).map(|why| why.via(key.1)),
            None if name.as_str().contains('.') => self.method_ordered(name, at),
            None => None,
        })
    }

    fn declared(&self, module: Option<Sym>, name: Sym) -> Option<(Option<Sym>, Sym)> {
        let own = [(module, name), (None, name)].into_iter().find(|key| self.fns.contains_key(key));
        own.or_else(|| self.lowered.get(&name).copied())
    }

    fn fn_ordered(&self, module: Option<Sym>, name: Sym) -> Option<Ordered> {
        self.body_ordered(self.declared(module, name)?).map(|why| why.via(name))
    }

    fn body_ordered(&self, key: (Option<Sym>, Sym)) -> Option<Ordered> {
        let f = self.fns.get(&key)?;
        if let Some(known) = self.memo.borrow().get(&key) {
            return known.clone();
        }
        self.memo.borrow_mut().insert(key, None);
        let why = self.first_ordered(&f.body, key.0);
        self.memo.borrow_mut().insert(key, why.clone());
        why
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

type Leaf = fn(&almide_lang::types::Ty) -> bool;

fn ty_holds_rc(ty: &almide_lang::types::Ty, decls: &[&IrTypeDecl], seen: &mut Vec<almide_base::intern::Sym>) -> bool {
    use almide_lang::types::{Ty, constructor::TypeConstructorId as TC};
    ty_holds(ty, decls, seen, |t| matches!(t, Ty::Fn { .. } | Ty::Bytes | Ty::Matrix | Ty::Applied(TC::Matrix, _)))
}

pub(super) fn holds_a_function(ty: &almide_lang::types::Ty, decls: &[&IrTypeDecl]) -> bool {
    ty_holds(ty, decls, &mut Vec::new(), |t| matches!(t, almide_lang::types::Ty::Fn { .. }))
}

fn ty_holds(ty: &almide_lang::types::Ty, decls: &[&IrTypeDecl], seen: &mut Vec<almide_base::intern::Sym>, leaf: Leaf) -> bool {
    use almide_lang::types::Ty;
    match ty {
        _ if leaf(ty) => true,
        Ty::Tuple(args) | Ty::Applied(_, args) => args.iter().any(|t| ty_holds(t, decls, seen, leaf)),
        Ty::Record { fields } | Ty::OpenRecord { fields } => fields.iter().any(|(_, t)| ty_holds(t, decls, seen, leaf)),
        Ty::Named(name, args) => {
            if args.iter().any(|t| ty_holds(t, decls, seen, leaf)) { return true; }
            if seen.contains(name) { return false; }
            seen.push(*name);
            let found = decls.iter().filter(|d| d.name == *name).any(|d| decl_holds(&d.kind, decls, seen, leaf));
            seen.pop();
            found
        }
        _ => false,
    }
}

fn decl_holds(kind: &IrTypeDeclKind, decls: &[&IrTypeDecl], seen: &mut Vec<almide_base::intern::Sym>, leaf: Leaf) -> bool {
    let mut holds = |t: &almide_lang::types::Ty| ty_holds(t, decls, seen, leaf);
    match kind {
        IrTypeDeclKind::Record { fields } => fields.iter().any(|f| holds(&f.ty)),
        IrTypeDeclKind::Alias { target } => holds(target),
        IrTypeDeclKind::Variant { cases, .. } => cases.iter().any(|c| match &c.kind {
            IrVariantKind::Unit => false,
            IrVariantKind::Tuple { fields } => fields.iter().any(&mut holds),
            IrVariantKind::Record { fields } => fields.iter().any(|f| holds(&f.ty)),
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
