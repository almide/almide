use crate::fan_requests::{at, is_module_call, list, module_call, owned_param, request_of};
use almide_base::intern::{sym, Sym};
use almide_ir::visit_mut::{walk_expr_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrPattern, IrProgram, IrStmt, IrStmtKind, IrStringPart, Mutability, VarId, VarTable};
use almide_types::types::Ty;
use std::collections::BTreeSet;

type Key = (Option<Sym>, Sym);

struct Known {
    waiting: BTreeSet<Key>,
    total: BTreeSet<Key>,
    ctors: BTreeSet<Sym>,
}

pub fn rewrite(ir: &mut IrProgram) {
    let known = Known::of(ir);
    let mut wanted = BTreeSet::new();
    rewrite_in(None, &mut ir.functions, &mut ir.var_table, &known, &mut wanted);
    for m in ir.modules.iter_mut() {
        rewrite_in(Some(m.name), &mut m.functions, &mut m.var_table, &known, &mut wanted);
    }
    let mut made = BTreeSet::new();
    while let Some(key) = wanted.iter().find(|k| !made.contains(*k)).copied() {
        made.insert(key);
        let (functions, vars) = match key.0 {
            None => (&mut ir.functions, &mut ir.var_table),
            Some(name) => match ir.modules.iter_mut().find(|m| m.name == name) {
                Some(m) => (&mut m.functions, &mut m.var_table),
                None => continue,
            },
        };
        let Some(mut f) = functions.iter().find(|f| f.name == key.1).cloned() else { continue };
        let out = Ty::TypeVar(sym(OUT));
        let then_ty = Ty::Fn { params: vec![f.ret_ty.clone()], ret: Box::new(step_ty(&out)), is_effect: false };
        let then = vars.alloc(sym("__fan_then"), then_ty.clone(), Mutability::Let, None);
        let mut b = Builder { module: key.0, vars, known: &known, wanted: &mut wanted, asks: 0, out: out.clone(), then: Some((then, then_ty.clone())) };
        f.body = b.step(f.body, &f.ret_ty);
        f.name = stepped(f.name);
        f.ret_ty = step_ty(&out);
        f.params.push(owned_param(then, "__fan_then", then_ty));
        f.generics = Some(vec![out_param()]);
        f.is_effect = false;
        f.def_id = None;
        functions.push(f);
    }
}

fn rewrite_in(module: Option<Sym>, functions: &mut [IrFunction], vars: &mut VarTable, known: &Known, wanted: &mut BTreeSet<Key>) {
    let mut v = Fans(Builder { module, vars, known, wanted, asks: 0, out: Ty::Unit, then: None });
    for f in functions.iter_mut() {
        v.visit_expr_mut(&mut f.body);
    }
}

const OUT: &str = "T";

fn out_param() -> almide_lang::ast::GenericParam {
    almide_lang::ast::GenericParam { name: sym(OUT), bounds: None, bound_refs: None, bound_spans: Vec::new(), structural_bound: None }
}

fn stepped(name: Sym) -> Sym {
    sym(&format!("{}__fan_steps", name.as_str()))
}

fn step_ty(t: &Ty) -> Ty {
    Ty::Named(sym("HttpStep"), vec![t.clone()].into())
}

fn callee_key(module: Option<Sym>, target: &CallTarget) -> Option<Key> {
    match target {
        CallTarget::Named { name } => Some((module, *name)),
        CallTarget::Module { module, func, .. } => Some((Some(*module), *func)),
        _ => None,
    }
}

