use crate::fan_requests::{at, is_module_call, list, module_call, owned_param, request_of};
use almide_base::intern::{sym, Sym};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrPattern, IrProgram, IrStmt, IrStmtKind, IrStringPart, Mutability, VarId, VarTable};
use almide_types::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) type Key = (Option<Sym>, Sym);

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Over {
    Http,
    Sleep,
}

impl Over {
    pub(crate) fn module(self) -> &'static str {
        match self {
            Over::Http => "http",
            Over::Sleep => "env",
        }
    }

    fn step(self) -> &'static str {
        match self {
            Over::Http => "HttpStep",
            Over::Sleep => "NapStep",
        }
    }

    fn stepped(self, name: Sym) -> Sym {
        sym(&match self {
            Over::Http => format!("{}__fan_steps", name.as_str()),
            Over::Sleep => format!("{}__fan_naps", name.as_str()),
        })
    }
}

pub(crate) struct Known {
    orders_a_fan: fn(&str, &str) -> bool,
    waiting: BTreeSet<Key>,
    asking: BTreeSet<Key>,
    ordered: BTreeSet<Key>,
    total: BTreeSet<Key>,
    ctors: BTreeSet<Sym>,
    declared: BTreeSet<Key>,
    methods: BTreeMap<String, Vec<Key>>,
    races: bool,
    pub(crate) bodies: BTreeMap<Key, IrFunction>,
    blocking: BTreeSet<Key>,
    ending: BTreeSet<Key>,
}

pub fn rewrite(ir: &mut IrProgram, orders: fn(&str, &str) -> bool) {
    let known = Known::of(ir, orders);
    let mut wanted = BTreeSet::new();
    if known.races {
        crate::fan_first::overlap(None, &mut ir.functions, &mut ir.var_table, &known, &mut wanted);
        for m in ir.modules.iter_mut() {
            crate::fan_first::overlap(Some(m.name), &mut m.functions, &mut m.var_table, &known, &mut wanted);
        }
    }
    rewrite_in(None, &mut ir.functions, &mut ir.var_table, &known, &mut wanted);
    for m in ir.modules.iter_mut() {
        rewrite_in(Some(m.name), &mut m.functions, &mut m.var_table, &known, &mut wanted);
    }
    let mut made = BTreeSet::new();
    while let Some(want) = wanted.iter().find(|k| !made.contains(*k)).copied() {
        made.insert(want);
        let (key, over) = want;
        let (functions, vars) = match key.0 {
            None => (&mut ir.functions, &mut ir.var_table),
            Some(name) => match ir.modules.iter_mut().find(|m| m.name == name) {
                Some(m) => (&mut m.functions, &mut m.var_table),
                None => continue,
            },
        };
        let Some(f) = functions.iter().find(|f| f.name == key.1).cloned() else { continue };
        let f = stepped_fn(key.0, f, over, vars, &known, &mut wanted);
        functions.push(f);
    }
}

pub(crate) fn stepped_fn(module: Option<Sym>, mut f: IrFunction, over: Over, vars: &mut VarTable, known: &Known, wanted: &mut BTreeSet<(Key, Over)>) -> IrFunction {
    let out = Ty::TypeVar(sym(OUT));
    let then_ty = Ty::Fn { params: vec![f.ret_ty.clone()], ret: Box::new(step_ty(over, &out)), is_effect: false };
    let then = vars.alloc(sym("__fan_then"), then_ty.clone(), Mutability::Let, None);
    let mut b = Builder { module, vars, known, wanted, asks: 0, over, out: out.clone(), then: Some((then, then_ty.clone())), lane: None, muts: Vec::new(), turns: Vec::new(), failed: false };
    let started = Ty::result(step_ty(over, &out), Ty::String);
    let step = b.stepped(f.body, &f.ret_ty);
    f.body = at(IrExprKind::ResultOk { expr: Box::new(step) }, started.clone(), None);
    f.name = over.stepped(f.name);
    f.ret_ty = started;
    f.params.push(owned_param(then, "__fan_then", then_ty));
    f.generics = Some(vec![out_param()]);
    f.def_id = None;
    f
}

fn rewrite_in(module: Option<Sym>, functions: &mut [IrFunction], vars: &mut VarTable, known: &Known, wanted: &mut BTreeSet<(Key, Over)>) {
    let mut v = Fans(Builder::over(module, vars, known, wanted, Over::Http, Ty::Unit));
    for f in functions.iter_mut() {
        v.visit_expr_mut(&mut f.body);
    }
}

const OUT: &str = "T";

fn out_param() -> almide_lang::ast::GenericParam {
    almide_lang::ast::GenericParam { name: sym(OUT), bounds: None, bound_refs: None, bound_spans: Vec::new(), structural_bound: None }
}

