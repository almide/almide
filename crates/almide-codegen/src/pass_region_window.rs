use std::collections::{HashMap, HashSet};

use almide_base::intern::{sym, Sym};
use almide_ir::visit::{walk_expr, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::*;
use almide_lang::types::Ty;

use super::pass::{NanoPass, PassResult, Postcondition, Target};
use super::pass_region_window_clone::{admissible_enums, closure_typable, named_types_in, synthesize_twins, RGN_PREFIX};

pub(crate) const SCALAR_MODULES: &[&str] = &["int", "float", "math", "bool"];

#[derive(Debug)]
pub struct RegionWindowPass;

impl NanoPass for RegionWindowPass {
    fn name(&self) -> &str { "RegionWindow" }
    fn targets(&self) -> Option<Vec<Target>> { Some(vec![Target::Rust]) }
    fn depends_on(&self) -> Vec<&'static str> { vec!["ResolveCalls"] }
    fn run_before(&self) -> Vec<&'static str> { vec!["BoxDeref"] }
    fn postconditions(&self) -> Vec<Postcondition> {
        vec![Postcondition::Custom(verify_twins_closed)]
    }

    fn run(&self, mut program: IrProgram, _target: Target) -> PassResult {
        let changed = rewrite_windows(&mut program);
        PassResult { program, changed }
    }
}

pub(crate) struct Cx<'a> {
    /// Root fn name → index into `program.functions`.
    pub fns: HashMap<Sym, usize>,
    /// The region-pure root fns (by name).
    pub pure: HashSet<Sym>,
    /// Every top-let var, root and module.
    pub globals: HashSet<VarId>,
    /// Constructor name → the root variant enum declaring it.
    pub ctors: HashMap<Sym, Sym>,
    pub decls: &'a [IrTypeDecl],
}

pub(crate) fn is_scalar_ty(t: &Ty) -> bool {
    matches!(t, Ty::Int | Ty::Float | Ty::Bool | Ty::Unit)
}

pub(crate) fn is_scalar_module_call(name: &str) -> bool {
    SCALAR_MODULES.iter().any(|m| name.starts_with(&format!("almide_rt_{m}_")))
}

fn seed_ok(f: &IrFunction) -> bool {
    !f.is_effect
        && !f.is_test
        && f.name.as_str() != "main"
        && f.generics.is_none()
        && f.extern_attrs.is_empty()
        && f.params.iter().all(|p| !p.is_mut)
}

fn region_pure_fns(program: &IrProgram, cx: &mut Cx) {
    let mut pure: HashSet<Sym> = program.functions.iter().filter(|f| seed_ok(f)).map(|f| f.name).collect();
    loop {
        let before = pure.len();
        let snapshot = pure;
        pure = snapshot
            .iter()
            .copied()
            .filter(|n| expr_pure(&program.functions[cx.fns[n]].body, &PureCx { pure: &snapshot, cx }))
            .collect();
        if pure.len() == before {
            break;
        }
    }
    if almide_base::env::flag("ALMIDE_REGION_DEBUG") {
        let mut names: Vec<&str> = pure.iter().map(|n| n.as_str()).collect();
        names.sort_unstable();
        eprintln!("[region:native] pure fns: {}", names.join(" "));
    }
    cx.pure = pure;
}

struct PureCx<'a, 'b> {
    pure: &'a HashSet<Sym>,
    cx: &'a Cx<'b>,
}

fn all_pure(es: &[IrExpr], p: &PureCx) -> bool {
    es.iter().all(|e| expr_pure(e, p))
}

fn stmts_pure(ss: &[IrStmt], p: &PureCx) -> bool {
    ss.iter().all(|s| match &s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => expr_pure(value, p),
        IrStmtKind::Assign { var, value } => !p.cx.globals.contains(var) && expr_pure(value, p),
        IrStmtKind::Expr { expr } => expr_pure(expr, p),
        IrStmtKind::Comment { .. } => true,
        _ => false,
    })
}

