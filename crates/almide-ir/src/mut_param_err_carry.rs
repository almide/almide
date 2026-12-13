//! The err arm of a CAN-ERR effect fn's C-132 move-mode carrier (#2917,
//! #1871 ruling (B): write visible).
//!
//! Native passes a `mut` param as `&mut`, so a write the callee makes BEFORE
//! it errs stays visible to the caller. The move-mode convention returns the
//! buffer by value instead, so the err arm has to carry it too. A can-err
//! effect fn `f(mut b: Buf, ..) -> T` (the rewrite already returns `(T, Buf)`)
//! is declared
//!
//!   f(b, ..) -> Result[(T, Buf), (E, Buf)]
//!
//! (`E` the fn's err type: its declared `Result[_, E]`'s, else `String`;
//! was-Unit: `Result[Buf, (E, Buf)]`; several `mut` params: every buffer in
//! both tuples). Every raising exit pairs the buffer it holds at
//! that point with the error:
//!
//!   err(m) tail / raise leaf   → err((m, b))!
//!   x!  (x : Result[A, E])      → match x { ok(v) => v, err(e) => err((e, b))! }
//!   guard c else err(m)         → guard c else err((m, b))
//!   guard c else v              → guard c else ok(<v paired>)
//!   guard c else r  (a Result)  → guard c else ok(<r! paired>), its `!` as above
//!
//! and the tail `(ret, b)` becomes `ok((ret, b))`.
//!
//! A call site writes back on BOTH arms, then yields the Result the source
//! declared:
//!
//!   { let (__mp_r, b') = match f(p, ..) {
//!       ok((r, b)) => (ok(r), b),
//!       err((e, b)) => (err(e), b),
//!     };
//!     p = b';
//!     __mp_r }                                       : Result[T, E]
//!
//! A `!` site writes back, then propagates. Where the place is one of the
//! calling fn's own carried buffers, the err arm writes back and re-raises —
//! a raising exit of the caller, so it pairs the caller's buffer AFTER the
//! write-back and a partial write travels up any number of `!` levels:
//!
//!   match f(p, ..) { ok((r, b)) => { p = b; r }, err((e, b)) => { p = b; err(e)! } }
//!
//! So does a module variable, and inside a closure a captured variable: the
//! next reader sees what the callee wrote before it erred (#5300). Any other
//! place dies with the propagation, so its err arm only re-raises:
//!
//!   { let (r, b) = match f(p, ..) { ok(x) => x, err((e, _)) => err(e)! }; p = b; r }
//!
//! A fn whose raises cannot all be paired keeps the #1576 form (ok arm
//! only); its unpropagated call sites stay walled. That is an error of another
//! type than `E` in the body. (An Option's `!` is already spelled as an
//! `err("none")!` here: `mut_param_option_bang`.)

use std::collections::HashSet;

use almide_base::intern::sym;
use almide_lang::types::Ty;

use crate::visit::IrVisitor;
use crate::visit_mut::{walk_expr_mut, walk_stmt_mut, IrMutVisitor};
use crate::*;

/// Is `t` an err type a raise can carry as the first half of an err tuple
/// whose channel is `chan`? (`Unknown` is the checker's placeholder on an
/// `ok(..)`-only Result; it rides the channel as it is.)
fn channel_admits(t: &Ty, chan: &Ty) -> bool {
    matches!(t, Ty::Unknown) || t == chan
}

/// The err type `func` raises through: its declared `Result[_, E]`'s `E`
/// (#4668: any type, not only `String`), or `String` — the lifted carrier of
/// an effect fn declared with a plain return. Read off the ORIGINAL signature.
pub(crate) fn channel_err_ty(func: &IrFunction) -> Ty {
    func.ret_ty.result_err_ty().filter(|t| !matches!(t, Ty::Unknown)).unwrap_or(Ty::String)
}

/// Can every raising exit of `body` be paired with the buffer, on an err
/// channel of type `chan`?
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
                // An exit that is a whole Result raises its err as a tail
                // does; a `!` in it is an operand like any other.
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

/// Is `e` an `err(..)` constructor, bare or under `!`?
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

/// The err-carrying fns, by `MutFns` key, each with its channel's err type.
pub(crate) type Carry = std::collections::HashMap<String, Ty>;

/// Every `MutFns` key of a can-err move-mode fn whose raises can all be
/// paired: an [`err_channel`](crate::mut_param::err_channel) fn, not
/// never-err, [`pairable`].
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

/// The err payload a raise carries: `(E, Buf1, …, BufN)`, `E` the channel's
/// err type.
pub(crate) fn err_payload_ty(chan: &Ty, buf_tys: &[Ty]) -> Ty {
    Ty::Tuple(std::iter::once(chan.clone()).chain(buf_tys.iter().cloned()).collect())
}

/// A site block's binders: the buffers the write-backs read, and the
/// callee's value `__mp_res` when it returns one (the block's tail reads it).
/// `(buffers, value)` binders of a site block.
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

/// An unpropagated site (bound as a Result, `??`, `match`, `let _ =`): turn
/// the rewriter's block `{ let <pat> = call; <write-backs>; <tail> }` into
///
///   { let (__mp_r, b'..) = match call {
///       ok((r, b..)) => (ok(r), b..),
///       err((e, b..)) => (err(e), b..),
///     };
///     <write-backs of b'..>;
///     __mp_r }                                  : Result[<tail>, E]
///
/// The write-backs stay straight-line after the match (an Assign inside a
/// value-position arm is not a shape the lowering releases correctly).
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

    // ok((r, b..)) => (ok(r), b..)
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

    // err((e, b..)) => (err(e), b..)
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