impl Known {
    fn of(ir: &IrProgram) -> Self {
        let ctors = ir.type_decls.iter().chain(ir.modules.iter().flat_map(|m| m.type_decls.iter()))
            .filter_map(|d| match &d.kind {
                almide_ir::IrTypeDeclKind::Variant { cases, .. } => Some(cases.iter().map(|c| c.name)),
                _ => None,
            })
            .flatten()
            .collect();
        let mut known = Known { waiting: BTreeSet::new(), total: BTreeSet::new(), ctors };
        let all: Vec<(Option<Sym>, &IrFunction)> = ir.functions.iter().map(|f| (None, f))
            .chain(ir.modules.iter().flat_map(|m| m.functions.iter().map(|f| (Some(m.name), f))))
            .filter(|(_, f)| !f.is_test && f.generics.is_none() && f.extern_attrs.is_empty() && f.export_attrs.is_empty()
                && f.attrs.is_empty() && f.mutated_params.is_empty() && f.params.iter().all(|p| !p.is_mut))
            .collect();
        loop {
            let before = (known.waiting.len(), known.total.len());
            for (module, f) in &all {
                let key = (*module, f.name);
                if !f.is_effect && known.total(*module, &f.body) {
                    known.total.insert(key);
                }
                if f.is_effect && f.name.as_str() != "main" && f.ret_ty.is_result() && f.body.ty == f.ret_ty && known.mentions_wait(*module, &f.body) {
                    known.waiting.insert(key);
                }
            }
            if before == (known.waiting.len(), known.total.len()) {
                return known;
            }
        }
    }

    fn mentions_wait(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        struct Find<'a>(&'a Known, Option<Sym>, bool);
        impl almide_ir::visit::IrVisitor for Find<'_> {
            fn visit_expr(&mut self, e: &IrExpr) {
                self.2 = self.2 || self.0.waits(self.1, e);
                if !self.2 {
                    almide_ir::visit::walk_expr(self, e);
                }
            }
        }
        let mut find = Find(self, module, false);
        almide_ir::visit::IrVisitor::visit_expr(&mut find, e);
        find.2
    }

    fn waits(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        request_of(e, &|_| true).is_some() || self.callee(module, e).is_some()
    }

    fn callee(&self, module: Option<Sym>, e: &IrExpr) -> Option<Key> {
        let IrExprKind::Call { target, type_args, .. } = &e.kind else { return None };
        let key = callee_key(module, target)?;
        (type_args.is_empty() && self.waiting.contains(&key)).then_some(key)
    }

    fn total(&self, module: Option<Sym>, e: &IrExpr) -> bool {
        let mut walk = Total { known: self, module, holds: true };
        almide_ir::visit::IrVisitor::visit_expr(&mut walk, e);
        walk.holds
    }

    fn total_stmt(&self, module: Option<Sym>, s: &IrStmt) -> bool {
        let mut walk = Total { known: self, module, holds: true };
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
}

impl almide_ir::visit::IrVisitor for Total<'_> {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.holds = self.holds && match &e.kind {
            IrExprKind::Call { target, .. } => self.known.total_call(self.module, target),
            IrExprKind::BinOp { op, .. } => total_op(*op),
            IrExprKind::StringInterp { parts } => parts.iter().all(shows_a_scalar),
            kind => total_shape(kind),
        };
        if self.holds {
            almide_ir::visit::walk_expr(self, e);
        }
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.holds = self.holds && matches!(s.kind,
            IrStmtKind::Bind { mutability: Mutability::Let, .. } | IrStmtKind::BindDestructure { .. }
            | IrStmtKind::Expr { .. } | IrStmtKind::Comment { .. });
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

struct Builder<'a> {
    module: Option<Sym>,
    vars: &'a mut VarTable,
    known: &'a Known,
    wanted: &'a mut BTreeSet<Key>,
    asks: usize,
    out: Ty,
    then: Option<(VarId, Ty)>,
}