fn call_pure(target: &CallTarget, args: &[IrExpr], p: &PureCx) -> bool {
    if !all_pure(args, p) {
        return false;
    }
    match target {
        CallTarget::Named { name } => {
            p.cx.ctors.contains_key(name) || p.pure.contains(name) || is_scalar_module_call(name.as_str())
        }
        CallTarget::Module { module, .. } => SCALAR_MODULES.contains(&module.as_str()),
        _ => false,
    }
}

fn expr_pure(e: &IrExpr, p: &PureCx) -> bool {
    use IrExprKind as K;
    match &e.kind {
        K::LitInt { .. } | K::LitFloat { .. } | K::LitStr { .. } | K::LitBool { .. } | K::Unit => true,
        K::OptionNone | K::Break | K::Continue => true,
        K::Var { id } => !p.cx.globals.contains(id),
        K::BinOp { left, right, .. } => expr_pure(left, p) && expr_pure(right, p),
        K::UnOp { operand, .. } => expr_pure(operand, p),
        K::If { cond, then, else_ } => expr_pure(cond, p) && expr_pure(then, p) && expr_pure(else_, p),
        K::Match { subject, arms } => {
            expr_pure(subject, p)
                && arms.iter().all(|a| a.guard.as_ref().is_none_or(|g| expr_pure(g, p)) && expr_pure(&a.body, p))
        }
        K::Block { stmts, expr } => stmts_pure(stmts, p) && expr.as_deref().is_none_or(|t| expr_pure(t, p)),
        K::While { cond, body } => expr_pure(cond, p) && stmts_pure(body, p),
        K::ForIn { iterable, body, .. } => {
            matches!(iterable.kind, K::Range { .. }) && expr_pure(iterable, p) && stmts_pure(body, p)
        }
        K::Range { start, end, .. } => expr_pure(start, p) && expr_pure(end, p),
        K::Call { target, args, .. } => call_pure(target, args, p),
        K::Tuple { elements } => all_pure(elements, p),
        K::Record { fields, .. } => fields.iter().all(|(_, fe)| expr_pure(fe, p)),
        K::Member { object, .. } | K::TupleIndex { object, .. } => expr_pure(object, p),
        K::OptionSome { expr } | K::ResultOk { expr } | K::ResultErr { expr } | K::Unwrap { expr } => {
            expr_pure(expr, p)
        }
        K::UnwrapOr { expr, fallback } => expr_pure(expr, p) && expr_pure(fallback, p),
        _ => false,
    }
}

fn scalar_arg(e: &IrExpr, cx: &Cx) -> bool {
    use IrExprKind as K;
    match &e.kind {
        K::LitInt { .. } | K::LitFloat { .. } | K::LitBool { .. } | K::Unit => true,
        K::Var { id } => !cx.globals.contains(id),
        K::BinOp { left, right, .. } => scalar_arg(left, cx) && scalar_arg(right, cx),
        K::UnOp { operand, .. } => scalar_arg(operand, cx),
        K::Call { target, args, .. } => {
            args.iter().all(|a| scalar_arg(a, cx))
                && match target {
                    CallTarget::Named { name } => cx.pure.contains(name) || is_scalar_module_call(name.as_str()),
                    CallTarget::Module { module, .. } => SCALAR_MODULES.contains(&module.as_str()),
                    _ => false,
                }
        }
        _ => false,
    }
}

#[derive(Debug, Clone)]
pub(crate) struct Site {
    pub consume: Sym,
    pub produce: Sym,
    pub heap_ty: Sym,
}

pub(crate) fn window_site(target: &CallTarget, args: &[IrExpr], program: &IrProgram, cx: &Cx) -> Option<Site> {
    let CallTarget::Named { name: consume } = target else { return None };
    if !cx.pure.contains(consume) {
        return None;
    }
    let cf = &program.functions[cx.fns[consume]];
    if !is_scalar_ty(&cf.ret_ty) || cf.params.len() != args.len() {
        return None;
    }
    let mut heap: Option<(Sym, Sym)> = None;
    for (a, p) in args.iter().zip(&cf.params) {
        if is_scalar_ty(&p.ty) {
            if !scalar_arg(a, cx) {
                return None;
            }
            continue;
        }
        if heap.is_some() {
            return None;
        }
        heap = Some((produce_of(a, &p.ty, program, cx)?, enum_name(&p.ty)?));
    }
    let (produce, heap_ty) = heap?;
    Some(Site { consume: *consume, produce, heap_ty })
}

