use std::collections::{HashMap, HashSet};
use almide_ir::*;
use almide_ir::visit::IrVisitor;
use almide_base::intern::Sym;
use crate::types::{Ty, TypeConstructorId};

struct TryCtx<'a> {
    var_table: &'a mut VarTable,
    record_fields: &'a HashMap<Sym, Vec<(Sym, Ty)>>,
    annotated_result_vars: &'a HashSet<VarId>,
    skip_unwrap: HashSet<u32>,
    force_skip: HashSet<u32>,
}

/// Insert auto-? (Try nodes) in all effect fn bodies of the program.
pub fn insert_auto_try(program: &mut IrProgram, annotated_result_vars: &HashSet<VarId>) {
    let mut record_fields: HashMap<Sym, Vec<(Sym, Ty)>> = HashMap::new();
    for td in program.type_decls.iter().chain(program.modules.iter().flat_map(|m| m.type_decls.iter())) {
        if let IrTypeDeclKind::Record { fields } = &td.kind {
            record_fields.insert(td.name, fields.iter().map(|f| (f.name, f.ty.clone())).collect());
        }
    }
    let IrProgram { functions, modules, var_table, .. } = program;
    for func in functions.iter_mut() {
        if func.is_effect && !func.is_test {
            let returns_result = func.ret_ty.is_result();
            let (skip_unwrap, force_skip) = collect_result_match_vars(&func.body);
            let mut ctx = TryCtx { var_table, record_fields: &record_fields, annotated_result_vars, skip_unwrap, force_skip };
            let ret_ty = func.ret_ty.clone();
            func.body = insert_try_body(std::mem::take(&mut func.body), returns_result, &ret_ty, &mut ctx);
        }
    }
    for module in modules.iter_mut() {
        let IrModule { functions, var_table, .. } = module;
        for func in functions.iter_mut() {
            if func.is_effect {
                let returns_result = func.ret_ty.is_result();
                let (skip_unwrap, force_skip) = collect_result_match_vars(&func.body);
                let mut ctx = TryCtx { var_table, record_fields: &record_fields, annotated_result_vars, skip_unwrap, force_skip };
                let ret_ty = func.ret_ty.clone();
                func.body = insert_try_body(std::mem::take(&mut func.body), returns_result, &ret_ty, &mut ctx);
            }
        }
    }
}

fn match_has_result_arms(arms: &[IrMatchArm]) -> bool {
    arms.iter().any(|arm| matches!(&arm.pattern, IrPattern::Ok { .. } | IrPattern::Err { .. }))
}

fn collect_result_match_vars(body: &IrExpr) -> (HashSet<u32>, HashSet<u32>) {
    let mut scan = ResultConsumerScan { vars: HashSet::new(), force: HashSet::new() };
    scan.visit_expr(body);
    (scan.vars, scan.force)
}

struct ResultConsumerScan {
    vars: HashSet<u32>,
    force: HashSet<u32>,
}

impl almide_ir::visit::IrVisitor for ResultConsumerScan {
    fn visit_expr(&mut self, expr: &IrExpr) {
        match &expr.kind {
            IrExprKind::Match { subject, arms } => {
                if match_has_result_arms(arms) {
                    if let IrExprKind::Var { id } = &subject.kind {
                        self.vars.insert(id.0);
                        self.force.insert(id.0);
                    }
                }
            }
            IrExprKind::UnwrapOr { expr: inner, .. } => {
                if let IrExprKind::Var { id } = &inner.kind { self.vars.insert(id.0); }
            }
            IrExprKind::BinOp { op: BinOp::Eq | BinOp::Neq, left, right } => {
                let is_res = |e: &IrExpr| matches!(&e.kind,
                    IrExprKind::ResultOk { .. } | IrExprKind::ResultErr { .. });
                if is_res(right) { if let IrExprKind::Var { id } = &left.kind { self.vars.insert(id.0); self.force.insert(id.0); } }
                if is_res(left) { if let IrExprKind::Var { id } = &right.kind { self.vars.insert(id.0); self.force.insert(id.0); } }
            }
            _ => {}
        }
        almide_ir::visit::walk_expr(self, expr);
    }
}

fn insert_try_body(expr: IrExpr, fn_returns_result: bool, ret_ty: &Ty, ctx: &mut TryCtx) -> IrExpr {
    let body = insert_try_body_inner(expr, fn_returns_result, ret_ty, ctx);
    hoist_root_unwrap_operands(body, ctx)
}