/// Callee side: give every fn in `carry` the err-carrying signature.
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
    // The original body is the first statement (`let __mp_ret = <body>` or
    // `<body>;`). An effect fn declared `-> T` may still yield a whole
    // Result, or a Result in some tails (`if c then err(..) else ok(n)`, a
    // `none => err(..)` arm): strip every tail to the raw payload so its
    // `err(..)` tails are raise leaves.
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
    /// The fn's err channel type `E`.
    chan: Ty,
    err_ty: Ty,
    /// The fn's return type, `Result[R, (E, Buf..)]` — a guard's exit.
    carrier: Ty,
    vt: &'a mut VarTable,
}

impl Pairer<'_> {
    /// `(m, b1, …, bN)` — the buffers as they are at this point.
    fn paired(&self, m: IrExpr) -> IrExpr {
        let elements = std::iter::once(m).chain(self.bufs.iter().map(|(v, t)| var(*v, t.clone()))).collect();
        node(IrExprKind::Tuple { elements }, self.err_ty.clone())
    }

    /// `err((m, b..))!` typed `ty`.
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
                    // `err(m)!`: pair the payload in place.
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
                // `x!` → match x { ok(v) => v, err(e) => err((e, b..))! }
                let ty = e.ty.clone();
                let mut x = std::mem::replace(inner.as_mut(), placeholder());
                // A rotated move-mode call (`let b = f(r)!`, a never-err
                // callee) is typed with its raw payload; its value is still
                // the lifted carrier on this fn's channel.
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
            // A raise leaf: an `err(m)` typed with the raw payload (a stripped tail).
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
            // Already paired by the walk: `err((m, b..))!`.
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
            // A value exit (already paired with the buffers by the #2907
            // guard pairing): the fn's ok.
            None => {
                let v = std::mem::replace(else_, placeholder());
                node(IrExprKind::ResultOk { expr: Box::new(v) }, self.carrier.clone())
            }
        };
        *else_ = IrExpr { span, ..new_exit };
    }
}

/// The type an empty-block chain carries after its innermost node was retyped.
fn target_ty_of(e: &IrExpr) -> Ty {
    through_empty_blocks(e).ty.clone()
}

/// The buffers `func` carries on its own err arm, when it is a carry fn.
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

/// The places that outlive a raise out of the body being walked: the fn's own
/// carried buffers ([`own_buffers`]), the module variables, and inside a
/// closure every variable it captures.
#[derive(Clone, Default)]
pub(crate) struct Outliving {
    vars: HashSet<VarId>,
    /// Inside a closure: the vars it binds itself. Any other one is captured.
    closure_own: Option<HashSet<VarId>>,
}

impl Outliving {
    /// The module variables a body of this table can name: its module's own,
    /// and the use-site vars of other modules' (`module_origin`).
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

/// The recorded site blocks of carry callees, by [`site_key`], each with its
/// callee's err channel type.
pub(crate) type Sites = std::collections::HashMap<VarId, Ty>;

/// The key a site block is recorded under: the first var its first statement
/// binds, while that statement still binds the bare call.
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

/// A `!` over a recorded site block. When the block writes back into a place
/// that outlives the raise ([`Outliving`]), the write-back is observable after
/// the err, so both arms write back and the err arm then re-raises
/// ([`write_back_armwise`]). Any other place dies with the propagation, so the
/// err arm only re-raises the message:
///
///   { let <pat> = match f(p, ..) { ok(x) => x, err((e, _)) => err(e)! }; p = b; <tail> }
///
/// Returns true when `expr` was such a site.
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
    // A nested place's level temps are the block's own.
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

/// The light `!` form of [`propagate_site`]: the bound call becomes
/// `match call { ok(x) => x, err((e, _..)) => err(e)! }`.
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

/// Convert every recorded site block no `!` reached to the Result-valued form.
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

/// A site block, arm-wise: both arms write back, then the ok arm yields the
/// block's value and the err arm the error — re-raised when `propagate`
/// (`err(e)!`, typed `ty`), else as the value `err(e)` of the Result `ty`:
///
///   match f(p, ..) { ok((r, b)) => { p = b; r }, err((e, b)) => { p = b; err(e)! } }
///
/// A re-raise inside a carry fn is paired afterwards with that fn's buffers,
/// read after the write-back.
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
    // The ok arm keeps the original binders (the write-backs read them).
    let mut ok_binds: Vec<IrPattern> = Vec::new();
    if let Some((v, t)) = &res {
        ok_binds.push(IrPattern::Bind { var: *v, ty: t.clone() });
    }
    ok_binds.extend(buf_vars.iter().map(|(v, t)| IrPattern::Bind { var: *v, ty: t.clone() }));
    let ok_inner = if ok_binds.len() == 1 { ok_binds.remove(0) } else { IrPattern::Tuple { elements: ok_binds } };
    let ok_tail = if propagate { *tail } else { node(IrExprKind::ResultOk { expr: tail }, ty.clone()) };
    let ok_body =
        IrExpr { kind: IrExprKind::Block { stmts: wbs.clone(), expr: Some(Box::new(ok_tail)) }, ty: ty.clone(), span: None, def_id: None };
    // The err arm binds fresh buffers and writes them back the same way.
    let e = vt.alloc(sym("__mp_err"), chan.clone(), Mutability::Let, None);
    let fresh: Vec<(VarId, VarId, Ty)> = buf_vars
        .iter()
        .map(|(v, t)| (*v, vt.alloc(sym("__mp_ebuf"), t.clone(), Mutability::Let, None), t.clone()))
        .collect();
    // A nested place's write-back (#3092) binds `var` temps and stores a
    // rebuilt tuple: the err arm gets its own temps, and every buffer read —
    // at any depth of a statement — reads the err arm's buffer.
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
                // The write into a level temp names it as a target, which the
                // substitution (of reads) leaves: it wrote the ok arm's.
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
