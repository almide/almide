
    #[test]
    fn literal_call_arg_materializes_and_drops() {
        use almide_lang::intern::sym;
        let call = ir_expr(
            IrExprKind::Call {
                target: CallTarget::Named { name: sym("f") },
                args: vec![ir_expr(IrExprKind::LitStr { value: "hello".into() }, Ty::String)],
                type_args: vec![],
            },
            Ty::Unit,
        );
        let b = body(vec![stmt(IrStmtKind::Expr { expr: call })]);
        let mir = lower_body(&b, "main").expect("literal call arg lowers");
        assert!(
            mir.ops.iter().any(|o| matches!(o, Op::Alloc { .. })),
            "the literal is materialized via Alloc: {:?}",
            mir.ops
        );
        assert!(mir.ops.iter().any(|o| matches!(o, Op::CallFn { name, .. } if name == "f")));
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn elided_calls_in_an_opaque_value_emit_cert_neutral_effect_markers() {
        use almide_lang::intern::sym;
        let named = |n: &str, args: Vec<IrExpr>| {
            ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: sym(n) },
                    args,
                    type_args: vec![],
                },
                list_int(),
            )
        };
        let rt = IrExprKind::RuntimeCall {
            symbol: sym("__rt"),
            args: vec![named("helper", vec![]), named("other", vec![])],
        };
        let b = body(vec![bind(0, list_int(), ir_expr(rt, list_int()))]);
        let mir = lower_body(&b, "main").expect("lowers");

        let markers: Vec<&str> = mir
            .ops
            .iter()
            .filter_map(|o| match o {
                Op::CallFn { dst: None, name, args, result: None } if args.is_empty() => {
                    Some(name.as_str())
                }
                _ => None,
            })
            .collect();
        assert_eq!(markers, vec!["helper", "other"], "one marker per elided call");

        assert_eq!(verify_ownership(&mir), Ok(()));
        let cert = crate::certificate::ownership_certificate(&mir);
        assert_eq!(cert.matches('i').count(), 1, "only the list Alloc is a +1, not the markers");
        let nw = crate::certificate::name_witness(&mir);
        assert!(nw.used.iter().all(|u| nw.defined.contains(u)), "no dangling MIR reference");

        let fn_ty = Ty::Fn { is_effect: false, params: vec![], ret: Box::new(Ty::Int) };
        let ho = body(vec![bind(
            1,
            list_int(),
            ir_expr(
                IrExprKind::RuntimeCall {
                    symbol: sym("__rt"),
                    args: vec![named(
                        "apply",
                        vec![ir_expr(IrExprKind::Var { id: VarId(2) }, fn_ty)],
                    )],
                },
                list_int(),
            ),
        )]);
        let mir2 = lower_body(&ho, "main").expect("lowers");
        assert!(
            !mir2.ops.iter().any(|o| matches!(o, Op::CallFn { dst: None, .. })),
            "a higher-order call is not recorded as a marker"
        );
    }

    #[test]
    fn range_bind_materializes_list_range() {
        let range = IrExprKind::Range {
            start: Box::new(ir_expr(IrExprKind::LitInt { value: 0 }, Ty::Int)),
            end: Box::new(ir_expr(IrExprKind::LitInt { value: 3 }, Ty::Int)),
            inclusive: false,
        };
        let b = body(vec![bind(0, list_int(), ir_expr(range, list_int()))]);
        let mir = lower_body(&b, "main").expect("lowers");
        assert!(
            mir.ops.iter().any(|o| matches!(o, Op::CallFn { dst: Some(_), name, .. } if name == "list.range")),
            "a scalar-bound Range bind must materialize via list.range"
        );
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn range_bind_used_only_as_a_for_in_head_does_not_materialize() {
        let range = IrExprKind::Range {
            start: Box::new(ir_expr(IrExprKind::LitInt { value: 0 }, Ty::Int)),
            end: Box::new(ir_expr(IrExprKind::LitInt { value: 3 }, Ty::Int)),
            inclusive: false,
        };
        let loop_expr = ir_expr(
            IrExprKind::ForIn {
                var: VarId(1),
                var_tuple: None,
                iterable: Box::new(ir_expr(IrExprKind::Var { id: VarId(0) }, list_int())),
                body: vec![],
            },
            Ty::Unit,
        );
        let b = body(vec![
            bind(0, list_int(), ir_expr(range, list_int())),
            stmt(IrStmtKind::Expr { expr: loop_expr }),
        ]);
        let mir = lower_body(&b, "main").expect("lowers");
        assert!(
            !mir.ops.iter().any(|o| matches!(o, Op::CallFn { name, .. } if name == "list.range")),
            "a head-only Range bind must NOT materialize — it takes the counting loop"
        );
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn range_bind_with_call_bounds_executes_them() {
        use almide_lang::intern::sym;
        let named = |n: &str| {
            ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: sym(n) },
                    args: vec![],
                    type_args: vec![],
                },
                Ty::Int,
            )
        };
        let range = IrExprKind::Range {
            start: Box::new(named("f")),
            end: Box::new(named("g")),
            inclusive: false,
        };
        let b = body(vec![bind(0, list_int(), ir_expr(range, list_int()))]);
        let mir = lower_body(&b, "main").expect("lowers");
        for callee in ["f", "g", "list.range"] {
            assert!(
                mir.ops.iter().any(|o| matches!(o, Op::CallFn { dst: Some(_), name, .. } if name == callee)),
                "expected a real {callee} call in the materialized range bind"
            );
        }
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    fn bool_var() -> IrExpr {
        ir_expr(IrExprKind::Var { id: VarId(5) }, Ty::Bool)
    }
    fn unit_block(stmts: Vec<IrStmt>) -> IrExpr {
        ir_expr(IrExprKind::Block { stmts, expr: None }, Ty::Unit)
    }
    fn iff(then: IrExpr, els: IrExpr, ty: Ty) -> IrExpr {
        ir_expr(
            IrExprKind::If { cond: Box::new(bool_var()), then: Box::new(then), else_: Box::new(els) },
            ty,
        )
    }

    #[test]
    fn for_in_heap_element_aliases_container_per_iteration() {
        use almide_lang::intern::sym;
        let prn_s = stmt(IrStmtKind::Expr {
            expr: ir_expr(
                IrExprKind::Call {
                    target: CallTarget::Named { name: sym("println") },
                    args: vec![ir_expr(IrExprKind::Var { id: VarId(1) }, Ty::String)],
                    type_args: vec![],
                },
                Ty::Unit,
            ),
        });
        let forin = ir_expr(
            IrExprKind::ForIn {
                var: VarId(1),
                var_tuple: None,
                iterable: Box::new(ir_expr(IrExprKind::Var { id: VarId(0) }, list_int())),
                body: vec![prn_s],
            },
            Ty::Unit,
        );
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            stmt(IrStmtKind::Expr { expr: forin }),
        ]);
        let mir = lower_body(&b, "main").expect("for-in lowers");
        assert!(
            mir.ops.iter().any(|o| matches!(o, Op::Dup { src: ValueId(0), .. })),
            "loop var aliases the container: {:?}",
            mir.ops
        );
        assert_eq!(verify_ownership(&mir), Ok(()), "per-iteration frame balanced");
    }

    #[test]
    fn computed_effect_call_is_deferred_and_tainted() {
        let g_ref = ir_expr(IrExprKind::Var { id: VarId(0) }, Ty::Unit);
        let computed = ir_expr(
            IrExprKind::Call {
                target: CallTarget::Computed { callee: Box::new(g_ref) },
                args: vec![],
                type_args: vec![],
            },
            Ty::Unit,
        );
        let b = body(vec![stmt(IrStmtKind::Expr { expr: computed })]);
        let mir = lower_body(&b, "main").expect("a Computed effect call is deferred, not walled");
        assert!(
            !mir.ops.iter().any(|o| matches!(o, Op::CallFn { .. } | Op::Call { .. })),
            "the computed call is elided (no marker): {:?}",
            mir.ops
        );
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn heap_bind_from_block_lowers() {
        let blk = ir_expr(
            IrExprKind::Block {
                stmts: vec![bind(1, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int()))],
                expr: Some(Box::new(ir_expr(IrExprKind::Var { id: VarId(1) }, list_int()))),
            },
            list_int(),
        );
        let b = body(vec![bind(0, list_int(), blk)]);
        let mir = lower_body(&b, "main").expect("heap bind from a block lowers");
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn map_insert_is_a_functional_rebind() {
        let mi = stmt(IrStmtKind::MapInsert {
            target: VarId(0),
            key: ir_expr(IrExprKind::LitStr { value: "b".into() }, Ty::String),
            value: ir_expr(IrExprKind::LitInt { value: 2 }, Ty::Int),
        });
        let b = body(vec![
            bind(0, list_int(), ir_expr(IrExprKind::List { elements: vec![] }, list_int())),
            mi,
        ]);
        let mir = lower_body(&b, "main").expect("map insert lowers");
        assert!(
            mir.ops.iter().any(|o| matches!(o, Op::CallFn { name, .. } if name.starts_with("map.set"))),
            "map insert rebinds through map.set: {:?}",
            mir.ops
        );
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn nested_tuple_destructure_recurses() {
        let inner_pat = IrPattern::Tuple {
            elements: vec![
                IrPattern::Bind { var: VarId(1), ty: Ty::Int },
                IrPattern::Bind { var: VarId(2), ty: Ty::String },
            ],
        };
        let pat = IrPattern::Tuple {
            elements: vec![IrPattern::Bind { var: VarId(0), ty: Ty::Int }, inner_pat],
        };
        let inner_val = ir_expr(
            IrExprKind::Tuple {
                elements: vec![
                    ir_expr(IrExprKind::LitInt { value: 2 }, Ty::Int),
                    ir_expr(IrExprKind::LitStr { value: "x".into() }, Ty::String),
                ],
            },
            Ty::Unit,
        );
        let val = ir_expr(
            IrExprKind::Tuple {
                elements: vec![ir_expr(IrExprKind::LitInt { value: 1 }, Ty::Int), inner_val],
            },
            Ty::Unit,
        );
        let b = body(vec![stmt(IrStmtKind::BindDestructure { pattern: pat, value: val })]);
        let mir = lower_body(&b, "main").expect("nested tuple destructure lowers");
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn scalar_global_reference_is_a_const() {
        use almide_lang::intern::sym;
        let mut globals = HashMap::new();
        globals.insert(VarId(7), Ty::Int);
        let call = ir_expr(
            IrExprKind::Call {
                target: CallTarget::Named { name: sym("f") },
                args: vec![ir_expr(IrExprKind::Var { id: VarId(7) }, Ty::Int)],
                type_args: vec![],
            },
            Ty::Unit,
        );
        let b = body(vec![stmt(IrStmtKind::Expr { expr: call })]);
        let mir = lower_body_with_globals(&b, "main", globals).expect("scalar global ref admitted");
        assert!(
            mir.ops.iter().any(|o| matches!(o, Op::Const { .. })),
            "scalar global is a Const: {:?}",
            mir.ops
        );
    }

    #[test]
    fn heap_global_reference_is_walled_not_an_empty_opaque() {
        use almide_lang::intern::sym;
        let mut globals = HashMap::new();
        globals.insert(VarId(8), list_int());
        let call = ir_expr(
            IrExprKind::Call {
                target: CallTarget::Named { name: sym("f") },
                args: vec![ir_expr(IrExprKind::Var { id: VarId(8) }, list_int())],
                type_args: vec![],
            },
            Ty::Unit,
        );
        let b = body(vec![stmt(IrStmtKind::Expr { expr: call })]);
        match lower_body_with_globals(&b, "main", globals) {
            Err(LowerError::Unsupported(_)) => {}
            other => panic!("expected an explicit heap-global reject, got: {other:?}"),
        }
    }

    #[test]
    fn unbound_non_global_var_still_walls() {
        use almide_lang::intern::sym;
        let call = ir_expr(
            IrExprKind::Call {
                target: CallTarget::Named { name: sym("f") },
                args: vec![ir_expr(IrExprKind::Var { id: VarId(99) }, Ty::Int)],
                type_args: vec![],
            },
            Ty::Unit,
        );
        let b = body(vec![stmt(IrStmtKind::Expr { expr: call })]);
        match lower_body_with_globals(&b, "main", HashMap::new()) {
            Err(LowerError::Unsupported(m)) => assert!(m.contains("unbound var"), "got: {m}"),
            other => panic!("expected an unbound-var wall (a real gap), got {other:?}"),
        }
    }

    #[test]
    fn while_with_scalar_counter_reassign_lowers() {
        let inc = stmt(IrStmtKind::Assign {
            var: VarId(0),
            value: ir_expr(IrExprKind::LitInt { value: 5 }, Ty::Int),
        });
        let w = ir_expr(
            IrExprKind::While { cond: Box::new(bool_var()), body: vec![inc] },
            Ty::Unit,
        );
        let b = body(vec![
            bind(0, Ty::Int, ir_expr(IrExprKind::LitInt { value: 0 }, Ty::Int)),
            stmt(IrStmtKind::Expr { expr: w }),
        ]);
        let mir = lower_body(&b, "main").expect("while with scalar reassign lowers");
        assert_eq!(verify_ownership(&mir), Ok(()));
    }

    #[test]
    fn scalar_frame_break_walls() {
        let w = ir_expr(
            IrExprKind::While {
                cond: Box::new(bool_var()),
                body: vec![stmt(IrStmtKind::Expr { expr: ir_expr(IrExprKind::Break, Ty::Unit) })],
            },
            Ty::Unit,
        );
        let b = body(vec![stmt(IrStmtKind::Expr { expr: w })]);
        match lower_body(&b, "main") {
            Err(LowerError::Unsupported(r)) => assert!(r.contains("break/continue"), "got: {r}"),
            other => panic!("expected a break/continue wall, got {other:?}"),
        }
    }

    #[test]
    fn build_variant_layouts_registers_tags_fields_and_slot_count() {
        use almide_lang::intern::sym;
        let f = |name: &str, ty: Ty| IrFieldDecl {
            name: sym(name),
            ty,
            default: None,
            alias: None,
            attrs: vec![],
        };
        let decl = IrTypeDecl {
            name: "Shape".into(),
            kind: IrTypeDeclKind::Variant {
                cases: vec![
                    IrVariantDecl {
                        name: "Circle".into(),
                        kind: IrVariantKind::Tuple { fields: vec![Ty::Float] },
                    },
                    IrVariantDecl {
                        name: "Rect".into(),
                        kind: IrVariantKind::Record {
                            fields: vec![f("w", Ty::Float), f("h", Ty::Float)],
                        },
                    },
                    IrVariantDecl { name: "Dot".into(), kind: IrVariantKind::Unit },
                ],
                is_generic: false,
                boxed_args: HashSet::new(),
                boxed_record_fields: HashSet::new(),
            },
            deriving: None,
            generics: None,
            visibility: IrVisibility::Public,
            doc: None,
            blank_lines_before: 0,
        };

        let vl = build_variant_layouts(&[decl]);
        let layout = vl.by_type.get("Shape").expect("Shape registered");

        assert_eq!(layout.slot_count, 3);
        assert!(layout.generics.is_empty());
        assert_eq!(layout.cases.len(), 3);

        assert_eq!(layout.cases[0].ctor.as_str(), "Circle");
        assert_eq!(layout.cases[0].tag, 0);
        assert_eq!(layout.cases[0].fields.len(), 1);
        assert_eq!(layout.cases[0].fields[0].0.as_str(), "_0");
        assert_eq!(layout.cases[0].fields[0].1, Ty::Float);

        assert_eq!(layout.cases[1].ctor.as_str(), "Rect");
        assert_eq!(layout.cases[1].tag, 1);
        let rect_names: Vec<&str> =
            layout.cases[1].fields.iter().map(|(n, _)| n.as_str()).collect();
        assert_eq!(rect_names, ["w", "h"]);

        assert_eq!(layout.cases[2].ctor.as_str(), "Dot");
        assert_eq!(layout.cases[2].tag, 2);
        assert!(layout.cases[2].fields.is_empty());

        for ctor in ["Circle", "Rect", "Dot"] {
            assert_eq!(vl.ctor_to_type.get(ctor).map(String::as_str), Some("Shape"));
        }

        let (ty_name, _layout, case) = vl.lookup_ctor("Rect").expect("Rect resolves");
        assert_eq!(ty_name, "Shape");
        assert_eq!(case.tag, 1);
        assert!(vl.lookup_ctor("Nope").is_none());
    }

