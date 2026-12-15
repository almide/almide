use std::collections::HashSet;

use almide_base::intern::sym;
use almide_lang::types::Ty;

use crate::visit::IrVisitor;
use crate::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use crate::*;

fn channel_admits(t: &Ty, chan: &Ty) -> bool {
    matches!(t, Ty::Unknown) || t == chan
}

pub(crate) fn channel_err_ty(func: &IrFunction) -> Ty {
    func.ret_ty.result_err_ty().filter(|t| !matches!(t, Ty::Unknown)).unwrap_or(Ty::String)
}

pub(crate) fn pairable(body: &IrExpr, chan: &Ty) -> bool {
    struct Scan<'c>(bool, &'c Ty);
    impl IrVisitor for Scan<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if !self.0 || matches!(e.kind, IrExprKind::Lambda { .. }) {
                return;
            }
            if let IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } = &e.kind {
                let raises_err = matches!(through_empty_blocks(expr).kind, IrExprKind::ResultErr { .. });
                if !raises_err && !expr.ty.result_err_ty().is_some_and(|t| channel_admits(&t, self.1)) {
                    self.0 = false;
                    return;
                }
            }
            crate::visit::walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) {
            if let IrStmtKind::Guard { else_, .. } = &s.kind {
                if !raises_err(else_) && !else_.ty.result_err_ty().is_none_or(|t| channel_admits(&t, self.1)) {
                    self.0 = false;
                    return;
                }
            }
            crate::visit::walk_stmt(self, s);
        }
    }
    let mut s = Scan(true, chan);
    s.visit_expr(body);
    s.0
}

fn through_empty_blocks(mut e: &IrExpr) -> &IrExpr {
    while let IrExprKind::Block { stmts, expr: Some(inner) } = &e.kind
        && stmts.is_empty()
    {
        e = inner;
    }
    e
}

pub(crate) fn raises_err(e: &IrExpr) -> bool {
    match &through_empty_blocks(e).kind {
        IrExprKind::ResultErr { .. } => true,
        IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => {
            matches!(through_empty_blocks(expr).kind, IrExprKind::ResultErr { .. })
        }
        _ => false,
    }
}

fn through_empty_blocks_mut(e: &mut IrExpr) -> &mut IrExpr {
    if matches!(&e.kind, IrExprKind::Block { stmts, expr: Some(_) } if stmts.is_empty()) {
        let IrExprKind::Block { expr: Some(inner), .. } = &mut e.kind else { unreachable!() };
        return through_empty_blocks_mut(inner);
    }
    e
}

pub(crate) type Carry = std::collections::HashMap<String, Ty>;

pub(crate) fn carry_keys(
    program: &IrProgram,
    is_mut_key: impl Fn(&str) -> bool,
    never_err: &HashSet<String>,
) -> Carry {
    let mut keys = Carry::new();
    let mut admit = |module: Option<&str>, f: &IrFunction| {
        let scoped = crate::mut_param::scope_key(module.unwrap_or(""), f.name.as_str());
        let chan = channel_err_ty(f);
        if !crate::mut_param::err_channel(f) || !is_mut_key(&scoped) || never_err.contains(&scoped) || !pairable(&f.body, &chan) {
            return;
        }
        let spellings = crate::mut_param_unpropagated::fn_spellings(module, f.name.as_str());
        keys.extend(spellings.into_iter().filter(|k| is_mut_key(k)).map(|k| (k, chan.clone())));
    };
    for f in &program.functions {
        admit(None, f);
    }
    for m in &program.modules {
        for f in &m.functions {
            admit(Some(m.name.as_str()), f);
        }
    }
    keys
}

fn var(id: VarId, ty: Ty) -> IrExpr {
    IrExpr { kind: IrExprKind::Var { id }, ty, span: None, def_id: None }
}

fn node(kind: IrExprKind, ty: Ty) -> IrExpr {
    IrExpr { kind, ty, span: None, def_id: None }
}

fn placeholder() -> IrExpr {
    node(IrExprKind::Unit, Ty::Unit)
}

