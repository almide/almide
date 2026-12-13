use crate::mut_param::{mut_call_spelling, scope_key, MutFns};
use crate::*;
use almide_lang::types::Ty;

pub(crate) fn fold_value_tail_writebacks(program: &mut IrProgram, mut_fns: &MutFns) {
    for func in program.functions.iter_mut() {
        fold_one_fn(func, "", mut_fns);
    }
    for m in program.modules.iter_mut() {
        let scope = m.name.to_string();
        for func in m.functions.iter_mut() {
            fold_one_fn(func, &scope, mut_fns);
        }
    }
}

struct Shape<'a> {
    bufs: Vec<(VarId, Ty)>,
    orig: Option<Ty>,
    pair: Ty,
    carrier: Option<Ty>,
    scope: &'a str,
    mut_fns: &'a MutFns,
}

impl Shape<'_> {
    fn ret(&self) -> &Ty {
        self.carrier.as_ref().unwrap_or(&self.pair)
    }

    fn pack(&self, x: Option<IrExpr>) -> IrExpr {
        let mut elements: Vec<IrExpr> = x.into_iter().collect();
        elements.extend(self.bufs.iter().map(|(v, t)| var(*v, t.clone())));
        let packed = if elements.len() == 1 {
            elements.remove(0)
        } else {
            node(IrExprKind::Tuple { elements }, self.pair.clone())
        };
        match &self.carrier {
            Some(c) => node(IrExprKind::ResultOk { expr: Box::new(packed) }, c.clone()),
            None => packed,
        }
    }

    fn is_pack(&self, e: &IrExpr, ret: Option<VarId>) -> bool {
        let e = match (&self.carrier, &e.kind) {
            (Some(_), IrExprKind::ResultOk { expr }) => &**expr,
            (Some(_), _) => return false,
            (None, _) => e,
        };
        let want: Vec<VarId> = ret.into_iter().chain(self.bufs.iter().map(|(v, _)| *v)).collect();
        match (&e.kind, want.as_slice()) {
            (IrExprKind::Var { id }, [only]) => id == only,
            (IrExprKind::Tuple { elements }, _) => vars_are(elements, &want),
            _ => false,
        }
    }

    fn forwards(&self, target: &CallTarget, args: &[IrExpr]) -> bool {
        let Some(name) = mut_call_spelling(target) else { return false };
        let Some((idx, buf_ty, was_unit, orig, extra)) =
            self.mut_fns.get(&name).or_else(|| self.mut_fns.get(&scope_key(self.scope, &name)))
        else {
            return false;
        };
        if *was_unit != self.orig.is_none() || (!*was_unit && Some(orig) != self.orig.as_ref()) {
            return false;
        }
        let slots: Vec<(usize, &Ty)> = std::iter::once((*idx, buf_ty)).chain(extra.iter().map(|(i, t)| (*i, t))).collect();
        slots.len() == self.bufs.len()
            && slots.iter().zip(&self.bufs).all(|(&(i, t), (p, pt))| {
                t == pt && matches!(args.get(i).map(|a| &a.kind), Some(IrExprKind::Var { id }) if id == p)
            })
    }
}

fn fold_one_fn(func: &mut IrFunction, scope: &str, mut_fns: &MutFns) {
    let Some(shape) = shape_of(func, scope, mut_fns) else { return };
    let IrExprKind::Block { stmts, expr: Some(tail) } = &func.body.kind else { return };
    let (value, ret_var) = match (stmts.as_slice(), &shape.orig) {
        ([IrStmt { kind: IrStmtKind::Bind { var, value, .. }, .. }], Some(_)) => (value, Some(*var)),
        ([IrStmt { kind: IrStmtKind::Expr { expr }, .. }], None) => (expr, None),
        _ => return,
    };
    if !shape.is_pack(tail, ret_var) {
        return;
    }
    let mut folded = value.clone();
    let mut calls = 0;
    if !fold_leaf(&mut folded, &shape, &mut calls) || calls == 0 {
        return;
    }
    func.body = folded;
}

