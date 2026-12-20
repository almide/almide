use almide_ir::{IrExpr, IrExprKind, IrStmt, IrStmtKind, VarId, VarTable};
use almide_lang::types::Ty;

/// Lean-certified: Ty.isHeap
/// Corresponds to: `def Ty.isHeap : Ty → Bool`
pub fn is_heap_type(ty: &Ty) -> bool {
    matches!(ty, Ty::String | Ty::Applied(_, _) | Ty::Record { .. } | Ty::Named(..)
        | Ty::Unknown | Ty::Fn { .. })
}

/// Lean-certified: countDecs
/// Counts RcDec statements for a specific variable in a statement list.
/// Corresponds to: `def countDecs : FnBody → VarId → Nat`
pub fn count_decs(stmts: &[IrStmt], var: VarId) -> usize {
    stmts.iter().filter(|s| matches!(&s.kind, IrStmtKind::RcDec { var: v } if *v == var)).count()
}

/// Lean-certified: countIncs
/// Corresponds to: `def countIncs : FnBody → VarId → Nat`
pub fn count_incs(stmts: &[IrStmt], var: VarId) -> usize {
    stmts.iter().filter(|s| matches!(&s.kind, IrStmtKind::RcInc { var: v } if *v == var)).count()
}

/// Lean-certified: isFreed
/// A variable is freed when decs = incs + 1 (initial RC=1 reaches 0).
/// Corresponds to: `def isFreed (fb : FnBody) (v : VarId) : Prop := countDecs fb v = countIncs fb v + 1`
pub fn is_freed(stmts: &[IrStmt], var: VarId) -> bool {
    count_decs(stmts, var) == count_incs(stmts, var) + 1
}

/// Lean-certified: hasDec
/// Corresponds to: `def hasDec (fb : FnBody) (v : VarId) : Prop := countDecs fb v ≥ 1`
pub fn has_dec(stmts: &[IrStmt], var: VarId) -> bool {
    count_decs(stmts, var) >= 1
}

/// Lean-certified: verify RC balance for all heap variables.
/// Returns list of (VarId, issue) for any violations.
///
/// Lean theorem: `perceus_strictly_better` proves that
/// with Dec, RC reaches 0. Without Dec, RC stays at 1 (leak).
pub fn verify_rc_balance(
    stmts: &[IrStmt],
    var_table: &VarTable,
) -> Vec<(VarId, &'static str)> {
    let mut issues = Vec::new();

    for stmt in stmts {
        if let IrStmtKind::Bind { var, ty, value, .. } = &stmt.kind {
            if !is_heap_type(ty) { continue; }
            if matches!(&value.kind, IrExprKind::EnvLoad { .. }) { continue; }

            let decs = count_decs(stmts, *var);
            let incs = count_incs(stmts, *var);

            if decs == 0 {
                issues.push((*var, "LEAK: no RcDec"));
            }

            let info = var_table.get(*var);
            if !matches!(info.mutability, almide_ir::Mutability::Var) && decs > incs + 1 {
                issues.push((*var, "DOUBLE-FREE: too many RcDec"));
            }
        }
    }

    issues
}

struct VerifyCtx<'a> {
    var_table: &'a VarTable,
    returned_vars: &'a std::collections::HashSet<VarId>,
    moved_out_vars: &'a std::collections::HashSet<VarId>,
    env_load_vars: &'a std::collections::HashSet<VarId>,
}

/// Lean-certified recursive verification of entire expression tree.
/// Walks all blocks, if/else, match, while, for-in.
/// Reports (VarId, message) for every violation.
pub fn verify_expr(
    expr: &IrExpr,
    var_table: &VarTable,
    returned_vars: &std::collections::HashSet<VarId>,
    moved_out_vars: &std::collections::HashSet<VarId>,
    env_load_vars: &std::collections::HashSet<VarId>,
) -> Vec<(VarId, &'static str)> {
    let ctx = VerifyCtx { var_table, returned_vars, moved_out_vars, env_load_vars };
    let mut issues = Vec::new();
    verify_expr_inner(expr, &ctx, &mut issues);
    issues
}