fn step_ty(over: Over, t: &Ty) -> Ty {
    Ty::Named(sym(over.step()), vec![t.clone()].into())
}

fn is_step(t: &Ty) -> bool {
    matches!(t, Ty::Named(name, _) if [Over::Http, Over::Sleep].iter().any(|o| o.step() == name.as_str()))
}

fn last_name(name: Sym) -> &'static str {
    let name: &'static str = name.as_str();
    name.rsplit_once('.').map_or(name, |(_, last)| last)
}

fn callee_key(module: Option<Sym>, target: &CallTarget) -> Option<Key> {
    match target {
        CallTarget::Named { name } => Some((module, *name)),
        CallTarget::Module { module, func, .. } => Some((Some(*module), *func)),
        _ => None,
    }
}

impl Known {
    fn of(ir: &IrProgram, orders_a_fan: fn(&str, &str) -> bool) -> Self {
        let ctors = ir.type_decls.iter().chain(ir.modules.iter().flat_map(|m| m.type_decls.iter()))
            .filter_map(|d| match &d.kind {
                almide_ir::IrTypeDeclKind::Variant { cases, .. } => Some(cases.iter().map(|c| c.name)),
                _ => None,
            })
            .flatten()
            .collect();
        let mut known = Known { orders_a_fan, waiting: BTreeSet::new(), asking: BTreeSet::new(), ordered: BTreeSet::new(), total: BTreeSet::new(), ctors, declared: BTreeSet::new(), methods: BTreeMap::new(), races: almide_ir::runtime_use::uses_a_race(ir) && crate::fuel::omega_replay() < 0, bodies: BTreeMap::new(), blocking: BTreeSet::new(), ending: BTreeSet::new() };
        let all: Vec<(Option<Sym>, &IrFunction)> = ir.functions.iter().map(|f| (None, f))
            .chain(ir.modules.iter().flat_map(|m| m.functions.iter().map(|f| (Some(m.name), f))))
            .filter(|(_, f)| !f.is_test && f.generics.is_none() && f.extern_attrs.is_empty() && f.export_attrs.is_empty()
                && !f.has_attrs_besides_effect_origin() && f.mutated_params.is_empty() && f.params.iter().all(|p| !p.is_mut))
            .collect();
        let every: Vec<(Option<Sym>, &IrFunction)> = ir.functions.iter().map(|f| (None, f))
            .chain(ir.modules.iter().flat_map(|m| m.functions.iter().map(|f| (Some(m.name), f))))
            .collect();
        for (module, f) in &every {
            known.declared.insert((*module, f.name));
            if module.is_some() || f.name.as_str().contains('.') {
                known.methods.entry(last_name(f.name).to_string()).or_default().push((*module, f.name));
            }
        }
        loop {
            let before = known.sizes();
            for (module, f) in &every {
                let key = (*module, f.name);
                if !known.ordered.contains(&key) && known.mentions(*module, &f.body, Known::orders) {
                    known.ordered.insert(key);
                }
                if !known.asking.contains(&key) && known.mentions(*module, &f.body, Known::asks) {
                    known.asking.insert(key);
                }
                if known.races && !known.blocking.contains(&key) && known.mentions(*module, &f.body, Known::blocks_here) {
                    known.blocking.insert(key);
                }
                if known.races && !known.ending.contains(&key) && known.ends(*module, &f.body) {
                    known.ending.insert(key);
                }
            }
            for (module, f) in &all {
                let key = (*module, f.name);
                if !f.is_effect && known.total(*module, &f.body) {
                    known.total.insert(key);
                }
                if f.is_effect && f.name.as_str() != "main" && f.ret_ty.is_result() && (f.body.ty == f.ret_ty || known.races && f.body.ty == Ty::Never) && known.mentions_wait(*module, &f.body) {
                    known.waiting.insert(key);
                }
            }
            if before == known.sizes() {
                if known.races {
                    known.bodies = every.iter().map(|(module, f)| ((*module, f.name), (*f).clone())).filter(|(key, _)| known.waiting.contains(key)).collect();
                }
                return known;
            }
        }
    }

    fn sizes(&self) -> [usize; 6] {
        [&self.waiting, &self.asking, &self.ordered, &self.total, &self.blocking, &self.ending].map(BTreeSet::len)
    }

