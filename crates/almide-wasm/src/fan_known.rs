use crate::fan_requests::{at, is_module_call, module_call, request_of};
use crate::fan_steps::{is_step, Key, Over};
use almide_base::intern::{sym, Sym};
use almide_ir::visit::{walk_expr, walk_pattern, walk_stmt, IrVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrPattern, IrProgram, IrStmt, IrStmtKind, IrStringPart, Mutability, VarId};
use almide_types::types::Ty;
use std::collections::{BTreeMap, BTreeSet};

pub(crate) struct Known {
    orders_a_fan: fn(&str, &str) -> bool,
    waiting: BTreeSet<Key>,
    asking: BTreeSet<Key>,
    ordered: BTreeSet<Key>,
    total: BTreeSet<Key>,
    ctors: BTreeSet<Sym>,
    declared: BTreeSet<Key>,
    methods: BTreeMap<String, Vec<Key>>,
    pub(crate) races: bool,
    pub(crate) bodies: BTreeMap<Key, IrFunction>,
    blocking: BTreeSet<Key>,
    ending: BTreeSet<Key>,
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
    pub(crate) fn of(ir: &IrProgram, orders_a_fan: fn(&str, &str) -> bool) -> Self {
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
            .filter(|(_, f)| !f.is_test && f.extern_attrs.is_empty() && f.export_attrs.is_empty()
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
            every.iter().for_each(|(module, f)| known.learn(*module, f));
            all.iter().for_each(|(module, f)| known.learn_plain(*module, f));
            if before == known.sizes() {
                break;
            }
        }
        if known.races {
            known.bodies = every.iter().map(|(module, f)| ((*module, f.name), (*f).clone())).filter(|(key, _)| known.waiting.contains(key)).collect();
        }
        known
    }

    fn learn(&mut self, module: Option<Sym>, f: &IrFunction) {
        let key = (module, f.name);
        if !self.ordered.contains(&key) && self.mentions(module, &f.body, Known::orders) {
            self.ordered.insert(key);
        }
        if !self.asking.contains(&key) && self.mentions(module, &f.body, Known::asks) {
            self.asking.insert(key);
        }
        if self.races && !self.blocking.contains(&key) && self.blocks(module, &f.body) {
            self.blocking.insert(key);
        }
        if self.races && !self.ending.contains(&key) && self.ends(module, &f.body) {
            self.ending.insert(key);
        }
    }

