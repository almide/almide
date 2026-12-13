fn extract_first_callarg_branch(e: &IrExpr, tmp: VarId) -> Option<(IrExpr, IrExpr)> {
    if let IrExprKind::Tuple { elements } = &e.kind {
        for (idx, el) in elements.iter().enumerate() {
            if let Some((branch, new_el)) = extract_first_callarg_branch(el, tmp) {
                let mut new_elements = elements.clone();
                new_elements[idx] = new_el;
                return Some((
                    branch,
                    IrExpr {
                        kind: IrExprKind::Tuple { elements: new_elements },
                        ty: e.ty.clone(),
                        span: e.span.clone(),
                        def_id: e.def_id,
                    },
                ));
            }
        }
        return None;
    }
    if let IrExprKind::BinOp {
        op: almide_ir::BinOp::ConcatStr | almide_ir::BinOp::ConcatList, ..
    } = &e.kind
    {
        return extract_callarg_branch_from_concat(e, tmp);
    }
    let IrExprKind::Call { target, args, type_args } = &e.kind else {
        return None;
    };
    let rebuild = |new_args: Vec<IrExpr>| IrExpr {
        kind: IrExprKind::Call {
            target: target.clone(),
            args: new_args,
            type_args: type_args.clone(),
        },
        ty: e.ty.clone(),
        span: e.span.clone(),
        def_id: e.def_id,
    };
    for (idx, a) in args.iter().enumerate() {
        if let Some((branch, new_a)) = extract_first_callarg_branch(a, tmp) {
            let mut new_args = args.clone();
            new_args[idx] = new_a;
            return Some((branch, rebuild(new_args)));
        }
    }
    let arg_idx = args.iter().position(is_heap_branch)?;
    let branch = args[arg_idx].clone();
    let mut new_args = args.clone();
    new_args[arg_idx] = IrExpr {
        kind: IrExprKind::Var { id: tmp },
        ty: branch.ty.clone(),
        span: branch.span.clone(),
        def_id: None,
    };
    Some((branch, rebuild(new_args)))
}

fn extract_callarg_branch_from_concat(e: &IrExpr, tmp: VarId) -> Option<(IrExpr, IrExpr)> {
    let IrExprKind::BinOp {
        op: bop @ (almide_ir::BinOp::ConcatStr | almide_ir::BinOp::ConcatList),
        left,
        right,
    } = &e.kind
    else {
        unreachable!("caller matched the concat binop")
    };
    let mk = |nl: Box<IrExpr>, nr: Box<IrExpr>| IrExpr {
        kind: IrExprKind::BinOp { op: *bop, left: nl, right: nr },
        ty: e.ty.clone(),
        span: e.span.clone(),
        def_id: e.def_id,
    };
    if let Some((branch, nl)) = extract_first_callarg_branch(left, tmp) {
        return Some((branch, mk(Box::new(nl), right.clone())));
    }
    if let Some((branch, nr)) = extract_first_callarg_branch(right, tmp) {
        return Some((branch, mk(left.clone(), Box::new(nr))));
    }
    let var_of = |b: &IrExpr| IrExpr {
        kind: IrExprKind::Var { id: tmp },
        ty: b.ty.clone(),
        span: b.span.clone(),
        def_id: None,
    };
    if is_heap_branch(left) {
        return Some((left.as_ref().clone(), mk(Box::new(var_of(left)), right.clone())));
    }
    if is_heap_branch(right) {
        return Some((right.as_ref().clone(), mk(left.clone(), Box::new(var_of(right)))));
    }
    None
}

