use std::collections::{BTreeSet, HashMap};
use almide_ir::*;
use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_lang::types::{Ty, TypeConstructorId};
use super::graph::{bit, Edge, FnIx, Graph, NodeId, EFFECT_FN};
use super::callee::{bounds_of, dispatch_var, Callees, Conformer};
use super::index::{Index, Pools};
use almide_base::intern::Sym;
use super::{module_to_effect, runtime_name_to_effect};

pub(super) fn may_hold_fn(ty: &Ty) -> bool {
    match ty {
        Ty::Fn { .. } | Ty::TypeVar(_) | Ty::Unknown => true,
        Ty::Applied(TypeConstructorId::Option | TypeConstructorId::Result, args) => args.first().is_some_and(may_hold_fn),
        Ty::Named(..) => aliases::target(ty).is_some_and(|t| may_hold_fn(&t)),
        _ => false,
    }
}

pub(super) mod aliases {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use almide_ir::{IrProgram, IrTypeDeclKind};
    use almide_lang::types::Ty;

    thread_local! {
        static TABLE: RefCell<HashMap<String, Ty>> = RefCell::new(HashMap::new());
    }

    /// Installs `program`'s aliases until the guard drops.
    pub struct Scope;

    impl Scope {
        pub fn new(program: &IrProgram) -> Scope {
            let mut table = HashMap::new();
            let decls = program.type_decls.iter().map(|d| (None, d))
                .chain(program.modules.iter().flat_map(|m| m.type_decls.iter().map(move |d| (Some(m.name), d))));
            for (module, d) in decls {
                if let IrTypeDeclKind::Alias { target } = &d.kind {
                    table.insert(d.name.to_string(), target.clone());
                    if let Some(m) = module {
                        table.insert(format!("{}.{}", m, d.name), target.clone());
                    }
                }
            }
            TABLE.with(|t| *t.borrow_mut() = table);
            Scope
        }
    }

    impl Drop for Scope {
        fn drop(&mut self) {
            TABLE.with(|t| t.borrow_mut().clear());
        }
    }

    /// The alias `ty` names, followed to a non-alias (bounded: a cycle is
    /// refused by the checker, the bound only keeps this total).
    pub fn target(ty: &Ty) -> Option<Ty> {
        let mut cur = ty.clone();
        let mut hops = 0;
        while let Ty::Named(name, _) = &cur {
            let next = TABLE.with(|t| {
                let t = t.borrow();
                t.get(name.as_str()).or_else(|| name.as_str().rsplit_once('.').and_then(|(_, n)| t.get(n))).cloned()
            })?;
            cur = next;
            hops += 1;
            if hops > 16 {
                return None;
            }
        }
        (hops > 0).then_some(cur)
    }
}

pub(super) fn loc(span: Option<Span>) -> String {
    span.map_or_else(|| "unknown line".to_string(), |s| format!("line {}:{}", s.line, s.col))
}

#[derive(Default)]
pub(super) struct Shared {
    /// Functions taken as a value (`FnRef`): wired after every scan.
    pub taken: BTreeSet<FnIx>,
    /// One global node per record field name.
    pub fields: HashMap<Sym, NodeId>,
    pub calls: Vec<(FnIx, FnIx)>,
    pub unknown: Vec<FnIx>,
    pub lambdas: Vec<(FnIx, NodeId)>,
    pub types: super::typeslots::TypeSlots,
}

pub(super) struct Scan<'g, 'a> {
    pub g: &'g mut Graph,
    pub ix: &'g Index<'a>,
    pub pools: &'g Pools,
    pub callees: &'g Callees,
    pub sh: &'g mut Shared,
    pub table: usize,
    pub scope: FnIx,
    pub params: HashMap<VarId, usize>,
    pub locals: HashMap<VarId, NodeId>,
    pub syms: HashMap<usize, NodeId>,
    pub performer: NodeId,
    /// Where a `guard … else v` early return goes: the function's return
    /// node, or `None` inside a lambda (its result is untracked).
    pub ret_target: Option<NodeId>,
}

