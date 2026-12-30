use crate::fan_known::both;
use crate::fan_requests::{at, module_call};
use crate::fan_steps::{boxed_message, Builder};
use almide_ir::visit::{walk_expr, walk_stmt, IrVisitor};
use almide_ir::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use almide_ir::{BinOp, CallTarget, IrExpr, IrExprKind, IrMatchArm, IrPattern, IrStmt, IrStmtKind, Mutability, VarId};
use almide_types::types::{Ty, TypeConstructorId};
use std::collections::BTreeSet;

pub(crate) struct Turn {
    next: (VarId, Ty),
    rest: (VarId, Ty),
    at: Option<VarId>,
    carried: Vec<usize>,
}

fn target(s: &IrStmt) -> Option<VarId> {
    match &s.kind {
        IrStmtKind::Assign { var, .. } => Some(*var),
        IrStmtKind::IndexAssign { target, .. } | IrStmtKind::MapInsert { target, .. } | IrStmtKind::FieldAssign { target, .. }
        | IrStmtKind::ListSwap { target, .. } | IrStmtKind::ListReverse { target, .. } | IrStmtKind::ListRotateLeft { target, .. }
        | IrStmtKind::ListCopySlice { dst: target, .. } => Some(*target),
        _ => None,
    }
}

#[derive(Default)]
struct Uses {
    vars: BTreeSet<VarId>,
    captured: BTreeSet<VarId>,
    lambdas: usize,
    guards: bool,
    unwraps: bool,
}

impl IrVisitor for Uses {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::Var { id } => {
                self.vars.insert(*id);
                if self.lambdas > 0 {
                    self.captured.insert(*id);
                }
            }
            IrExprKind::Lambda { .. } => {
                self.lambdas += 1;
                walk_expr(self, e);
                self.lambdas -= 1;
                return;
            }
            IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } => self.unwraps |= self.lambdas == 0,
            _ => {}
        }
        walk_expr(self, e);
    }

    fn visit_stmt(&mut self, s: &IrStmt) {
        self.vars.extend(target(s));
        if self.lambdas > 0 {
            self.captured.extend(target(s));
        }
        self.guards |= self.lambdas == 0 && matches!(s.kind, IrStmtKind::Guard { .. });
        walk_stmt(self, s);
    }
}

fn uses_of(e: &IrExpr) -> Uses {
    let mut uses = Uses::default();
    uses.visit_expr(e);
    uses
}

fn uses_of_stmt(s: &IrStmt) -> Uses {
    let mut uses = Uses::default();
    uses.visit_stmt(s);
    uses
}

struct Diverts(bool);

impl IrVisitor for Diverts {
    fn visit_expr(&mut self, e: &IrExpr) {
        self.0 |= matches!(e.kind, IrExprKind::Break | IrExprKind::Continue);
        if !matches!(e.kind, IrExprKind::Lambda { .. } | IrExprKind::ForIn { .. } | IrExprKind::While { .. }) {
            walk_expr(self, e);
        }
    }
}

fn diverts(s: &IrStmt) -> bool {
    let mut find = Diverts(false);
    find.visit_stmt(s);
    find.0
}

struct Rename<'a>(&'a [(VarId, VarId)]);

impl Rename<'_> {
    fn of(&self, id: &mut VarId) {
        if let Some((_, to)) = self.0.iter().find(|(from, _)| from == id) {
            *id = *to;
        }
    }
}

impl IrMutVisitor for Rename<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if let IrExprKind::Var { id } = &mut e.kind {
            self.of(id);
        }
        walk_expr_mut(self, e);
    }

    fn visit_stmt_mut(&mut self, s: &mut IrStmt) {
        match &mut s.kind {
            IrStmtKind::Assign { var: id, .. } | IrStmtKind::IndexAssign { target: id, .. } | IrStmtKind::MapInsert { target: id, .. }
            | IrStmtKind::FieldAssign { target: id, .. } | IrStmtKind::ListSwap { target: id, .. } | IrStmtKind::ListReverse { target: id, .. }
            | IrStmtKind::ListRotateLeft { target: id, .. } => self.of(id),
            IrStmtKind::ListCopySlice { dst, src, .. } => {
                self.of(dst);
                self.of(src);
            }
            _ => {}
        }
        walk_stmt_mut(self, s);
    }
}

