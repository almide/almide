    fn wbl_use(var: u32) -> IrStmt {
        stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: almide_lang::intern::sym("use") },
                    args: vec![ir_expr(IrExprKind::Var { id: VarId(var) }, list_int())],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        })
    }

    fn wbl_one(n: i64) -> IrExpr {
        ir_expr(
            IrExprKind::List { elements: vec![ir_expr(IrExprKind::LitInt { value: n }, Ty::Int)] },
            list_int(),
        )
    }

    fn wbl_assign(var: u32, value: IrExpr) -> IrStmt {
        stmt(IrStmtKind::Assign { var: VarId(var), value })
    }

    fn wbl_while(body_stmts: Vec<IrStmt>) -> IrStmt {
        stmt(IrStmtKind::Expr {
            expr: ir_expr(IrExprKind::While { cond: Box::new(bool_var()), body: body_stmts }, Ty::Unit),
        })
    }

    fn wbl_expect_accumulator_wall(b: &IrExpr, what: &str) {
        match lower_body(b, "main") {
            Err(LowerError::Unsupported(r)) => assert!(r.contains("heap-accumulator"), "{what}: got {r}"),
            other => panic!("{what}: expected a heap-accumulator wall, got {other:?}"),
        }
    }

    #[test]
    fn while_body_bound_heap_var_reassign_is_seen_by_later_statements() {
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            wbl_while(vec![
                bind(1, list_int(), wbl_one(1)),
                wbl_assign(1, wbl_one(2)),
                wbl_use(1),
            ]),
        ]);
        let mir = lower_body(&b, "main").expect("a body-bound heap var reassigned in the body lowers");
        assert_eq!(verify_ownership(&mir), Ok(()), "{:?}", mir.ops);
        let allocs: Vec<ValueId> = mir
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => Some(*dst),
                _ => None,
            })
            .collect();
        assert_eq!(allocs.len(), 3, "outer, old and new body values: {:?}", mir.ops);
        let used: Vec<&crate::CallArg> = mir
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::CallFn { name, args, .. } if name == "use" => args.first(),
                _ => None,
            })
            .collect();
        assert_eq!(used, vec![&crate::CallArg::Handle(allocs[2])], "the use reads the reassigned value: {:?}", mir.ops);
        for v in &allocs[1..] {
            assert_eq!(
                mir.ops.iter().filter(|o| matches!(o, Op::Drop { v: d } if d == v)).count(),
                1,
                "{v:?} is released exactly once: {:?}",
                mir.ops
            );
        }
    }

    #[test]
    fn while_outer_heap_accumulator_stays_walled_next_to_a_body_local() {
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            wbl_while(vec![
                bind(1, list_int(), wbl_one(1)),
                wbl_assign(1, wbl_one(2)),
                wbl_assign(0, wbl_one(3)),
            ]),
        ]);
        wbl_expect_accumulator_wall(&b, "outer accumulator beside a body local");
    }

    #[test]
    fn while_accumulator_assigned_before_a_same_id_body_bind_stays_walled() {
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            wbl_while(vec![
                wbl_assign(0, wbl_one(1)),
                bind(0, list_int(), wbl_one(2)),
                wbl_assign(0, wbl_one(3)),
            ]),
        ]);
        wbl_expect_accumulator_wall(&b, "assign to the outer var before the body rebinds its id");
    }

    #[test]
    fn while_body_local_reassigned_in_a_nested_arm_or_loop_stays_walled() {
        let in_arm = body(vec![wbl_while(vec![
            bind(1, list_int(), wbl_one(1)),
            stmt(IrStmtKind::Expr {
                expr: iff(unit_block(vec![wbl_assign(1, wbl_one(2))]), unit_block(vec![]), Ty::Unit),
            }),
        ])]);
        wbl_expect_accumulator_wall(&in_arm, "body local reassigned in a branch arm");
        let in_inner_loop = body(vec![wbl_while(vec![
            bind(1, list_int(), wbl_one(1)),
            wbl_while(vec![wbl_assign(1, wbl_one(2))]),
        ])]);
        wbl_expect_accumulator_wall(&in_inner_loop, "body local reassigned in an inner loop");
    }

    fn wbl_push(var: u32, n: i64) -> IrStmt {
        stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Module {
                        module: almide_lang::intern::sym("list"),
                        func: almide_lang::intern::sym("push"),
                        def_id: None,
                    },
                    args: vec![
                        ir_expr(IrExprKind::Var { id: VarId(var) }, list_int()),
                        ir_expr(IrExprKind::LitInt { value: n }, Ty::Int),
                    ],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        })
    }

    #[test]
    fn while_push_into_an_outer_list_walls_instead_of_dropping_the_accumulation() {
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            wbl_while(vec![wbl_push(0, 1)]),
            wbl_use(0),
        ]);
        wbl_expect_accumulator_wall(&b, "list.push into an outer list");
        let shadowed = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            wbl_while(vec![
                bind(1, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
                wbl_push(1, 1),
                wbl_push(0, 2),
            ]),
        ]);
        wbl_expect_accumulator_wall(&shadowed, "list.push into an outer list beside a body-local push");
    }

    #[test]
    fn while_push_into_a_body_local_list_lowers_with_the_push() {
        let b = body(vec![wbl_while(vec![
            bind(1, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            wbl_push(1, 1),
            wbl_use(1),
        ])]);
        let mir = lower_body(&b, "main").expect("a push into a body-local list lowers");
        assert_eq!(verify_ownership(&mir), Ok(()), "{:?}", mir.ops);
        let used: Vec<&crate::CallArg> = mir
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::CallFn { name, args, .. } if name == "use" => args.first(),
                _ => None,
            })
            .collect();
        let first = mir.ops.iter().find_map(|o| match o {
            Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => Some(*dst),
            _ => None,
        });
        assert_eq!(used.len(), 1, "{:?}", mir.ops);
        assert_ne!(Some(used[0]), first.map(crate::CallArg::Handle).as_ref(), "the use reads the pushed list: {:?}", mir.ops);
    }