pub(crate) fn err_payload_ty(chan: &Ty, buf_tys: &[Ty]) -> Ty {
    Ty::Tuple(std::iter::once(chan.clone()).chain(buf_tys.iter().cloned()).collect())
}

type SiteBinders = (Vec<(VarId, Ty)>, Option<(VarId, Ty)>);

fn site_binders(block: &IrExpr) -> Option<SiteBinders> {
    let IrExprKind::Block { stmts, expr: Some(tail) } = &block.kind else { return None };
    match &stmts.first()?.kind {
        IrStmtKind::Bind { var, ty, .. } => Some((vec![(*var, ty.clone())], None)),
        IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, .. } => {
            let mut binds = Vec::new();
            for el in elements {
                let IrPattern::Bind { var, ty } = el else { return None };
                binds.push((*var, ty.clone()));
            }
            match &tail.kind {
                IrExprKind::Var { id } if binds.first().is_some_and(|(v, _)| v == id) => {
                    let r = binds.remove(0);
                    Some((binds, Some(r)))
                }
                IrExprKind::Unit => Some((binds, None)),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(crate) fn to_result_block(expr: &mut IrExpr, vt: &mut VarTable, chan: &Ty) {
    let Some((buf_vars, res)) = site_binders(expr) else { return };
    let IrExprKind::Block { stmts, expr: Some(tail) } = &mut expr.kind else { return };
    let span = expr.span;
    let t_ty = tail.ty.clone();
    let res_ty = Ty::result(t_ty, chan.clone());
    let buf_tys: Vec<Ty> = buf_vars.iter().map(|(_, t)| t.clone()).collect();
    let err_ty = err_payload_ty(chan, &buf_tys);
    let pair_ty = Ty::Tuple(std::iter::once(res_ty.clone()).chain(buf_tys.iter().cloned()).collect());

    let first = stmts.remove(0);
    let (mut call, ok_ty) = match first.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => {
            let ok_ty = value.ty.clone();
            (value, ok_ty)
        }
        _ => unreachable!("site_binders matched a bind"),
    };
    call.ty = Ty::result(ok_ty, err_ty);

    let o_res = res.as_ref().map(|(_, t)| (vt.alloc(sym("__mp_ores"), t.clone(), Mutability::Let, None), t.clone()));
    let o_bufs: Vec<(VarId, Ty)> =
        buf_tys.iter().map(|t| (vt.alloc(sym("__mp_obuf"), t.clone(), Mutability::Let, None), t.clone())).collect();
    let mut ok_binds: Vec<IrPattern> = Vec::new();
    if let Some((v, t)) = &o_res {
        ok_binds.push(IrPattern::Bind { var: *v, ty: t.clone() });
    }
    ok_binds.extend(o_bufs.iter().map(|(v, t)| IrPattern::Bind { var: *v, ty: t.clone() }));
    let ok_inner = if ok_binds.len() == 1 { ok_binds.remove(0) } else { IrPattern::Tuple { elements: ok_binds } };
    let ok_val = match &o_res {
        Some((v, t)) => var(*v, t.clone()),
        None => placeholder(),
    };
    let ok_body = node(
        IrExprKind::Tuple {
            elements: std::iter::once(node(IrExprKind::ResultOk { expr: Box::new(ok_val) }, res_ty.clone()))
                .chain(o_bufs.iter().map(|(v, t)| var(*v, t.clone())))
                .collect(),
        },
        pair_ty.clone(),
    );

    let e = vt.alloc(sym("__mp_err"), chan.clone(), Mutability::Let, None);
    let e_bufs: Vec<(VarId, Ty)> =
        buf_tys.iter().map(|t| (vt.alloc(sym("__mp_ebuf"), t.clone(), Mutability::Let, None), t.clone())).collect();
    let err_inner = IrPattern::Tuple {
        elements: std::iter::once(IrPattern::Bind { var: e, ty: chan.clone() })
            .chain(e_bufs.iter().map(|(v, t)| IrPattern::Bind { var: *v, ty: t.clone() }))
            .collect(),
    };
    let err_body = node(
        IrExprKind::Tuple {
            elements: std::iter::once(node(IrExprKind::ResultErr { expr: Box::new(var(e, chan.clone())) }, res_ty.clone()))
                .chain(e_bufs.iter().map(|(v, t)| var(*v, t.clone())))
                .collect(),
        },
        pair_ty.clone(),
    );

    let matched = IrExpr {
        kind: IrExprKind::Match {
            subject: Box::new(call),
            arms: vec![
                IrMatchArm { pattern: IrPattern::Ok { inner: Box::new(ok_inner) }, guard: None, body: ok_body },
                IrMatchArm { pattern: IrPattern::Err { inner: Box::new(err_inner) }, guard: None, body: err_body },
            ],
        },
        ty: pair_ty,
        span,
        def_id: None,
    };
    let r = vt.alloc(sym("__mp_r"), res_ty.clone(), Mutability::Let, None);
    let outer = IrPattern::Tuple {
        elements: std::iter::once(IrPattern::Bind { var: r, ty: res_ty.clone() })
            .chain(buf_vars.iter().map(|(v, t)| IrPattern::Bind { var: *v, ty: t.clone() }))
            .collect(),
    };
    stmts.insert(0, IrStmt { kind: IrStmtKind::BindDestructure { pattern: outer, value: matched }, span });
    **tail = var(r, res_ty.clone());
    expr.ty = res_ty;
}

pub(crate) fn carry_bodies(program: &mut IrProgram, mut_fns: &crate::mut_param::MutFns, carry: &Carry) {
    if carry.is_empty() {
        return;
    }
    let vt = &mut program.var_table;
    for f in program.functions.iter_mut() {
        carry_fn(f, "", mut_fns, carry, vt);
    }
    for m in program.modules.iter_mut() {
        let scope = m.name.to_string();
        let mvt = &mut m.var_table;
        for f in m.functions.iter_mut() {
            carry_fn(f, &scope, mut_fns, carry, mvt);
        }
    }
}

fn carry_fn(
    func: &mut IrFunction,
    scope: &str,
    mut_fns: &crate::mut_param::MutFns,
    carry: &Carry,
    vt: &mut VarTable,
) {
    let key = crate::mut_param::scope_key(scope, func.name.as_str());
    let Some(chan) = carry.get(&key).cloned() else { return };
    let Some((idx, mut_ty, _, _, extra)) = mut_fns.get(&key).cloned() else { return };
    let Some(p) = func.params.get(idx) else { return };
    let mut bufs = vec![(p.var, mut_ty)];
    for (i, t) in &extra {
        let Some(q) = func.params.get(*i) else { return };
        bufs.push((q.var, t.clone()));
    }
    let buf_tys: Vec<Ty> = bufs.iter().map(|(_, t)| t.clone()).collect();
    let err_ty = err_payload_ty(&chan, &buf_tys);
    let ret_ty = func.ret_ty.clone();
    let carrier = Ty::result(ret_ty.clone(), err_ty.clone());
    let IrExprKind::Block { stmts, expr: Some(tail) } = &mut func.body.kind else { return };
    match stmts.first_mut().map(|s| &mut s.kind) {
        Some(IrStmtKind::Bind { value, ty, .. }) if ty.result_ok_ty().is_none() => {
            let ty = ty.clone();
            crate::mut_param::strip_ok_layer(value, &ty);
        }
        Some(IrStmtKind::Expr { expr }) => {
            crate::mut_param::strip_ok_layer(expr, &Ty::Unit);
        }
        _ => {}
    }
    let old_tail = std::mem::replace(tail.as_mut(), placeholder());
    **tail = node(IrExprKind::ResultOk { expr: Box::new(old_tail) }, carrier.clone());
    func.body.ty = carrier.clone();
    func.ret_ty = carrier.clone();
    let mut pairer = Pairer { bufs: &bufs, chan, err_ty, carrier, vt };
    pairer.visit_expr_mut(&mut func.body);
}

struct Pairer<'a> {
    bufs: &'a [(VarId, Ty)],
    chan: Ty,
    err_ty: Ty,
    carrier: Ty,
    vt: &'a mut VarTable,
}

impl Pairer<'_> {
    fn paired(&self, m: IrExpr) -> IrExpr {
        let elements = std::iter::once(m).chain(self.bufs.iter().map(|(v, t)| var(*v, t.clone()))).collect();
        node(IrExprKind::Tuple { elements }, self.err_ty.clone())
    }

    fn raise(&self, m: IrExpr, ty: &Ty) -> IrExpr {
        let err = node(IrExprKind::ResultErr { expr: Box::new(self.paired(m)) }, Ty::result(ty.clone(), self.err_ty.clone()));
        node(IrExprKind::Unwrap { expr: Box::new(err) }, ty.clone())
    }
}

