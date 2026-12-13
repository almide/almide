fn rewrite_to_loop(
    func: &mut IrFunction,
    var_table: &mut VarTable,
    infer_bindings: &mut std::collections::BTreeSet<VarId>,
    deferred_init: &mut std::collections::BTreeSet<VarId>,
    tco_owned_params: &mut HashSet<VarId>,
    always_clone_vars: &HashSet<VarId>,
) -> HashSet<usize> {
    let fn_name = func.name.clone();
    let ret_ty = if func.is_effect {
        match &func.ret_ty {
            Ty::Applied(TypeConstructorId::Result, args) if !args.is_empty() => args[0].clone(),
            _ => func.ret_ty.clone(),
        }
    } else {
        func.ret_ty.clone()
    };

    let kept = tco_kept_borrows(func, |_, p| !matches!(p.borrow, almide_ir::ParamBorrow::Own));
    let mut kept_borrow_params: HashSet<usize> = HashSet::new();
    let mut reverted_to_own: HashSet<usize> = HashSet::new();
    for (i, param) in func.params.iter_mut().enumerate() {
        var_table.entries[param.var.0 as usize].mutability = Mutability::Var;
        let keep_borrow = kept.get(i).copied().unwrap_or(false);
        if keep_borrow {
            kept_borrow_params.insert(i);
        } else {
            if !matches!(param.borrow, almide_ir::ParamBorrow::Own) {
                reverted_to_own.insert(i);
            }
            param.borrow = almide_ir::ParamBorrow::Own;
        }
    }

    let result_var = var_table.alloc(
        "__tco_result".into(),
        ret_ty.clone(),
        Mutability::Var,
        None,
    );

    let temps: Vec<(VarId, Ty)> = func.params.iter().enumerate().map(|(i, p)| {
        let tmp_ty = p.ty.clone();
        let tmp = var_table.alloc(
            format!("__tco_tmp_{}", p.name).into(),
            tmp_ty.clone(),
            Mutability::Let,
            None,
        );
        if kept_borrow_params.contains(&i) {
            infer_bindings.insert(tmp);
        }
        (tmp, tmp_ty)
    }).collect();

    let params: Vec<(VarId, Ty)> = func.params.iter()
        .map(|p| (p.var, p.ty.clone()))
        .collect();

    let dec_params: Vec<VarId> = tco_managed_params(&func.body, &params, fn_name.as_str());
    if almide_base::env::flag("ALMIDE_TCO_DEBUG") {
        let names = |vs: &[VarId]| vs.iter().map(|v| var_table.get(*v).name.as_str().to_string()).collect::<Vec<_>>();
        eprintln!("[tco] {} dec_params={:?}", fn_name.as_str(), names(&dec_params));
    }

    let owned_params = tco_owned_candidates(func, &kept_borrow_params, always_clone_vars);

    let old_body = std::mem::take(&mut func.body);
    let is_effect = func.is_effect;
    let subjects = std::cell::RefCell::new(subject_slots(&func.params, &old_body, var_table));
    let rewritten = rewrite_tail_expr(
        old_body,
        &TailFrame {
            fn_name: fn_name.as_str(),
            params: &params,
            temps: &temps,
            result_var,
            is_effect,
            dec_params: &dec_params,
            owned_params: &owned_params,
            borrowed_params: &kept_borrow_params,
            subjects: &subjects,
        },
    );
    tco_owned_params.extend(owned_params.iter().copied());

    deferred_init.insert(result_var);
    let bind_result = IrStmt {
        kind: IrStmtKind::Bind {
            var: result_var,
            mutability: Mutability::Var,
            ty: ret_ty.clone(),
            value: IrExpr { kind: IrExprKind::Hole, ty: ret_ty.clone(), span: None, def_id: None },
        },
        span: None,
    };

    let while_body_stmt = IrStmt {
        kind: IrStmtKind::Expr { expr: rewritten },
        span: None,
    };

    let while_body = vec![while_body_stmt];

    let while_expr = IrExpr {
        kind: IrExprKind::While {
            cond: Box::new(IrExpr {
                kind: IrExprKind::LitBool { value: true },
                ty: Ty::Bool,
                span: None, def_id: None,
            }),
            body: while_body,
        },
        ty: Ty::Unit,
        span: None, def_id: None,
    };

    let while_stmt = IrStmt {
        kind: IrStmtKind::Expr { expr: while_expr },
        span: None,
    };

    let tail_var = IrExpr {
        kind: IrExprKind::Var { id: result_var },
        ty: ret_ty.clone(),
        span: None, def_id: None,
    };

    let tail_expr = if func.is_effect {
        IrExpr {
            kind: IrExprKind::ResultOk { expr: Box::new(tail_var) },
            ty: func.ret_ty.clone(),
            span: None, def_id: None,
        }
    } else {
        tail_var
    };

    let mut body_stmts = vec![bind_result];
    for p in &dec_params {
        body_stmts.push(IrStmt { kind: IrStmtKind::RcInc { var: *p }, span: None });
    }
    body_stmts.push(while_stmt);

    func.body = IrExpr {
        kind: IrExprKind::Block {
            stmts: body_stmts,
            expr: Some(Box::new(tail_expr)),
        },
        ty: func.ret_ty.clone(),
        span: func.body.span, def_id: None,
    };

    reverted_to_own
}