/// ANF-LIFT a heap-result `if`/`match` out of a CALL-ARGUMENT into a fresh let-bind, so the
/// existing `desugar_let_bound_heap_branch` tail-duplication then makes it lower. Rewrites the
/// FIRST `f(.., if c then A else B, ..)` (including a nested `f(g(if..))` and the block's TAIL
/// expression `{ ..; f(if..) }`) to `let tmp = if c then A else B; f(.., tmp, ..)` (tmp = a fresh
/// `Var` of the arg's type). Returns `None` if no such call-arg exists. MUST be applied in BOTH
/// the lowering and the `count_ir_calls` gate via [`desugar_heap_branches`] (desugar-before-both)
/// so the duplicated calls stay 1:1 (mir == ir).
pub fn desugar_callarg_heap_if(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        let tmp = VarId(*next_var);
        *next_var += 1;
        let (branch, new_body) = extract_first_callarg_branch(body, tmp)?;
        let lift = IrStmt {
            kind: IrStmtKind::Bind {
                var: tmp,
                mutability: almide_ir::Mutability::Let,
                ty: branch.ty.clone(),
                value: branch,
            },
            span: body.span.clone(),
        };
        return Some(IrExpr {
            kind: IrExprKind::Block { stmts: vec![lift], expr: Some(Box::new(new_body)) },
            ty: body.ty.clone(),
            span: body.span.clone(),
            def_id: body.def_id,
        });
    };
    let tmp = VarId(*next_var);
    *next_var += 1;
    for (i, s) in stmts.iter().enumerate() {
        let value = match &s.kind {
            IrStmtKind::Expr { expr } => Some(expr),
            IrStmtKind::Bind { value, .. } => Some(value),
            IrStmtKind::Assign { value, .. } => Some(value),
            _ => None,
        };
        let Some(v) = value else { continue };
        let Some((branch, new_v)) = extract_first_callarg_branch(v, tmp) else {
            continue;
        };
        let lift = IrStmt {
            kind: IrStmtKind::Bind {
                var: tmp,
                mutability: almide_ir::Mutability::Let,
                ty: branch.ty.clone(),
                value: branch,
            },
            span: s.span.clone(),
        };
        let new_stmt = IrStmt {
            kind: match &s.kind {
                IrStmtKind::Expr { .. } => IrStmtKind::Expr { expr: new_v },
                IrStmtKind::Bind { var, mutability, ty, .. } => IrStmtKind::Bind {
                    var: *var,
                    mutability: *mutability,
                    ty: ty.clone(),
                    value: new_v,
                },
                IrStmtKind::Assign { var, .. } => IrStmtKind::Assign { var: *var, value: new_v },
                other => other.clone(),
            },
            span: s.span.clone(),
        };
        let mut new_stmts: Vec<IrStmt> = stmts[..i].to_vec();
        new_stmts.push(lift);
        new_stmts.push(new_stmt);
        new_stmts.extend(stmts[i + 1..].iter().cloned());
        return Some(IrExpr {
            kind: IrExprKind::Block { stmts: new_stmts, expr: tail.clone() },
            ty: body.ty.clone(),
            span: body.span.clone(),
            def_id: body.def_id,
        });
    }
    if let Some(t) = tail.as_deref() {
        if let Some((branch, new_t)) = extract_first_callarg_branch(t, tmp) {
            let lift = IrStmt {
                kind: IrStmtKind::Bind {
                    var: tmp,
                    mutability: almide_ir::Mutability::Let,
                    ty: branch.ty.clone(),
                    value: branch,
                },
                span: t.span.clone(),
            };
            let mut new_stmts = stmts.clone();
            new_stmts.push(lift);
            return Some(IrExpr {
                kind: IrExprKind::Block { stmts: new_stmts, expr: Some(Box::new(new_t)) },
                ty: body.ty.clone(),
                span: body.span.clone(),
                def_id: body.def_id,
            });
        }
    }
    None
}

include!("desugar_callarg_unwrap.rs");

/// Apply the call-arg ANF-lift ([`desugar_callarg_heap_if`]) and the heap-branch tail-duplication
/// ([`desugar_let_bound_heap_branch`]) repeatedly to a FIXPOINT — the exact rewrite sequence
/// `lower_body_into` performs before lowering. Both the lowering and the `count_ir_calls` caps gate
/// call this, so the duplicated calls are counted 1:1 (mir == ir) regardless of how many branches
/// a body lifts. Returns `None` if the body is already in normal form (no rewrite applied).
pub fn desugar_heap_branches(
    body: &IrExpr,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let mut next_var = crate::lower::desugar_var_seed();
    let rewritten = desugar_heap_branches_inner(body, &mut next_var, layouts)?;
    const MAX_DESUGARED_NODES: usize = 200_000;
    if count_expr_nodes(&rewritten) > MAX_DESUGARED_NODES {
        return None;
    }
    Some(rewritten)
}