impl Scan<'_, '_> {
    pub(crate) fn bind_locals(&mut self, body: &IrExpr) {
        struct Binds(Vec<VarId>);
        impl IrVisitor for Binds {
            fn visit_stmt(&mut self, s: &IrStmt) {
                if let IrStmtKind::Bind { var, ty, .. } = &s.kind
                    && may_hold_fn(ty)
                {
                    self.0.push(*var);
                }
                walk_stmt(self, s);
            }
        }
        let mut b = Binds(Vec::new());
        b.visit_expr(body);
        for v in b.0 {
            let n = self.g.node(None);
            self.locals.insert(v, n);
        }
    }

    pub fn flow(&mut self, e: &IrExpr) -> Option<NodeId> {
        match &e.kind {
            IrExprKind::Var { id } => self.read_var(*id, &e.ty),
            IrExprKind::FnRef { name } | IrExprKind::ClosureCreate { func_name: name, .. } => self.fn_ref(name),
            IrExprKind::Lambda { body, .. } => Some(self.lambda(body, e.span)),
            IrExprKind::Call { target, args, .. } | IrExprKind::TailCall { target, args } => self.call(target, args, e),
            IrExprKind::RuntimeCall { symbol, args } => {
                self.g.site = e.span;
                let label = format!("{} ({})", almide_ir::effect::runtime_symbol_shown(symbol), loc(e.span));
                if almide_ir::effect::runtime_symbol_classified(symbol) {
                    self.perform(runtime_name_to_effect(symbol), label.clone());
                } else {
                    self.perform_unknown(label.clone());
                }
                self.perform_effect_fn(almide_ir::effect::runtime_symbol_is_effect(symbol), label);
                self.opaque_call(args, &e.ty)
            }
            IrExprKind::If { cond, then, else_ } => {
                self.consume(cond);
                let branches = [self.flow(then), self.flow(else_)];
                self.join(&branches)
            }
            IrExprKind::Match { subject, arms } => self.match_(subject, arms),
            IrExprKind::Block { .. } if almide_ir::effect::is_failing_assert_arm(e) => None,
            IrExprKind::Block { stmts, expr } => {
                for s in stmts {
                    self.visit_stmt(s);
                }
                expr.as_deref().and_then(|t| self.flow(t))
            }
            IrExprKind::Member { object, field } | IrExprKind::OptionalChain { expr: object, field } => {
                self.consume(object);
                if !may_hold_fn(&e.ty) {
                    return None;
                }
                let f = Some(self.field(*field));
                let p = self.untracked(&e.ty);
                self.join(&[f, p])
            }
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } | IrExprKind::ToOption { expr }
            | IrExprKind::Clone { expr } | IrExprKind::Deref { expr } | IrExprKind::Borrow { expr, .. }
            | IrExprKind::BoxNew { expr } | IrExprKind::RcWrap { expr, .. } => self.flow(expr),
            IrExprKind::ResultOk { expr } | IrExprKind::OptionSome { expr } => {
                let v = self.flow(expr);
                self.escape(v, &expr.ty);
                v
            }
            IrExprKind::Record { fields, .. } | IrExprKind::SpreadRecord { fields, .. } => {
                if let IrExprKind::SpreadRecord { base, .. } = &e.kind {
                    self.consume(base);
                }
                record_fields(self, fields);
                None
            }
            IrExprKind::UnwrapOr { expr, fallback } => {
                let both = [self.flow(expr), self.flow(fallback)];
                self.join(&both)
            }
            IrExprKind::Fan { exprs } => {
                self.perform(vec![almide_ir::effect::Effect::Fan], format!("fan ({})", loc(e.span)));
                exprs.iter().for_each(|x| self.consume(x));
                None
            }
            IrExprKind::IterChain { source, steps, collector, .. } => self.iter_chain(source, steps, collector, &e.ty),
            _ => {
                walk_expr(self, e);
                self.untracked(&e.ty)
            }
        }
    }

    fn iter_chain(&mut self, source: &IrExpr, steps: &[IterStep], collector: &IterCollector, ty: &Ty) -> Option<NodeId> {
        self.consume(source);
        let lambdas = steps.iter().filter_map(IterStep::lambda).chain(collector.lambda());
        for l in lambdas {
            let v = self.flow(l);
            self.run(v);
        }
        if let IterCollector::Fold { init, .. } = collector {
            self.consume(init);
        }
        self.untracked(ty)
    }

    /// Evaluates `e` for what it performs; a fn value it yields escapes.
    pub fn consume(&mut self, e: &IrExpr) {
        let v = self.flow(e);
        self.escape(v, &e.ty);
    }

    /// A fn value leaves every tracked position: callers of untracked values
    /// of a type it may share are charged with it.
    pub fn escape(&mut self, v: Option<NodeId>, ty: &Ty) {
        if let Some(v) = v.filter(|_| may_hold_fn(ty) && !super::index::is_bare_typevar(ty)) {
            let to = self.pools.write(self.g, ty);
            self.g.push(Edge::Concretize { to, from: v, scope: self.scope });
        }
    }

    fn untracked(&mut self, ty: &Ty) -> Option<NodeId> {
        if !may_hold_fn(ty) || super::index::is_bare_typevar(ty) {
            return None;
        }
        Some(self.pools.read(self.g, ty))
    }

    fn run(&mut self, v: Option<NodeId>) {
        if let Some(v) = v {
            self.g.copy(self.performer, v);
        }
    }

    fn perform(&mut self, cats: Vec<almide_ir::effect::Effect>, label: String) {
        let mask = cats.into_iter().fold(0, |m, c| m | bit(c));
        if mask != 0 {
            self.g.push(Edge::Const { to: self.performer, cats: mask, sym: None, label: Some(label) });
        }
    }

    fn perform_unknown(&mut self, label: String) {
        let label = format!("unclassified call {label}");
        self.perform(almide_ir::effect::unknown_call_effects(), label.clone());
        self.g.push(Edge::Const { to: self.performer, cats: super::graph::EVERY_NATIVE, sym: None, label: Some(label) });
        self.sh.unknown.push(self.scope);
    }

    fn dispatch(&mut self, tv: &str, method: &str, bounds: &[String], vals: Vec<Option<NodeId>>, args: &[IrExpr], e: &IrExpr) -> Option<NodeId> {
        let label = format!("{} ({})", method, loc(e.span));
        let mut rets = Vec::new();
        let mut by_type = Vec::new();
        let performer = self.performer;
        for (of, c) in self.callees.conformers(self.ix, self.table, method, bounds) {
            let n = self.g.node(Some(label.clone()));
            self.performer = n;
            match c {
                Conformer::Scanned { f, stdlib } => {
                    if let Some((m, func)) = stdlib {
                        self.perform(module_to_effect(&m, &func), label.clone());
                    }
                    rets.push(self.user_call(f, vals.clone(), args, e));
                }
                Conformer::Declared { module, func } => {
                    self.perform(module_to_effect(&module, &func), label.clone());
                    let is_effect = almide_ir::effect::stdlib_fn_is_effect(&module, &func);
                    self.perform_effect_fn(is_effect, label.clone());
                }
            }
            by_type.push((of, n));
        }
        self.performer = performer;
        let base = self.g.param_in[self.scope].len();
        let pos = self.sh.types.slot(self.scope, base, tv, method, by_type);
        self.g.push(Edge::Const { to: self.performer, cats: 0, sym: Some(pos), label: Some(label) });
        self.opaque_call_vals(&vals, args, &e.ty);
        rets.push(self.untracked(&e.ty));
        self.join(&rets)
    }

    fn perform_effect_fn(&mut self, is_effect: bool, label: String) {
        if is_effect {
            self.g.push(Edge::Const { to: self.performer, cats: EFFECT_FN, sym: None, label: Some(label) });
        }
    }

    fn join(&mut self, vs: &[Option<NodeId>]) -> Option<NodeId> {
        let some: Vec<NodeId> = vs.iter().flatten().copied().collect();
        match some.as_slice() {
            [] => None,
            [one] => Some(*one),
            many => {
                let t = self.g.node(None);
                many.iter().for_each(|&m| self.g.copy(t, m));
                Some(t)
            }
        }
    }

    fn match_(&mut self, subject: &IrExpr, arms: &[IrMatchArm]) -> Option<NodeId> {
        self.consume(subject);
        let mut bodies = Vec::with_capacity(arms.len());
        for arm in arms {
            walk_pattern(self, &arm.pattern);
            if let Some(guard) = &arm.guard {
                self.consume(guard);
            }
            bodies.push(self.flow(&arm.body));
        }
        self.join(&bodies)
    }

    fn field(&mut self, name: Sym) -> NodeId {
        if let Some(&n) = self.sh.fields.get(&name) {
            return n;
        }
        let n = self.g.node(Some(format!("field `{name}`")));
        self.sh.fields.insert(name, n);
        n
    }

    fn read_var(&mut self, id: VarId, ty: &Ty) -> Option<NodeId> {
        if let Some(&i) = self.params.get(&id) {
            return Some(self.sym(i));
        }
        if let Some(&n) = self.locals.get(&id).or_else(|| self.ix.toplets[self.table].get(&id)) {
            return Some(n);
        }
        self.untracked(ty)
    }

    /// The node `{arg i}` of the scope function.
    pub fn sym_node(&mut self, i: usize) -> NodeId {
        self.sym(i)
    }

    fn sym(&mut self, i: usize) -> NodeId {
        if let Some(&n) = self.syms.get(&i) {
            return n;
        }
        let n = self.g.node(None);
        self.g.push(Edge::Const { to: n, cats: 0, sym: Some(i), label: None });
        self.syms.insert(i, n);
        n
    }

    fn callee_effects(&self, f: FnIx, module: &str, func: &str) -> Vec<almide_ir::effect::Effect> {
        self.ix.reviewed_effects(f).unwrap_or_else(|| module_to_effect(module, func))
    }

    fn fn_ref(&mut self, name: &str) -> Option<NodeId> {
        if let Some(f) = self.ix.resolve(self.table, name) {
            self.sh.taken.insert(f);
            self.sh.calls.push((self.scope, f));
            let val = self.ix.fns[f].fn_val;
            let cats = match name.split_once('.') {
                Some((m, func)) if self.ix.is_stdlib_fn(f) => self.callee_effects(f, m, func).into_iter().fold(0, |a, c| a | bit(c)),
                _ => 0,
            };
            if cats == 0 {
                return Some(val);
            }
            let n = self.g.node(None);
            self.g.copy(n, val);
            self.g.push(Edge::Const { to: n, cats, sym: None, label: Some(name.to_string()) });
            return Some(n);
        }
        let declared = name.split_once('.').is_some_and(|(m, f)| almide_ir::effect::stdlib_declares(m, f));
        let cat = if declared {
            name.split_once('.').map(|(m, f)| module_to_effect(m, f)).unwrap_or_default()
        } else if almide_ir::effect::runtime_symbol_classified(name) {
            runtime_name_to_effect(name)
        } else if let Some(c) = almide_ir::effect::builtin_call_effects(name) {
            c
        } else if let Some(c) = almide_ir::effect::derived_helper_effect(name) {
            c
        } else {
            almide_ir::effect::unknown_call_effects()
        };
        let effect = name.split_once('.').is_some_and(|(m, f)| almide_ir::effect::stdlib_fn_is_effect(m, f))
            || almide_ir::effect::runtime_symbol_is_effect(name);
        let cats = cat.into_iter().fold(0, |m, c| m | bit(c)) | if effect { EFFECT_FN } else { 0 };
        (cats != 0).then(|| {
            let n = self.g.node(None);
            self.g.push(Edge::Const { to: n, cats, sym: None, label: Some(name.to_string()) });
            n
        })
    }

    fn lambda(&mut self, body: &IrExpr, span: Option<Span>) -> NodeId {
        let label = format!("closure ({} in {})", loc(span), self.g.fn_names[self.scope]);
        let l = self.g.node(Some(label));
        self.sh.lambdas.push((self.scope, l));
        let saved = (self.performer, self.ret_target.take());
        self.performer = l;
        let tail = self.flow(body);
        self.escape(tail, &body.ty);
        (self.performer, self.ret_target) = saved;
        l
    }

    fn call(&mut self, target: &CallTarget, args: &[IrExpr], e: &IrExpr) -> Option<NodeId> {
        match target {
            CallTarget::Named { name } => {
                let vals: Vec<Option<NodeId>> = args.iter().map(|a| self.flow(a)).collect();
                self.g.site = e.span;
                if let Some(f) = self.ix.resolve(self.table, name) {
                    return self.user_call(f, vals, args, e);
                }
                let label = format!("{} ({})", name, loc(e.span));
                if let Some((tv, method)) = dispatch_var(name, self.ix.fns[self.scope].func) {
                    let bounds = bounds_of(tv, self.ix.fns[self.scope].func);
                    return self.dispatch(tv, method, &bounds, vals, args, e);
                }
                let builtin = almide_ir::effect::builtin_call_effects(name);
                let own = if builtin.is_none() { self.callees.program_fns(name) } else { Vec::new() };
                if !own.is_empty() {
                    let mut rets = Vec::new();
                    for f in own {
                        rets.push(self.user_call(f, vals.clone(), args, e));
                    }
                    return self.join(&rets);
                }
                if let Some((m, base)) = name.split_once('.').and_then(|(m, f)| almide_ir::mono_name::mono_instance_base(f).map(|b| (m, b))) {
                    if let Some(f) = self.ix.resolve(self.table, &format!("{m}.{base}")) {
                        if self.ix.is_stdlib_fn(f) {
                            self.perform(self.callee_effects(f, m, base), label.clone());
                        }
                        return self.user_call(f, vals, args, e);
                    }
                    self.perform(module_to_effect(m, base), label.clone());
                    self.perform_effect_fn(almide_ir::effect::stdlib_fn_is_effect(m, base), label);
                    self.store_args(&vals, args);
                    return self.untracked(&e.ty);
                }
                if builtin.is_none()
                    && let Some(m) = self.ix.stdlib_module(self.table).map(str::to_string)
                    && almide_ir::effect::stdlib_declares(&m, name)
                {
                    self.perform(module_to_effect(&m, name), label.clone());
                    self.perform_effect_fn(almide_ir::effect::stdlib_fn_is_effect(&m, name), label);
                    self.store_args(&vals, args);
                    return self.untracked(&e.ty);
                }
                let cats = if builtin.is_some() {
                    builtin
                } else if almide_ir::effect::runtime_symbol_classified(name) {
                    Some(runtime_name_to_effect(name))
                } else if self.callees.is_constructor(name, &e.ty) {
                    Some(Vec::new())
                } else {
                    almide_ir::effect::derived_helper_effect(name)
                };
                match cats {
                    Some(c) => self.perform(c, label.clone()),
                    None => self.perform_unknown(label.clone()),
                }
                self.perform_effect_fn(almide_ir::effect::runtime_symbol_is_effect(name), label);
                self.store_args(&vals, args);
                self.untracked(&e.ty)
            }
            CallTarget::Module { module, func, .. } => {
                let vals: Vec<Option<NodeId>> = args.iter().map(|a| self.flow(a)).collect();
                self.g.site = e.span;
                let label = format!("{}.{} ({})", module, func, loc(e.span));
                let held = self.ix.resolve(self.table, &format!("{module}.{func}"));
                if held.is_none_or(|f| self.ix.is_stdlib_fn(f)) && almide_ir::effect::stdlib_fn_judges_a_place(module.as_str(), func.as_str()) {
                    return self.untracked(&e.ty);
                }
                if let Some(f) = self.ix.resolve(self.table, &format!("{module}.{func}")) {
                    if self.ix.is_stdlib_fn(f) {
                        self.perform(self.callee_effects(f, module, func), label);
                    }
                    return self.user_call(f, vals, args, e);
                }
                let func = almide_ir::mono_name::mono_instance_base(func.as_str()).unwrap_or(func.as_str());
                if let Some(f) = self.ix.resolve(self.table, &format!("{module}.{func}")) {
                    if self.ix.is_stdlib_fn(f) {
                        self.perform(self.callee_effects(f, module, func), label);
                    }
                    return self.user_call(f, vals, args, e);
                }
                self.perform(module_to_effect(module, func), label);
                let is_effect = almide_ir::effect::stdlib_fn_is_effect(module.as_str(), func);
                self.perform_effect_fn(is_effect, format!("{}.{} ({})", module, func, loc(e.span)));
                if let Some(uses) = almide_ir::effect::stdlib_param_uses(module.as_str(), func) {
                    for (i, (v, a)) in vals.iter().zip(args).enumerate() {
                        let u = uses.get(i).copied().unwrap_or(almide_ir::effect::ParamUse { runs: true, keeps: true });
                        if u.runs {
                            self.run(*v);
                        }
                        if u.keeps {
                            self.escape(*v, &a.ty);
                        }
                    }
                    return self.untracked(&e.ty);
                }
                self.opaque_call_vals(&vals, args, &e.ty)
            }
            CallTarget::Method { object, method } => {
                let vals: Vec<Option<NodeId>> =
                    std::iter::once(object.as_ref()).chain(args.iter()).map(|a| self.flow(a)).collect();
                self.g.site = e.span;
                let all: Vec<IrExpr> = std::iter::once((**object).clone()).chain(args.iter().cloned()).collect();
                if let Some(f) = self.ix.resolve(self.table, method) {
                    return self.user_call(f, vals, &all, e);
                }
                if let Ty::TypeVar(tv) = &object.ty {
                    let requirement = method.as_str().strip_prefix(&format!("{tv}.")).unwrap_or(method.as_str()).to_string();
                    let bounds = bounds_of(tv.as_str(), self.ix.fns[self.scope].func);
                    return self.dispatch(tv.as_str(), &requirement, &bounds, vals, &all, e);
                }
                self.perform_unknown(format!("{} ({})", method, loc(e.span)));
                self.opaque_call_vals(&vals, &all, &e.ty)
            }
            CallTarget::Computed { callee } => {
                let c = self.flow(callee);
                self.g.site = e.span;
                self.run(c);
                let vals: Vec<Option<NodeId>> = args.iter().map(|a| self.flow(a)).collect();
                self.store_args(&vals, args);
                self.untracked(&e.ty)
            }
        }
    }

    fn opaque_call(&mut self, args: &[IrExpr], ret: &Ty) -> Option<NodeId> {
        let vals: Vec<Option<NodeId>> = args.iter().map(|a| self.flow(a)).collect();
        self.opaque_call_vals(&vals, args, ret)
    }

    fn opaque_call_vals(&mut self, vals: &[Option<NodeId>], args: &[IrExpr], ret: &Ty) -> Option<NodeId> {
        vals.iter().for_each(|&v| self.run(v));
        self.store_args(vals, args);
        self.untracked(ret)
    }

    fn store_args(&mut self, vals: &[Option<NodeId>], args: &[IrExpr]) {
        for (v, a) in vals.iter().zip(args) {
            self.escape(*v, &a.ty);
        }
    }

    fn user_call(&mut self, f: FnIx, mut vals: Vec<Option<NodeId>>, args: &[IrExpr], e: &IrExpr) -> Option<NodeId> {
        self.sh.calls.push((self.scope, f));
        if let Some(func) = self.ix.fns[f].func.filter(|func| super::is_foreign_bodied(func)) {
            return self.foreign_call(f, func, vals, args, e);
        }
        if let Some(func) = self.ix.fns[f].func {
            for (i, (v, a)) in vals.iter().zip(args).enumerate() {
                if func.params.get(i).is_some_and(|p| super::index::is_bare_typevar(&p.ty)) {
                    self.escape(*v, &a.ty);
                }
            }
        }
        let arity = self.g.param_in[f].len();
        vals.resize(arity.max(vals.len()), None);
        for (i, v) in vals.iter_mut().enumerate().take(arity) {
            match v {
                Some(a) => self.g.push(Edge::Concretize { to: self.g.param_in[f][i], from: *a, scope: self.scope }),
                None => *v = Some(self.g.param_in[f][i]),
            }
        }
        let (own, ret) = (self.ix.fns[f].own, self.ix.fns[f].ret);
        let mut binds = std::collections::HashMap::new();
        if let Some(func) = self.ix.fns[f].func {
            for (p, a) in func.params.iter().zip(args) {
                super::typeslots::bind(&p.ty, &a.ty, &mut binds);
            }
        }
        let caller_generics = self.ix.fns[self.scope].func.map(super::typeslots::type_vars_of).unwrap_or_default();
        let first = self.g.edges.len();
        self.g.push(Edge::Inst { to: self.performer, src: own, callee: f, args: vals.clone() });
        let t = self.g.node(None);
        self.g.push(Edge::Inst { to: t, src: ret, callee: f, args: vals.clone() });
        self.sh.types.calls.push(super::typeslots::GenericCall { caller: self.scope, caller_generics, callee: f, edges: vec![first, first + 1], args: vals, binds });
        if self.ix.fns[f].func.is_some_and(|func| super::index::is_bare_typevar(&func.ret_ty))
            && let Some(p) = self.untracked(&e.ty)
        {
            self.g.copy(t, p);
        }
        Some(t)
    }
}