fn hoist_root_unwrap_operands(body: IrExpr, ctx: &mut TryCtx) -> IrExpr {
    fn has_unwrap(e: &IrExpr) -> bool {
        match &e.kind {
            IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } => true,
            IrExprKind::BinOp { left, right, .. } => has_unwrap(left) || has_unwrap(right),
            IrExprKind::UnOp { operand, .. } => has_unwrap(operand),
            _ => false,
        }
    }
    fn hoist(e: IrExpr, stmts: &mut Vec<IrStmt>, ctx: &mut TryCtx) -> IrExpr {
        let (ty, span, def_id) = (e.ty.clone(), e.span, e.def_id);
        match e.kind {
            IrExprKind::BinOp { op, left, right } => {
                let left = Box::new(hoist(*left, stmts, ctx));
                let right = Box::new(hoist(*right, stmts, ctx));
                IrExpr { kind: IrExprKind::BinOp { op, left, right }, ty, span, def_id }
            }
            IrExprKind::UnOp { op, operand } => {
                let operand = Box::new(hoist(*operand, stmts, ctx));
                IrExpr { kind: IrExprKind::UnOp { op, operand }, ty, span, def_id }
            }
            IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitStr { .. }
            | IrExprKind::LitBool { .. } | IrExprKind::Unit | IrExprKind::Var { .. } => e,
            _ => {
                let var = ctx.var_table.alloc_fresh("__opnd", ty.clone(), Mutability::Let, span);
                stmts.push(IrStmt {
                    kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value: e },
                    span,
                });
                IrExpr { kind: IrExprKind::Var { id: var }, ty, span, def_id: None }
            }
        }
    }
    if !matches!(body.kind, IrExprKind::BinOp { .. } | IrExprKind::UnOp { .. }) || !has_unwrap(&body) {
        return body;
    }
    let (ty, span, def_id) = (body.ty.clone(), body.span, body.def_id);
    let mut stmts = Vec::new();
    let tail = hoist(body, &mut stmts, ctx);
    IrExpr { kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) }, ty, span, def_id }
}

fn insert_try_body_inner(expr: IrExpr, fn_returns_result: bool, ret_ty: &Ty, ctx: &mut TryCtx) -> IrExpr {
    if fn_returns_result {
        match expr.kind {
            IrExprKind::Block { stmts, expr: Some(tail) } => {
                let stmts = stmts.into_iter()
                    .map(|s| insert_try_stmt(s, ctx))
                    .collect();
                let tail = insert_try(*tail, false, ctx);
                let tail = strip_tail_try(tail);
                return IrExpr {
                    kind: IrExprKind::Block { stmts, expr: Some(Box::new(tail)) },
                    ty: expr.ty, span: expr.span, def_id: None,
                };
            }
            _ => {
                let result = insert_try(expr, false, ctx);
                return strip_tail_try(result);
            }
        }
    }
    let result = insert_try(expr, false, ctx);
    if body_never_constructs_err(&result) {
        strip_tail_result_ok_sugar(result, ret_ty)
    } else if *ret_ty == Ty::Unit && tail_mixes_unit_and_result(&result) {
        raise_result_tails(result)
    } else {
        result
    }
}

fn each_tail(e: &IrExpr, see: &mut dyn FnMut(&IrExpr)) {
    match &e.kind {
        IrExprKind::Block { expr: Some(tail), .. } => each_tail(tail, see),
        IrExprKind::If { then, else_, .. } => {
            each_tail(then, see);
            each_tail(else_, see);
        }
        IrExprKind::Match { arms, .. } => arms.iter().for_each(|a| each_tail(&a.body, see)),
        _ => see(e),
    }
}

fn tail_mixes_unit_and_result(body: &IrExpr) -> bool {
    let (mut unit, mut result) = (false, false);
    each_tail(body, &mut |leaf| {
        let is_result = leaf.ty.is_result();
        result |= is_result;
        unit |= !is_result && leaf.ty != Ty::Never;
    });
    unit && result
}

fn raise_result_tails(e: IrExpr) -> IrExpr {
    let IrExpr { kind, ty, span, def_id } = e;
    let kind = match kind {
        IrExprKind::Block { stmts, expr: Some(tail) } => {
            IrExprKind::Block { stmts, expr: Some(Box::new(raise_result_tails(*tail))) }
        }
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond,
            then: Box::new(raise_result_tails(*then)),
            else_: Box::new(raise_result_tails(*else_)),
        },
        IrExprKind::Match { subject, arms } => IrExprKind::Match {
            subject,
            arms: arms.into_iter().map(|a| IrMatchArm { body: raise_result_tails(a.body), ..a }).collect(),
        },
        kind if ty.is_result() => {
            let err_ty = ty.result_err_ty().unwrap_or(Ty::String);
            let leaf = IrExpr { kind, ty: Ty::result(Ty::Unit, err_ty), span, def_id };
            return IrExpr { kind: IrExprKind::Unwrap { expr: Box::new(leaf) }, ty: Ty::Unit, span, def_id: None };
        }
        kind => return IrExpr { kind, ty, span, def_id },
    };
    IrExpr { kind, ty: Ty::Unit, span, def_id }
}