fn boxed_message(t: &Ty) -> bool {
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
    fn fresh(&mut self, name: &str, ty: &Ty) -> VarId {
        self.vars.alloc(sym(name), ty.clone(), Mutability::Let, None)
    }

    fn var(&self, id: VarId, ty: &Ty) -> IrExpr {
        at(IrExprKind::Var { id }, ty.clone(), None)
    }

    fn lambda(&self, params: Vec<(VarId, Ty)>, body: IrExpr) -> IrExpr {
        let ty = Ty::Fn { params: params.iter().map(|(_, t)| t.clone()).collect(), ret: Box::new(body.ty.clone()), is_effect: false };
        at(IrExprKind::Lambda { params, body: Box::new(body), lambda_id: None }, ty, None)
    }

    fn step_ty(&self) -> Ty {
        step_ty(&self.out)
    }

    fn done(&self, value: IrExpr) -> IrExpr {
        let Some((then, ty)) = &self.then else {
            return module_call("http", "__step_done", vec![value], self.step_ty(), None);
        };
        let target = CallTarget::Computed { callee: Box::new(self.var(*then, ty)) };
        let next = at(IrExprKind::Call { target, args: vec![value], type_args: Vec::new() }, self.step_ty(), None);
        module_call("http", "__step_next", vec![self.lambda(Vec::new(), next)], self.step_ty(), None)
    }

    fn held(&self, rest: IrExpr) -> IrExpr {
        module_call("http", "__step_held", vec![self.lambda(Vec::new(), rest)], self.step_ty(), None)
    }

    fn whole(&self, body: IrExpr, t: &Ty) -> IrExpr {
        if self.known.total(self.module, &body) {
            return self.done(body);
        }
        let run = self.lambda(Vec::new(), body);
        let call = at(IrExprKind::Call { target: CallTarget::Computed { callee: Box::new(run) }, args: Vec::new(), type_args: Vec::new() }, t.clone(), None);
        self.held(self.done(call))
    }

    fn step(&mut self, mut body: IrExpr, t: &Ty) -> IrExpr {
        if !self.known.mentions_wait(self.module, &body) {
            return self.whole(body, t);
        }
        if let IrExprKind::Block { stmts, expr } = &mut body.kind {
            if stmts.is_empty() {
                return match expr.take() {
                    Some(e) => self.step(*e, t),
                    None => self.whole(body, t),
                };
            }
            return self.step_block(body, t);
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
                **then = self.step(std::mem::take(&mut **then), t);
                **else_ = self.step(std::mem::take(&mut **else_), t);
            }
            IrExprKind::Match { subject, arms } if self.known.total(self.module, subject)
                && arms.iter().all(|a| a.guard.as_ref().is_none_or(|g| self.known.total(self.module, g))) =>
            {
                for a in arms.iter_mut() {
                    a.body = self.step(std::mem::take(&mut a.body), t);
                }
            }
            _ => return self.whole(body, t),
        }
        body.ty = self.step_ty();
        body
    }

    fn step_block(&mut self, mut body: IrExpr, t: &Ty) -> IrExpr {
        let IrExprKind::Block { stmts, .. } = &mut body.kind else { return self.whole(body, t) };
        if let IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } | IrStmtKind::Expr { expr: value } = &mut stmts[0].kind
            && self.known.mentions_wait(self.module, value)
        {
            return match self.ask(value, t) {
                Some(asked) => asked.finish(self, body, t),
                None => self.whole(body, t),
            };
        }
        let total = self.known.total_stmt(self.module, &stmts[0]);
        let (early, plain) = match &stmts[0].kind {
            IrStmtKind::Bind { mutability: Mutability::Let, value, .. } => match &value.kind {
                IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => (boxed_message(&expr.ty) && boxed_message(t) && !leaves_early(expr), false),
                _ => (false, !leaves_early(value)),
            },
            IrStmtKind::BindDestructure { value, .. } | IrStmtKind::Expr { expr: value } => (false, !leaves_early(value)),
            _ => (false, false),
        };
        if !total && !early && !plain {
            return self.whole(body, t);
        }
        let first = stmts.remove(0);
        let rest = self.step(body, t);
        if !early {
            let then = at(IrExprKind::Block { stmts: vec![first], expr: Some(Box::new(rest)) }, self.step_ty(), None);
            return if total { then } else { self.held(then) };
        }
        let IrStmtKind::Bind { var, ty, value, .. } = first.kind else { return rest };
        let (IrExprKind::Unwrap { expr: subject } | IrExprKind::Try { expr: subject }) = value.kind else { return rest };
        let total = self.known.total(self.module, &subject);
        let matched = self.on_ok(*subject, (var, ty), rest, t);
        if total { matched } else { self.held(matched) }
    }

    fn on_ok(&mut self, subject: IrExpr, (var, ty): (VarId, Ty), rest: IrExpr, t: &Ty) -> IrExpr {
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

    fn ask(&mut self, e: &mut IrExpr, t: &Ty) -> Option<Asked> {
        let (known, module) = (self.known, self.module);
        let slot = self.slot(e, t)?;
        let span = slot.span;
        let (call, unwrapped) = match &slot.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => ((**expr).clone(), true),
            _ => (slot.clone(), false),
        };
        let answer = if unwrapped { ok_ty(&call.ty)? } else { call.ty.clone() };
        let var = self.vars.alloc(sym("__fan_answer"), answer.clone(), Mutability::Let, None);
        *slot = at(IrExprKind::Var { id: var }, answer.clone(), span);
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

    fn mapper(&mut self, call: &mut IrExpr) {
        let IrExprKind::Call { args, .. } = &mut call.kind else { return };
        let [xs, cb] = args.as_mut_slice() else { return };
        let IrExprKind::Lambda { params, body, .. } = &mut cb.kind else { return };
        if !self.known.mentions_wait(self.module, body) {
            return;
        }
        let t = body.ty.clone();
        self.asks = 0;
        self.out = t.clone();
        let step = self.step((**body).clone(), &t);
        if self.asks == 0 {
            return;
        }
        let steps = self.lambda(std::mem::take(params), step);
        let started = module_call("list", "map", vec![std::mem::take(xs), steps], list(step_ty(&t)), call.span);
        let run = module_call("http", "__steps_run", vec![started], Ty::result(list(t.clone()), Ty::String), call.span);
        let none = at(IrExprKind::List { elements: Vec::new() }, list(t.clone()), None);
        *xs = at(IrExprKind::UnwrapOr { expr: Box::new(run), fallback: Box::new(none) }, list(t.clone()), call.span);
        let done = self.fresh("__fan_done", &t);
        let kept = self.var(done, &t);
        let kept = self.rebuilt(kept, &t);
        *cb = self.lambda(vec![(done, t.clone())], kept);
    }
}