impl IrMutVisitor for Pairer<'_> {
    fn visit_expr_mut(&mut self, e: &mut IrExpr) {
        if matches!(e.kind, IrExprKind::Lambda { .. }) {
            return;
        }
        walk_expr_mut(self, e);
        let span = e.span;
        match &mut e.kind {
            IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner } => {
                let target = through_empty_blocks_mut(inner);
                if let IrExprKind::ResultErr { expr: m } = &mut target.kind {
                    let m = std::mem::replace(m.as_mut(), placeholder());
                    let IrExprKind::ResultErr { expr: slot } = &mut target.kind else { unreachable!() };
                    **slot = self.paired(m);
                    target.ty = Ty::result(e.ty.clone(), self.err_ty.clone());
                    inner.ty = target_ty_of(inner);
                    return;
                }
                if inner.ty.is_option() {
                    return;
                }
                let ty = e.ty.clone();
                let mut x = std::mem::replace(inner.as_mut(), placeholder());
                if x.ty.result_ok_ty().is_none() {
                    x.ty = Ty::result(x.ty.clone(), self.chan.clone());
                }
                let e_ty = x.ty.result_err_ty().filter(|t| !matches!(t, Ty::Unknown)).unwrap_or_else(|| self.chan.clone());
                let ok_ty = x.ty.result_ok_ty().filter(|t| !matches!(t, Ty::Unknown)).unwrap_or_else(|| ty.clone());
                let v = self.vt.alloc(sym("__mp_v"), ok_ty.clone(), Mutability::Let, None);
                let er = self.vt.alloc(sym("__mp_e"), e_ty.clone(), Mutability::Let, None);
                let raise = self.raise(var(er, e_ty.clone()), &ty);
                *e = IrExpr {
                    kind: IrExprKind::Match {
                        subject: Box::new(x),
                        arms: vec![
                            IrMatchArm {
                                pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: v, ty: ok_ty.clone() }) },
                                guard: None,
                                body: var(v, ok_ty),
                            },
                            IrMatchArm {
                                pattern: IrPattern::Err { inner: Box::new(IrPattern::Bind { var: er, ty: e_ty }) },
                                guard: None,
                                body: raise,
                            },
                        ],
                    },
                    ty,
                    span,
                    def_id: None,
                };
            }
            IrExprKind::ResultErr { expr: m } if e.ty.result_ok_ty().is_none() => {
                let m = std::mem::replace(m.as_mut(), placeholder());
                let ty = e.ty.clone();
                *e = self.raise(m, &ty);
                e.span = span;
            }
            _ => {}
        }
    }

    fn visit_stmt_mut(&mut self, stmt: &mut IrStmt) {
        walk_stmt_mut(self, stmt);
        let IrStmtKind::Guard { else_, .. } = &mut stmt.kind else { return };
        let exit = through_empty_blocks_mut(else_);
        let paired_payload = match &mut exit.kind {
            IrExprKind::Unwrap { expr } | IrExprKind::Try { expr } => match &mut through_empty_blocks_mut(expr).kind {
                IrExprKind::ResultErr { expr: payload } => Some(std::mem::replace(payload.as_mut(), placeholder())),
                _ => None,
            },
            IrExprKind::ResultErr { expr: m } => {
                let m = std::mem::replace(m.as_mut(), placeholder());
                Some(self.paired(m))
            }
            _ => None,
        };
        let span = else_.span;
        let new_exit = match paired_payload {
            Some(p) => node(IrExprKind::ResultErr { expr: Box::new(p) }, self.carrier.clone()),
            None => {
                let v = std::mem::replace(else_, placeholder());
                node(IrExprKind::ResultOk { expr: Box::new(v) }, self.carrier.clone())
            }
        };
        *else_ = IrExpr { span, ..new_exit };
    }
}