    fn learn_plain(&mut self, module: Option<Sym>, f: &IrFunction) {
        let key = (module, f.name);
        let answers = f.ret_ty.is_result() && (f.body.ty == f.ret_ty || self.races && f.body.ty == Ty::Never);
        if (!f.is_effect || answers) && self.total_body(module, &f.body, answers) {
            self.total.insert(key);
        }
        if f.is_effect && f.name.as_str() != "main" && answers && self.mentions_wait(module, &f.body) {
            self.waiting.insert(key);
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

    pub(crate) fn waits(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        request_of(e, &|_| true).is_some() || nap_of(e).is_some() || self.callee(module, e).is_some()
    }

    pub(crate) fn asks(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        request_of(e, &|_| true).is_some() || self.named(module, e).is_some_and(|key| self.asking.contains(&key))
    }

    pub(crate) fn orders(&self, module: Option<Sym>, e: &IrExpr) -> bool {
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

    pub(crate) fn callee(&self, module: Option<Sym>, e: &IrExpr) -> Option<Key> {
        let IrExprKind::Call { target, .. } = &e.kind else { return None };
        let key = callee_key(module, target)?;
        self.waiting.contains(&key).then_some(key)
    }

    pub(crate) fn total(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        let mut walk = Total { known: self, module, holds: true, moves: false, leaves: false, tests: None };
        walk.visit_expr(e);
        walk.holds
    }

    fn total_body(&self, module: Option<Sym>, body: &IrExpr, leaves: bool) -> bool {
        let mut walk = Total { known: self, module, holds: true, moves: true, leaves, tests: None };
        walk.visit_expr(body);
        let mut own = Own::default();
        own.visit_expr(body);
        walk.holds && own.assigned.is_subset(&own.bound)
    }

    pub(crate) fn calm(&self, module: Option<Sym>, s: &IrStmt) -> Option<Vec<IrExpr>> {
        let mut walk = Total { known: self, module, holds: true, moves: true, leaves: false, tests: Some(Vec::new()) };
        walk.visit_stmt(s);
        let tests = walk.tests.filter(|_| walk.holds)?;
        let mut own = Own::default();
        own.visit_stmt(s);
        let mut read = Own::default();
        tests.iter().for_each(|t| read.visit_expr(t));
        read.used.is_disjoint(&own.bound).then_some(tests).filter(|t| t.is_empty() || own.assigned.is_empty())
    }

    fn only_reads_files(&self, module: &str, func: &str) -> bool {
        use almide_ir::runtime_use::{starts_within_a_deadline, waits_on_the_outside};
        starts_within_a_deadline(module, func) && !waits_on_the_outside(module, func) && !(self.orders_a_fan)(module, func)
    }

    fn total_call(&self, module: Option<Sym>, target: &CallTarget) -> bool {
        match target {
            CallTarget::Named { name } => self.ctors.contains(name) || self.total.contains(&(module, *name)),
            CallTarget::Module { module, func, .. } => {
                almide_types::stdlib_info::is_total_stdlib_fn(module.as_str(), func.as_str())
                    || self.only_reads_files(module.as_str(), func.as_str())
                    || self.total.contains(&(Some(*module), *func))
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
    leaves: bool,
    tests: Option<Vec<IrExpr>>,
}

#[derive(Default)]
struct Own {
    bound: BTreeSet<VarId>,
    assigned: BTreeSet<VarId>,
    used: BTreeSet<VarId>,
}

impl IrVisitor for Own {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } => {
                self.used.insert(*id);
            }
            IrExprKind::Lambda { params, .. } => self.bound.extend(params.iter().map(|(v, _)| *v)),
            IrExprKind::ForIn { var, var_tuple, .. } => {
                self.bound.insert(*var);
                self.bound.extend(var_tuple.iter().flatten());
            }
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        match &s.kind {
            IrStmtKind::Bind { var, .. } => {
                self.bound.insert(*var);
            }
            IrStmtKind::Assign { var, .. } => {
                self.assigned.insert(*var);
            }
            _ => {}
        }
        walk_stmt(self, s);
    }

    fn visit_pattern(&mut self, p: &IrPattern) {
        if let IrPattern::Bind { var, .. } = p {
            self.bound.insert(*var);
        }
        walk_pattern(self, p);
    }
}

impl Total<'_> {
    fn passes(&mut self, test: Option<IrExpr>) -> bool {
        match (&mut self.tests, test) {
            (Some(tests), Some(test)) => {
                tests.push(test);
                true
            }
            _ => false,
        }
    }
}

impl IrVisitor for Total<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.holds = self.holds && match &e.kind {
            IrExprKind::Call { target, .. } => self.known.total_call(self.module, target),
            IrExprKind::BinOp { op: BinOp::DivInt | BinOp::ModInt, right, .. } => matches!(right.kind, IrExprKind::LitInt { value } if value != 0 && value != -1) || self.passes(divides(right)),
            IrExprKind::IndexAccess { object, index } => self.passes(within(object, index)),
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => self.leaves && expr.ty.is_result(),
            IrExprKind::Var { .. } => !matches!(e.ty, Ty::Fn { .. }),
            IrExprKind::BinOp { op, .. } => total_op(*op),
            IrExprKind::StringInterp { parts } => parts.iter().all(shows_a_scalar),
            IrExprKind::ForIn { .. } | IrExprKind::Range { .. } | IrExprKind::Break | IrExprKind::Continue => self.moves,
            kind => total_shape(kind),
        };
        if self.holds {
            let leaves = self.leaves;
            self.leaves &= !matches!(e.kind, IrExprKind::Lambda { .. });
            walk_expr(self, e);
            self.leaves = leaves;
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.holds = self.holds && match &s.kind {
            IrStmtKind::Bind { mutability, .. } => self.moves || *mutability == Mutability::Let,
            IrStmtKind::Assign { .. } => self.moves,
            IrStmtKind::BindDestructure { .. } | IrStmtKind::Expr { .. } | IrStmtKind::Comment { .. } => true,
            _ => false,
        };
        walk_stmt(self, s);
    }
}

fn int(value: i64) -> IrExpr {
    at(IrExprKind::LitInt { value }, Ty::Int, None)
}

pub(crate) fn both(op: BinOp, left: IrExpr, right: IrExpr, ty: Ty) -> IrExpr {
    at(IrExprKind::BinOp { op, left: Box::new(left), right: Box::new(right) }, ty, None)
}

fn plain_read(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::Var { .. } | IrExprKind::LitInt { .. } => true,
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => plain_read(object),
        IrExprKind::BinOp { op: BinOp::AddInt | BinOp::SubInt | BinOp::MulInt, left, right } => plain_read(left) && plain_read(right),
        _ => false,
    }
}

fn divides(right: &IrExpr) -> Option<IrExpr> {
    plain_read(right).then(|| both(BinOp::Gt, right.clone(), int(0), Ty::Bool))
}

fn within(object: &IrExpr, index: &IrExpr) -> Option<IrExpr> {
    let listed = matches!(&object.ty, Ty::Applied(almide_types::types::TypeConstructorId::List, _));
    (listed && index.ty == Ty::Int && plain_read(object) && plain_read(index)).then(|| {
        let len = module_call("list", "len", vec![object.clone()], Ty::Int, None);
        both(BinOp::And, both(BinOp::Gte, index.clone(), int(0), Ty::Bool), both(BinOp::Lt, index.clone(), len, Ty::Bool), Ty::Bool)
    })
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
        | IrExprKind::Unit | IrExprKind::EmptyMap | IrExprKind::Lambda { .. } | IrExprKind::OptionNone
        | IrExprKind::UnOp { .. } | IrExprKind::If { .. } | IrExprKind::Match { .. } | IrExprKind::Block { .. }
        | IrExprKind::List { .. } | IrExprKind::Tuple { .. } | IrExprKind::Record { .. } | IrExprKind::SpreadRecord { .. }
        | IrExprKind::Member { .. } | IrExprKind::TupleIndex { .. } | IrExprKind::OptionalChain { .. }
        | IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. } | IrExprKind::OptionSome { .. }
        | IrExprKind::ToOption { .. } | IrExprKind::UnwrapOr { .. })
}

pub(crate) fn nap_of(e: &IrExpr) -> Option<&IrExpr> {
    match &e.kind {
        IrExprKind::Call { args, .. } if is_module_call(e, "env", "sleep_ms") => args.first(),
        _ => None,
    }
}