pub(crate) fn tco_kept_borrows(func: &IrFunction, borrowed: impl Fn(usize, &IrParam) -> bool) -> Vec<bool> {
    let slots = tco_slot_args(func);
    let mut kept: Vec<bool> = func.params.iter().enumerate().map(|(i, p)| {
        let s = &slots[i];
        borrowed(i, p) && (s.identity || (matches!(p.ty, Ty::Bytes | Ty::Fn { .. }) && s.roots.is_some()))
    }).collect();
    loop {
        let refused: Vec<usize> = (0..kept.len()).filter(|&i| {
            kept[i] && !slots[i].identity
                && slots[i].roots.as_ref().is_some_and(|r| r.iter().any(|&j| !kept[j]))
        }).collect();
        if refused.is_empty() { return kept; }
        for i in refused { kept[i] = false; }
    }
}

fn carried_var(arg: &IrExpr) -> Option<VarId> {
    match &arg.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Borrow { expr, .. } => carried_var(expr),
        _ => None,
    }
}

fn place_root(arg: &IrExpr) -> Option<VarId> {
    match &arg.kind {
        IrExprKind::Var { id } => Some(*id),
        IrExprKind::Borrow { expr, .. } => place_root(expr),
        IrExprKind::Member { object, .. } | IrExprKind::TupleIndex { object, .. } => place_root(object),
        _ => None,
    }
}

struct SlotArgs {
    identity: bool,
    roots: Option<std::collections::BTreeSet<usize>>,
}

fn tco_slot_args(func: &IrFunction) -> Vec<SlotArgs> {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    struct V<'a> { fn_name: &'a str, params: &'a [VarId], slots: Vec<SlotArgs>, saw: bool }
    impl IrVisitor for V<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind
                && name.as_str() == self.fn_name
            {
                self.saw = true;
                for (i, p) in self.params.iter().enumerate() {
                    let arg = args.get(i);
                    let slot = &mut self.slots[i];
                    if arg.and_then(carried_var) != Some(*p) {
                        slot.identity = false;
                    }
                    let root = arg.and_then(place_root)
                        .and_then(|v| self.params.iter().position(|q| *q == v));
                    match (root, &mut slot.roots) {
                        (Some(j), Some(roots)) => { roots.insert(j); }
                        _ => slot.roots = None,
                    }
                }
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) { walk_stmt(self, s); }
    }
    let params: Vec<VarId> = func.params.iter().map(|p| p.var).collect();
    let slots = params.iter().map(|_| SlotArgs { identity: true, roots: Some(Default::default()) }).collect();
    let mut v = V { fn_name: func.name.as_str(), params: &params, slots, saw: false };
    v.visit_expr(&func.body);
    if !v.saw {
        return params.iter().map(|_| SlotArgs { identity: false, roots: None }).collect();
    }
    v.slots
}