fn target_ty_of(e: &IrExpr) -> Ty {
    through_empty_blocks(e).ty.clone()
}

pub(crate) fn own_buffers(
    func: &IrFunction,
    scope: &str,
    mut_fns: &crate::mut_param::MutFns,
    carry: &Carry,
) -> HashSet<VarId> {
    let key = crate::mut_param::scope_key(scope, func.name.as_str());
    let Some((idx, _, _, _, extra)) = carry.contains_key(&key).then(|| mut_fns.get(&key)).flatten() else {
        return HashSet::new();
    };
    std::iter::once(*idx).chain(extra.iter().map(|(i, _)| *i)).filter_map(|i| func.params.get(i).map(|p| p.var)).collect()
}

#[derive(Clone, Default)]
pub(crate) struct Outliving {
    vars: HashSet<VarId>,
    closure_own: Option<HashSet<VarId>>,
}

impl Outliving {
    pub(crate) fn globals(own: impl IntoIterator<Item = VarId>, vt: &VarTable) -> Outliving {
        let imported = vt.entries.iter().enumerate().filter(|(_, v)| v.module_origin.is_some()).map(|(i, _)| VarId(i as u32));
        Outliving { vars: own.into_iter().chain(imported).collect(), closure_own: None }
    }

    pub(crate) fn with_buffers(&self, buffers: HashSet<VarId>) -> Outliving {
        Outliving { vars: self.vars.union(&buffers).copied().collect(), closure_own: None }
    }