fn shape_of<'a>(func: &IrFunction, scope: &'a str, mut_fns: &'a MutFns) -> Option<Shape<'a>> {
    let (idx, buf, was_unit, orig, extra) = mut_fns.get(&scope_key(scope, func.name.as_str()))?;
    let mut bufs = vec![(func.params.get(*idx)?.var, buf.clone())];
    for (i, t) in extra {
        bufs.push((func.params.get(*i)?.var, t.clone()));
    }
    let orig = (!was_unit).then(|| orig.clone());
    let elems: Vec<Ty> = orig.iter().cloned().chain(bufs.iter().map(|(_, t)| t.clone())).collect();
    let pair = if elems.len() == 1 { elems[0].clone() } else { Ty::Tuple(elems.into()) };
    let buf_tys: Vec<Ty> = bufs.iter().map(|(_, t)| t.clone()).collect();
    let chan = match func.ret_ty.result_err_ty() {
        Some(Ty::Tuple(es)) => es.first().cloned().unwrap_or(Ty::String),
        _ => Ty::String,
    };
    let carried = Ty::result(pair.clone(), crate::mut_param_err_carry::err_payload_ty(&chan, &buf_tys));
    let carrier = if func.ret_ty == pair {
        None
    } else if func.ret_ty == carried {
        Some(carried)
    } else {
        return None;
    };
    Some(Shape { bufs, orig, pair, carrier, scope, mut_fns })
}

fn fold_leaf(e: &mut IrExpr, s: &Shape<'_>, calls: &mut usize) -> bool {
    if let Some(call) = carried_writeback_call(e, s) {
        *e = call;
        *calls += 1;
        return true;
    }
    match &mut e.kind {
        IrExprKind::If { then, else_, .. } => {
            if !(fold_leaf(then, s, calls) && fold_leaf(else_, s, calls)) {
                return false;
            }
        }
        IrExprKind::Match { arms, .. } => {
            if !arms.iter_mut().all(|arm| fold_leaf(&mut arm.body, s, calls)) {
                return false;
            }
        }
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            if let Some(call) = take_writeback_call(stmts, tail, s) {
                **tail = call;
                *calls += 1;
            } else if !fold_leaf(tail, s, calls) {
                return false;
            }
        }
        _ if matches!(e.ty, Ty::Never) => return true,
        _ => {
            let span = e.span;
            let leaf = std::mem::replace(e, node(IrExprKind::Unit, Ty::Unit));
            *e = pack_leaf(leaf, s);
            e.span = span;
            return true;
        }
    }
    e.ty = s.ret().clone();
    true
}

fn pack_leaf(leaf: IrExpr, s: &Shape<'_>) -> IrExpr {
    if s.orig.is_some() {
        return s.pack(Some(leaf));
    }
    if matches!(leaf.kind, IrExprKind::Unit) {
        return s.pack(None);
    }
    node(
        IrExprKind::Block { stmts: vec![IrStmt { kind: IrStmtKind::Expr { expr: leaf }, span: None }], expr: Some(Box::new(s.pack(None))) },
        s.ret().clone(),
    )
}