fn body_never_constructs_err(body: &IrExpr) -> bool {
    struct HasErr(bool);
    impl almide_ir::visit::IrVisitor for HasErr {
        fn visit_expr(&mut self, e: &IrExpr) {
            if matches!(&e.kind, IrExprKind::ResultErr { .. }) {
                self.0 = true;
            }
            if !self.0 {
                almide_ir::visit::walk_expr(self, e);
            }
        }
    }
    let mut scan = HasErr(false);
    scan.visit_expr(body);
    !scan.0
}

fn strip_tail_result_ok_sugar(expr: IrExpr, ret_ty: &Ty) -> IrExpr {
    match expr.kind {
        IrExprKind::ResultOk { expr: inner } => {
            let mut inner = *inner;
            inner.ty = ret_ty.clone();
            inner
        }
        IrExprKind::Match { subject, arms } => {
            let arms = arms.into_iter().map(|arm| IrMatchArm {
                pattern: arm.pattern, guard: arm.guard,
                body: strip_tail_result_ok_sugar(arm.body, ret_ty),
            }).collect();
            IrExpr { kind: IrExprKind::Match { subject, arms }, ty: ret_ty.clone(), span: expr.span, def_id: None }
        }
        IrExprKind::If { cond, then, else_ } => IrExpr {
            kind: IrExprKind::If {
                cond,
                then: Box::new(strip_tail_result_ok_sugar(*then, ret_ty)),
                else_: Box::new(strip_tail_result_ok_sugar(*else_, ret_ty)),
            },
            ty: ret_ty.clone(), span: expr.span, def_id: None,
        },
        IrExprKind::Block { stmts, expr: Some(tail) } => IrExpr {
            kind: IrExprKind::Block { stmts, expr: Some(Box::new(strip_tail_result_ok_sugar(*tail, ret_ty))) },
            ty: ret_ty.clone(), span: expr.span, def_id: None,
        },
        _ => expr,
    }
}

fn value_ok_is_result(value: &IrExpr) -> bool {
    match &value.ty {
        Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].is_result(),
        _ => false,
    }
}

fn strip_tail_try(expr: IrExpr) -> IrExpr {
    match expr.kind {
        IrExprKind::Try { expr: inner } if inner.ty.is_result() => *inner,
        IrExprKind::Match { subject, arms } => {
            let arms = arms.into_iter().map(|arm| IrMatchArm {
                pattern: arm.pattern, guard: arm.guard,
                body: strip_tail_try(arm.body),
            }).collect();
            IrExpr { kind: IrExprKind::Match { subject, arms }, ty: expr.ty, span: expr.span, def_id: None }
        }
        IrExprKind::If { cond, then, else_ } => IrExpr {
            kind: IrExprKind::If {
                cond,
                then: Box::new(strip_tail_try(*then)),
                else_: Box::new(strip_tail_try(*else_)),
            },
            ty: expr.ty, span: expr.span, def_id: None,
        },
        IrExprKind::Block { stmts, expr: Some(tail) } => IrExpr {
            kind: IrExprKind::Block { stmts, expr: Some(Box::new(strip_tail_try(*tail))) },
            ty: expr.ty, span: expr.span, def_id: None,
        },
        _ => expr,
    }
}

fn insert_try(expr: IrExpr, keeps_result: bool, ctx: &mut TryCtx) -> IrExpr {
    let ty = expr.ty.clone();
    let span = expr.span;
    let should_wrap = !keeps_result && is_result_call(&expr);
    let keep_leaves = keeps_result && ty.is_result();

    let kind = insert_try_control(expr.kind, &ty, keep_leaves, ctx)
        .or_else(|k| insert_try_construct(k, &ty, ctx))
        .or_else(|k| insert_try_iterate(k, &ty, ctx))
        .or_else(|k| insert_try_wrapper(k, &ty, ctx))
        .unwrap_or_else(|k| k);

    let node_ty = match &kind {
        IrExprKind::If { then, else_, .. } if then.ty == else_.ty => then.ty.clone(),
        IrExprKind::Match { arms, .. }
            if !arms.is_empty() && arms.iter().all(|a| a.body.ty == arms[0].body.ty)
            => arms[0].body.ty.clone(),
        IrExprKind::Block { expr: Some(tail), .. } => tail.ty.clone(),
        _ => ty.clone(),
    };
    let mut result = IrExpr { kind, ty: node_ty, span, def_id: None };

    if should_wrap {
        let inner_ty = match &ty {
            Ty::Applied(TypeConstructorId::Result, args) if args.len() == 2 => args[0].clone(),
            _ => ty,
        };
        result = IrExpr {
            kind: IrExprKind::Try { expr: Box::new(result) },
            ty: inner_ty,
            span, def_id: None,
        };
    }

    result
}