    pub(crate) fn mentions(&self, module: Option<Sym>, e: &IrExpr, is: fn(&Known, Option<Sym>, &IrExpr) -> bool) -> bool {
        struct Find<'a>(&'a Known, Option<Sym>, fn(&Known, Option<Sym>, &IrExpr) -> bool, bool);
        impl almide_ir::visit::IrVisitor for Find<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                self.3 = self.3 || (self.2)(self.0, self.1, e);
                if !self.3 {
                    almide_ir::visit::walk_expr(self, e);
                }
            }
        }
        let mut find = Find(self, module, is, false);
        almide_ir::visit::IrVisitor::visit_expr(&mut find, e);
        find.3
    }

    pub(crate) fn mentions_wait(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        self.mentions(module, e, Known::waits)
    }

    fn waits(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        request_of(e, &|_| true).is_some() || nap_of(e).is_some() || self.callee(module, e).is_some()
    }

    fn asks(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        request_of(e, &|_| true).is_some() || self.named(module, e).is_some_and(|key| self.asking.contains(&key))
    }

    fn orders(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        let unseen = match &e.kind {
            IrExprKind::Call { target: CallTarget::Computed { callee }, .. } => !matches!(callee.kind, IrExprKind::Lambda { .. }),
            IrExprKind::Call { target: CallTarget::Method { method, .. }, .. } => self.method_orders(*method),
            IrExprKind::Call { target: CallTarget::Named { name }, .. } if name.as_str().contains('.') && !self.declared.contains(&(module, *name)) && !self.ctors.contains(name) => self.method_orders(*name),
            IrExprKind::RuntimeCall { .. } => true,
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => (self.orders_a_fan)(module.as_str(), func.as_str()),
            _ => false,
        };
        unseen || self.named(module, e).is_some_and(|key| self.ordered.contains(&key))
    }

    pub(crate) fn waits_over(&self, module: Option<Sym>, bodies: &[&IrExpr]) -> Option<Over> {
        let some = |is: fn(&Known, Option<Sym>, &IrExpr) -> bool| bodies.iter().any(|b| self.mentions(module, b, is));
        some(Known::waits).then(|| if some(Known::asks) { Over::Http } else { Over::Sleep })
    }

    pub(crate) fn blocks(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        self.mentions(module, e, Known::blocks_here)
    }

    fn blocks_here(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        let here = match &e.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, .. } => {
                nap_of(e).is_some() || e.ty != Ty::Never && almide_ir::runtime_use::waits_on_the_outside(module.as_str(), func.as_str())
            }
            IrExprKind::RuntimeCall { .. } => true,
            _ => self.unseen(module, e, |key| self.blocking.contains(key)),
        };
        here || self.named(module, e).is_some_and(|key| self.blocking.contains(&key))
    }

    pub(crate) fn ends(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        !self.mentions(module, e, |known, module, e| {
            matches!(e.kind, IrExprKind::While { .. })
                || known.unseen(module, e, |key| !known.ending.contains(key))
                || known.named(module, e).is_some_and(|key| known.declared.contains(&key) && !known.ending.contains(&key))
        })
    }

    fn unseen(&self, module: Option<Sym>, e: &IrExpr, is: impl Fn(&Key) -> bool) -> bool {
        let any = |method: Sym| self.methods.get(last_name(method)).is_none_or(|all| all.iter().any(&is));
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Computed { callee }, .. } => !matches!(callee.kind, IrExprKind::Lambda { .. }) && !is_step(&e.ty),
            IrExprKind::Call { target: CallTarget::Method { method, .. }, .. } => any(*method),
            IrExprKind::Call { target: CallTarget::Named { name }, .. } if name.as_str().contains('.') && !self.declared.contains(&(module, *name)) && !self.ctors.contains(name) => any(*name),
            _ => false,
        }
    }

    fn method_orders(&self, method: Sym) -> bool {
        self.methods.get(last_name(method)).is_none_or(|any| any.iter().any(|key| self.ordered_key(key)))
    }

    fn ordered_key(&self, key: &Key) -> bool {
        self.ordered.contains(key) || key.0.is_some_and(|m| (self.orders_a_fan)(m.as_str(), key.1.as_str()))
    }

    fn named(&self, module: Option<Sym>, e: &IrExpr) -> Option<Key> {
        match &e.kind {
            IrExprKind::Call { target, .. } => callee_key(module, target),
            IrExprKind::FnRef { name } => Some(match name.as_str().rsplit_once('.') {
                Some((m, f)) => (Some(sym(m)), sym(f)),
                None => (module, *name),
            }),
            _ => None,
        }
    }

    fn callee(&self, module: Option<Sym>, e: &IrExpr) -> Option<Key> {
        let IrExprKind::Call { target, type_args, .. } = &e.kind else { return None };
        let key = callee_key(module, target)?;
        (type_args.is_empty() && self.waiting.contains(&key)).then_some(key)
    }

    pub(crate) fn total(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        let mut walk = Total { known: self, module, holds: true, moves: false };
        almide_ir::visit::IrVisitor::visit_expr(&mut walk, e);
        walk.holds
    }

    pub(crate) fn calm(&self, module: Option<Sym>, s: &IrStmt) -> bool {
        let mut walk = Total { known: self, module, holds: true, moves: true };
        almide_ir::visit::IrVisitor::visit_stmt(&mut walk, s);
        walk.holds
    }

    fn total_call(&self, module: Option<Sym>, target: &CallTarget) -> bool {
        match target {
            CallTarget::Named { name } => self.ctors.contains(name) || self.total.contains(&(module, *name)),
            CallTarget::Module { module, func, .. } => {
                almide_types::stdlib_info::is_total_stdlib_fn(module.as_str(), func.as_str()) || self.total.contains(&(Some(*module), *func))
            }
            _ => false,
        }
    }
}

