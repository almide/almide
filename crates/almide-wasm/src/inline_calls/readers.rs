use std::collections::HashSet;

use almide_ir::visit_mut::IrMutVisitor as _;
use almide_ir::{CallTarget, IrExpr, IrExprKind, IrFunction, IrMatchArm, IrPattern, IrProgram, IrStmt, IrStmtKind, Mutability};
use almide_types::types::constructor::TypeConstructorId;
use almide_types::types::Ty;

use super::writers::{Respell, WRITER_MAX};
use super::{admissible_size, inline_parts, is_byte_view, is_byte_view_var, is_scalar, Callee, Respan, Rewriter};

fn option_payload(ty: &Ty) -> Option<&Ty> {
    match ty {
        Ty::Applied(TypeConstructorId::Option, args) => match args.as_slice() {
            [t] if is_scalar(t) => Some(t),
            _ => None,
        },
        _ => None,
    }
}

fn room_test(f: &IrFunction) -> Option<(usize, usize, usize)> {
    use almide_ir::BinOp;
    let body = match &f.body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.is_empty() => tail,
        _ => &f.body,
    };
    let IrExprKind::BinOp { op: BinOp::And, left, right } = &body.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::Gte, left: p0, right: zero } = &left.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::Lte, left: p1, right: room } = &right.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::SubInt, left: len, right: w } = &room.kind else { return None };
    let IrExprKind::Call { target: CallTarget::Module { module: lm, func: lf, .. }, args: largs, .. } = &len.kind else { return None };
    let [b] = largs.as_slice() else { return None };
    let reads_len = lm.as_str() == "bytes" && lf.as_str() == "len" && matches!(zero.kind, IrExprKind::LitInt { value: 0 });
    let param = |e: &IrExpr| match e.kind {
        IrExprKind::Var { id } => f.params.iter().position(|p| p.var == id),
        _ => None,
    };
    let (pi, bi, wi) = (param(p0)?, param(b)?, param(w)?);
    (reads_len && param(p1)? == pi).then_some((bi, pi, wi))
}

pub(super) fn room_guard(cond: &IrExpr, decls: &[IrFunction]) -> IrExpr {
    let mut cond: IrExpr = cond.clone();
    if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &cond.kind
        && let Some((bi, pi, wi)) = decls.iter().find(|d| d.name == *name).and_then(room_test)
        && matches!(args.get(wi).map(|a| &a.kind), Some(IrExprKind::LitInt { .. }))
    {
        let args = vec![args[bi].clone(), args[pi].clone(), args[wi].clone()];
        cond.kind = IrExprKind::Call {
            target: CallTarget::Module {
                module: almide_base::intern::sym("bytes"),
                func: almide_base::intern::sym(crate::emit::front_desugar::BYTES_ROOM),
                def_id: None,
            },
            args,
            type_args: Vec::new(),
        };
    } else if let Some(args) = spelled_room(&cond) {
        let span = cond.span;
        cond = bytes_op(crate::emit::front_desugar::BYTES_ROOM, args, Ty::Bool, span);
    }
    cond
}

fn spelled_room(cond: &IrExpr) -> Option<Vec<IrExpr>> {
    use almide_ir::BinOp;
    let IrExprKind::BinOp { op: BinOp::And, left, right } = &cond.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::Gte, left: p0, right: zero } = &left.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::Lte, left: p1, right: room } = &right.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::SubInt, left: len, right: w } = &room.kind else { return None };
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &len.kind else { return None };
    let ([b], IrExprKind::Var { id: a }, IrExprKind::Var { id: c }) = (args.as_slice(), &p0.kind, &p1.kind) else { return None };
    let fixed = matches!(zero.kind, IrExprKind::LitInt { value: 0 }) && matches!(w.kind, IrExprKind::LitInt { value } if value > 0);
    let measured = module.as_str() == "bytes" && func.as_str() == "len" && is_byte_view_var(b);
    (fixed && measured && a == c).then(|| vec![b.clone(), (**p0).clone(), (**w).clone()])
}