impl Scan<'_, '_> {
    fn foreign_call(&mut self, f: FnIx, func: &IrFunction, vals: Vec<Option<NodeId>>, args: &[IrExpr], e: &IrExpr) -> Option<NodeId> {
        let own = self.ix.fns[f].own;
        for (i, (v, a)) in vals.iter().zip(args).enumerate() {
            let callback = func.params.get(i).is_some_and(|p| matches!(p.ty, Ty::Fn { .. }));
            if !callback {
                self.escape(*v, &a.ty);
            }
        }
        self.g.push(Edge::Inst { to: self.performer, src: own, callee: f, args: vals });
        self.untracked(&e.ty)
    }
}

impl IrVisitor for Scan<'_, '_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.consume(e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Bind { var, value, .. } | IrStmtKind::Assign { var, value } => {
                let v = self.flow(value);
                match (v, self.locals.get(var).copied()) {
                    (Some(v), Some(l)) => self.g.copy(l, v),
                    (v, _) => self.escape(v, &value.ty),
                }
            }
            IrStmtKind::FieldAssign { field, value, .. } => {
                let v = self.flow(value);
                if let Some(v) = v {
                    let to = self.field(*field);
                    self.g.push(Edge::Concretize { to, from: v, scope: self.scope });
                }
            }
            IrStmtKind::Guard { cond, else_ } => {
                self.consume(cond);
                let v = self.flow(else_);
                match (v, self.ret_target) {
                    (Some(v), Some(r)) => self.g.copy(r, v),
                    (v, _) => self.escape(v, &else_.ty),
                }
            }
            IrStmtKind::Expr { expr } => {
                self.flow(expr);
            }
            _ => walk_stmt(self, s),
        }
    }
}

pub(super) fn record_fields(scan: &mut Scan<'_, '_>, fields: &[(Sym, IrExpr)]) {
    for (name, value) in fields {
        let v = scan.flow(value);
        if let Some(v) = v {
            let to = scan.field(*name);
            scan.g.push(Edge::Concretize { to, from: v, scope: scan.scope });
        }
        scan.escape(v, &value.ty);
    }
}