fn tco_is_heap(ty: &Ty) -> bool {
    crate::perceus_verified::is_heap_type(ty)
}

fn tco_managed_params(body: &IrExpr, params: &[(VarId, Ty)], fn_name: &str) -> Vec<VarId> {
    use almide_ir::visit::{IrVisitor, walk_expr, walk_stmt};
    let mut managed: Vec<bool> = vec![true; params.len()];
    struct V<'a> { fn_name: &'a str, managed: &'a mut Vec<bool>, saw_self_call: bool }
    impl IrVisitor for V<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Call { target: CallTarget::Named { name }, args, .. } = &e.kind {
                if name.as_str() == self.fn_name {
                    self.saw_self_call = true;
                    for (i, arg) in args.iter().enumerate() {
                        if i < self.managed.len() && !is_fresh_alloc(arg) {
                            self.managed[i] = false;
                        }
                    }
                }
            }
            walk_expr(self, e);
        }
        fn visit_stmt(&mut self, s: &IrStmt) { walk_stmt(self, s); }
    }
    let mut v = V { fn_name, managed: &mut managed, saw_self_call: false };
    v.visit_expr(body);
    if !v.saw_self_call { return Vec::new(); }
    params.iter().zip(managed).filter_map(|((var, _), m)| m.then_some(*var)).collect()
}

fn is_fresh_alloc(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::List { .. } | IrExprKind::Record { .. } | IrExprKind::MapLiteral { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::StringInterp { .. }
        | IrExprKind::BinOp { op: BinOp::ConcatStr, .. } => true,
        IrExprKind::Call { .. } | IrExprKind::RuntimeCall { .. } => match &e.ty {
            Ty::Int | Ty::Float | Ty::Bool | Ty::Unit | Ty::Unknown => false,
            Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::UInt8 | Ty::UInt16 | Ty::UInt32
            | Ty::UInt64 | Ty::Float32 => false,
            _ => true,
        },
        IrExprKind::Block { expr: Some(tail), .. } => is_fresh_alloc(tail),
        _ => false,
    }
}

#[derive(Clone, Copy)]
struct TailFrame<'a> {
    fn_name: &'a str,
    params: &'a [(VarId, Ty)],
    temps: &'a [(VarId, Ty)],
    result_var: VarId,
    is_effect: bool,
    dec_params: &'a [VarId],
    owned_params: &'a HashSet<VarId>,
    borrowed_params: &'a HashSet<usize>,
    subjects: &'a std::cell::RefCell<HashMap<VarId, Vec<VarId>>>,
}

fn subject_slots(params: &[IrParam], body: &IrExpr, var_table: &mut VarTable) -> HashMap<VarId, Vec<VarId>> {
    struct Count<'a> { params: &'a [IrParam], n: HashMap<VarId, usize> }
    impl almide_ir::visit::IrVisitor for Count<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Match { subject, .. } = &e.kind
                && let IrExprKind::Var { id } = &subject.kind
                && self.params.iter().any(|p| p.var == *id)
            {
                *self.n.entry(*id).or_insert(0) += 1;
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut c = Count { params, n: HashMap::new() };
    almide_ir::visit::IrVisitor::visit_expr(&mut c, body);
    c.n.into_iter().map(|(p, k)| {
        let ty = params.iter().find(|q| q.var == p).map(|q| q.ty.clone()).unwrap_or(Ty::Unknown);
        let vars = (0..k).map(|_| var_table.alloc("__tco_subject".into(), ty.clone(), Mutability::Let, None)).collect();
        (p, vars)
    }).collect()
}