fn count_expr_nodes(e: &IrExpr) -> usize {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct C(usize);
    impl IrVisitor for C {
        fn visit_expr(&mut self, e: &IrExpr) {
            self.0 += 1;
            walk_expr(self, e);
        }
    }
    let mut c = C(0);
    c.visit_expr(e);
    c.0
}

type BranchPass = fn(&IrExpr, &mut u32, &crate::lower::VariantLayouts) -> Option<IrExpr>;

#[derive(Clone, Copy, PartialEq)]
enum RowTrigger {
    Always,
    MapLiteral,
    FanCall,
    AnyMatch,
    TupleMatch,
    StringInterp,
    AnyUnwrap,
}

#[derive(Default, Clone, Copy)]
struct RegionTriggers {
    map_literal: bool,
    fan_call: bool,
    any_match: bool,
    tuple_match: bool,
    string_interp: bool,
    any_unwrap: bool,
}

impl RegionTriggers {
    fn allows(&self, t: RowTrigger) -> bool {
        match t {
            RowTrigger::Always => true,
            RowTrigger::MapLiteral => self.map_literal,
            RowTrigger::FanCall => self.fan_call,
            RowTrigger::AnyMatch => self.any_match,
            RowTrigger::TupleMatch => self.tuple_match,
            RowTrigger::StringInterp => self.string_interp,
            RowTrigger::AnyUnwrap => self.any_unwrap,
        }
    }
    fn saturated(&self) -> bool {
        self.map_literal
            && self.fan_call
            && self.any_match
            && self.tuple_match
            && self.string_interp
            && self.any_unwrap
    }
}