struct Asked {
    call: IrExpr,
    var: VarId,
    answer: Ty,
    unwrapped: bool,
    through: Option<Key>,
}

impl Asked {
    fn finish(self, b: &mut Builder, body: IrExpr, t: &Ty) -> IrExpr {
        if self.through.is_some() && matches!(body.kind, IrExprKind::Var { id } if id == self.var) && let Some((then, ty)) = b.then.clone() {
            let then = b.var(then, &ty);
            return self.asked(b, then);
        }
        let rest = b.step(body, t);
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
            return module_call("http", "__step_ask", vec![ask, next], b.step_ty(), None);
        };
        b.wanted.insert(key);
        let IrExprKind::Call { mut target, mut args, type_args } = self.call.kind else { return next };
        match &mut target {
            CallTarget::Named { name } => *name = stepped(*name),
            CallTarget::Module { func, def_id, .. } => {
                *func = stepped(*func);
                *def_id = None;
            }
            _ => {}
        }
        args.push(next);
        at(IrExprKind::Call { target, args, type_args }, b.step_ty(), self.call.span)
    }
}

fn steps_ran(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::UnwrapOr { expr, .. } if is_module_call(expr, "http", "__steps_run"))
}

struct Fans<'a>(Builder<'a>);

impl IrMutVisitor for Fans<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        walk_expr_mut(self, e);
        if is_module_call(e, "fan", "map") {
            self.0.mapper(e);
        } else if let IrExprKind::Fan { exprs } = &mut e.kind
            && let [one] = exprs.as_mut_slice()
            && is_module_call(one, "list", "map")
        {
            self.0.mapper(one);
            if let IrExprKind::Call { args, .. } = &mut one.kind
                && args[0].ty == e.ty
                && steps_ran(&args[0])
            {
                let ran = std::mem::take(&mut args[0]);
                *e = ran;
            }
        }
    }
}