fn bytes_op(func: &str, args: Vec<IrExpr>, ty: Ty, span: Option<almide_ir::Span>) -> IrExpr {
    let target = CallTarget::Module { module: almide_base::intern::sym("bytes"), func: almide_base::intern::sym(func), def_id: None };
    IrExpr { kind: IrExprKind::Call { target, args, type_args: Vec::new() }, ty, span, def_id: None }
}

fn byte_get_body(f: &IrFunction, payload: &Ty) -> Option<IrExpr> {
    let [b, pos] = f.params.as_slice() else { return None };
    if *payload != Ty::Int || b.is_mut || pos.is_mut || !is_byte_view(&b.ty) || pos.ty != Ty::Int {
        return None;
    }
    let body = match &f.body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.is_empty() => tail,
        _ => &f.body,
    };
    let (IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. }
    | IrExprKind::TailCall { target: CallTarget::Module { module, func, .. }, args }) = &body.kind
    else {
        return None;
    };
    let [a0, a1] = args.as_slice() else { return None };
    let is = |e: &IrExpr, v: almide_ir::VarId| matches!(e.kind, IrExprKind::Var { id } if id == v);
    if module.as_str() != "bytes" || func.as_str() != "get" || !is(a0, b.var) || !is(a1, pos.var) {
        return None;
    }
    let one = IrExpr { kind: IrExprKind::LitInt { value: 1 }, ty: Ty::Int, span: body.span, def_id: None };
    let room = bytes_op(crate::emit::front_desugar::BYTES_ROOM, vec![a0.clone(), a1.clone(), one], Ty::Bool, body.span);
    let read = bytes_op("__read_u8", args.clone(), Ty::Int, body.span);
    let none = IrExpr { kind: IrExprKind::OptionNone, ty: f.ret_ty.clone(), span: body.span, def_id: None };
    Some(IrExpr {
        kind: IrExprKind::If { cond: Box::new(room), then: Box::new(read), else_: Box::new(none) },
        ty: Ty::Int,
        span: body.span,
        def_id: None,
    })
}

pub(super) fn reader_body(f: &IrFunction, fns: &HashSet<String>, module: &str, decls: &[IrFunction]) -> Option<IrExpr> {
    let payload_ty = option_payload(&f.ret_ty)?;
    if let Some(body) = byte_get_body(f, payload_ty) {
        return Some(body);
    }
    if !f.params.iter().any(|p| is_byte_view(&p.ty)) || !f.params.iter().all(|p| !p.is_mut && (is_scalar(&p.ty) || is_byte_view(&p.ty))) {
        return None;
    }
    let body = match &f.body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.is_empty() => tail,
        _ => &f.body,
    };
    let IrExprKind::If { cond, then, else_ } = &body.kind else { return None };
    let (IrExprKind::OptionSome { expr: read }, IrExprKind::OptionNone) = (&then.kind, &else_.kind) else { return None };
    if read.ty != *payload_ty || admissible_size(cond, fns)? + admissible_size(read, fns)? > WRITER_MAX {
        return None;
    }
    let mut body = IrExpr {
        kind: IrExprKind::If { cond: Box::new(room_guard(cond, decls)), then: read.clone(), else_: else_.clone() },
        ty: payload_ty.clone(),
        span: body.span,
        def_id: None,
    };
    Respell(module).visit_expr_mut(&mut body);
    Some(body)
}