    pub(crate) fn in_closure(&self, params: &[(VarId, Ty)], body: &IrExpr) -> Outliving {
        let own = params.iter().map(|(v, _)| *v).chain(crate::free_vars::bound_vars(body)).collect();
        Outliving { vars: self.vars.clone(), closure_own: Some(own) }
    }

    fn contains(&self, v: &VarId) -> bool {
        self.vars.contains(v) || self.closure_own.as_ref().is_some_and(|own| !own.contains(v))
    }
}

pub(crate) type Sites = std::collections::HashMap<VarId, Ty>;

pub(crate) fn site_key(block: &IrExpr) -> Option<VarId> {
    let IrExprKind::Block { stmts, expr: Some(_) } = &block.kind else { return None };
    match &stmts.first()?.kind {
        IrStmtKind::Bind { var, value, .. } if matches!(value.kind, IrExprKind::Call { .. }) => Some(*var),
        IrStmtKind::BindDestructure { pattern: IrPattern::Tuple { elements }, value }
            if matches!(value.kind, IrExprKind::Call { .. }) =>
        {
            match elements.first() {
                Some(IrPattern::Bind { var, .. }) => Some(*var),
                _ => None,
            }
        }
        _ => None,
    }
}

pub(crate) fn propagate_site(
    expr: &mut IrExpr,
    pending: &mut Sites,
    vt: &mut VarTable,
    outliving: &Outliving,
) -> bool {
    let (IrExprKind::Unwrap { expr: inner } | IrExprKind::Try { expr: inner }) = &mut expr.kind else {
        return false;
    };
    let Some(chan) = site_key(inner).and_then(|k| pending.remove(&k)) else { return false };
    let ty = expr.ty.clone();
    let span = expr.span;
    let mut block = std::mem::replace(inner.as_mut(), placeholder());
    let IrExprKind::Block { stmts, .. } = &block.kind else { unreachable!("site_key matched a block") };
    let temps: HashSet<VarId> = stmts[1..].iter().filter_map(|s| match &s.kind {
        IrStmtKind::Bind { var, .. } => Some(*var),
        _ => None,
    }).collect();
    let writes_outliving = stmts[1..].iter().any(|s| match &s.kind {
        IrStmtKind::Assign { var: v, .. } | IrStmtKind::FieldAssign { target: v, .. } => !temps.contains(v) && outliving.contains(v),
        _ => false,
    });
    if writes_outliving {
        write_back_armwise(&mut block, vt, &ty, true, &chan);
    } else {
        reraise_only(&mut block, vt, &chan);
    }
    block.ty = ty;
    block.span = span;
    *expr = block;
    true
}

