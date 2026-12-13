    #[test]
    fn heap_frame_break_is_walled() {
        let brk = unit_block(vec![stmt(IrStmtKind::Expr { expr: ir_expr(IrExprKind::Break, Ty::Unit) })]);
        let body_if = stmt(IrStmtKind::Expr { expr: iff(brk, unit_block(vec![]), Ty::Unit) });
        let forin = ir_expr(
            IrExprKind::ForIn {
                var: VarId(1),
                var_tuple: None,
                iterable: Box::new(ir_expr(IrExprKind::Var { id: VarId(0) }, list_int())),
                body: vec![body_if],
            },
            Ty::Unit,
        );
        let use_s = stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: almide_lang::intern::sym("use") },
                    args: vec![ir_expr(IrExprKind::Var { id: VarId(1) }, Ty::String)],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        });
        let forin = match forin.kind {
            IrExprKind::ForIn { var, var_tuple, iterable, mut body } => {
                body.push(use_s);
                ir_expr(IrExprKind::ForIn { var, var_tuple, iterable, body }, Ty::Unit)
            }
            _ => unreachable!(),
        };
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            stmt(IrStmtKind::Expr { expr: forin }),
        ]);
        match lower_body(&b, "main") {
            Err(LowerError::Unsupported(r)) => assert!(r.contains("break/continue"), "got: {r}"),
            other => panic!("expected a break/continue wall, got {other:?}"),
        }
    }

    #[test]
    fn scalar_loop_with_break_walls() {
        let brk = unit_block(vec![stmt(IrStmtKind::Expr { expr: ir_expr(IrExprKind::Break, Ty::Unit) })]);
        let body_if = stmt(IrStmtKind::Expr { expr: iff(brk, unit_block(vec![]), Ty::Unit) });
        let acc_plus = stmt(IrStmtKind::Assign {
            var: VarId(0),
            value: ir_expr(
                IrExprKind::BinOp {
                    op: almide_ir::BinOp::ConcatList,
                    left: Box::new(ir_expr(IrExprKind::Var { id: VarId(0) }, list_int())),
                    right: Box::new(ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
                },
                list_int(),
            ),
        });
        let forin = ir_expr(
            IrExprKind::ForIn {
                var: VarId(1),
                var_tuple: None,
                iterable: Box::new(ir_expr(
                    IrExprKind::Range {
                        start: Box::new(ir_expr(IrExprKind::LitInt { value: 0 }, Ty::Int)),
                        end: Box::new(ir_expr(IrExprKind::LitInt { value: 5 }, Ty::Int)),
                        inclusive: false,
                    },
                    Ty::Int,
                )),
                body: vec![body_if, acc_plus],
            },
            Ty::Unit,
        );
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            stmt(IrStmtKind::Expr { expr: forin }),
        ]);
        match lower_body(&b, "main") {
            Err(LowerError::Unsupported(r)) => assert!(r.contains("break/continue"), "got: {r}"),
            other => panic!("expected a break/continue wall, got {other:?}"),
        }
    }

    #[test]
    fn while_body_heap_accumulator_walls() {
        let reassign = stmt(IrStmtKind::Assign {
            var: VarId(0),
            value: ir_expr(IrExprKind::List { elements: vec![] }, list_int()),
        });
        let w = ir_expr(
            IrExprKind::While { cond: Box::new(bool_var()), body: vec![reassign] },
            Ty::Unit,
        );
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            stmt(IrStmtKind::Expr { expr: w }),
        ]);
        match lower_body(&b, "main") {
            Err(LowerError::Unsupported(r)) => {
                assert!(r.contains("heap-accumulator"), "got: {r}")
            }
            other => panic!("expected a heap-accumulator wall, got {other:?}"),
        }
    }

    #[test]
    fn accumulator_read_after_the_loop_is_memory_safe() {
        use almide_lang::intern::sym;
        let plus = ir_expr(
            IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatList,
                left: Box::new(ir_expr(IrExprKind::Var { id: VarId(0) }, list_int())),
                right: Box::new(ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            },
            list_int(),
        );
        let acc_plus = stmt(IrStmtKind::Assign { var: VarId(0), value: plus });
        let forin = ir_expr(
            IrExprKind::ForIn {
                var: VarId(1),
                var_tuple: None,
                iterable: Box::new(ir_expr(IrExprKind::Var { id: VarId(2) }, list_int())),
                body: vec![acc_plus],
            },
            Ty::Unit,
        );
        let use_acc = stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: sym("use") },
                    args: vec![ir_expr(IrExprKind::Var { id: VarId(0) }, list_int())],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        });
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            bind(2, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            stmt(IrStmtKind::Expr { expr: forin }),
            use_acc,
        ]);
        let mir = lower_body(&b, "main").expect("accumulator + post-loop read lowers");
        assert_eq!(verify_ownership(&mir), Ok(()), "post-loop read borrows a still-live handle — no UAF");
    }

    #[test]
    fn unit_if_with_effect_arms_walls_instead_of_linearizing() {
        use almide_lang::intern::sym;
        let prn = |s: &str| {
            ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: sym("println") },
                    args: vec![ir_expr(IrExprKind::LitStr { value: s.into() }, Ty::String)],
                    type_args: vec![],
                },
                Ty::Unit,
            )
        };
        let b = body(vec![stmt(IrStmtKind::Expr { expr: iff(prn("a"), prn("b"), Ty::Unit) })]);
        match lower_body(&b, "main") {
            Err(LowerError::Unsupported(m)) => {
                assert!(m.contains("call-bearing arm"), "got: {m}")
            }
            other => panic!("expected the call-bearing linearization wall, got {other:?}"),
        }
    }

    #[test]
    fn if_arm_local_alloc_is_dropped_within_the_arm() {
        let then = unit_block(vec![bind(
            0,
            list_int(),
            ir_expr(IrExprKind::List { elements: vec![] }, list_int()),
        )]);
        let b = body(vec![stmt(IrStmtKind::Expr {
            expr: iff(then, unit_block(vec![]), Ty::Unit),
        })]);
        let mir = lower_body(&b, "main").expect("lowers");
        assert!(mir.ops.iter().any(|o| matches!(o, Op::Alloc { .. })), "arm-local alloc");
        assert!(mir.ops.iter().any(|o| matches!(o, Op::Drop { .. })), "arm-local drop");
        assert_eq!(verify_ownership(&mir), Ok(()), "arm balanced by construction");
    }

    #[test]
    fn scalar_if_tail_linearizes_arms_and_const_merges() {
        let b = ir_expr(
            IrExprKind::Block {
                stmts: vec![],
                expr: Some(Box::new(iff(
                    ir_expr(IrExprKind::LitInt { value: 1 }, Ty::Int),
                    ir_expr(IrExprKind::LitInt { value: 2 }, Ty::Int),
                    Ty::Int,
                ))),
            },
            Ty::Int,
        );
        let mir = lower_body(&b, "f").expect("scalar if tail lowers");
        assert!(matches!(mir.ops.last(), Some(Op::Const { .. })), "merged scalar result is a Const");
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn heap_result_if_outside_executable_subset_is_walled_not_an_empty_opaque() {
        use almide_lang::intern::sym;
        let then = ir_expr(
            IrExprKind::Call {
                target: CallTarget::Named { name: sym("make") },
                args: vec![],
                type_args: vec![],
            },
            list_int(),
        );
        let els = ir_expr(IrExprKind::List { elements: vec![] }, list_int());
        let b = ir_expr(
            IrExprKind::Block { stmts: vec![], expr: Some(Box::new(iff(then, els, list_int()))) },
            list_int(),
        );
        match lower_body(&b, "f") {
            Err(LowerError::Unsupported(_)) => {}
            other => panic!("expected an explicit heap-result-if reject, got: {other:?}"),
        }
    }

    #[test]
    fn heap_result_if_bound_to_a_var_is_memory_safe_after_desugar() {
        let then = ir_expr(IrExprKind::List { elements: vec![] }, list_int());
        let els = ir_expr(IrExprKind::List { elements: vec![] }, list_int());
        let b = body(vec![bind(0, list_int(), iff(then, els, list_int()))]);
        let mir = lower_body(&b, "main").expect("the desugared form lowers memory-safely");
        let allocs = mir.ops.iter().filter(|o| matches!(o, Op::Alloc { .. })).count();
        let drops = mir.ops.iter().filter(|o| matches!(o, Op::Drop { .. })).count();
        assert_eq!(allocs, drops, "every per-arm alloc is dropped within its arm: {:?}", mir.ops);
        assert_eq!(verify_ownership(&mir), Ok(()), "no double-free, no leak");
    }

    fn faithful_cond() -> IrExpr {
        ir_expr(IrExprKind::LitBool { value: true }, Ty::Bool)
    }
    fn iff_faithful(then: IrExpr, els: IrExpr, ty: Ty) -> IrExpr {
        ir_expr(
            IrExprKind::If {
                cond: Box::new(faithful_cond()),
                then: Box::new(then),
                else_: Box::new(els),
            },
            ty,
        )
    }
    fn lit_str(s: &str) -> IrExpr {
        ir_expr(IrExprKind::LitStr { value: s.into() }, Ty::String)
    }
    fn bind_stmt(var: VarId, ty: Ty, value: IrExpr) -> IrStmt {
        IrStmt {
            kind: IrStmtKind::Bind { var, mutability: almide_ir::Mutability::Let, ty, value },
            span: None,
        }
    }

    #[test]
    fn let_bound_heap_result_if_lowers_via_tail_duplication_and_is_balanced() {
        let then = lit_str("A");
        let els = lit_str("B");
        let prn = stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: almide_lang::intern::sym("println") },
                    args: vec![ir_expr(IrExprKind::Var { id: VarId(0) }, Ty::String)],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        });
        let b = body(vec![bind(0, Ty::String, iff_faithful(then, els, Ty::String)), prn]);
        let mir = lower_body(&b, "main").expect("the faithful let-bound heap-result if lowers");
        assert!(
            mir.ops.iter().any(|o| matches!(o, Op::IfThen { .. })),
            "executes via an IfThen marker (only the taken arm runs): {:?}",
            mir.ops
        );
        assert_eq!(
            mir.ops.iter().filter(|o| matches!(o, Op::Alloc { .. })).count(),
            2,
            "one String alloc per arm (no merged-dst): {:?}",
            mir.ops
        );
        assert_eq!(
            verify_ownership(&mir),
            Ok(()),
            "each arm independently allocs + drops its own s — no double-free, no leak"
        );
    }

    #[test]
    fn let_bound_heap_result_if_with_a_continuation_use_lowers() {
        let then = lit_str("A");
        let els = lit_str("B");
        let concat = ir_expr(
            IrExprKind::BinOp {
                op: almide_ir::BinOp::ConcatStr,
                left: Box::new(ir_expr(IrExprKind::Var { id: VarId(0) }, Ty::String)),
                right: Box::new(lit_str("!")),
            },
            Ty::String,
        );
        let prn = stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: almide_lang::intern::sym("println") },
                    args: vec![ir_expr(IrExprKind::Var { id: VarId(1) }, Ty::String)],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        });
        let b = body(vec![
            bind(0, Ty::String, iff_faithful(then, els, Ty::String)),
            bind(1, Ty::String, concat),
            prn,
        ]);
        let mir = lower_body(&b, "main").expect("the continuation-using let-bound if lowers");
        assert!(mir.ops.iter().any(|o| matches!(o, Op::IfThen { .. })));
        assert_eq!(
            verify_ownership(&mir),
            Ok(()),
            "the duplicated continuation (let t = s + \"!\") is per-arm balanced"
        );
    }

    #[test]
    fn let_bound_heap_result_if_scalar_continuation_returns_value() {
        let then = lit_str("A");
        let els = lit_str("BB");
        let len_call = ir_expr(
            IrExprKind::Call {
                target: CallTarget::Module {
                    module: almide_lang::intern::sym("string"),
                    func: almide_lang::intern::sym("len"),
                    def_id: None,
                },
                args: vec![ir_expr(IrExprKind::Var { id: VarId(0) }, Ty::String)],
                type_args: vec![],
            },
            Ty::Int,
        );
        let b = ir_expr(
            IrExprKind::Block {
                stmts: vec![bind(0, Ty::String, iff_faithful(then, els, Ty::String))],
                expr: Some(Box::new(len_call)),
            },
            Ty::Int,
        );
        let mir = lower_body(&b, "f").expect("the scalar-continuation let-bound if lowers");
        assert!(mir.ops.iter().any(|o| matches!(o, Op::IfThen { .. })));
        assert_eq!(verify_ownership(&mir), Ok(()), "each arm's String drops within the arm");
    }

    #[test]
    fn let_bound_heap_result_match_lowers_via_tail_duplication() {
        let arm0 = almide_ir::IrMatchArm {
            pattern: IrPattern::Literal { expr: ir_expr(IrExprKind::LitInt { value: 0 }, Ty::Int) },
            guard: None,
            body: lit_str("zero"),
        };
        let arm_default = almide_ir::IrMatchArm {
            pattern: IrPattern::Wildcard,
            guard: None,
            body: lit_str("other"),
        };
        let subject = ir_expr(IrExprKind::LitInt { value: 0 }, Ty::Int);
        let m = ir_expr(
            IrExprKind::Match { subject: Box::new(subject), arms: vec![arm0, arm_default] },
            Ty::String,
        );
        let prn = stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: almide_lang::intern::sym("println") },
                    args: vec![ir_expr(IrExprKind::Var { id: VarId(0) }, Ty::String)],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        });
        let b = body(vec![bind(0, Ty::String, m), prn]);
        let mir = lower_body(&b, "main").expect("the let-bound heap-result match lowers");
        assert!(mir.ops.iter().any(|o| matches!(o, Op::IfThen { .. })));
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn nested_let_bound_branch_continuation_bounded_duplication() {
        let println_s = |v: u32| {
            stmt(IrStmtKind::Expr {
                expr: ir_expr(
                    IrExprKind::Call {
                        target: CallTarget::Named { name: almide_lang::intern::sym("println") },
                        args: vec![ir_expr(IrExprKind::Var { id: VarId(v) }, Ty::String)],
                        type_args: vec![],
                    },
                    Ty::Unit,
                ),
            })
        };
        let mk = || iff_faithful(lit_str("A"), lit_str("B"), Ty::String);
        let b = body(vec![bind(0, Ty::String, mk()), bind(1, Ty::String, mk()), println_s(0)]);
        let mir = lower_body(&b, "main").expect("the bounded 2-if continuation now lowers");
        assert_eq!(
            verify_ownership(&mir),
            Ok(()),
            "each leaf's s+t allocs are dropped exactly once: {:?}",
            mir.ops
        );

        let b4 = body(vec![
            bind(0, Ty::String, mk()),
            bind(1, Ty::String, mk()),
            bind(2, Ty::String, mk()),
            bind(3, Ty::String, mk()),
            println_s(0),
        ]);
        let mir4 = lower_body(&b4, "main").expect("a 4-chain duplicates boundedly and lowers");
        assert_eq!(verify_ownership(&mir4), Ok(()), "all 16 leaves balanced");
        let b20 = body(
            (0..20)
                .map(|i| bind(i, Ty::String, mk()))
                .chain([println_s(0)])
                .collect::<Vec<_>>(),
        );
        let mir20 = lower_body(&b20, "main").expect("a 20-chain lowers through the join");
        let ifs = mir20.ops.iter().filter(|o| matches!(o, Op::IfThen { .. })).count();
        assert_eq!(ifs, 20, "one merge per bind — the continuation is not duplicated");
        assert_eq!(verify_ownership(&mir20), Ok(()), "every merge dropped exactly once");
    }

    #[test]
    fn branch_arm_heap_reassign_ssa_merges_by_value() {
        let then = unit_block(vec![stmt(IrStmtKind::Assign {
            var: VarId(0),
            value: ir_expr(IrExprKind::List { elements: vec![] }, list_int()),
        })]);
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            stmt(IrStmtKind::Expr { expr: iff(then, unit_block(vec![]), Ty::Unit) }),
        ]);
        let mir = lower_body(&b, "main").expect("the arm reassign SSA-merges, not walled");
        let allocs = mir.ops.iter().filter(|o| matches!(o, Op::Alloc { .. })).count();
        assert_eq!(
            allocs, 2,
            "both the pre-branch alloc AND the arm's new value are real: {:?}",
            mir.ops
        );
        assert_eq!(verify_ownership(&mir), Ok(()), "every path drop-balanced — no UAF, no leak");
    }

    #[test]
    fn read_counts_see_a_shadow_rebind_as_its_own_last_reader() {
        let a0 = VarId(0);
        let a1 = VarId(1);
        let a0_ref = || ir_expr(IrExprKind::Var { id: a0 }, Ty::String);
        let value = iff_faithful(
            ir_expr(
                IrExprKind::BinOp {
                    op: almide_ir::BinOp::ConcatStr,
                    left: Box::new(a0_ref()),
                    right: Box::new(lit_str("x")),
                },
                Ty::String,
            ),
            a0_ref(),
            Ty::String,
        );
        let body = ir_expr(
            IrExprKind::Block {
                stmts: vec![
                    bind_stmt(a0, Ty::String, lit_str("")),
                    bind_stmt(a1, Ty::String, value.clone()),
                ],
                expr: Some(Box::new(ir_expr(IrExprKind::Var { id: a1 }, Ty::String))),
            },
            Ty::String,
        );
        let counts = collect_var_read_counts(&body);
        assert_eq!(counts.get(&a0).copied().unwrap_or(0), 2);
        assert_eq!(collect_var_read_counts(&value).get(&a0).copied().unwrap_or(0), 2, "both reads are inside the bind value");
    }

    #[test]
    fn read_counts_expose_a_non_shadow_binder_that_is_read_later() {
        let b = VarId(0);
        let j = VarId(1);
        let b_ref = || ir_expr(IrExprKind::Var { id: b }, Ty::String);
        let value = iff_faithful(lit_str("A"), b_ref(), Ty::String);
        let body = ir_expr(
            IrExprKind::Block {
                stmts: vec![
                    bind_stmt(b, Ty::String, lit_str("")),
                    bind_stmt(j, Ty::String, value.clone()),
                ],
                expr: Some(Box::new(b_ref())),
            },
            Ty::String,
        );
        let counts = collect_var_read_counts(&body);
        assert_eq!(counts.get(&b).copied().unwrap_or(0), 2);
        assert_eq!(collect_var_read_counts(&value).get(&b).copied().unwrap_or(0), 1);
        assert_ne!(
            counts.get(&b).copied().unwrap_or(0),
            collect_var_read_counts(&value).get(&b).copied().unwrap_or(0),
            "the gate must decline: a later read of the else-arm var survives this bind"
        );
    }

    #[test]
    fn read_counts_see_a_read_in_a_loop_of_an_outer_var_as_repeated() {
        let (s, t, w) = (VarId(0), VarId(1), VarId(2));
        let var = |id| ir_expr(IrExprKind::Var { id }, Ty::String);
        let value = iff_faithful(var(s), var(t), Ty::String);
        let lp = IrExprKind::While { cond: Box::new(faithful_cond()), body: vec![bind_stmt(w, Ty::String, value.clone())] };
        let body = ir_expr(
            IrExprKind::Block {
                stmts: vec![
                    bind_stmt(s, Ty::String, lit_str("")),
                    bind_stmt(t, Ty::String, lit_str("")),
                    IrStmt { kind: IrStmtKind::Expr { expr: ir_expr(lp, Ty::Unit) }, span: None },
                ],
                expr: None,
            },
            Ty::Unit,
        );
        let counts = collect_var_read_counts(&body);
        assert_ne!(
            counts.get(&t).copied().unwrap_or(0),
            collect_var_read_counts(&value).get(&t).copied().unwrap_or(0),
            "the gate must decline: the next iteration reads the else-arm var again"
        );
    }