fn rewrite_tail_expr(expr: IrExpr, f: &TailFrame<'_>) -> IrExpr {
    let TailFrame { fn_name, result_var, is_effect, dec_params, owned_params, .. } = *f;
    match expr.kind {
        IrExprKind::Call { target: CallTarget::Named { name }, args, .. } if name == fn_name => {
            emit_tail_call_replacement(args, f)
        }

        IrExprKind::Try { expr: inner } | IrExprKind::Unwrap { expr: inner }
            if matches!(&inner.kind, IrExprKind::Call { target: CallTarget::Named { name }, .. } if name == fn_name) =>
        {
            match inner.kind {
                IrExprKind::Call { args, .. } => emit_tail_call_replacement(args, f),
                _ => unreachable!("guard guarantees a self-call"),
            }
        }

        IrExprKind::ResultOk { expr: inner } if is_effect => {
            rewrite_tail_expr(*inner, f)
        }

        IrExprKind::ResultErr { .. } if is_effect => {
            let payload_ty = match &expr.ty {
                Ty::Applied(TypeConstructorId::Result, args) if !args.is_empty() => {
                    args[0].clone()
                }
                other => other.clone(),
            };
            let span = expr.span;
            let wrapped = IrExpr {
                kind: IrExprKind::Try { expr: Box::new(expr) },
                ty: payload_ty,
                span,
                def_id: None,
            };
            emit_base_case(wrapped, result_var, dec_params, owned_params)
        }

        IrExprKind::If { cond, then, else_ } => {
            let new_cond = wrap_owned_reads(*cond, owned_params);
            let new_then = rewrite_tail_expr(*then, f);
            let new_else = rewrite_tail_expr(*else_, f);
            IrExpr {
                kind: IrExprKind::If {
                    cond: Box::new(new_cond),
                    then: Box::new(new_then),
                    else_: Box::new(new_else),
                },
                ty: Ty::Unit,
                span: expr.span, def_id: None,
            }
        }

        IrExprKind::Match { subject, arms } => {
            let moved_subject = match &subject.kind {
                IrExprKind::Var { id } if owned_params.contains(id) => {
                    let tracked: HashSet<VarId> = std::iter::once(*id).collect();
                    let mut reads: HashMap<VarId, OwnedReadCensus> = HashMap::new();
                    for arm in &arms {
                        census_owned_reads(&arm.body, &tracked, false, &mut reads);
                        if let Some(g) = &arm.guard { census_owned_reads(g, &tracked, false, &mut reads); }
                    }
                    !reads.contains_key(id)
                }
                _ => false,
            };
            let new_arms = arms.into_iter().map(|arm| {
                IrMatchArm {
                    pattern: arm.pattern,
                    guard: arm.guard.map(|g| wrap_owned_reads(g, owned_params)),
                    body: rewrite_tail_expr(arm.body, f),
                }
            }).collect();
            if !moved_subject {
                let new_subject = wrap_owned_reads(*subject, owned_params);
                return IrExpr {
                    kind: IrExprKind::Match { subject: Box::new(new_subject), arms: new_arms },
                    ty: Ty::Unit,
                    span: expr.span, def_id: None,
                };
            }
            let subj_ty = subject.ty.clone();
            let IrExprKind::Var { id: param } = &subject.kind else { unreachable!("a moved subject is a param") };
            let param = *param;
            let Some(subj) = f.subjects.borrow_mut().get_mut(&param).and_then(Vec::pop) else {
                unreachable!("subject_slots counted every match on a param")
            };
            let bind = IrStmt {
                kind: IrStmtKind::Bind { var: subj, mutability: Mutability::Let, ty: subj_ty.clone(), value: *subject },
                span: None,
            };
            let matched = IrExpr {
                kind: IrExprKind::Match {
                    subject: Box::new(IrExpr { kind: IrExprKind::Var { id: subj }, ty: subj_ty, span: None, def_id: None }),
                    arms: new_arms,
                },
                ty: Ty::Unit,
                span: expr.span, def_id: None,
            };
            IrExpr {
                kind: IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(matched)) },
                ty: Ty::Unit,
                span: expr.span, def_id: None,
            }
        }

        IrExprKind::Block { stmts, expr: Some(tail) } => {
            let new_stmts = stmts.into_iter().map(|s| wrap_owned_reads_stmt(s, owned_params)).collect();
            let new_stmts = move_statement_sources(new_stmts, &tail, f);
            let new_tail = rewrite_tail_expr(*tail, f);
            IrExpr {
                kind: IrExprKind::Block {
                    stmts: new_stmts,
                    expr: Some(Box::new(new_tail)),
                },
                ty: Ty::Unit,
                span: expr.span, def_id: None,
            }
        }

        IrExprKind::Call { .. } | IrExprKind::ResultOk { .. }
        | IrExprKind::Block { .. }
        | IrExprKind::TailCall { .. } | IrExprKind::RuntimeCall { .. }
        | IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. }
        | IrExprKind::LitStr { .. } | IrExprKind::LitBool { .. }
        | IrExprKind::Unit | IrExprKind::Var { .. } | IrExprKind::FnRef { .. }
        | IrExprKind::BinOp { .. } | IrExprKind::UnOp { .. }
        | IrExprKind::Fan { .. } | IrExprKind::ForIn { .. }
        | IrExprKind::While { .. } | IrExprKind::Break | IrExprKind::Continue
        | IrExprKind::List { .. } | IrExprKind::MapLiteral { .. }
        | IrExprKind::EmptyMap | IrExprKind::Record { .. }
        | IrExprKind::SpreadRecord { .. } | IrExprKind::Tuple { .. }
        | IrExprKind::Range { .. } | IrExprKind::Member { .. }
        | IrExprKind::TupleIndex { .. } | IrExprKind::IndexAccess { .. }
        | IrExprKind::MapAccess { .. } | IrExprKind::Lambda { .. }
        | IrExprKind::StringInterp { .. }
        | IrExprKind::ResultErr { .. } | IrExprKind::OptionSome { .. }
        | IrExprKind::OptionNone | IrExprKind::Try { .. }
        | IrExprKind::Unwrap { .. } | IrExprKind::UnwrapOr { .. }
        | IrExprKind::ToOption { .. } | IrExprKind::OptionalChain { .. }
        | IrExprKind::Clone { .. }
        | IrExprKind::Deref { .. } | IrExprKind::Borrow { .. }
        | IrExprKind::BoxNew { .. } | IrExprKind::RcWrap { .. }
        | IrExprKind::RustMacro { .. } | IrExprKind::ToVec { .. }
        | IrExprKind::RenderedCall { .. } | IrExprKind::InlineRust { .. }
        | IrExprKind::ClosureCreate { .. } | IrExprKind::EnvLoad { .. }
        | IrExprKind::IterChain { .. }
        | IrExprKind::Hole | IrExprKind::Todo { .. } => {
            emit_base_case(expr, result_var, dec_params, owned_params)
        }
    }
}

fn strip_borrow(expr: IrExpr) -> IrExpr {
    match expr.kind {
        IrExprKind::Borrow { expr: inner, .. } => *inner,
        _ => expr,
    }
}

fn movable_accumulators(
    args: &[Option<IrExpr>],
    params: &[(VarId, Ty)],
    identity_carry: &[bool],
    owned_params: &HashSet<VarId>,
) -> (HashSet<VarId>, HashSet<VarId>) {
    let mut census: HashMap<VarId, OwnedReadCensus> = HashMap::new();
    for arg in args.iter().flatten() {
        census_owned_reads(arg, owned_params, false, &mut census);
    }
    let reassigned = params
        .iter()
        .enumerate()
        .filter(|(j, _)| !identity_carry.get(*j).copied().unwrap_or(false))
        .map(|(_, (p_var, _))| *p_var)
        .filter(|p_var| owned_params.contains(p_var));
    let read_once = |pred: fn(&OwnedReadCensus) -> bool| {
        reassigned.clone().filter(|p| census.get(p).is_some_and(pred)).collect::<HashSet<VarId>>()
    };
    (read_once(OwnedReadCensus::only_bare), read_once(OwnedReadCensus::only_source))
}

include!("pass_tco_loop_rewrite_emit.rs");