struct Total<'a> {
    known: &'a Known,
    module: Option<Sym>,
    holds: bool,
    moves: bool,
}

impl almide_ir::visit::IrVisitor for Total<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.holds = self.holds && match &e.kind {
            IrExprKind::Call { target, .. } => self.known.total_call(self.module, target),
            IrExprKind::BinOp { op: BinOp::DivInt | BinOp::ModInt, right, .. } => matches!(right.kind, IrExprKind::LitInt { value } if value != 0 && value != -1),
            IrExprKind::BinOp { op, .. } => total_op(*op),
            IrExprKind::StringInterp { parts } => parts.iter().all(shows_a_scalar),
            IrExprKind::ForIn { .. } | IrExprKind::Range { .. } | IrExprKind::Break | IrExprKind::Continue => self.moves,
            kind => total_shape(kind),
        };
        if self.holds {
            almide_ir::visit::walk_expr(self, e);
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.holds = self.holds && match &s.kind {
            IrStmtKind::Bind { mutability, .. } => self.moves || *mutability == Mutability::Let,
            IrStmtKind::Assign { .. } => self.moves,
            IrStmtKind::BindDestructure { .. } | IrStmtKind::Expr { .. } | IrStmtKind::Comment { .. } => true,
            _ => false,
        };
        almide_ir::visit::walk_stmt(self, s);
    }
}

fn total_op(op: BinOp) -> bool {
    !matches!(op, BinOp::DivInt | BinOp::ModInt | BinOp::PowInt | BinOp::MulMatrix | BinOp::AddMatrix | BinOp::SubMatrix | BinOp::ScaleMatrix)
}

fn shows_a_scalar(part: &IrStringPart) -> bool {
    match part {
        IrStringPart::Lit { .. } => true,
        IrStringPart::Expr { expr } => matches!(expr.ty, Ty::String | Ty::Int | Ty::Bool | Ty::Float),
    }
}

fn total_shape(kind: &IrExprKind) -> bool {
    matches!(kind,
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::EmptyMap | IrExprKind::OptionNone
        | IrExprKind::UnOp { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. }
        | IrExprKind::List { .. } | IrExprKind::Tuple { .. } | IrExprKind::Record { .. } | IrExprKind::SpreadRecord { .. }
        | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::OptionalChain { .. }
        | IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. } | IrExprKind::OptionSome { .. }
        | IrExprKind::ToOption { .. } | IrExprKind::UnwrapOr { .. })
}

fn nap_of(e: &IrExpr) -> Option<&IrExpr> {
    match &e.kind {
        IrExprKind::Call { args, .. } if is_module_call(e, "env", "sleep_ms") => args.first(),
        _ => None,
    }
}

#[derive(Clone)]
struct Lane {
    at: usize,
    kinds: Vec<Ty>,
}

pub(crate) struct Builder<'a> {
    pub(crate) module: Option<Sym>,
    vars: &'a mut VarTable,
    pub(crate) known: &'a Known,
    wanted: &'a mut BTreeSet<(Key, Over)>,
    asks: usize,
    over: Over,
    out: Ty,
    then: Option<(VarId, Ty)>,
    lane: Option<Lane>,
    pub(crate) muts: Vec<(VarId, Ty)>,
    pub(crate) turns: Vec<crate::fan_flow::Turn>,
    pub(crate) failed: bool,
}

pub(crate) fn boxed_message(t: &Ty) -> bool {
    matches!(t, Ty::Applied(almide_types::types::TypeConstructorId::Result, a) if a.len() == 2 && a[1] == Ty::String)
}

fn ok_ty(t: &Ty) -> Option<Ty> {
    match t {
        Ty::Applied(almide_types::types::TypeConstructorId::Result, a) if a.len() == 2 => Some(a[0].clone()),
        _ => None,
    }
}

fn leaves_early(e: &IrExpr) -> bool {
    struct Find(bool);
    impl almide_ir::visit::IrVisitor for Find {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 |= matches!(e.kind, IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } | IrExprKind::Break | IrExprKind::Continue);
            if !matches!(e.kind, IrExprKind::Lambda { .. }) {
                almide_ir::visit::walk_expr(self, e);
            }
        }
    }
    let mut find = Find(false);
    almide_ir::visit::IrVisitor::visit_expr(&mut find, e);
    find.0
}