fn verify_block(
    expr: &IrExpr,
    ctx: &VerifyCtx,
    issues: &mut Vec<(VarId, &'static str)>,
) {
    let IrExprKind::Block { stmts, expr: tail } = &expr.kind else { unreachable!() };
    verify_block_leak_check(stmts, ctx, issues);
    for stmt in stmts {
        match &stmt.kind {
            IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } =>
                verify_expr_inner(value, ctx, issues),
            IrStmtKind::Expr { expr } =>
                verify_expr_inner(expr, ctx, issues),
            IrStmtKind::Guard { cond, else_ } => {
                verify_expr_inner(cond, ctx, issues);
                verify_expr_inner(else_, ctx, issues);
            }
            _ => {}
        }
    }
    if let Some(t) = tail {
        verify_expr_inner(t, ctx, issues);
    }
}

fn bind_dec_check_exempt(var: VarId, value: &IrExpr, ctx: &VerifyCtx) -> bool {
    if matches!(&value.kind, IrExprKind::EnvLoad { .. }) { return true; }
    if ctx.env_load_vars.contains(&var) { return true; }
    if ctx.returned_vars.contains(&var) { return true; }
    let info = ctx.var_table.get(var);
    let vname = info.name.as_str();
    if !info.synthetic {
        return false;
    }
    if vname.starts_with("__tco_") {
        return true;
    }
    vname.starts_with("__br_")
}