fn reraise_only(block: &mut IrExpr, vt: &mut VarTable, chan: &Ty) {
    let Some((buf_vars, _)) = site_binders(block) else { return };
    let bufs: Vec<Ty> = buf_vars.into_iter().map(|(_, t)| t).collect();
    let IrExprKind::Block { stmts, .. } = &mut block.kind else { return };
    let value = match &mut stmts[0].kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => value,
        _ => return,
    };
    let span = value.span;
    let mut call = std::mem::replace(value, placeholder());
    let ok_ty = call.ty.clone();
    call.ty = Ty::result(ok_ty.clone(), err_payload_ty(chan, &bufs));
    let x = vt.alloc(sym("__mp_ok"), ok_ty.clone(), Mutability::Let, None);
    let e = vt.alloc(sym("__mp_err"), chan.clone(), Mutability::Let, None);
    let raise = node(
        IrExprKind::Unwrap {
            expr: Box::new(node(
                IrExprKind::ResultErr { expr: Box::new(var(e, chan.clone())) },
                Ty::result(ok_ty.clone(), chan.clone()),
            )),
        },
        ok_ty.clone(),
    );
    let err_inner = IrPattern::Tuple {
        elements: std::iter::once(IrPattern::Bind { var: e, ty: chan.clone() })
            .chain(bufs.iter().map(|_| IrPattern::Wildcard))
            .collect(),
    };
    *value = IrExpr {
        kind: IrExprKind::Match {
            subject: Box::new(call),
            arms: vec![
                IrMatchArm {
                    pattern: IrPattern::Ok { inner: Box::new(IrPattern::Bind { var: x, ty: ok_ty.clone() }) },
                    guard: None,
                    body: var(x, ok_ty.clone()),
                },
                IrMatchArm { pattern: IrPattern::Err { inner: Box::new(err_inner) }, guard: None, body: raise },
            ],
        },
        ty: ok_ty,
        span,
        def_id: None,
    };
}

pub(crate) fn settle_sites<'b>(
    bodies: impl Iterator<Item = &'b mut IrExpr>,
    pending: &Sites,
    vt: &mut VarTable,
) {
    if pending.is_empty() {
        return;
    }
    struct Settle<'p, 'v> {
        pending: &'p Sites,
        vt: &'v mut VarTable,
    }
    impl IrMutVisitor for Settle<'_, '_> {
        fn visit_expr_mut(&mut self, e: &mut IrExpr) {
            walk_expr_mut(self, e);
            if let Some(chan) = site_key(e).and_then(|k| self.pending.get(&k)) {
                to_result_block(e, self.vt, chan);
            }
        }
    }
    let mut s = Settle { pending, vt };
    for b in bodies {
        s.visit_expr_mut(b);
    }
}