pub(crate) fn enum_name(t: &Ty) -> Option<Sym> {
    match t {
        Ty::Named(n, args) if args.is_empty() => Some(*n),
        _ => None,
    }
}

fn produce_of(a: &IrExpr, param_ty: &Ty, program: &IrProgram, cx: &Cx) -> Option<Sym> {
    let IrExprKind::Call { target: CallTarget::Named { name }, args: fargs, .. } = &a.kind else { return None };
    if !cx.pure.contains(name) || !fargs.iter().all(|x| scalar_arg(x, cx)) {
        return None;
    }
    let pf = &program.functions[cx.fns[name]];
    let ok = pf.params.iter().all(|p| is_scalar_ty(&p.ty)) && &pf.ret_ty == param_ty && &a.ty == param_ty;
    ok.then_some(*name)
}

pub(crate) fn build_cx(program: &IrProgram) -> Cx<'_> {
    let fns = program.functions.iter().enumerate().map(|(i, f)| (f.name, i)).collect();
    let globals = program
        .top_lets
        .iter()
        .map(|t| t.var)
        .chain(program.modules.iter().flat_map(|m| m.top_lets.iter().map(|t| t.var)))
        .collect();
    let mut ctors = HashMap::new();
    for td in &program.type_decls {
        if let IrTypeDeclKind::Variant { cases, .. } = &td.kind {
            ctors.extend(cases.iter().map(|c| (c.name, td.name)));
        }
    }
    let mut cx = Cx { fns, pure: HashSet::new(), globals, ctors, decls: &program.type_decls };
    region_pure_fns(program, &mut cx);
    cx
}

fn rewrite_windows(program: &mut IrProgram) -> bool {
    let entries: HashSet<Sym> = program
        .functions
        .iter()
        .filter(|f| f.is_scoped_block_entry())
        .map(|f| f.name)
        .collect();
    let cx = build_cx(program);
    if cx.pure.is_empty() && entries.is_empty() {
        return false;
    }
    let discovery = if almide_base::env::flag("ALMIDE_REGION_OFF") {
        None
    } else {
        let sites = find_sites(program, &cx);
        (!sites.is_empty()).then(|| plan_twins(program, &cx, sites)).flatten()
    };
    let mut twinned_entries: HashSet<Sym> = HashSet::new();
    let mut fns: HashSet<Sym> = HashSet::new();
    let mut enums: HashSet<Sym> = HashSet::new();
    for entry in &entries {
        match declared_plan(program, &cx, *entry) {
            Some((f, e)) => {
                twinned_entries.insert(*entry);
                fns.extend(f);
                enums.extend(e);
            }
            None => {
                if almide_base::env::flag("ALMIDE_REGION_DEBUG") {
                    eprintln!("[region:native] declared window {entry} runs on ownership (its closure is not twin-able)");
                }
            }
        }
    }
    if let Some(plan) = &discovery {
        fns.extend(plan.fns.iter().copied());
        enums.extend(plan.enums.iter().copied());
    }
    if entries.is_empty() && discovery.is_none() {
        return false;
    }
    if !fns.is_empty() {
        synthesize_twins(program, &TwinPlan { sites: Vec::new(), enums, fns });
    }
    let admitted: HashSet<(Sym, Sym)> = discovery
        .iter()
        .flat_map(|p| p.sites.iter().map(|s| (s.consume, s.produce)))
        .collect();
    let mut declared = DeclaredRewriter { entries: &entries, twinned: &twinned_entries };
    let mut discovered = SiteRewriter { admitted: &admitted };
    for f in &mut program.functions {
        declared.visit_expr_mut(&mut f.body);
        discovered.visit_expr_mut(&mut f.body);
    }
    true
}