fn region_triggers(root: &IrExpr) -> RegionTriggers {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct T(RegionTriggers);
    impl IrVisitor for T {
        fn visit_expr(&mut self, e: &IrExpr) {
            if self.0.saturated() {
                return;
            }
            match &e.kind {
                IrExprKind::MapLiteral { .. } => self.0.map_literal = true,
                IrExprKind::Call { target: CallTarget::Module { module, .. }, .. }
                    if module.as_str() == "fan" =>
                {
                    self.0.fan_call = true;
                }
                IrExprKind::StringInterp { .. } => self.0.string_interp = true,
                IrExprKind::Unwrap { .. } | IrExprKind::Try { .. } => self.0.any_unwrap = true,
                IrExprKind::Match { subject, arms } => {
                    self.0.any_match = true;
                    let tuple_subject = matches!(subject.ty, almide_lang::types::Ty::Tuple(_))
                        || matches!(subject.kind, IrExprKind::Tuple { .. });
                    if tuple_subject
                        || arms.iter().any(|a| matches!(a.pattern, almide_ir::IrPattern::Tuple { .. }))
                    {
                        self.0.tuple_match = true;
                    }
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    let mut t = T(RegionTriggers::default());
    for_each_owned_region(root, &mut |e| t.visit_expr(e));
    match &root.kind {
        IrExprKind::Match { subject, arms } => {
            t.0.any_match = true;
            if matches!(subject.ty, almide_lang::types::Ty::Tuple(_))
                || matches!(subject.kind, IrExprKind::Tuple { .. })
                || arms.iter().any(|a| matches!(a.pattern, almide_ir::IrPattern::Tuple { .. }))
            {
                t.0.tuple_match = true;
            }
        }
        IrExprKind::MapLiteral { .. } => t.0.map_literal = true,
        IrExprKind::StringInterp { .. } => t.0.string_interp = true,
        IrExprKind::Call { target: CallTarget::Module { module, .. }, .. }
            if module.as_str() == "fan" =>
        {
            t.0.fan_call = true;
        }
        _ => {}
    }
    t.0
}

const BRANCH_PASSES: &[(RowTrigger, BranchPass)] = &[
    (RowTrigger::Always, |src, next_var, _| desugar_match_subject_hoist(src, next_var)),
    (RowTrigger::MapLiteral, |src, _, _| desugar_map_literal(src)),
    (RowTrigger::FanCall, |src, next_var, _| desugar_fan_race_any(src, next_var)),
    (RowTrigger::AnyMatch, |src, next_var, layouts| desugar_grouped_variant_match(src, next_var, layouts)),
    (RowTrigger::StringInterp, |src, next_var, _| desugar_interp_literal_aggregate_hoist(src, next_var)),
    (RowTrigger::TupleMatch, |src, _, _| desugar_tuple_match(src)),
    (RowTrigger::Always, |src, next_var, _| desugar_destructure_branch_unwrap(src, next_var)),
    (RowTrigger::Always, |src, _, _| if crate::lower::bang_return_probe() { None } else { desugar_if_arm_unwrap(src) }),
    (RowTrigger::Always, |src, _, _| desugar_flatten_let_block(src)),
    (RowTrigger::Always, |src, _, _| desugar_inline_tail_accumulator(src)),
    (RowTrigger::Always, |src, next_var, _| desugar_callarg_heap_if(src, next_var)),
    (RowTrigger::Always, |src, next_var, _| desugar_callarg_unwrap(src, next_var)),
    (RowTrigger::TupleMatch, |src, _, _| desugar_tuple_variant_match(src)),
    (RowTrigger::TupleMatch, |src, _, layouts| desugar_tuple_variant_match_deep(src, layouts)),
    (RowTrigger::AnyMatch, |src, _, _| crate::lower::desugar_str_list_literal_pattern_match(src)),
    (RowTrigger::AnyMatch, |src, _, layouts| crate::lower::desugar_variant_guard_match(src, layouts)),
    (RowTrigger::Always, |src, _, _| desugar_let_bound_heap_branch(src)),
    (RowTrigger::Always, |src, _, _| desugar_unwrap_rewrap_identity(src)),
    (RowTrigger::Always, |src, next_var, layouts| desugar_returned_ctor_call_payload(src, next_var, layouts)),
    (RowTrigger::Always, |src, _, _| if crate::lower::bang_return_probe() { None } else { desugar_let_unwrap(src) }),
    (RowTrigger::Always, |src, _, _| desugar_known_ctor_match(src)),
    (RowTrigger::Always, |src, _, _| desugar_drop_unit_read_stmts(src)),
    (RowTrigger::Always, |src, _, _| desugar_flatten_empty_block(src)),
    (RowTrigger::AnyUnwrap, |src, next_var, _| desugar_stmt_value_nested_unwrap(src, next_var)),
    (RowTrigger::Always, |src, next_var, _| if crate::lower::bang_return_probe() { None } else { desugar_loop_unwrap(src, next_var) }),
    (RowTrigger::Always, |src, next_var, _| desugar_loop_break(src, next_var)),
    (RowTrigger::Always, |src, next_var, _| desugar_unit_if_heap_reassign(src, next_var)),
    (RowTrigger::Always, |src, _, layouts| if crate::lower::bang_return_probe() { None } else { desugar_stmt_control_unwrap(src, layouts) }),
    (RowTrigger::Always, |src, next_var, layouts| desugar_nested_branch_arms(src, next_var, layouts)),
];

/// Upper bound on the rewrites ONE `desugar_heap_branches_inner` fixpoint may apply
/// before it gives up (see the guard in the loop). A real body fires a few dozen
/// times (one per lifted branch / regrouped match / hoisted `!`); the cap is far
/// above that and only ever trips on a row that has stopped making progress.
pub const MAX_FIXPOINT_FIRES: usize = 10_000;

fn desugar_heap_branches_inner(
    body: &IrExpr,
    next_var: &mut u32,
    layouts: &crate::lower::VariantLayouts,
) -> Option<IrExpr> {
    let mut cur: Option<IrExpr> = None;
    let nested_arms_row = BRANCH_PASSES.len() - 1;
    let mut arms_normalized = false;
    let mut fires = 0usize;
    'fixpoint: loop {
        if fires > MAX_FIXPOINT_FIRES {
            return None;
        }
        let src = cur.as_ref().unwrap_or(body);
        let triggers = region_triggers(src);
        let rows = if arms_normalized { &BRANCH_PASSES[..nested_arms_row] } else { BRANCH_PASSES };
        for (i, (trigger, pass)) in rows.iter().enumerate() {
            if !triggers.allows(*trigger) {
                continue;
            }
            if let Some(r) = pass(src, next_var, layouts) {
                fires += 1;
                cur = Some(r);
                arms_normalized = i == nested_arms_row;
                continue 'fixpoint;
            }
        }
        return cur;
    }
}