fn verify_block_leak_check(
    stmts: &[IrStmt],
    ctx: &VerifyCtx,
    issues: &mut Vec<(VarId, &'static str)>,
) {
    for stmt in stmts {
        if let IrStmtKind::Bind { var, ty, value, .. } = &stmt.kind {
            if !is_heap_type(ty) { continue; }
            if bind_dec_check_exempt(*var, value, ctx) { continue; }

            let decs = count_decs(stmts, *var);
            let incs = count_incs(stmts, *var);
            let info = ctx.var_table.get(*var);
            let is_mutable = matches!(info.mutability, almide_ir::Mutability::Var);

            if decs == 0 && !is_mutable && !ctx.moved_out_vars.contains(var) {
                issues.push((*var, "LEAK: no RcDec"));
            }
            if !is_mutable && decs > incs + 1 {
                issues.push((*var, "DOUBLE-FREE: too many RcDec"));
            }
        }
    }
}

fn verify_expr_inner(
    expr: &IrExpr,
    ctx: &VerifyCtx,
    issues: &mut Vec<(VarId, &'static str)>,
) {
    match &expr.kind {
        IrExprKind::Block { .. } => verify_block(expr, ctx, issues),
        IrExprKind::If { cond, then, else_ } => {
            verify_expr_inner(cond, ctx, issues);
            verify_expr_inner(then, ctx, issues);
            verify_expr_inner(else_, ctx, issues);
        }
        IrExprKind::Match { subject, arms } => {
            verify_expr_inner(subject, ctx, issues);
            for arm in arms {
                verify_expr_inner(&arm.body, ctx, issues);
            }
        }
        IrExprKind::While { cond, body } => {
            verify_expr_inner(cond, ctx, issues);
            for stmt in body {
                match &stmt.kind {
                    IrStmtKind::Bind { value, .. } | IrStmtKind::Assign { value, .. } =>
                        verify_expr_inner(value, ctx, issues),
                    IrStmtKind::Expr { expr } =>
                        verify_expr_inner(expr, ctx, issues),
                    _ => {}
                }
            }
        }
        IrExprKind::Lambda { body, .. } =>
            verify_expr_inner(body, ctx, issues),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_strictly_better() {
        let stmts_leak = vec![
            IrStmt { kind: IrStmtKind::Bind {
                var: VarId(0), ty: Ty::String,
                mutability: almide_ir::Mutability::Let,
                value: IrExpr { kind: IrExprKind::LitStr { value: "test".into() },
                    ty: Ty::String, span: None, def_id: None },
            }, span: None },
        ];
        assert!(!has_dec(&stmts_leak, VarId(0)));

        let stmts_freed = vec![
            IrStmt { kind: IrStmtKind::Bind {
                var: VarId(0), ty: Ty::String,
                mutability: almide_ir::Mutability::Let,
                value: IrExpr { kind: IrExprKind::LitStr { value: "test".into() },
                    ty: Ty::String, span: None, def_id: None },
            }, span: None },
            IrStmt { kind: IrStmtKind::RcDec { var: VarId(0) }, span: None },
        ];
        assert!(has_dec(&stmts_freed, VarId(0)));
        assert!(is_freed(&stmts_freed, VarId(0)));
    }
}

#[cfg(test)]
mod proptest_lean_rust {
    use super::*;
    use proptest::prelude::*;

    fn arb_var_id() -> impl Strategy<Value = VarId> {
        (0u32..8).prop_map(VarId)
    }

    fn arb_heap_ty() -> impl Strategy<Value = Ty> {
        prop_oneof![
            Just(Ty::String),
            Just(Ty::Unknown),
            Just(Ty::Applied(
                almide_lang::types::constructor::TypeConstructorId::List, vec![Ty::Int].into(),
            )),
            Just(Ty::Record { fields: vec![(almide_base::intern::sym("x"), Ty::Int)] }),
            Just(Ty::Fn { is_effect: false, params: vec![Ty::Int], ret: Box::new(Ty::Int) }),
        ]
    }

    fn arb_nonheap_ty() -> impl Strategy<Value = Ty> {
        prop_oneof![
            Just(Ty::Int),
            Just(Ty::Float),
            Just(Ty::Bool),
            Just(Ty::Unit),
        ]
    }

    fn arb_ty() -> impl Strategy<Value = Ty> {
        prop_oneof![arb_heap_ty(), arb_nonheap_ty()]
    }

    fn dummy_expr(ty: Ty) -> IrExpr {
        IrExpr { kind: IrExprKind::LitInt { value: 0 }, ty, span: None, def_id: None }
    }

    fn arb_stmt() -> impl Strategy<Value = IrStmt> {
        prop_oneof![
            arb_var_id().prop_map(|v| IrStmt {
                kind: IrStmtKind::RcInc { var: v }, span: None,
            }),
            arb_var_id().prop_map(|v| IrStmt {
                kind: IrStmtKind::RcDec { var: v }, span: None,
            }),
            (arb_var_id(), arb_ty()).prop_map(|(v, ty)| IrStmt {
                kind: IrStmtKind::Bind {
                    var: v, ty: ty.clone(),
                    mutability: almide_ir::Mutability::Let,
                    value: dummy_expr(ty),
                },
                span: None,
            }),
            (arb_var_id(), arb_heap_ty()).prop_map(|(v, ty)| IrStmt {
                kind: IrStmtKind::Bind {
                    var: v, ty: ty.clone(),
                    mutability: almide_ir::Mutability::Var,
                    value: dummy_expr(ty),
                },
                span: None,
            }),
            (arb_var_id(), arb_heap_ty()).prop_map(|(v, ty)| IrStmt {
                kind: IrStmtKind::Assign {
                    var: v,
                    value: dummy_expr(ty),
                },
                span: None,
            }),
        ]
    }

    fn arb_stmts() -> impl Strategy<Value = Vec<IrStmt>> {
        prop::collection::vec(arb_stmt(), 0..20)
    }

    proptest! {
        #[test]
        fn count_decs_is_filter_count(stmts in arb_stmts(), var in arb_var_id()) {
            let expected = stmts.iter()
                .filter(|s| matches!(&s.kind, IrStmtKind::RcDec { var: v } if *v == var))
                .count();
            prop_assert_eq!(count_decs(&stmts, var), expected);
        }

        #[test]
        fn count_incs_is_filter_count(stmts in arb_stmts(), var in arb_var_id()) {
            let expected = stmts.iter()
                .filter(|s| matches!(&s.kind, IrStmtKind::RcInc { var: v } if *v == var))
                .count();
            prop_assert_eq!(count_incs(&stmts, var), expected);
        }
    }

    proptest! {
        #[test]
        fn insert_dec_adds_one(stmts in arb_stmts(), var in arb_var_id()) {
            let before = count_decs(&stmts, var);
            let mut with_dec = stmts;
            with_dec.push(IrStmt { kind: IrStmtKind::RcDec { var }, span: None });
            prop_assert_eq!(count_decs(&with_dec, var), before + 1);
        }
    }

    proptest! {
        #[test]
        fn insert_dec_keeps_incs(stmts in arb_stmts(), var in arb_var_id()) {
            let before = count_incs(&stmts, var);
            let mut with_dec = stmts;
            with_dec.push(IrStmt { kind: IrStmtKind::RcDec { var }, span: None });
            prop_assert_eq!(count_incs(&with_dec, var), before);
        }
    }

    proptest! {
        #[test]
        fn single_dec_frees(var in arb_var_id()) {
            let stmts = vec![
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
            ];
            prop_assert!(is_freed(&stmts, var), "single Dec must free a fresh var");
        }
    }

    proptest! {
        #[test]
        fn inc_dec_is_identity(stmts in arb_stmts(), var in arb_var_id()) {
            let freed_before = is_freed(&stmts, var);
            let mut with_pair = stmts;
            with_pair.push(IrStmt { kind: IrStmtKind::RcInc { var }, span: None });
            with_pair.push(IrStmt { kind: IrStmtKind::RcDec { var }, span: None });
            prop_assert_eq!(
                is_freed(&with_pair, var), freed_before,
                "Inc+Dec pair must not change freed status"
            );
        }
    }

    proptest! {
        #[test]
        fn freed_iff_decs_eq_incs_plus_one(stmts in arb_stmts(), var in arb_var_id()) {
            let freed = is_freed(&stmts, var);
            let expected = count_decs(&stmts, var) == count_incs(&stmts, var) + 1;
            prop_assert_eq!(freed, expected);
        }
    }

    proptest! {
        #[test]
        fn has_dec_iff_count_ge_one(stmts in arb_stmts(), var in arb_var_id()) {
            let has = has_dec(&stmts, var);
            let expected = count_decs(&stmts, var) >= 1;
            prop_assert_eq!(has, expected);
        }
    }

    proptest! {
        #[test]
        fn heap_type_is_heap(ty in arb_heap_ty()) {
            prop_assert!(is_heap_type(&ty), "String/Unknown must be heap");
        }

        #[test]
        fn nonheap_type_is_not_heap(ty in arb_nonheap_ty()) {
            prop_assert!(!is_heap_type(&ty), "Int/Float/Bool/Unit must not be heap");
        }
    }

    proptest! {
        #[test]
        fn dec_independence(
            stmts in arb_stmts(),
            a in (0u32..4).prop_map(VarId),
            b in (4u32..8).prop_map(VarId),
        ) {
            let decs_b = count_decs(&stmts, b);
            let incs_b = count_incs(&stmts, b);
            let mut extended = stmts;
            extended.push(IrStmt { kind: IrStmtKind::RcDec { var: a }, span: None });
            prop_assert_eq!(count_decs(&extended, b), decs_b, "Dec(a) must not change decs(b)");
            prop_assert_eq!(count_incs(&extended, b), incs_b, "Dec(a) must not change incs(b)");
        }

        #[test]
        fn inc_independence(
            stmts in arb_stmts(),
            a in (0u32..4).prop_map(VarId),
            b in (4u32..8).prop_map(VarId),
        ) {
            let decs_b = count_decs(&stmts, b);
            let incs_b = count_incs(&stmts, b);
            let mut extended = stmts;
            extended.push(IrStmt { kind: IrStmtKind::RcInc { var: a }, span: None });
            prop_assert_eq!(count_decs(&extended, b), decs_b, "Inc(a) must not change decs(b)");
            prop_assert_eq!(count_incs(&extended, b), incs_b, "Inc(a) must not change incs(b)");
        }
    }

    proptest! {
        #[test]
        fn strictly_better(var in arb_var_id()) {
            let without = vec![
                IrStmt {
                    kind: IrStmtKind::Bind {
                        var, ty: Ty::String,
                        mutability: almide_ir::Mutability::Let,
                        value: dummy_expr(Ty::String),
                    },
                    span: None,
                },
            ];
            prop_assert!(!is_freed(&without, var), "no Dec = not freed (leak)");

            let mut with_dec = without;
            with_dec.push(IrStmt { kind: IrStmtKind::RcDec { var }, span: None });
            prop_assert!(is_freed(&with_dec, var), "1 Dec = freed");
        }
    }

    proptest! {
        #[test]
        fn assign_pattern_both_freed(var in arb_var_id()) {
            let stmts = vec![
                IrStmt {
                    kind: IrStmtKind::Bind {
                        var, ty: Ty::String,
                        mutability: almide_ir::Mutability::Var,
                        value: dummy_expr(Ty::String),
                    },
                    span: None,
                },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
                IrStmt {
                    kind: IrStmtKind::Assign {
                        var,
                        value: dummy_expr(Ty::String),
                    },
                    span: None,
                },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
            ];
            prop_assert_eq!(count_decs(&stmts, var), 2);
            prop_assert_eq!(count_incs(&stmts, var), 0);
        }
    }

    proptest! {
        #[test]
        fn alias_pattern_freed(var in arb_var_id()) {
            let stmts = vec![
                IrStmt { kind: IrStmtKind::RcInc { var }, span: None },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
            ];
            prop_assert!(is_freed(&stmts, var), "alias pattern must be freed");
        }
    }

    proptest! {
        #[test]
        fn count_order_independent(stmts in arb_stmts(), var in arb_var_id()) {
            let mut shuffled = stmts.clone();
            shuffled.reverse();
            prop_assert_eq!(count_decs(&stmts, var), count_decs(&shuffled, var));
            prop_assert_eq!(count_incs(&stmts, var), count_incs(&shuffled, var));
        }
    }

    proptest! {
        #[test]
        fn assign_does_not_affect_counts(stmts in arb_stmts(), var in arb_var_id(), ty in arb_heap_ty()) {
            let decs_before = count_decs(&stmts, var);
            let incs_before = count_incs(&stmts, var);
            let mut with_assign = stmts;
            with_assign.push(IrStmt {
                kind: IrStmtKind::Assign { var, value: dummy_expr(ty) },
                span: None,
            });
            prop_assert_eq!(count_decs(&with_assign, var), decs_before);
            prop_assert_eq!(count_incs(&with_assign, var), incs_before);
        }
    }

    proptest! {
        #[test]
        fn applied_record_fn_are_heap(ty in arb_heap_ty()) {
            prop_assert!(is_heap_type(&ty), "{:?} must be heap", ty);
        }
    }

    proptest! {
        #[test]
        fn mutable_reassign_two_decs(var in arb_var_id()) {
            let stmts = vec![
                IrStmt {
                    kind: IrStmtKind::Bind {
                        var, ty: Ty::String,
                        mutability: almide_ir::Mutability::Var,
                        value: dummy_expr(Ty::String),
                    },
                    span: None,
                },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
                IrStmt {
                    kind: IrStmtKind::Assign { var, value: dummy_expr(Ty::String) },
                    span: None,
                },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
            ];
            prop_assert_eq!(count_decs(&stmts, var), 2);
            prop_assert_eq!(count_incs(&stmts, var), 0);
        }

        #[test]
        fn mutable_triple_reassign(var in arb_var_id()) {
            let stmts = vec![
                IrStmt {
                    kind: IrStmtKind::Bind {
                        var, ty: Ty::String,
                        mutability: almide_ir::Mutability::Var,
                        value: dummy_expr(Ty::String),
                    },
                    span: None,
                },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
                IrStmt { kind: IrStmtKind::Assign { var, value: dummy_expr(Ty::String) }, span: None },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
                IrStmt { kind: IrStmtKind::Assign { var, value: dummy_expr(Ty::String) }, span: None },
                IrStmt { kind: IrStmtKind::RcDec { var }, span: None },
            ];
            prop_assert_eq!(count_decs(&stmts, var), 3, "3 allocations need 3 decs");
        }
    }

    proptest! {
        #[test]
        fn opt_inc_dec_preserves_freed(stmts in arb_stmts(), var in arb_var_id()) {
            let freed_before = is_freed(&stmts, var);
            let mut wrapped = vec![IrStmt { kind: IrStmtKind::RcInc { var }, span: None }];
            wrapped.extend(stmts);
            wrapped.push(IrStmt { kind: IrStmtKind::RcDec { var }, span: None });
            prop_assert_eq!(
                is_freed(&wrapped, var), freed_before,
                "Inc+Dec wrapper must not change freed status (PerceusOpt soundness)"
            );
        }

        #[test]
        fn opt_inc_dec_count_balance(stmts in arb_stmts(), var in arb_var_id()) {
            let decs_before = count_decs(&stmts, var);
            let incs_before = count_incs(&stmts, var);
            let mut wrapped = vec![IrStmt { kind: IrStmtKind::RcInc { var }, span: None }];
            wrapped.extend(stmts);
            wrapped.push(IrStmt { kind: IrStmtKind::RcDec { var }, span: None });
            prop_assert_eq!(count_decs(&wrapped, var), decs_before + 1);
            prop_assert_eq!(count_incs(&wrapped, var), incs_before + 1);
        }
    }
}

#[cfg(test)]
mod heap_classification_pin {
    use super::is_heap_type;
    use almide_lang::intern::sym;
    use almide_lang::types::constructor::TypeConstructorId as TC;
    use almide_lang::types::{Ty, VariantCase};

    #[test]
    fn the_native_model_classification_is_pinned_per_variant() {
        let cases: Vec<(Ty, bool)> = vec![
            (Ty::Int, false),
            (Ty::Int8, false),
            (Ty::Int16, false),
            (Ty::Int32, false),
            (Ty::Int64, false),
            (Ty::UInt8, false),
            (Ty::UInt16, false),
            (Ty::UInt32, false),
            (Ty::UInt64, false),
            (Ty::Float, false),
            (Ty::Float32, false),
            (Ty::Float64, false),
            (Ty::Bool, false),
            (Ty::Unit, false),
            (Ty::Never, false),
            (Ty::RawPtr, false),
            (Ty::Bytes, false),
            (Ty::Buf, false),
            (Ty::Span, false),
            (Ty::Mem, false),
            (Ty::Matrix, false),
            (Ty::Tuple(vec![Ty::Int, Ty::Bool].into()), false),
            (Ty::OpenRecord { fields: vec![(sym("x"), Ty::Int)] }, false),
            (Ty::Variant { name: sym("V"), cases: Vec::<VariantCase>::new() }, false),
            (Ty::Union(vec![Ty::Int, Ty::String].into()), false),
            (Ty::TypeVar(sym("T")), false),
            (Ty::ConstParam { name: sym("N"), ty: Box::new(Ty::Int) }, false),
            (Ty::ConstValue { ty: Box::new(Ty::Int), value: 3 }, false),
            (Ty::String, true),
            (Ty::Applied(TC::List, vec![Ty::Int].into()), true),
            (Ty::Record { fields: vec![(sym("x"), Ty::Int)] }, true),
            (Ty::Named(sym("P"), Default::default()), true),
            (Ty::Fn { is_effect: false, params: vec![], ret: Box::new(Ty::Unit) }, true),
            (Ty::Unknown, true),
        ];
        for (ty, expected) in &cases {
            match ty {
                Ty::Int | Ty::Int8 | Ty::Int16 | Ty::Int32 | Ty::Int64 | Ty::UInt8
                | Ty::UInt16 | Ty::UInt32 | Ty::UInt64 | Ty::Float | Ty::Float32
                | Ty::Float64 | Ty::Bool | Ty::Unit | Ty::Never | Ty::RawPtr
                | Ty::Bytes | Ty::Buf | Ty::Span | Ty::Mem | Ty::Matrix | Ty::Tuple(..) | Ty::OpenRecord { .. }
                | Ty::Variant { .. } | Ty::Union(..) | Ty::TypeVar(..)
                | Ty::ConstParam { .. } | Ty::ConstValue { .. } | Ty::String
                | Ty::Applied(..) | Ty::Record { .. } | Ty::Named(..)
                | Ty::Fn { .. } | Ty::Unknown => {}
            }
            assert_eq!(
                is_heap_type(ty),
                *expected,
                "{ty:?} native-model classification changed — if deliberate, update this pin"
            );
        }
    }
}