fn bound(pattern: &IrPattern, out: &mut Vec<(VarId, Ty)>) -> bool {
    match pattern {
        IrPattern::Bind { var, ty } => {
            out.push((*var, ty.clone()));
            true
        }
        IrPattern::Tuple { elements } => elements.iter().all(|p| bound(p, out)),
        IrPattern::Wildcard => true,
        _ => false,
    }
}

fn packed_ty(tys: &[Ty]) -> Ty {
    match tys {
        [] => Ty::Unit,
        [one] => one.clone(),
        many => Ty::Tuple(many.to_vec().into()),
    }
}

fn packed(mut values: Vec<IrExpr>) -> IrExpr {
    let ty = packed_ty(&values.iter().map(|v| v.ty.clone()).collect::<Vec<_>>());
    match values.len() {
        0 => at(IrExprKind::Unit, Ty::Unit, None),
        1 => values.remove(0),
        _ => at(IrExprKind::Tuple { elements: values }, ty, None),
    }
}

fn stmt(kind: IrStmtKind) -> IrStmt {
    IrStmt { kind, span: None }
}

fn bind(var: VarId, ty: &Ty, value: IrExpr) -> IrStmt {
    stmt(IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value })
}

fn block(stmts: Vec<IrStmt>, end: IrExpr) -> IrExpr {
    let ty = end.ty.clone();
    at(IrExprKind::Block { stmts, expr: Some(Box::new(end)) }, ty, None)
}

fn listed(t: &Ty) -> Option<Ty> {
    match t {
        Ty::Applied(TypeConstructorId::List, a) if a.len() == 1 => Some(a[0].clone()),
        _ => None,
    }
}

fn value_of(s: &mut IrStmt) -> Option<&mut IrExpr> {
    match &mut s.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } | IrStmtKind::Expr { expr: value } | IrStmtKind::Assign { value, .. } => Some(value),
        _ => None,
    }
}

fn prepend(first: IrStmt, mut rest: IrExpr) -> IrExpr {
    if let IrExprKind::Block { stmts, .. } = &mut rest.kind {
        stmts.insert(0, first);
        return rest;
    }
    block(vec![first], rest)
}