impl Builder<'_> {
    pub(crate) fn over<'a>(module: Option<Sym>, vars: &'a mut VarTable, known: &'a Known, wanted: &'a mut BTreeSet<(Key, Over)>, over: Over, out: Ty) -> Builder<'a> {
        Builder { module, vars, known, wanted, asks: 0, over, out, then: None, lane: None, muts: Vec::new(), turns: Vec::new(), failed: false }
    }

    pub(crate) fn fresh(&mut self, name: &str, ty: &Ty) -> VarId {
        self.vars.alloc(sym(name), ty.clone(), Mutability::Let, None)
    }

    pub(crate) fn var(&self, id: VarId, ty: &Ty) -> IrExpr {
        at(IrExprKind::Var { id }, ty.clone(), None)
    }

    pub(crate) fn lambda(&self, params: Vec<(VarId, Ty)>, body: IrExpr) -> IrExpr {
        let ty = Ty::Fn { params: params.iter().map(|(_, t)| t.clone()).collect(), ret: Box::new(body.ty.clone()), is_effect: false };
        at(IrExprKind::Lambda { params, body: Box::new(body), lambda_id: None }, ty, None)
    }

    pub(crate) fn step_ty(&self) -> Ty {
        step_ty(self.over, &self.out)
    }

    pub(crate) fn stepper(&self, name: &str, args: Vec<IrExpr>) -> IrExpr {
        module_call(self.over.module(), name, args, self.step_ty(), None)
    }

    fn laned(&self, value: IrExpr) -> IrExpr {
        let Some(Lane { at: lane, kinds }) = &self.lane else { return value };
        let mut value = Some(value);
        let elements = kinds.iter().enumerate()
            .map(|(k, t)| at(IrExprKind::List { elements: value.take_if(|_| k == *lane).into_iter().collect() }, list(t.clone()), None))
            .collect();
        at(IrExprKind::Tuple { elements }, self.out.clone(), None)
    }

    fn done(&self, value: IrExpr) -> IrExpr {
        let Some((then, ty)) = &self.then else {
            return self.stepper("__step_done", vec![self.laned(value)]);
        };
        let target = CallTarget::Computed { callee: Box::new(self.var(*then, ty)) };
        let next = at(IrExprKind::Call { target, args: vec![value], type_args: Vec::new() }, self.step_ty(), None);
        self.stepper("__step_next", vec![self.lambda(Vec::new(), next)])
    }

    pub(crate) fn held(&self, rest: IrExpr) -> IrExpr {
        self.stepper("__step_held", vec![self.lambda(Vec::new(), rest)])
    }

    pub(crate) fn whole(&mut self, mut body: IrExpr, t: &Ty) -> IrExpr {
        if body.ty == Ty::Never && boxed_message(t) {
            let unread = at(IrExprKind::ResultErr { expr: Box::new(crate::fan_requests::text("")) }, t.clone(), None);
            let ends = IrStmt { kind: IrStmtKind::Expr { expr: body }, span: None };
            body = at(IrExprKind::Block { stmts: vec![ends], expr: Some(Box::new(unread)) }, t.clone(), None);
        }
        if self.known.total(self.module, &body) {
            return self.done(body);
        }
        let body = self.shielded(body);
        let run = self.lambda(Vec::new(), body);
        let call = at(IrExprKind::Call { target: CallTarget::Computed { callee: Box::new(run) }, args: Vec::new(), type_args: Vec::new() }, t.clone(), None);
        self.held(self.done(call))
    }

    pub(crate) fn stepped(&mut self, body: IrExpr, t: &Ty) -> IrExpr {
        self.failed = false;
        let step = self.step(body.clone(), t);
        self.muts.clear();
        self.turns.clear();
        if !std::mem::take(&mut self.failed) {
            return step;
        }
        self.asks = 0;
        self.whole(body, t)
    }

    pub(crate) fn step(&mut self, mut body: IrExpr, t: &Ty) -> IrExpr {
        if matches!(body.kind, IrExprKind::Break | IrExprKind::Continue) {
            body = self.turned(matches!(body.kind, IrExprKind::Continue));
        }
        let on = self.goes_on(&body);
        let open = on || self.then.is_some() || self.known.mentions_wait(self.module, &body);
        if let IrExprKind::Block { stmts, expr } = &mut body.kind && open {
            if stmts.is_empty() {
                return match expr.take() {
                    Some(e) => self.step(*e, t),
                    None => self.whole(body, t),
                };
            }
            let first = stmts.remove(0);
            return self.step_first(first, body, t);
        }
        if on {
            return self.go_on(body);
        }
        if body.ty != self.step_ty() && !self.known.mentions_wait(self.module, &body) {
            return self.whole(body, t);
        }
        if let IrExprKind::Call { target: CallTarget::Computed { callee }, args, .. } = &mut body.kind
            && args.is_empty()
            && let IrExprKind::Lambda { params, body: inner, .. } = &mut callee.kind
            && params.is_empty()
            && inner.ty == *t
        {
            let inner = std::mem::take(&mut **inner);
            return self.step(inner, t);
        }
        if let Some(asked) = self.ask(&mut body, t) {
            return asked.finish(self, body, t);
        }
        match &mut body.kind {
            IrExprKind::If { cond, then, else_ } if self.known.total(self.module, cond) => {
                let muts = self.muts.clone();
                **then = self.step(std::mem::take(&mut **then), t);
                self.muts = muts;
                **else_ = self.step(std::mem::take(&mut **else_), t);
            }
            IrExprKind::Match { subject, arms } if self.known.total(self.module, subject)
                && arms.iter().all(|a| a.guard.as_ref().is_none_or(|g| self.known.total(self.module, g))) =>
            {
                let muts = self.muts.clone();
                for a in arms.iter_mut() {
                    self.muts.clone_from(&muts);
                    a.body = self.step(std::mem::take(&mut a.body), t);
                }
            }
            IrExprKind::If { cond: tested, .. } | IrExprKind::Match { subject: tested, .. } if !self.known.total(self.module, tested) => {
                let ty = tested.ty.clone();
                let var = self.fresh("__fan_tested", &ty);
                let value = std::mem::replace(&mut **tested, self.var(var, &ty));
                let first = IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value }, span: None };
                return self.step_first(first, body, t);
            }
            _ if body.ty == self.step_ty() => return self.lost(),
            _ => return self.whole(body, t),
        }
        body.ty = self.step_ty();
        body
    }

    pub(crate) fn on_ok(&mut self, subject: IrExpr, (var, ty): (VarId, Ty), rest: IrExpr, t: &Ty) -> IrExpr {
        let message = self.fresh("__fan_message", &Ty::String);
        let failed = at(IrExprKind::ResultErr { expr: Box::new(self.var(message, &Ty::String)) }, t.clone(), None);
        let arms = vec![
            IrMatchArm { pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var, ty }) }, guard: None, body: rest },
            IrMatchArm { pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: message, ty: Ty::String }) }, guard: None, body: self.done(failed) },
        ];
        at(IrExprKind::Match { subject: Box::new(subject), arms }, self.step_ty(), None)
    }

    fn slot<'e>(&self, e: &'e mut IrExpr, t: &Ty) -> Option<&'e mut IrExpr> {
        let ready = |e: &IrExpr| self.known.total(self.module, e);
        let asks = |e: &IrExpr| match &e.kind {
            IrExprKind::Call { args, .. } => self.known.waits(self.module, e) && args.iter().all(ready),
            _ => false,
        };
        if asks(e) {
            return Some(e);
        }
        if let IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } = &e.kind
            && asks(expr) && boxed_message(&expr.ty) && boxed_message(t)
        {
            return Some(e);
        }
        let among = |es: Vec<&'e mut IrExpr>| es.into_iter().find(|e| !ready(e)).and_then(|e| self.slot(e, t));
        match &mut e.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } | IrExprKind::ToOption { expr } | IrExprKind::ResultOk { expr }
            | IrExprKind::ResultErr { expr } | IrExprKind::OptionSome { expr } | IrExprKind::UnwrapOr { expr, .. }
            | IrExprKind::Member { object: expr, .. } | IrExprKind::TupleIndex { object: expr, .. }
            | IrExprKind::Match { subject: expr, .. } | IrExprKind::If { cond: expr, .. } => self.slot(expr, t),
            IrExprKind::BinOp { op: BinOp::And | BinOp::Or, left, .. } => self.slot(left, t),
            IrExprKind::BinOp { left, right, .. } => among(vec![left, right]),
            IrExprKind::List { elements } | IrExprKind::Tuple { elements } => among(elements.iter_mut().collect()),
            IrExprKind::Record { fields, .. } => among(fields.iter_mut().map(|(_, v)| v).collect()),
            IrExprKind::StringInterp { parts } => among(parts.iter_mut().filter_map(|p| match p {
                IrStringPart::Expr { expr } => Some(expr),
                IrStringPart::Lit { .. } => None,
            }).collect()),
            IrExprKind::Block { stmts, expr } => match stmts.first_mut() {
                None => expr.as_deref_mut().and_then(|e| self.slot(e, t)),
                Some(IrStmt { kind: IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } | IrStmtKind::Expr { expr: value }, .. }) => self.slot(value, t),
                Some(_) => None,
            },
            IrExprKind::Call { target: CallTarget::Module { .. } | CallTarget::Named { .. }, args, .. } => among(args.iter_mut().collect()),
            _ => None,
        }
    }

    pub(crate) fn ask(&mut self, e: &mut IrExpr, t: &Ty) -> Option<Asked> {
        let (known, module) = (self.known, self.module);
        let slot = self.slot(e, t)?;
        let span = slot.span;
        let (call, unwrapped) = match &slot.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => ((**expr).clone(), true),
            _ => (slot.clone(), false),
        };
        let answer = if unwrapped { ok_ty(&call.ty)? } else { call.ty.clone() };
        let var = self.vars.alloc(sym("__fan_answer"), answer.clone(), Mutability::Let, None);
        *slot = match nap_of(&call) {
            Some(_) => at(IrExprKind::Unit, answer.clone(), span),
            None => at(IrExprKind::Var { id: var }, answer.clone(), span),
        };
        let through = known.callee(module, &call);
        self.asks += 1;
        Some(Asked { call, var, answer, unwrapped, through })
    }

    fn rebuilt(&mut self, result: IrExpr, t: &Ty) -> IrExpr {
        let Ty::Applied(almide_types::types::TypeConstructorId::Result, sides) = t else { return result };
        let [ok, failed] = &sides[..] else { return result };
        let (value, why) = (self.fresh("__fan_value", ok), self.fresh("__fan_why", failed));
        let arms = vec![
            IrMatchArm {
                pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: value, ty: ok.clone() }) },
                guard: None,
                body: at(IrExprKind::ResultOk { expr: Box::new(self.var(value, ok)) }, t.clone(), None),
            },
            IrMatchArm {
                pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: why, ty: failed.clone() }) },
                guard: None,
                body: at(IrExprKind::ResultErr { expr: Box::new(self.var(why, failed)) }, t.clone(), None),
            },
        ];
        at(IrExprKind::Match { subject: Box::new(result), arms }, t.clone(), None)
    }

    fn overlaps(&mut self, bodies: &[&IrExpr]) -> bool {
        let known = self.known;
        let some = |is: fn(&Known, Option<Sym>, &IrExpr) -> bool| bodies.iter().any(|b| known.mentions(self.module, b, is));
        self.over = if some(Known::asks) { Over::Http } else { Over::Sleep };
        some(Known::waits) && !some(Known::orders)
    }

    fn ran(&self, started: IrExpr) -> IrExpr {
        let out = list(self.out.clone());
        let run = module_call(self.over.module(), "__steps_run", vec![started], Ty::result(out.clone(), Ty::String), None);
        let none = at(IrExprKind::List { elements: Vec::new() }, out.clone(), None);
        at(IrExprKind::UnwrapOr { expr: Box::new(run), fallback: Box::new(none) }, out, None)
    }

    fn mapper(&mut self, call: &mut IrExpr) -> bool {
        let IrExprKind::Call { args, .. } = &mut call.kind else { return false };
        let [xs, cb] = args.as_mut_slice() else { return false };
        let IrExprKind::Lambda { params, body, .. } = &mut cb.kind else { return false };
        if !self.overlaps(&[&**body]) {
            return false;
        }
        let t = body.ty.clone();
        (self.asks, self.out) = (0, t.clone());
        let step = self.stepped((**body).clone(), &t);
        if self.asks == 0 {
            return false;
        }
        let steps = self.lambda(std::mem::take(params), step);
        let started = module_call("list", "map", vec![std::mem::take(xs), steps], list(self.step_ty()), call.span);
        *xs = self.ran(started);
        let done = self.fresh("__fan_done", &t);
        let kept = self.var(done, &t);
        let kept = self.rebuilt(kept, &t);
        *cb = self.lambda(vec![(done, t)], kept);
        true
    }

    fn arms(&mut self, arms: &mut [IrExpr]) -> Option<IrStmt> {
        let fallible: Vec<bool> = arms.iter().map(leaves_early).collect();
        let waiting = arms.iter().filter(|a| self.known.mentions_wait(self.module, a)).count();
        if arms.len() < 2 || waiting == 0 || !self.overlaps(&arms.iter().collect::<Vec<_>>()) {
            return None;
        }
        let ends: Vec<Ty> = arms.iter().zip(&fallible).map(|(a, f)| if *f { Ty::result(a.ty.clone(), Ty::String) } else { a.ty.clone() }).collect();
        let mut kinds: Vec<Ty> = Vec::new();
        for t in &ends {
            if !kinds.contains(t) {
                kinds.push(t.clone());
            }
        }
        self.out = Ty::Tuple(kinds.iter().cloned().map(list).collect::<Vec<_>>().into());
        self.asks = 0;
        let mut steps = Vec::new();
        for ((arm, end), fallible) in arms.iter().zip(&ends).zip(&fallible) {
            let lane = kinds.iter().position(|t| t == end)?;
            self.lane = Some(Lane { at: lane, kinds: kinds.clone() });
            let body = if *fallible { at(IrExprKind::ResultOk { expr: Box::new(arm.clone()) }, end.clone(), arm.span) } else { arm.clone() };
            let asked = self.asks;
            let step = self.stepped(body, end);
            self.asks += asked;
            steps.push(step);
        }
        self.lane = None;
        if self.asks == 0 {
            return None;
        }
        let started = at(IrExprKind::List { elements: steps }, list(self.step_ty()), None);
        let all = list(self.out.clone());
        let held = self.fresh("__fan_arms", &all);
        let value = self.ran(started);
        for (k, ((arm, end), fallible)) in arms.iter_mut().zip(&ends).zip(&fallible).enumerate() {
            let lane = kinds.iter().position(|t| t == end)?;
            let nth = |object: IrExpr, index: usize, ty: Ty| at(IrExprKind::IndexAccess {
                object: Box::new(object),
                index: Box::new(at(IrExprKind::LitInt { value: index as i64 }, Ty::Int, None)),
            }, ty, None);
            let mine = nth(self.var(held, &all), k, self.out.clone());
            let taken = nth(at(IrExprKind::TupleIndex { object: Box::new(mine), index: lane }, list(end.clone()), None), 0, end.clone());
            let (ty, span) = (arm.ty.clone(), arm.span);
            *arm = if *fallible { at(IrExprKind::Unwrap { expr: Box::new(taken) }, ty, span) } else { taken };
        }
        Some(IrStmt { kind: IrStmtKind::Bind { var: held, mutability: Mutability::Let, ty: all, value }, span: None })
    }
}

