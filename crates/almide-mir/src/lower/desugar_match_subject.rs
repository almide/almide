fn is_pure_match_subject(e: &IrExpr) -> bool {
    matches!(
        &e.kind,
        IrExprKind::Var { .. }
            | IrExprKind::LitInt { .. }
            | IrExprKind::LitBool { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitStr { .. }
    )
}

fn desugar_match_subject_hoist(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    if let IrExprKind::Match { subject, arms } = &body.kind {
        if let Some(absorbed) = absorb_block_match_subject(body, subject, arms) {
            return Some(absorbed);
        }
        if match_subject_needs_hoist(subject, arms) {
            return Some(hoist_match_subject(body, subject, arms, next_var));
        }
    }
    match &body.kind {
        IrExprKind::Block { .. } => hoist_subject_in_block(body, next_var),
        IrExprKind::If { .. } => hoist_subject_in_if(body, next_var),
        IrExprKind::Match { .. } => hoist_subject_in_arms(body, next_var),
        _ => None,
    }
}

fn absorb_block_match_subject(
    body: &IrExpr,
    subject: &IrExpr,
    arms: &[almide_ir::IrMatchArm],
) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: Some(tail) } = &subject.kind else { return None };
    if stmts.is_empty() {
        return None;
    }
    let new_match = IrExpr {
        kind: IrExprKind::Match { subject: tail.clone(), arms: arms.to_vec() },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    };
    Some(IrExpr {
        kind: IrExprKind::Block { stmts: stmts.clone(), expr: Some(Box::new(new_match)) },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

fn match_subject_needs_hoist(subject: &IrExpr, arms: &[almide_ir::IrMatchArm]) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    use almide_lang::types::Ty;
    let is_variant_subject = |ty: &Ty| {
        matches!(ty, Ty::Applied(TC::Option | TC::Result, _))
            || matches!(ty, Ty::Named(..) | Ty::Variant { .. })
    };
    let has_literal_arm = arms
        .iter()
        .any(|a| matches!(a.pattern, almide_ir::IrPattern::Literal { .. }));
    let tuple_call_subject = matches!(subject.ty, Ty::Tuple(_))
        && matches!(subject.kind, IrExprKind::Call { .. })
        && arms.iter().any(|a| matches!(a.pattern, almide_ir::IrPattern::Tuple { .. }));
    (has_literal_arm && !is_pure_match_subject(subject) && !is_variant_subject(&subject.ty))
        || is_hoistable_call_subject(subject)
        || is_branch_carrier_subject(subject)
        || tuple_call_subject
}

fn is_branch_carrier_subject(subject: &IrExpr) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    use almide_lang::types::Ty;
    matches!(&subject.kind, IrExprKind::If { .. })
        && matches!(&subject.ty, Ty::Applied(TC::Option | TC::Result, _))
        && is_heap_ty(&subject.ty)
}

fn is_hoistable_call_subject(subject: &IrExpr) -> bool {
    use almide_lang::types::constructor::TypeConstructorId as TC;
    use almide_lang::types::Ty;
    matches!(
        &subject.kind,
        IrExprKind::Call { target: almide_ir::CallTarget::Computed { .. }, .. }
    ) || matches!(
        &subject.kind,
        IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func, .. }, .. }
            if module.as_str() == "fan" && func.as_str() == "map"
    ) || matches!(
        &subject.kind,
        IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func, .. }, .. }
            if module.as_str() == "regex" && (func.as_str() == "find" || func.as_str() == "captures")
    ) || matches!(
        &subject.kind,
        IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func, .. }, .. }
            if module.as_str() == "list"
                && func.as_str() == "fold"
                && matches!(&subject.ty, Ty::Applied(TC::Option, _))
    ) || matches!(
        &subject.kind,
        IrExprKind::UnwrapOr { .. } if is_heap_ty(&subject.ty)
    )
}

fn hoist_match_subject(
    body: &IrExpr,
    subject: &IrExpr,
    arms: &[almide_ir::IrMatchArm],
    next_var: &mut u32,
) -> IrExpr {
    let tmp = VarId(*next_var);
    *next_var += 1;
    let tmp_var = IrExpr {
        kind: IrExprKind::Var { id: tmp },
        ty: subject.ty.clone(),
        span: subject.span.clone(),
        def_id: None,
    };
    let new_match = IrExpr {
        kind: IrExprKind::Match { subject: Box::new(tmp_var), arms: arms.to_vec() },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    };
    let bind = IrStmt {
        kind: IrStmtKind::Bind {
            var: tmp,
            mutability: almide_ir::Mutability::Let,
            ty: subject.ty.clone(),
            value: subject.clone(),
        },
        span: body.span.clone(),
    };
    IrExpr {
        kind: IrExprKind::Block { stmts: vec![bind], expr: Some(Box::new(new_match)) },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    }
}