impl Builder<'_> {
    pub(crate) fn goes_on(&self, e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Call { target: CallTarget::Computed { callee }, .. } => matches!(callee.kind, IrExprKind::Var { .. }) && e.ty == self.step_ty(),
            IrExprKind::Block { expr: Some(end), .. } => self.goes_on(end),
            _ => false,
        }
    }

    fn go(&self, to: &(VarId, Ty), args: Vec<IrExpr>) -> IrExpr {
        let target = CallTarget::Computed { callee: Box::new(self.var(to.0, &to.1)) };
        at(IrExprKind::Call { target, args, type_args: Vec::new() }, self.step_ty(), None)
    }

    pub(crate) fn go_on(&self, go: IrExpr) -> IrExpr {
        self.stepper("__step_next", vec![self.lambda(Vec::new(), go)])
    }

    fn used_muts(&self, uses: &Uses) -> Vec<usize> {
        (0..self.muts.len()).filter(|&k| uses.vars.contains(&self.muts[k].0)).collect()
    }

    fn mut_vars(&self, which: &[usize]) -> Vec<IrExpr> {
        which.iter().map(|&k| self.var(self.muts[k].0, &self.muts[k].1)).collect()
    }

    fn renew(&mut self, which: &[usize], bodies: &mut [&mut IrExpr]) -> Vec<(VarId, Ty)> {
        let fresh: Vec<(VarId, Ty)> = which.iter().map(|&k| {
            let ty = self.muts[k].1.clone();
            (self.fresh("__fan_var", &ty), ty)
        }).collect();
        let pairs: Vec<(VarId, VarId)> = which.iter().zip(&fresh).map(|(&k, (to, _))| (self.muts[k].0, *to)).collect();
        for body in bodies.iter_mut() {
            Rename(&pairs).visit_expr_mut(body);
        }
        for (&k, (to, _)) in which.iter().zip(&fresh) {
            self.muts[k].0 = *to;
        }
        fresh
    }

    fn unpack(&self, whole: VarId, ty: &Ty, into: &[(VarId, Ty)]) -> Vec<IrStmt> {
        into.iter().enumerate().map(|(k, (var, t))| {
            let object = self.var(whole, ty);
            let value = if into.len() == 1 { object } else { at(IrExprKind::TupleIndex { object: Box::new(object), index: k }, t.clone(), None) };
            bind(*var, t, value)
        }).collect()
    }

    fn run_now(&self, body: IrExpr) -> IrExpr {
        let ty = body.ty.clone();
        let target = CallTarget::Computed { callee: Box::new(self.lambda(Vec::new(), body)) };
        at(IrExprKind::Call { target, args: Vec::new(), type_args: Vec::new() }, ty, None)
    }

    pub(crate) fn shielded(&mut self, mut body: IrExpr) -> IrExpr {
        let muts = self.used_muts(&uses_of(&body));
        let held = self.muts.clone();
        let values = self.mut_vars(&muts);
        let local = self.renew(&muts, &mut [&mut body]);
        self.muts = held;
        let stmts = local.into_iter().zip(values)
            .map(|((var, ty), value)| stmt(IrStmtKind::Bind { var, mutability: Mutability::Var, ty, value }))
            .collect::<Vec<_>>();
        if stmts.is_empty() { body } else { block(stmts, body) }
    }

    pub(crate) fn step_first(&mut self, mut first: IrStmt, rest: IrExpr, t: &Ty) -> IrExpr {
        if let IrStmtKind::Comment { .. } = first.kind {
            return self.step(rest, t);
        }
        if let IrStmtKind::Guard { cond, else_ } = first.kind {
            let ty = rest.ty.clone();
            return self.step(at(IrExprKind::If { cond: Box::new(cond), then: Box::new(rest), else_: Box::new(else_) }, ty, None), t);
        }
        let leaves = diverts(&first);
        if let Some(value) = value_of(&mut first) {
            if leaves && matches!(value.kind, IrExprKind::Break | IrExprKind::Continue) {
                let value = std::mem::take(value);
                return self.step(value, t);
            }
            if leaves || self.known.mentions_wait(self.module, value) || self.opens(value) {
                if let Some(asked) = self.ask(value, t) {
                    return asked.finish(self, prepend(first, rest), t);
                }
                if let Some(given) = self.argument(value, t) {
                    return self.step_first(given, prepend(first, rest), t);
                }
                return self.through(first, rest, t);
            }
        }
        self.plain(first, rest, t)
    }

    fn opens(&self, value: &IrExpr) -> bool {
        match &value.kind {
            IrExprKind::If { .. } | IrExprKind::Match { .. } => !self.known.total(self.module, value),
            IrExprKind::ForIn { .. } | IrExprKind::While { .. } => self.known.mentions(self.module, value, |_, _, e| is_print(e)),
            _ => false,
        }
    }

    fn through(&mut self, mut first: IrStmt, rest: IrExpr, t: &Ty) -> IrExpr {
        let alone = matches!(first.kind, IrStmtKind::Expr { .. });
        let Some(value) = value_of(&mut first) else { return self.lost() };
        match &mut value.kind {
            IrExprKind::Block { stmts, expr: Some(end) } => {
                let (inner, end) = (std::mem::take(stmts), std::mem::take(&mut **end));
                *value = end;
                let body = inner.into_iter().rev().fold(prepend(first, rest), |body, s| prepend(s, body));
                self.step(body, t)
            }
            IrExprKind::Block { stmts, expr: None } => {
                let inner = std::mem::take(stmts);
                let body = inner.into_iter().rev().fold(rest, |body, s| prepend(s, body));
                self.step(body, t)
            }
            IrExprKind::If { .. } | IrExprKind::Match { .. } => self.join(first, rest, t),
            IrExprKind::ForIn { .. } | IrExprKind::While { .. } if alone => self.turns(first, rest, t),
            _ => self.apart(first, rest, t),
        }
    }

    fn plain(&mut self, mut first: IrStmt, mut rest: IrExpr, t: &Ty) -> IrExpr {
        let known = self.known;
        let value_total = value_of(&mut first).is_some_and(|v| known.total(self.module, v));
        match &mut first.kind {
            IrStmtKind::Expr { expr } if is_print(expr) && all_args(expr, |a| known.total(self.module, a)) => {
                let say = self.lambda(Vec::new(), std::mem::take(expr));
                let rest = self.step(rest, t);
                let rest = self.lambda(Vec::new(), rest);
                return self.stepper("__step_say", vec![say, rest]);
            }
            IrStmtKind::Assign { var, value } if value_total => {
                let Some(k) = self.muts.iter().position(|(v, _)| v == var) else { return self.lost() };
                let (value, ty) = (std::mem::take(value), self.muts[k].1.clone());
                let fresh = self.renew(&[k], &mut [&mut rest]);
                let rest = self.step(rest, t);
                return block(vec![bind(fresh[0].0, &ty, value)], rest);
            }
            IrStmtKind::Bind { var, mutability: mutability @ Mutability::Var, ty, .. } => {
                if uses_of(&rest).captured.contains(var) {
                    return if self.goes_on(&rest) { self.lost() } else { self.whole(prepend(first, rest), t) };
                }
                *mutability = Mutability::Let;
                self.muts.push((*var, ty.clone()));
            }
            _ => {}
        }
        if value_total && !matches!(first.kind, IrStmtKind::Assign { .. }) {
            let rest = self.step(rest, t);
            return block(vec![first], rest);
        }
        self.unwrapped_or_apart(first, rest, t)
    }

    fn unwrapped_or_apart(&mut self, first: IrStmt, rest: IrExpr, t: &Ty) -> IrExpr {
        let ready = match &first.kind {
            IrStmtKind::Bind { value: IrExpr { kind: IrExprKind::Unwrap { expr } | IrExprKind::Try { expr }, .. }, .. } => {
                boxed_message(&expr.ty) && boxed_message(t) && self.known.total(self.module, expr)
            }
            _ => false,
        };
        if !ready {
            return self.apart(first, rest, t);
        }
        let IrStmtKind::Bind { var, ty, value, .. } = first.kind else { return self.lost() };
        let (IrExprKind::Unwrap { expr: subject } | IrExprKind::Try { expr: subject }) = value.kind else { return self.lost() };
        let rest = self.step(rest, t);
        self.on_ok(*subject, (var, ty), rest, t)
    }

    pub(crate) fn lost(&mut self) -> IrExpr {
        self.failed = true;
        at(IrExprKind::Unit, self.step_ty(), None)
    }

    fn apart(&mut self, first: IrStmt, mut rest: IrExpr, t: &Ty) -> IrExpr {
        let uses = uses_of_stmt(&first);
        let mut outs = Vec::new();
        let plain = match &first.kind {
            IrStmtKind::Bind { var, ty, .. } => {
                outs.push((*var, ty.clone()));
                true
            }
            IrStmtKind::BindDestructure { pattern, .. } => bound(pattern, &mut outs),
            _ => true,
        };
        if !plain || uses.guards || diverts(&first) || (uses.unwraps && !boxed_message(t)) {
            return if self.goes_on(&rest) { self.lost() } else { self.whole(prepend(first, rest), t) };
        }
        let muts = self.used_muts(&uses);
        let calm = self.known.calm(self.module, &first);
        if muts.is_empty() && !uses.unwraps {
            let rest = self.step(rest, t);
            return self.when(calm, block(vec![first], rest));
        }
        let values = self.mut_vars(&muts);
        let before = self.muts.clone();
        let mut own = block(vec![first], at(IrExprKind::Unit, Ty::Unit, None));
        let local = self.renew(&muts, &mut [&mut own]);
        self.muts = before;
        let IrExprKind::Block { stmts: ran, .. } = own.kind else { return self.lost() };
        let mut stmts: Vec<IrStmt> = local.iter().zip(values)
            .map(|((var, ty), value)| stmt(IrStmtKind::Bind { var: *var, mutability: Mutability::Var, ty: ty.clone(), value }))
            .collect();
        stmts.extend(ran);
        let kept = packed(outs.iter().chain(&local).map(|(var, ty)| self.var(*var, ty)).collect());
        let kept_ty = kept.ty.clone();
        let end = if uses.unwraps { at(IrExprKind::ResultOk { expr: Box::new(kept) }, Ty::result(kept_ty.clone(), Ty::String), None) } else { kept };
        let ran = self.run_now(block(stmts, end));

        let mut into: Vec<(VarId, Ty)> = outs.iter().map(|(_, ty)| (self.fresh("__fan_out", ty), ty.clone())).collect();
        let pairs: Vec<(VarId, VarId)> = outs.iter().zip(&into).map(|((from, _), (to, _))| (*from, *to)).collect();
        Rename(&pairs).visit_expr_mut(&mut rest);
        for (var, _) in self.muts.iter_mut() {
            Rename(&pairs).of(var);
        }
        into.extend(self.renew(&muts, &mut [&mut rest]));
        let whole = self.fresh("__fan_kept", &kept_ty);
        let mut opened = self.unpack(whole, &kept_ty, &into);
        let rest = self.step(rest, t);
        let on = if uses.unwraps {
            self.on_ok(ran, (whole, kept_ty), block(opened, rest), t)
        } else {
            opened.insert(0, bind(whole, &kept_ty, ran));
            block(opened, rest)
        };
        self.when(calm, on)
    }

    fn when(&mut self, calm: Option<Vec<IrExpr>>, on: IrExpr) -> IrExpr {
        let Some(tests) = calm else { return self.held(on) };
        let Some(safe) = tests.into_iter().reduce(|all, one| both(BinOp::And, all, one, Ty::Bool)) else { return on };
        let ((go, ty), bound) = self.closure("__fan_go", Vec::new(), on);
        let now = self.go(&(go, ty.clone()), Vec::new());
        let later = self.stepper("__step_held", vec![self.var(go, &ty)]);
        let either = at(IrExprKind::If { cond: Box::new(safe), then: Box::new(now), else_: Box::new(later) }, self.step_ty(), None);
        block(vec![bound], either)
    }

    fn closure(&mut self, name: &str, params: Vec<(VarId, Ty)>, body: IrExpr) -> ((VarId, Ty), IrStmt) {
        let lambda = self.lambda(params, body);
        let ty = lambda.ty.clone();
        let var = self.fresh(name, &ty);
        ((var, ty.clone()), bind(var, &ty, lambda))
    }

    fn join(&mut self, mut first: IrStmt, mut rest: IrExpr, t: &Ty) -> IrExpr {
        let kept = !matches!(first.kind, IrStmtKind::Expr { .. });
        let Some(value) = value_of(&mut first) else { return self.lost() };
        let mut value = std::mem::take(value);
        let muts = self.used_muts(&uses_of(&value));
        let before = self.muts.clone();
        let mut params = Vec::new();
        if kept {
            let ty = value.ty.clone();
            let param = self.fresh("__fan_joined", &ty);
            if let Some(slot) = value_of(&mut first) {
                *slot = self.var(param, &ty);
            }
            params.push((param, ty));
            rest = prepend(first, rest);
        }
        params.extend(self.renew(&muts, &mut [&mut rest]));
        let on = self.step(rest, t);
        let (join, bound) = self.closure("__fan_join", params, on);
        self.muts = before;
        let ty = value.ty.clone();
        let close = |b: &mut Self, arm: &mut IrExpr| {
            let end = std::mem::take(arm);
            let (stmt, mut args) = if kept {
                let ended = b.fresh("__fan_ended", &ty);
                (bind(ended, &ty, end), vec![b.var(ended, &ty)])
            } else {
                (stmt(IrStmtKind::Expr { expr: end }), Vec::new())
            };
            args.extend(b.mut_vars(&muts));
            *arm = block(vec![stmt], b.go(&join, args));
        };
        match &mut value.kind {
            IrExprKind::If { then, else_, .. } => {
                close(self, then);
                close(self, else_);
            }
            IrExprKind::Match { arms, .. } => arms.iter_mut().for_each(|a| close(self, &mut a.body)),
            _ => return self.lost(),
        }
        value.ty = self.step_ty();
        let value = self.step(value, t);
        block(vec![bound], value)
    }

    pub(crate) fn turned(&mut self, again: bool) -> IrExpr {
        let Some(turn) = self.turns.last() else { return self.lost() };
        let mut state = Vec::new();
        if let Some(index) = turn.at {
            let index = self.var(index, &Ty::Int);
            let one = at(IrExprKind::LitInt { value: 1 }, Ty::Int, None);
            state.push(if again { at(IrExprKind::BinOp { op: BinOp::AddInt, left: Box::new(index), right: Box::new(one) }, Ty::Int, None) } else { index });
        }
        state.extend(self.mut_vars(&turn.carried));
        self.go(if again { &turn.next } else { &turn.rest }, vec![packed(state)])
    }

    fn turns(&mut self, first: IrStmt, mut rest: IrExpr, t: &Ty) -> IrExpr {
        let muts = self.used_muts(&uses_of_stmt(&first));
        let IrStmtKind::Expr { expr: mut looped } = first.kind else { return self.lost() };
        if let IrExprKind::ForIn { iterable, .. } = &mut looped.kind
            && !matches!(iterable.kind, IrExprKind::Var { .. })
        {
            let items = std::mem::take(&mut **iterable);
            let (items, trusted) = match items.kind {
                IrExprKind::Range { start, end, inclusive } => {
                    let one = at(IrExprKind::LitInt { value: 1 }, Ty::Int, None);
                    let end = if inclusive { at(IrExprKind::BinOp { op: BinOp::AddInt, left: end, right: Box::new(one) }, Ty::Int, None) } else { *end };
                    let trusted = self.known.total(self.module, &start) && self.known.total(self.module, &end);
                    (module_call("list", "range", vec![*start, end], Ty::list(Ty::Int), None), trusted)
                }
                kind => (IrExpr { kind, ..items }, false),
            };
            let ty = items.ty.clone();
            let var = self.fresh("__fan_items", &ty);
            **iterable = self.var(var, &ty);
            let bound = bind(var, &ty, items);
            let on = prepend(stmt(IrStmtKind::Expr { expr: looped }), rest);
            if trusted {
                let on = self.step(on, t);
                return block(vec![bound], on);
            }
            return self.step_first(bound, on, t);
        }
        let item = match &looped.kind {
            IrExprKind::ForIn { iterable, .. } => match listed(&iterable.ty) {
                Some(item) => Some(item),
                None => return self.apart(stmt(IrStmtKind::Expr { expr: looped }), rest, t),
            },
            _ => None,
        };
        let mut tys: Vec<Ty> = item.iter().map(|_| Ty::Int).collect();
        tys.extend(muts.iter().map(|&k| self.muts[k].1.clone()));
        let state_ty = packed_ty(&tys);
        let mut state: Vec<IrExpr> = item.iter().map(|_| at(IrExprKind::LitInt { value: 0 }, Ty::Int, None)).collect();
        state.extend(self.mut_vars(&muts));
        let before = self.muts.clone();

        let ended = self.fresh("__fan_state", &state_ty);
        let index = item.as_ref().map(|_| self.fresh("__fan_at", &Ty::Int));
        let mut into: Vec<(VarId, Ty)> = index.iter().map(|v| (*v, Ty::Int)).collect();
        into.extend(self.renew(&muts, &mut [&mut rest]));
        let on = self.step(rest, t);
        let on = block(self.unpack(ended, &state_ty, &into), on);
        let (after, bound) = self.closure("__fan_rest", vec![(ended, state_ty.clone())], on);
        self.muts = before.clone();

        let state_var = self.fresh("__fan_state", &state_ty);
        let next_ty = after.1.clone();
        let next = self.fresh("__fan_next", &next_ty);
        let index = item.as_ref().map(|_| self.fresh("__fan_at", &Ty::Int));
        let mut into: Vec<(VarId, Ty)> = index.iter().map(|v| (*v, Ty::Int)).collect();
        into.extend(self.renew(&muts, &mut [&mut looped]));
        self.turns.push(Turn { next: (next, next_ty.clone()), rest: after, at: index, carried: muts });
        let turn = self.one_turn(looped, item, t);
        self.turns.pop();
        self.muts = before;
        let turn = block(self.unpack(state_var, &state_ty, &into), turn);
        let turn = self.lambda(vec![(state_var, state_ty), (next, next_ty)], turn);
        let run = self.stepper("__step_loop", vec![packed(state), turn]);
        block(vec![bound], run)
    }

    fn one_turn(&mut self, looped: IrExpr, item: Option<Ty>, t: &Ty) -> IrExpr {
        let (again, done) = (self.turned(true), self.turned(false));
        let ty = self.step_ty();
        let body = match (looped.kind, item) {
            (IrExprKind::While { cond, body }, _) => {
                at(IrExprKind::If { cond, then: Box::new(block(body, again)), else_: Box::new(done) }, ty, None)
            }
            (IrExprKind::ForIn { var, var_tuple, iterable, body }, Some(item)) => {
                let pattern = match (&var_tuple, &item) {
                    (Some(vars), Ty::Tuple(tys)) if vars.len() == tys.len() => IrPattern::Tuple {
                        elements: vars.iter().zip(tys.iter()).map(|(v, t)| IrPattern::Bind { var: *v, ty: t.clone() }).collect(),
                    },
                    (Some(_), _) => return self.lost(),
                    (None, _) => IrPattern::Bind { var, ty: item.clone() },
                };
                let index = self.turns.last().and_then(|turn| turn.at).map(|v| self.var(v, &Ty::Int)).into_iter();
                let args = std::iter::once(*iterable).chain(index).collect();
                let subject = module_call("list", "get", args, Ty::option(item), None);
                let arms = vec![
                    IrMatchArm { pattern: IrPattern::Some { inner: Box::new(pattern) }, guard: None, body: block(body, again) },
                    IrMatchArm { pattern: IrPattern::None, guard: None, body: done },
                ];
                at(IrExprKind::Match { subject: Box::new(subject), arms }, ty, None)
            }
            _ => return self.lost(),
        };
        self.step(body, t)
    }
}

fn is_print(e: &IrExpr) -> bool {
    matches!(&e.kind, IrExprKind::Call { target: CallTarget::Named { name }, .. } if matches!(name.as_str(), "println" | "print" | "eprintln" | "eprint"))
}

fn all_args(e: &IrExpr, is: impl Fn(&IrExpr) -> bool) -> bool {
    matches!(&e.kind, IrExprKind::Call { args, .. } if args.iter().all(is))
}