pub(crate) struct Asked {
    call: IrExpr,
    var: VarId,
    answer: Ty,
    unwrapped: bool,
    through: Option<Key>,
}

impl Asked {
    pub(crate) fn finish(self, b: &mut Builder, body: IrExpr, t: &Ty) -> IrExpr {
        if self.through.is_some() && matches!(body.kind, IrExprKind::Var { id } if id == self.var) && let Some((then, ty)) = b.then.clone() {
            let then = b.var(then, &ty);
            return self.asked(b, then);
        }
        let rest = b.step(body, t);
        if let Some(ms) = nap_of(&self.call) {
            let next = b.lambda(Vec::new(), rest);
            return b.stepper("__step_nap", vec![ms.clone(), next]);
        }
        let given = self.call.ty.clone();
        let (param, rest) = if self.unwrapped {
            let param = b.fresh("__fan_given", &given);
            let subject = b.var(param, &given);
            (param, b.on_ok(subject, (self.var, self.answer.clone()), rest, t))
        } else {
            (self.var, rest)
        };
        let next = b.lambda(vec![(param, given)], rest);
        self.asked(b, next)
    }

    fn asked(self, b: &mut Builder, next: IrExpr) -> IrExpr {
        let Some(key) = self.through else {
            let ask = request_of(&self.call, &|_| true).unwrap_or(self.call);
            return b.stepper("__step_ask", vec![ask, next]);
        };
        b.wanted.insert((key, b.over));
        let IrExprKind::Call { mut target, mut args, type_args } = self.call.kind else { return next };
        match &mut target {
            CallTarget::Named { name } => *name = b.over.stepped(*name),
            CallTarget::Module { func, def_id, .. } => {
                *func = b.over.stepped(*func);
                *def_id = None;
            }
            _ => {}
        }
        args.push(next);
        let started = at(IrExprKind::Call { target, args, type_args }, Ty::result(b.step_ty(), Ty::String), self.call.span);
        b.stepper("__step_started", vec![started])
    }
}

struct Fans<'a>(Builder<'a>);

impl IrMutVisitor for Fans<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        if is_module_call(e, "fan", "map") {
            self.0.mapper(e);
            return;
        }
        let ty = e.ty.clone();
        let IrExprKind::Fan { exprs } = &mut e.kind else { return };
        let stmt = match exprs.as_mut_slice() {
            [one] if is_module_call(one, "list", "map") => {
                let listed = one.ty == ty;
                let ran = self.0.mapper(one);
                if let IrExprKind::Call { args, .. } = &mut one.kind && ran && listed && args[0].ty == ty {
                    let done = std::mem::take(&mut args[0]);
                    *e = done;
                }
                return;
            }
            [IrExpr { kind: IrExprKind::Tuple { elements }, .. }] => self.0.arms(elements),
            arms => self.0.arms(arms),
        };
        let Some(stmt) = stmt else { return };
        let span = e.span;
        let fan = std::mem::take(e);
        *e = at(IrExprKind::Block { stmts: vec![stmt], expr: Some(Box::new(fan)) }, ty, span);
    }
}