fn hoist_subject_in_block(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr } = &body.kind else {
        unreachable!("caller matched a block")
    };
    for (i, s) in stmts.iter().enumerate() {
        let v = match &s.kind {
            IrStmtKind::Expr { expr } => Some(expr),
            IrStmtKind::Bind { value, .. } => Some(value),
            IrStmtKind::Assign { value, .. } => Some(value),
            _ => None,
        };
        if let Some(v) = v {
            if let Some(nv) = desugar_match_subject_hoist(v, next_var) {
                let mut ns = stmts.clone();
                ns[i].kind = match s.kind.clone() {
                    IrStmtKind::Expr { .. } => IrStmtKind::Expr { expr: nv },
                    IrStmtKind::Bind { var, mutability, ty, .. } => {
                        IrStmtKind::Bind { var, mutability, ty, value: nv }
                    }
                    IrStmtKind::Assign { var, .. } => IrStmtKind::Assign { var, value: nv },
                    other => other,
                };
                return Some(IrExpr {
                    kind: IrExprKind::Block { stmts: ns, expr: expr.clone() },
                    ty: body.ty.clone(),
                    span: body.span.clone(),
                    def_id: body.def_id,
                });
            }
        }
    }
    if let Some(t) = expr {
        if let Some(nt) = desugar_match_subject_hoist(t, next_var) {
            return Some(IrExpr {
                kind: IrExprKind::Block { stmts: stmts.clone(), expr: Some(Box::new(nt)) },
                ty: body.ty.clone(),
                span: body.span.clone(),
                def_id: body.def_id,
            });
        }
    }
    None
}

fn hoist_subject_in_if(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    let IrExprKind::If { cond, then, else_ } = &body.kind else {
        unreachable!("caller matched an if")
    };
    if let Some(nt) = desugar_match_subject_hoist(then, next_var) {
        return Some(IrExpr {
            kind: IrExprKind::If {
                cond: cond.clone(),
                then: Box::new(nt),
                else_: else_.clone(),
            },
            ty: body.ty.clone(),
            span: body.span.clone(),
            def_id: body.def_id,
        });
    }
    if let Some(ne) = desugar_match_subject_hoist(else_, next_var) {
        return Some(IrExpr {
            kind: IrExprKind::If {
                cond: cond.clone(),
                then: then.clone(),
                else_: Box::new(ne),
            },
            ty: body.ty.clone(),
            span: body.span.clone(),
            def_id: body.def_id,
        });
    }
    None
}

fn hoist_subject_in_arms(body: &IrExpr, next_var: &mut u32) -> Option<IrExpr> {
    let IrExprKind::Match { subject, arms } = &body.kind else {
        unreachable!("caller matched a match")
    };
    for (i, a) in arms.iter().enumerate() {
        if let Some(nb) = desugar_match_subject_hoist(&a.body, next_var) {
            let mut na = arms.clone();
            na[i].body = nb;
            return Some(IrExpr {
                kind: IrExprKind::Match { subject: subject.clone(), arms: na },
                ty: body.ty.clone(),
                span: body.span.clone(),
                def_id: body.def_id,
            });
        }
    }
    None
}

fn count_var_uses(e: &IrExpr, var: VarId) -> usize {
    use almide_ir::visit::{walk_expr, IrVisitor};
    struct C {
        var: VarId,
        n: usize,
    }
    impl IrVisitor for C {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                if *id == self.var {
                    self.n += 1;
                }
            }
            walk_expr(self, e);
        }
    }
    let mut c = C { var, n: 0 };
    c.visit_expr(e);
    c.n
}