fn var(id: VarId, ty: Ty) -> IrExpr {
    node(IrExprKind::Var { id }, ty)
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn vars_are(elements: &[IrExpr], want: &[VarId]) -> bool {
    elements.len() == want.len()
        && elements.iter().zip(want).all(|(e, w)| matches!(e.kind, IrExprKind::Var { id } if id == *w))
}

fn binders(pattern: &IrPattern) -> Option<Vec<VarId>> {
    match pattern {
        IrPattern::Bind { var, .. } => Some(vec![*var]),
        IrPattern::Tuple { elements } => elements
            .iter()
            .map(|p| match p {
                IrPattern::Bind { var, .. } => Some(*var),
                _ => None,
            })
            .collect(),
        _ => None,
    }
}

fn assigns_back(stmts: &[IrStmt], s: &Shape<'_>, from: &[VarId]) -> bool {
    stmts.len() == s.bufs.len()
        && stmts.iter().zip(s.bufs.iter().zip(from)).all(|(st, ((p, _), b))| {
            matches!(&st.kind, IrStmtKind::Assign { var, value }
                if var == p && matches!(value.kind, IrExprKind::Var { id } if id == *b))
        })
}

fn yields(tail: &IrExpr, res: Option<VarId>) -> bool {
    match res {
        Some(r) => matches!(tail.kind, IrExprKind::Var { id } if id == r),
        None => matches!(tail.kind, IrExprKind::Unit),
    }
}

fn split_binders(all: Vec<VarId>, s: &Shape<'_>) -> Option<(Option<VarId>, Vec<VarId>)> {
    let has_res = s.orig.is_some();
    if all.len() != s.bufs.len() + usize::from(has_res) {
        return None;
    }
    let res = has_res.then(|| all[0]);
    Some((res, all[usize::from(has_res)..].to_vec()))
}

fn take_writeback_call(stmts: &mut Vec<IrStmt>, tail: &IrExpr, s: &Shape<'_>) -> Option<IrExpr> {
    if s.carrier.is_some() {
        return None;
    }
    let n = stmts.len();
    let k = s.bufs.len();
    if n < k + 1 {
        return None;
    }
    let (pattern, call) = match &stmts[n - k - 1].kind {
        IrStmtKind::BindDestructure { pattern, value } => (pattern.clone(), value),
        IrStmtKind::Bind { var, ty, value, .. } => (IrPattern::Bind { var: *var, ty: ty.clone() }, value),
        _ => return None,
    };
    let (res, bufs) = split_binders(binders(&pattern)?, s)?;
    if call.ty != s.pair || !yields(tail, res) || !assigns_back(&stmts[n - k..], s, &bufs) {
        return None;
    }
    let inner = match &call.kind {
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => &**expr,
        _ => call,
    };
    let IrExprKind::Call { target, args, .. } = &inner.kind else { return None };
    if !s.forwards(target, args) {
        return None;
    }
    stmts.truncate(n - k);
    let Some(IrStmt { kind: IrStmtKind::BindDestructure { value, .. } | IrStmtKind::Bind { value, .. }, .. }) = stmts.pop()
    else {
        unreachable!("checked the binding");
    };
    Some(value)
}

fn carried_writeback_call(e: &IrExpr, s: &Shape<'_>) -> Option<IrExpr> {
    let carrier = s.carrier.as_ref()?;
    let IrExprKind::Match { subject, arms } = &e.kind else { return None };
    let IrExprKind::Call { target, args, .. } = &subject.kind else { return None };
    let [ok, err] = arms.as_slice() else { return None };
    if subject.ty != *carrier || ok.guard.is_some() || err.guard.is_some() || !s.forwards(target, args) {
        return None;
    }
    (ok_arm_writes_back(ok, s) && err_arm_writes_back(err, s)).then(|| (**subject).clone())
}

fn ok_arm_writes_back(arm: &IrMatchArm, s: &Shape<'_>) -> bool {
    let IrPattern::Ok { inner } = &arm.pattern else { return false };
    let Some((res, bufs)) = binders(inner).and_then(|all| split_binders(all, s)) else { return false };
    let IrExprKind::Block { stmts, expr: Some(tail) } = &arm.body.kind else { return false };
    assigns_back(stmts, s, &bufs) && yields(tail, res)
}

fn err_arm_writes_back(arm: &IrMatchArm, s: &Shape<'_>) -> bool {
    let IrPattern::Err { inner } = &arm.pattern else { return false };
    let Some(all) = binders(inner) else { return false };
    let Some((e, bufs)) = all.split_first() else { return false };
    let IrExprKind::Block { stmts, expr: Some(tail) } = &arm.body.kind else { return false };
    if bufs.len() != s.bufs.len() || !assigns_back(stmts, s, bufs) {
        return false;
    }
    let IrExprKind::Unwrap { expr } = &tail.kind else { return false };
    let IrExprKind::ResultErr { expr: payload } = &expr.kind else { return false };
    let IrExprKind::Tuple { elements } = &payload.kind else { return false };
    let want: Vec<VarId> = std::iter::once(*e).chain(s.bufs.iter().map(|(v, _)| *v)).collect();
    vars_are(elements, &want)
}