fn insert_try_control(kind: IrExprKind, ty: &Ty, keep_leaves: bool, ctx: &mut TryCtx) -> Result<IrExprKind, IrExprKind> {
    Ok(match kind {
        IrExprKind::Block { stmts, expr: e } => IrExprKind::Block {
            stmts: stmts.into_iter().map(|s| insert_try_stmt(s, ctx)).collect(),
            expr: e.map(|e| Box::new(insert_try(*e, keep_leaves, ctx))),
        },
        IrExprKind::If { cond, then, else_ } => IrExprKind::If {
            cond: Box::new(insert_try(*cond, false, ctx)),
            then: Box::new(insert_try(*then, keep_leaves, ctx)),
            else_: Box::new(insert_try(*else_, keep_leaves, ctx)),
        },
        IrExprKind::Match { subject, arms } => {
            let arms_match_result = arms.iter().any(|a|
                matches!(&a.pattern, IrPattern::Ok { .. } | IrPattern::Err { .. }));
            IrExprKind::Match {
                subject: Box::new(insert_try(*subject, arms_match_result, ctx)),
                arms: arms.into_iter().map(|arm| IrMatchArm {
                    pattern: arm.pattern,
                    guard: arm.guard.map(|g| insert_try(g, false, ctx)),
                    body: insert_try(arm.body, keep_leaves, ctx),
                }).collect(),
            }
        },
        IrExprKind::BinOp { op, left, right } => {
            let left = insert_try(*left, false, ctx);
            let right = insert_try(*right, false, ctx);
            let l_try = matches!(left.kind, IrExprKind::Try { .. });
            let r_try = matches!(right.kind, IrExprKind::Try { .. });
            if l_try || r_try {
                let mut stmts = Vec::new();
                let hoist = |e: IrExpr, name: &str, stmts: &mut Vec<IrStmt>, ctx: &mut TryCtx| -> IrExpr {
                    let ty = e.ty.clone();
                    let span = e.span;
                    let var = ctx.var_table.alloc_fresh(name, ty.clone(), Mutability::Let, span);
                    stmts.push(IrStmt {
                        kind: IrStmtKind::Bind { var, mutability: Mutability::Let, ty: ty.clone(), value: e },
                        span,
                    });
                    IrExpr { kind: IrExprKind::Var { id: var }, ty, span, def_id: None }
                };
                let bin_ty = ty.clone();
                let left = hoist(left, "__opnd_l", &mut stmts, ctx);
                let right = if r_try { hoist(right, "__opnd_r", &mut stmts, ctx) } else { right };
                let bin = IrExpr {
                    kind: IrExprKind::BinOp { op, left: Box::new(left), right: Box::new(right) },
                    ty: bin_ty,
                    span: None,
                    def_id: None,
                };
                IrExprKind::Block { stmts, expr: Some(Box::new(bin)) }
            } else {
                IrExprKind::BinOp { op, left: Box::new(left), right: Box::new(right) }
            }
        }
        IrExprKind::UnOp { op, operand } => IrExprKind::UnOp {
            op,
            operand: Box::new(insert_try(*operand, false, ctx)),
        },
        IrExprKind::Call { target, args, type_args } => {
            IrExprKind::Call {
                target,
                args: args.into_iter().map(|a| insert_try(a, true, ctx)).collect(),
                type_args,
            }
        },
        IrExprKind::Lambda { params, body, lambda_id } => IrExprKind::Lambda {
            params, body, lambda_id,
        },
        other => return Err(other),
    })
}