fn sole_use_is_match_subject(e: &IrExpr, var: VarId) -> bool {
    use almide_ir::visit::{walk_expr, IrVisitor};
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let is_inlinable_variant_match = |arms: &[almide_ir::IrMatchArm], subj_ty: &Ty| -> bool {
        let variant_subject = matches!(subj_ty, Ty::Applied(TC::Option | TC::Result, _))
            || matches!(subj_ty, Ty::Named(..) | Ty::Variant { .. });
        let has_literal_arm = arms
            .iter()
            .any(|a| matches!(a.pattern, almide_ir::IrPattern::Literal { .. }));
        variant_subject && !has_literal_arm
    };
    struct C<'a> {
        var: VarId,
        ok: bool,
        bad: bool,
        subjects: Vec<usize>,
        pred: &'a dyn Fn(&[almide_ir::IrMatchArm], &Ty) -> bool,
    }
    impl IrVisitor for C<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Match { subject, arms } = &e.kind {
                if (self.pred)(arms, &subject.ty) {
                    self.subjects.push(subject.as_ref() as *const IrExpr as usize);
                }
            }
            if let IrExprKind::Var { id } = &e.kind {
                if *id == self.var {
                    if self.subjects.contains(&(e as *const IrExpr as usize)) {
                        self.ok = true;
                    } else {
                        self.bad = true;
                    }
                }
            }
            walk_expr(self, e);
        }
    }
    let mut c = C { var, ok: false, bad: false, subjects: Vec::new(), pred: &is_inlinable_variant_match };
    c.visit_expr(e);
    c.ok && !c.bad
}