pub(super) fn strict_reader_body(f: &IrFunction, fns: &HashSet<String>, module: &str, decls: &[IrFunction]) -> Option<IrExpr> {
    if !is_scalar(&f.ret_ty) || f.ret_ty == Ty::Unit || f.ret_ty == Ty::Never {
        return None;
    }
    let [b, pos] = f.params.as_slice() else { return None };
    if b.is_mut || pos.is_mut || !is_byte_view(&b.ty) || pos.ty != Ty::Int {
        return None;
    }
    let body = match &f.body.kind {
        IrExprKind::Block { stmts, expr: Some(tail) } if stmts.is_empty() => tail,
        _ => &f.body,
    };
    let IrExprKind::If { cond, then, else_ } = &body.kind else { return None };
    if then.ty != f.ret_ty || !never_returns(else_) {
        return None;
    }
    let IrExprKind::Call { args: stop_args, .. } = &else_.kind else { return None };
    let params = [b.var, pos.var];
    let mut stop = 1;
    for a in stop_args {
        stop += match &a.kind {
            IrExprKind::Var { id } if params.contains(id) => 1,
            IrExprKind::LitStr { .. } => 1,
            _ if is_scalar(&a.ty) => admissible_size(a, fns)?,
            _ => return None,
        };
    }
    if admissible_size(cond, fns)? + admissible_size(then, fns)? + stop > WRITER_MAX {
        return None;
    }
    let mut body = IrExpr {
        kind: IrExprKind::If { cond: Box::new(room_guard(cond, decls)), then: then.clone(), else_: else_.clone() },
        ty: f.ret_ty.clone(),
        span: body.span,
        def_id: None,
    };
    Respell(module).visit_expr_mut(&mut body);
    Some(body)
}

type SomeBind = Option<(almide_ir::VarId, Ty)>;

enum Use {
    Or(IrExpr),
    Match(SomeBind, IrExpr, IrExpr),
}

fn option_arms(arms: &[IrMatchArm]) -> Option<(SomeBind, IrExpr, IrExpr)> {
    let [a, b] = arms else { return None };
    if a.guard.is_some() || b.guard.is_some() {
        return None;
    }
    let some_of = |p: &IrPattern| match p {
        IrPattern::Some { inner } => match inner.as_ref() {
            IrPattern::Bind { var, ty } => Some(Some((*var, ty.clone()))),
            IrPattern::Wildcard => Some(None),
            _ => None,
        },
        _ => None,
    };
    let other = |p: &IrPattern| matches!(p, IrPattern::None | IrPattern::Wildcard);
    match (some_of(&a.pattern), some_of(&b.pattern)) {
        (Some(bind), _) if other(&b.pattern) => Some((bind, a.body.clone(), b.body.clone())),
        (_, Some(bind)) if matches!(a.pattern, IrPattern::None) => Some((bind, b.body.clone(), a.body.clone())),
        _ => None,
    }
}

fn never_returns(d: &IrExpr) -> bool {
    d.ty == Ty::Never || matches!(&d.kind, IrExprKind::Call { target, .. } if crate::emitter::diverge::is_diverging_call(target))
}

fn room_op_args(cond: &IrExpr) -> Option<(IrExpr, IrExpr, IrExpr)> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &cond.kind else { return None };
    let [b, p, w] = args.as_slice() else { return None };
    (module.as_str() == "bytes" && func.as_str() == crate::emit::front_desugar::BYTES_ROOM).then(|| (b.clone(), p.clone(), w.clone()))
}

fn read_call(e: &IrExpr) -> Option<(&str, &[IrExpr])> {
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &e.kind else { return None };
    let f = func.as_str();
    (module.as_str() == "bytes" && f.starts_with("__read_") && !f.ends_with("_at") && !f.ends_with("_array") && args.len() == 2)
        .then_some((f, args.as_slice()))
}