fn write_back_armwise(block: &mut IrExpr, vt: &mut VarTable, ty: &Ty, propagate: bool, chan: &Ty) {
    let Some((buf_vars, res)) = site_binders(block) else { return };
    let IrExprKind::Block { stmts, expr: Some(tail) } = std::mem::replace(&mut block.kind, IrExprKind::Unit) else {
        unreachable!()
    };
    let mut stmts = stmts;
    let first = stmts.remove(0);
    let wbs = stmts;
    let (mut call, ok_ty) = match first.kind {
        IrStmtKind::Bind { value, .. } | IrStmtKind::BindDestructure { value, .. } => {
            let t = value.ty.clone();
            (value, t)
        }
        _ => unreachable!(),
    };
    let buf_tys: Vec<Ty> = buf_vars.iter().map(|(_, t)| t.clone()).collect();
    call.ty = Ty::result(ok_ty, err_payload_ty(chan, &buf_tys));
    let mut ok_binds: Vec<IrPattern> = Vec::new();
    if let Some((v, t)) = &res {
        ok_binds.push(IrPattern::Bind { var: *v, ty: t.clone() });
    }
    ok_binds.extend(buf_vars.iter().map(|(v, t)| IrPattern::Bind { var: *v, ty: t.clone() }));
    let ok_inner = if ok_binds.len() == 1 { ok_binds.remove(0) } else { IrPattern::Tuple { elements: ok_binds } };
    let ok_tail = if propagate { *tail } else { node(IrExprKind::ResultOk { expr: tail }, ty.clone()) };
    let ok_body =
        IrExpr { kind: IrExprKind::Block { stmts: wbs.clone(), expr: Some(Box::new(ok_tail)) }, ty: ty.clone(), span: None, def_id: None };
    let e = vt.alloc(sym("__mp_err"), chan.clone(), Mutability::Let, None);
    let fresh: Vec<(VarId, VarId, Ty)> = buf_vars
        .iter()
        .map(|(v, t)| (*v, vt.alloc(sym("__mp_ebuf"), t.clone(), Mutability::Let, None), t.clone()))
        .collect();
    let mut temps: std::collections::HashMap<VarId, VarId> = Default::default();
    let mut subst: Vec<(VarId, IrExpr)> = fresh.iter().map(|(o, n, t)| (*o, var(*n, t.clone()))).collect();
    let err_wbs: Vec<IrStmt> = wbs
        .iter()
        .map(|s| {
            let mut s = subst.iter().fold(s.clone(), |s, (o, r)| crate::substitute::substitute_var_in_stmt(&s, *o, r));
            match &mut s.kind {
                IrStmtKind::Bind { var: v, ty, .. } => {
                    let t = vt.alloc(sym("__mp_place"), ty.clone(), Mutability::Var, None);
                    subst.push((*v, var(t, ty.clone())));
                    temps.insert(*v, t);
                    *v = t;
                }
                IrStmtKind::Assign { var: v, .. } | IrStmtKind::FieldAssign { target: v, .. } => {
                    if let Some(t) = temps.get(v) {
                        *v = *t;
                    }
                }
                _ => {}
            }
            s
        })
        .collect();
    let err_inner = IrPattern::Tuple {
        elements: std::iter::once(IrPattern::Bind { var: e, ty: chan.clone() })
            .chain(fresh.iter().map(|(_, n, t)| IrPattern::Bind { var: *n, ty: t.clone() }))
            .collect(),
    };
    let raise = if propagate {
        node(
            IrExprKind::Unwrap {
                expr: Box::new(node(
                    IrExprKind::ResultErr { expr: Box::new(var(e, chan.clone())) },
                    Ty::result(ty.clone(), chan.clone()),
                )),
            },
            ty.clone(),
        )
    } else {
        node(IrExprKind::ResultErr { expr: Box::new(var(e, chan.clone())) }, ty.clone())
    };
    let err_body = IrExpr { kind: IrExprKind::Block { stmts: err_wbs, expr: Some(Box::new(raise)) }, ty: ty.clone(), span: None, def_id: None };
    block.kind = IrExprKind::Match {
        subject: Box::new(call),
        arms: vec![
            IrMatchArm { pattern: IrPattern::Ok { inner: Box::new(ok_inner) }, guard: None, body: ok_body },
            IrMatchArm { pattern: IrPattern::Err { inner: Box::new(err_inner) }, guard: None, body: err_body },
        ],
    };
}