/// INLINE a SINGLE-USE let-bound MATCH SUBJECT: `{ …; let p = <expr>; …; match p { … } }` →
/// `{ …; …; match <expr> { … } }` WHEN `p`'s ONLY occurrence (across the remaining block stmts + tail)
/// is that match's subject. This turns a let-bound-Var variant-match subject (`let p = json.get(case,
/// "payload"); match p { some(pl) => …inner flat_map(pf => f(pf, capture))… }`) into the INLINE-subject
/// form the variant-match str-acc handler lowers via C1 (materializes `<expr>` fresh/owned + C1-inlines
/// the inner capturing flat_map) — instead of the let-bound Var routing the inner flat_map to the
/// funcref-dropping C2-lift (which now WALLS, the value-position-HOF guard). The bindgen / wasm-bindgen
/// `gen_pack_variant` / `emit_variant_helpers` value-position-HOF blocker.
///
/// VALUE-PRESERVING + ownership-neutral: `<expr>` is evaluated EXACTLY ONCE either way (the SINGLE-use
/// gate ⇒ no duplicated evaluation, no duplicated allocation), and moving it into the (sole) subject
/// position is exactly what the inline-subject source would have produced — the variant-match handler
/// materializes/owns it identically. STRICT: `p` is a `let` (not `var`), used EXACTLY ONCE, and that one
/// use is the match SUBJECT (`sole_use_is_match_subject`). A multi-use `p`, or a use elsewhere, declines
/// (NO inline — duplicating the value's evaluation would change semantics/ownership). A pure IR→IR
/// rewrite applied desugar-before-both, so the lowering + the `count_ir_calls` caps gate see the same
/// tree (mir == ir by construction — the call moves position, it is not duplicated).
pub fn desugar_inline_single_use_match_subject(body: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: tail } = &body.kind else {
        return None;
    };
    let (i, p, value) = stmts.iter().enumerate().find_map(|(i, s)| match &s.kind {
        IrStmtKind::Bind { var, value, mutability: almide_ir::Mutability::Let, .. } => {
            let rest_stmts = &stmts[i + 1..];
            let uses: usize = rest_stmts.iter().map(|s| count_var_uses_in_stmt(s, *var)).sum::<usize>()
                + tail.as_ref().map(|t| count_var_uses(t, *var)).unwrap_or(0);
            if uses != 1 {
                return None;
            }
            let in_rest = rest_stmts.iter().any(|s| stmt_sole_use_is_match_subject(s, *var));
            let in_tail = tail.as_ref().map(|t| sole_use_is_match_subject(t, *var)).unwrap_or(false);
            if in_rest || in_tail {
                Some((i, *var, value.clone()))
            } else {
                None
            }
        }
        _ => None,
    })?;
    let mut new_stmts: Vec<IrStmt> = stmts[..i].to_vec();
    for s in &stmts[i + 1..] {
        new_stmts.push(almide_ir::substitute::substitute_var_in_stmt(s, p, &value));
    }
    let new_tail = tail
        .as_ref()
        .map(|t| Box::new(almide_ir::substitute::substitute_var_in_expr(t, p, &value)));
    Some(IrExpr {
        kind: IrExprKind::Block { stmts: new_stmts, expr: new_tail },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

fn count_var_uses_in_stmt(s: &IrStmt, var: VarId) -> usize {
    use almide_ir::visit::{walk_stmt, IrVisitor};
    struct C {
        var: VarId,
        n: usize,
    }
    impl IrVisitor for C {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Var { id } = &e.kind {
                if *id == self.var {
                    self.n += 1;
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut c = C { var, n: 0 };
    walk_stmt(&mut c, s);
    c.n
}

fn stmt_sole_use_is_match_subject(s: &IrStmt, var: VarId) -> bool {
    use almide_ir::visit::{walk_stmt, IrVisitor};
    use almide_lang::types::constructor::TypeConstructorId as TC;
    let is_inlinable_variant_match = |arms: &[almide_ir::IrMatchArm], subj_ty: &Ty| -> bool {
        let variant_subject = matches!(subj_ty, Ty::Applied(TC::Option | TC::Result, _))
            || matches!(subj_ty, Ty::Named(..) | Ty::Variant { .. });
        let has_literal_arm = arms
            .iter()
            .any(|a| matches!(a.pattern, almide_ir::IrPattern::Literal { .. }));
        variant_subject && !has_literal_arm
    };
    struct C<'a> {
        var: VarId,
        ok: bool,
        bad: bool,
        subjects: Vec<usize>,
        pred: &'a dyn Fn(&[almide_ir::IrMatchArm], &Ty) -> bool,
    }
    impl IrVisitor for C<'_> {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::Match { subject, arms } = &e.kind {
                if (self.pred)(arms, &subject.ty) {
                    self.subjects.push(subject.as_ref() as *const IrExpr as usize);
                }
            }
            if let IrExprKind::Var { id } = &e.kind {
                if *id == self.var {
                    if self.subjects.contains(&(e as *const IrExpr as usize)) {
                        self.ok = true;
                    } else {
                        self.bad = true;
                    }
                }
            }
            almide_ir::visit::walk_expr(self, e);
        }
    }
    let mut c = C { var, ok: false, bad: false, subjects: Vec::new(), pred: &is_inlinable_variant_match };
    walk_stmt(&mut c, s);
    c.ok && !c.bad
}

/// `{ …; let v = <heap expr>; recurse(.., v, ..) }` — a let-bound heap accumulator passed to the block
/// TAIL — is INLINED: substitute `v` with its value in the tail and drop the let, yielding
/// `recurse(.., <heap expr>, ..)`. REQUIRED for the TCO over a tail-duplicated accumulator: the
/// let-bound-if pre-desugar turns `let new_acc = if c then acc+[..] else acc+[..]; recurse(.., new_acc)`
/// into branched `{ let new_acc = acc+[..]; recurse(.., new_acc) }` arms, but the recursion then passes
/// `new_acc` (a Var) — which `is_self_append` (`Var(acc) + …`) does NOT recognize, so the TCO declines.
/// Inlining restores the DIRECT `recurse(.., acc+[..])` the TCO admits. GATED: the let is the LAST stmt
/// (no intervening reassignment of the value's vars), its value is heap, and `v` is used EXACTLY ONCE
/// in the tail (so no allocation is duplicated). Base64 decode_chunks / toml accumulators.
pub fn desugar_inline_tail_accumulator(body: &IrExpr) -> Option<IrExpr> {
    let IrExprKind::Block { stmts, expr: Some(tail) } = &body.kind else {
        return None;
    };
    let i = stmts.len().checked_sub(1)?;
    let IrStmtKind::Bind { var, value, mutability: almide_ir::Mutability::Let, .. } = &stmts[i].kind
    else {
        return None;
    };
    if !is_heap_ty(&value.ty) {
        return None;
    }
    if !matches!(
        &value.kind,
        IrExprKind::BinOp {
            op: almide_ir::BinOp::ConcatList | almide_ir::BinOp::ConcatStr,
            ..
        }
    ) {
        return None;
    }
    if count_var_uses(tail, *var) != 1 {
        return None;
    }
    let new_tail = almide_ir::substitute::substitute_var_in_expr(tail, *var, value);
    Some(IrExpr {
        kind: IrExprKind::Block {
            stmts: stmts[..i].to_vec(),
            expr: Some(Box::new(new_tail)),
        },
        ty: body.ty.clone(),
        span: body.span.clone(),
        def_id: body.def_id,
    })
}