impl Rewriter<'_> {
    pub(super) fn reader_site(&mut self, e: &mut IrExpr) -> bool {
        let (call, usage) = match &e.kind {
            IrExprKind::UnwrapOr { expr, fallback } => (expr.as_ref(), Use::Or(fallback.as_ref().clone())),
            IrExprKind::Match { subject, arms } => match option_arms(arms) {
                Some((bind, some, none)) => (subject.as_ref(), Use::Match(bind, some, none)),
                None => return false,
            },
            _ => return false,
        };
        let (key, c, args) = match &call.kind {
            IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } => {
                let key = format!("{}.{}", module.as_str(), func.as_str());
                let Some(c) = self.cross.get(&key) else { return false };
                (key, c, args)
            }
            IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if name.as_str() != self.this => {
                let Some(c) = self.callees.get(name.as_str()) else { return false };
                (name.as_str().to_string(), c, args)
            }
            _ => return false,
        };
        if !c.reader || !self.args_fit(c, args) {
            return false;
        }
        if let Use::Or(d) = &usage
            && Some(&d.ty) != option_payload(&call.ty)
            && !never_returns(d)
        {
            return false;
        }
        match &c.body.kind {
            IrExprKind::If { cond, then, .. } if room_op_args(cond).is_some() && read_call(then).is_some() => {}
            _ => return false,
        }
        let mut c: Callee = c.clone();
        Respan(call.span).visit_expr_mut(&mut c.body);
        let (mut stmts, tail) = inline_parts(&c, &args.clone(), call.span, self.vt);
        let IrExprKind::If { cond, then: read, .. } = tail.kind else { return false };
        let trivial = |d: &IrExpr| matches!(d.kind, IrExprKind::Var { .. } | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. });
        let choice = match usage {
            Use::Or(d) if trivial(&d) => {
                let Some((func, _)) = read_call(&read) else { return false };
                let Some((rb, rp, rw)) = room_op_args(&cond) else { return false };
                IrExpr {
                    kind: IrExprKind::Call {
                        target: CallTarget::Module {
                            module: almide_base::intern::sym("bytes"),
                            func: almide_base::intern::sym(&format!("{func}{}", crate::bytes::READ_OR_SUFFIX)),
                            def_id: None,
                        },
                        args: vec![rb, rp, rw, d],
                        type_args: Vec::new(),
                    },
                    ty: e.ty.clone(),
                    span: e.span,
                    def_id: None,
                }
            }
            Use::Or(d) => {
                let ty = read.ty.clone();
                let r = self.vt.alloc(almide_base::intern::sym("__read"), ty.clone(), Mutability::Let, call.span);
                stmts.push(IrStmt { kind: IrStmtKind::Bind { var: r, mutability: Mutability::Let, ty: ty.clone(), value: *read }, span: call.span });
                let rv = IrExpr { kind: IrExprKind::Var { id: r }, ty, span: call.span, def_id: None };
                IrExpr { kind: IrExprKind::If { cond, then: Box::new(rv), else_: Box::new(d) }, ty: e.ty.clone(), span: e.span, def_id: None }
            }
            Use::Match(bind, some, none) => {
                if let Some((var, ty)) = bind {
                    stmts.push(IrStmt { kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty, value: *read }, span: call.span });
                }
                IrExpr { kind: IrExprKind::If { cond, then: Box::new(some), else_: Box::new(none) }, ty: e.ty.clone(), span: e.span, def_id: None }
            }
        };
        READER_SITES.with(|w| w.borrow_mut().as_mut().map(|v| v.push(key)));
        *e = if stmts.is_empty() {
            choice
        } else {
            IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(choice)) }, ty: e.ty.clone(), span: e.span, def_id: None }
        };
        true
    }
}

thread_local! {
    static READER_SITES: std::cell::RefCell<Option<Vec<String>>> = const { std::cell::RefCell::new(None) };
}

/// Test hook: emit `ir` and return the `module.fn` of every checked-reader
/// site the inliner rewrote (`Rewriter::reader_site`), in rewrite order.
#[doc(hidden)]
pub fn reader_sites(ir: &IrProgram) -> Vec<String> {
    READER_SITES.with(|w| *w.borrow_mut() = Some(Vec::new()));
    let _ = crate::emit_program(ir);
    READER_SITES.with(|w| w.borrow_mut().take()).unwrap_or_default()
}