fn insert_try_construct(kind: IrExprKind, ty: &Ty, ctx: &mut TryCtx) -> Result<IrExprKind, IrExprKind> {
    Ok(match kind {
        IrExprKind::List { elements } => {
            let elem_is_result = match &ty {
                Ty::Applied(c, args) if *c == TypeConstructorId::List && args.len() == 1 => args[0].is_result(),
                _ => false,
            };
            IrExprKind::List {
                elements: elements.into_iter()
                    .map(|e| insert_try(e, elem_is_result, ctx))
                    .collect(),
            }
        }
        IrExprKind::Record { name, fields } => {
            let field_tys: HashMap<Sym, bool> = match &ty {
                Ty::Record { fields: fs } | Ty::OpenRecord { fields: fs } =>
                    fs.iter().map(|(n, t)| (*n, t.is_result())).collect(),
                Ty::Named(tn, _) => ctx.record_fields.get(tn)
                    .map(|fs| fs.iter().map(|(n, t)| (*n, t.is_result())).collect())
                    .unwrap_or_default(),
                _ => name.as_ref().and_then(|n| ctx.record_fields.get(n))
                    .map(|fs| fs.iter().map(|(n, t)| (*n, t.is_result())).collect())
                    .unwrap_or_default(),
            };
            IrExprKind::Record {
                name,
                fields: fields.into_iter()
                    .map(|(k, v)| {
                        let tgt = field_tys.get(&k).copied().unwrap_or(false);
                        (k, insert_try(v, tgt, ctx))
                    })
                    .collect(),
            }
        }
        IrExprKind::OptionSome { expr: inner } => IrExprKind::OptionSome {
            expr: Box::new(insert_try(*inner, ctor_payload_is_result(ty, TypeConstructorId::Option, 0), ctx)),
        },
        IrExprKind::ResultOk { expr: inner } => IrExprKind::ResultOk {
            expr: Box::new(insert_try(*inner, ctor_payload_is_result(ty, TypeConstructorId::Result, 0), ctx)),
        },
        IrExprKind::ResultErr { expr: inner } => IrExprKind::ResultErr {
            expr: Box::new(insert_try(*inner, ctor_payload_is_result(ty, TypeConstructorId::Result, 1), ctx)),
        },
        IrExprKind::Member { object, field } => IrExprKind::Member {
            object: Box::new(insert_try(*object, false, ctx)),
            field,
        },
        IrExprKind::OptionalChain { expr, field } => IrExprKind::OptionalChain {
            expr: Box::new(insert_try(*expr, false, ctx)),
            field,
        },
        other => return Err(other),
    })
}

fn insert_try_iterate(kind: IrExprKind, ty: &Ty, ctx: &mut TryCtx) -> Result<IrExprKind, IrExprKind> {
    Ok(match kind {
        IrExprKind::ForIn { var, var_tuple, iterable, body } => IrExprKind::ForIn {
            var, var_tuple,
            iterable: Box::new(insert_try(*iterable, false, ctx)),
            body: body.into_iter().map(|s| insert_try_stmt(s, ctx)).collect(),
        },
        IrExprKind::While { cond, body } => IrExprKind::While {
            cond: Box::new(insert_try(*cond, false, ctx)),
            body: body.into_iter().map(|s| insert_try_stmt(s, ctx)).collect(),
        },
        IrExprKind::StringInterp { parts } => IrExprKind::StringInterp {
            parts: parts.into_iter().map(|p| match p {
                IrStringPart::Expr { expr } => IrStringPart::Expr { expr: insert_try(expr, false, ctx) },
                other => other,
            }).collect(),
        },
        IrExprKind::Fan { exprs } => IrExprKind::Fan {
            exprs: exprs.into_iter().map(|e| insert_try(e, true, ctx)).collect(),
        },
        IrExprKind::Tuple { elements } => {
            let elem_results: Vec<bool> = match &ty {
                Ty::Tuple(tys) => tys.iter().map(|t| t.is_result()).collect(),
                _ => Vec::new(),
            };
            IrExprKind::Tuple {
                elements: elements.into_iter().enumerate()
                    .map(|(i, e)| insert_try(e, elem_results.get(i).copied().unwrap_or(false), ctx))
                    .collect(),
            }
        }
        IrExprKind::SpreadRecord { base, fields } => IrExprKind::SpreadRecord {
            base: Box::new(insert_try(*base, false, ctx)),
            fields: fields.into_iter().map(|(k, v)| (k, insert_try(v, false, ctx))).collect(),
        },
        IrExprKind::IndexAccess { object, index } => IrExprKind::IndexAccess {
            object: Box::new(insert_try(*object, false, ctx)),
            index: Box::new(insert_try(*index, false, ctx)),
        },
        IrExprKind::TupleIndex { object, index } => IrExprKind::TupleIndex {
            object: Box::new(insert_try(*object, false, ctx)),
            index,
        },
        other => return Err(other),
    })
}

include!("auto_try_wrap.rs");

fn ctor_payload_is_result(ty: &Ty, ctor: TypeConstructorId, at: usize) -> bool {
    matches!(ty, Ty::Applied(c, args) if *c == ctor && args.get(at).is_some_and(|a| a.is_result()))
}