pub(crate) fn declared_plan(program: &IrProgram, cx: &Cx, entry: Sym) -> Option<(HashSet<Sym>, HashSet<Sym>)> {
    let mut fns: HashSet<Sym> = HashSet::new();
    let mut todo = vec![entry];
    while let Some(n) = todo.pop() {
        if !fns.insert(n) {
            continue;
        }
        let idx = *cx.fns.get(&n)?;
        let mut found = Vec::new();
        collect_named_callees(&program.functions[idx].body, &mut found);
        for c in found {
            if cx.ctors.contains_key(&c) || is_scalar_module_call(c.as_str()) {
                continue;
            }
            cx.fns.get(&c)?;
            todo.push(c);
        }
    }
    let mut enums: HashSet<Sym> = HashSet::new();
    for n in &fns {
        let f = &program.functions[cx.fns[n]];
        for t in named_types_in(f) {
            if variant_named(cx.decls, t) {
                enums.extend(admissible_enums(t, cx.decls)?);
            }
        }
    }
    if !closure_typable(program, cx, &fns, &enums) {
        return None;
    }
    if almide_base::env::flag("ALMIDE_REGION_DEBUG") {
        let mut names: Vec<&str> = fns.iter().map(|n| n.as_str()).collect();
        names.sort_unstable();
        eprintln!("[region:native] declared window {entry} twins {{{}}}", names.join(" "));
    }
    Some((fns, enums))
}

fn variant_named(decls: &[IrTypeDecl], n: Sym) -> bool {
    decls.iter().any(|td| td.name == n && matches!(td.kind, IrTypeDeclKind::Variant { .. }))
}

fn collect_named_callees(body: &IrExpr, out: &mut Vec<Sym>) {
    struct C<'a>(&'a mut Vec<Sym>);
    impl IrVisitor for C<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &e.kind {
                self.0.push(*name);
            }
            walk_expr(self, e);
        }
    }
    C(out).visit_expr(body);
}

struct DeclaredRewriter<'a> {
    entries: &'a HashSet<Sym>,
    twinned: &'a HashSet<Sym>,
}

impl IrMutVisitor for DeclaredRewriter<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        let IrExprKind::Call { target: CallTarget::Named { name }, args, type_args } = &e.kind else { return };
        if !self.entries.contains(name) {
            return;
        }
        let callee = if self.twinned.contains(name) { twin_name(*name) } else { *name };
        let call = IrExpr {
            kind: IrExprKind::Call {
                target: CallTarget::Named { name: callee },
                args: args.clone(),
                type_args: type_args.clone(),
            },
            ty: e.ty.clone(),
            span: e.span,
            def_id: None,
        };
        e.kind = IrExprKind::InlineRust {
            template: "almide_region_window(|| {call})".to_string(),
            args: vec![(sym("call"), call)],
        };
        e.def_id = None;
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
    }
}

pub(crate) fn find_sites(program: &IrProgram, cx: &Cx) -> Vec<Site> {
    struct Finder<'a> {
        program: &'a IrProgram,
        cx: &'a Cx<'a>,
        sites: Vec<Site>,
    }
    impl IrVisitor for Finder<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target, args, .. } = &e.kind
                && let Some(site) = window_site(target, args, self.program, self.cx)
            {
                self.sites.push(site);
            }
            walk_expr(self, e);
        }
    }
    let mut finder = Finder { program, cx, sites: Vec::new() };
    for f in &program.functions {
        finder.visit_expr(&f.body);
    }
    finder.sites
}

pub(crate) struct TwinPlan {
    pub sites: Vec<Site>,
    pub enums: HashSet<Sym>,
    pub fns: HashSet<Sym>,
}

pub(crate) fn plan_twins(program: &IrProgram, cx: &Cx, sites: Vec<Site>) -> Option<TwinPlan> {
    let mut enums: HashSet<Sym> = HashSet::new();
    let mut admitted: Vec<Site> = Vec::new();
    for s in sites {
        if let Some(set) = admissible_enums(s.heap_ty, cx.decls) {
            enums.extend(set);
            admitted.push(s);
        }
    }
    if admitted.is_empty() {
        return None;
    }
    let fns = callee_closure(program, cx, admitted.iter().flat_map(|s| [s.consume, s.produce]));
    if !closure_typable(program, cx, &fns, &enums) {
        return None;
    }
    if almide_base::env::flag("ALMIDE_REGION_DEBUG") {
        for s in &admitted {
            eprintln!("[region:native] window {}({}(..)) over {}", s.consume, s.produce, s.heap_ty);
        }
    }
    Some(TwinPlan { sites: admitted, enums, fns })
}

fn callee_closure(program: &IrProgram, cx: &Cx, roots: impl Iterator<Item = Sym>) -> HashSet<Sym> {
    struct Callees<'a>(&'a mut Vec<Sym>);
    impl IrVisitor for Callees<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &e.kind {
                self.0.push(*name);
            }
            walk_expr(self, e);
        }
    }
    let mut done: HashSet<Sym> = HashSet::new();
    let mut todo: Vec<Sym> = roots.collect();
    while let Some(n) = todo.pop() {
        if !cx.pure.contains(&n) || !done.insert(n) {
            continue;
        }
        let mut found = Vec::new();
        Callees(&mut found).visit_expr(&program.functions[cx.fns[&n]].body);
        todo.extend(found);
    }
    done
}

struct SiteRewriter<'a> {
    admitted: &'a HashSet<(Sym, Sym)>,
}

impl IrMutVisitor for SiteRewriter<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        if let Some(call) = self.window_call(e) {
            let template = "almide_region_window(|| {call})".to_string();
            e.kind = IrExprKind::InlineRust { template, args: vec![(sym("call"), call)] };
            e.def_id = None;
        }
    }
    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        walk_stmt_mut(self, s);
    }
}

impl SiteRewriter<'_> {
    fn window_call(&self, e: &IrExpr) -> Option<IrExpr> {
        let IrExprKind::Call { target: CallTarget::Named { name: consume }, args, type_args } = &e.kind else {
            return None;
        };
        let produce = args.iter().find_map(|a| match &a.kind {
            IrExprKind::Call { target: CallTarget::Named { name }, .. } if !is_scalar_ty(&a.ty) => Some(*name),
            _ => None,
        })?;
        if !self.admitted.contains(&(*consume, produce)) {
            return None;
        }
        let args = args.iter().cloned().map(|a| twin_produce_arg(a, produce)).collect();
        Some(IrExpr {
            kind: IrExprKind::Call { target: CallTarget::Named { name: twin_name(*consume) }, args, type_args: type_args.clone() },
            ty: e.ty.clone(),
            span: e.span,
            def_id: None,
        })
    }
}

fn twin_produce_arg(mut a: IrExpr, produce: Sym) -> IrExpr {
    let heap = !is_scalar_ty(&a.ty);
    if let IrExprKind::Call { target: CallTarget::Named { name }, .. } = &mut a.kind
        && *name == produce
        && heap
    {
        *name = twin_name(produce);
        a.ty = Ty::Named(twin_name(enum_name(&a.ty).expect("site enum")), Default::default());
        a.def_id = None;
    }
    a
}

pub(crate) fn twin_name(n: Sym) -> Sym {
    sym(&format!("{RGN_PREFIX}{}", n.as_str()))
}

fn verify_twins_closed(program: &IrProgram) -> Vec<String> {
    struct Check<'a> {
        fn_name: &'a str,
        out: &'a mut Vec<String>,
    }
    impl IrVisitor for Check<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Call { target: CallTarget::Named { name }, .. } => {
                    let n = name.as_str();
                    if !n.starts_with(RGN_PREFIX) && !is_scalar_module_call(n) {
                        self.out.push(format!("RegionWindow: twin `{}` calls non-twin `{n}`", self.fn_name));
                    }
                }
                IrExprKind::Call { target: CallTarget::Module { module, .. }, .. }
                    if !SCALAR_MODULES.contains(&module.as_str()) =>
                {
                    self.out.push(format!("RegionWindow: twin `{}` calls module `{module}`", self.fn_name));
                }
                IrExprKind::Call { target: CallTarget::Method { .. } | CallTarget::Computed { .. }, .. }
                | IrExprKind::Lambda { .. } => {
                    self.out.push(format!("RegionWindow: twin `{}` holds a computed call or lambda", self.fn_name));
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut out = Vec::new();
    for f in program.functions.iter().filter(|f| f.name.as_str().starts_with(RGN_PREFIX)) {
        Check { fn_name: f.name.as_str(), out: &mut out }.visit_expr(&f.body);
    }
    out
}
