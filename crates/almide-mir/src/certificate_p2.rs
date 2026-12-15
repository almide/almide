
    #[test]
    fn name_witness_total_for_wellformed_mirs() {
        for seed in 0u64..500 {
            let f = gen_wellformed(seed);
            let w = name_witness(&f);
            for u in &w.used {
                assert!(
                    w.defined.contains(u),
                    "seed {seed}: used {u:?} is not defined (dangling)\nops: {:?}",
                    f.ops
                );
            }
        }
    }

    #[test]
    fn cap_witness_derives_used_from_runtime_calls() {
        let print = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(ValueId(0))] , result: None },
            Op::Drop { v: ValueId(0) },
        ]);
        assert_eq!(cap_witness(&print).used, vec![Capability::Stdout]);

        let pure = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Opaque },
            Op::MakeUnique { v: ValueId(0) },
            Op::Call {
                dst: None,
                func: RtFn::ListSet,
                args: vec![CallArg::Handle(ValueId(0)), CallArg::Imm(0), CallArg::Imm(1)],
            result: None },
            Op::Drop { v: ValueId(0) },
        ]);
        assert!(cap_witness(&pure).used.is_empty());
    }

    #[test]
    fn call_indirect_conservatively_taints_every_capability() {
        let closure_caller = func(vec![
            Op::ConstInt { dst: ValueId(0), value: 0 },
            Op::CallIndirect { dst: None, table_idx: ValueId(0), args: vec![], result: None },
        ]);
        let w = cap_witness(&closure_caller);
        assert_eq!(w.used, vec![Capability::Stdout], "a CallIndirect must witness Stdout used");
        assert!(
            !w.used.iter().all(|c| w.allowed.contains(c)),
            "a closure caller with no declared caps must NOT be silently caps-verified"
        );
    }

    #[test]
    fn call_indirect_through_a_pure_funcref_folds_no_caps() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut pure_lambda = func(vec![Op::ConstInt { dst: ValueId(0), value: 1 }]);
        pure_lambda.name = "pure_lambda".into();
        let mut main = func(vec![
            Op::FuncRef { dst: ValueId(0), name: "pure_lambda".into() },
            Op::CallIndirect { dst: None, table_idx: ValueId(0), args: vec![], result: None },
        ]);
        main.name = "main".into();
        assert!(
            cap_witness(&main).used.is_empty(),
            "a CallIndirect to a known pure lambda must not conservatively taint"
        );
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [pure_lambda, main.clone()] {
            program.insert(f.name.clone(), f);
        }
        let mut seen = BTreeSet::new();
        assert!(
            reachable_caps("main", &program, &mut seen).is_empty(),
            "a pure-lambda closure reaches no capability"
        );
    }

    #[test]
    fn call_indirect_through_a_printing_funcref_still_reaches_stdout() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut printing_lambda = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call {
                dst: None,
                func: RtFn::PrintStr,
                args: vec![CallArg::Handle(ValueId(0))],
                result: None,
            },
            Op::Drop { v: ValueId(0) },
        ]);
        printing_lambda.name = "printing_lambda".into();
        let mut main = func(vec![
            Op::FuncRef { dst: ValueId(0), name: "printing_lambda".into() },
            Op::CallIndirect { dst: None, table_idx: ValueId(0), args: vec![], result: None },
        ]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [printing_lambda, main.clone()] {
            program.insert(f.name.clone(), f);
        }
        let mut seen = BTreeSet::new();
        assert!(
            reachable_caps("main", &program, &mut seen).contains(&Capability::Stdout),
            "a printing closure must still surface Stdout transitively (no accept-but-unsafe)"
        );
        assert_eq!(
            transitive_cap_witness_string(&main, &program),
            "|0",
            "rejected: declares no caps but reaches Stdout through the lambda"
        );
    }

    #[test]
    fn func_ref_alone_accounts_the_lambda_caps_without_a_call_indirect() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut printing = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call {
                dst: None,
                func: RtFn::PrintStr,
                args: vec![CallArg::Handle(ValueId(0))],
                result: None,
            },
            Op::Drop { v: ValueId(0) },
        ]);
        printing.name = "printing".into();
        let mut main = func(vec![Op::FuncRef { dst: ValueId(0), name: "printing".into() }]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [printing, main.clone()] {
            program.insert(f.name.clone(), f);
        }
        let mut seen = BTreeSet::new();
        assert!(
            reachable_caps("main", &program, &mut seen).contains(&Capability::Stdout),
            "creating a closure to a printing lambda must account its Stdout even without a call"
        );
    }

    #[test]
    fn cap_witness_string_matches_the_coq_parser_format() {
        let mut declared = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(ValueId(0))] , result: None },
            Op::Drop { v: ValueId(0) },
        ]);
        declared.declared_caps = vec![Capability::Stdout];
        assert_eq!(cap_witness_string(&declared), "0|0");

        let mut undeclared = declared.clone();
        undeclared.declared_caps = vec![];
        assert_eq!(cap_witness_string(&undeclared), "|0");
    }

    #[test]
    fn program_cap_graph_witness_emits_the_call_graph_for_check_prog_cert() {
        use std::collections::BTreeMap;
        let no = |_: &str| false;
        let mut helper = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(ValueId(0))], result: None },
            Op::Drop { v: ValueId(0) },
        ]);
        helper.name = "helper".into();
        helper.declared_caps = vec![Capability::Stdout];
        let mut main = func(vec![Op::CallFn { dst: None, name: "helper".into(), args: vec![], result: None }]);
        main.name = "main".into();
        main.declared_caps = vec![Capability::Stdout];
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [helper, main] { program.insert(f.name.clone(), f); }
        assert_eq!(program_cap_graph_witness(&program, &no, &no), "0|0|;0||0;1000000|1000000|");

        let mut m2 = func(vec![Op::CallFn { dst: None, name: "ext".into(), args: vec![], result: None }]);
        m2.name = "main".into();
        m2.declared_caps = vec![Capability::Stdout];
        let mut prog2: BTreeMap<String, MirFunction> = BTreeMap::new();
        prog2.insert("main".into(), m2);
        assert_eq!(program_cap_graph_witness(&prog2, &no, &no), "0||1;1000000|1000000|");
    }

    #[test]
    fn reachable_caps_folds_transitively_and_survives_cycles() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut beep = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(ValueId(0))] , result: None },
            Op::Drop { v: ValueId(0) },
        ]);
        beep.name = "beep".into();
        let mut main = func(vec![Op::CallFn { dst: None, name: "beep".into(), args: vec![] , result: None }]);
        main.name = "main".into();
        let mut looper = func(vec![Op::CallFn { dst: None, name: "main".into(), args: vec![] , result: None }]);
        looper.name = "loop".into();
        main.ops.push(Op::CallFn { dst: None, name: "loop".into(), args: vec![] , result: None });

        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [beep, main.clone(), looper] {
            program.insert(f.name.clone(), f);
        }
        let mut seen = BTreeSet::new();
        let reach = reachable_caps("main", &program, &mut seen);
        assert!(reach.contains(&Capability::Stdout));
        assert_eq!(transitive_cap_witness_string(&main, &program), "|0");
    }

    fn param_fn(name: &str, ops: Vec<Op>, ret: Option<ValueId>) -> MirFunction {
        MirFunction {
            name: name.into(),
            params: vec![MirParam { value: ValueId(0), repr: heap() }],
            ops,
            ret,
            ..Default::default()
        }
    }

    #[test]
    fn borrow_only_param_has_no_ownership_event() {
        let f = param_fn("borrow_only", vec![Op::Borrow { v: ValueId(0) }], None);
        assert_eq!(ownership_certificate(&f), "");
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn returning_a_borrowed_param_directly_is_rejected() {
        let f = param_fn("return_param", vec![], Some(ValueId(0)));
        assert_eq!(ownership_certificate(&f), "m\n");
        assert!(verify_ownership(&f).is_err());
    }

    #[test]
    fn acquiring_then_returning_a_param_balances() {
        let f = param_fn(
            "acquire_return",
            vec![Op::Dup { dst: ValueId(1), src: ValueId(0) }],
            Some(ValueId(1)),
        );
        assert_eq!(ownership_certificate(&f), "am\n");
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn releasing_a_borrowed_param_is_rejected() {
        let f = param_fn("drop_borrow", vec![Op::Drop { v: ValueId(0) }], None);
        assert_eq!(ownership_certificate(&f), "d\n");
        assert!(verify_ownership(&f).is_err());
    }

    #[test]
    fn passing_a_borrowed_param_to_a_call_is_accepted() {
        let f = param_fn(
            "forward",
            vec![Op::CallFn {
                dst: None,
                name: "g".into(),
                args: vec![CallArg::Handle(ValueId(0))],
                result: None,
            }],
            None,
        );
        assert_eq!(ownership_certificate(&f), "");
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn transitive_capability_through_callfn_is_caught() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut beep = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(ValueId(0))], result: None },
            Op::Drop { v: ValueId(0) },
        ]);
        beep.name = "beep".into();
        let mut main = func(vec![Op::CallFn { dst: None, name: "beep".into(), args: vec![], result: None }]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [beep, main] {
            program.insert(f.name.clone(), f);
        }
        let none_free = |_: &str| false;
        let not_elided = |_: &str| false;
        let mut v = BTreeSet::new();
        assert!(reaches_capability_or_unknown("main", &program, &none_free, &not_elided, &mut v));
    }

    #[test]
    fn an_elided_call_taints_the_function_and_its_callers() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut helper = func(vec![Op::Const { dst: ValueId(0) }]);
        helper.name = "helper".into();
        let mut main = func(vec![Op::CallFn { dst: None, name: "helper".into(), args: vec![], result: None }]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [helper, main] {
            program.insert(f.name.clone(), f);
        }
        let none_free = |_: &str| false;
        let elided_helper = |n: &str| n == "helper";
        let mut v = BTreeSet::new();
        assert!(reaches_capability_or_unknown("main", &program, &none_free, &elided_helper, &mut v));
        let not_elided = |_: &str| false;
        let mut v2 = BTreeSet::new();
        assert!(!reaches_capability_or_unknown("main", &program, &none_free, &not_elided, &mut v2));
    }

    #[test]
    fn unknown_callee_is_conservatively_tainted_unless_freed_by_policy() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut f = func(vec![Op::CallFn { dst: None, name: "helper".into(), args: vec![], result: None }]);
        f.name = "f".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        program.insert("f".to_string(), f);
        let none_free = |_: &str| false;
        let not_elided = |_: &str| false;
        let mut v1 = BTreeSet::new();
        assert!(reaches_capability_or_unknown("f", &program, &none_free, &not_elided, &mut v1));
        let helper_free = |n: &str| n == "helper";
        let mut v2 = BTreeSet::new();
        assert!(!reaches_capability_or_unknown("f", &program, &helper_free, &not_elided, &mut v2));
    }

    #[test]
    fn pure_chain_and_cycle_are_effect_free() {
        use std::collections::{BTreeMap, BTreeSet};
        let mut a = func(vec![Op::CallFn { dst: None, name: "b".into(), args: vec![], result: None }]);
        a.name = "a".into();
        let mut b = func(vec![Op::CallFn { dst: None, name: "a".into(), args: vec![], result: None }]);
        b.name = "b".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for x in [a, b] {
            program.insert(x.name.clone(), x);
        }
        let none_free = |_: &str| false;
        let not_elided = |_: &str| false;
        let mut v = BTreeSet::new();
        assert!(!reaches_capability_or_unknown("a", &program, &none_free, &not_elided, &mut v));
    }

    #[test]
    fn reachable_caps_returns_the_set_or_taints() {
        use std::collections::{BTreeMap, BTreeSet};
        let none_free = |_: &str| false;
        let not_elided = |_: &str| false;
        let mut beep = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(ValueId(0))], result: None },
            Op::Drop { v: ValueId(0) },
        ]);
        beep.name = "beep".into();
        let mut main = func(vec![Op::CallFn { dst: None, name: "beep".into(), args: vec![], result: None }]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [beep, main] {
            program.insert(f.name.clone(), f);
        }
        let mut v = BTreeSet::new();
        assert_eq!(
            reachable_caps_or_tainted("main", &program, &none_free, &not_elided, &mut v),
            Some(vec![Capability::Stdout])
        );
        let mut f = func(vec![Op::CallFn { dst: None, name: "x".into(), args: vec![], result: None }]);
        f.name = "f".into();
        let mut p2: BTreeMap<String, MirFunction> = BTreeMap::new();
        p2.insert("f".to_string(), f);
        let mut v2 = BTreeSet::new();
        assert_eq!(reachable_caps_or_tainted("f", &p2, &none_free, &not_elided, &mut v2), None);
        let elided = |n: &str| n == "f";
        let mut v3 = BTreeSet::new();
        assert_eq!(reachable_caps_or_tainted("f", &p2, &none_free, &elided, &mut v3), None);
    }

    #[test]
    fn tainted_fold_follows_funcref_edges_to_a_lifted_lambda() {
        use std::collections::{BTreeMap, BTreeSet};
        let none_free = |_: &str| false;
        let not_elided = |_: &str| false;
        let mut printing_lambda = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Str("hi".into()) },
            Op::Call {
                dst: None,
                func: RtFn::PrintStr,
                args: vec![CallArg::Handle(ValueId(0))],
                result: None,
            },
            Op::Drop { v: ValueId(0) },
        ]);
        printing_lambda.name = "printing_lambda".into();
        let mut main = func(vec![Op::FuncRef { dst: ValueId(0), name: "printing_lambda".into() }]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [printing_lambda, main] {
            program.insert(f.name.clone(), f);
        }
        let mut v = BTreeSet::new();
        assert_eq!(
            reachable_caps_or_tainted("main", &program, &none_free, &not_elided, &mut v),
            Some(vec![Capability::Stdout]),
            "a main holding a printing lifted lambda must reach Stdout in the harness fold"
        );
        let mut pure_lambda = func(vec![Op::ConstInt { dst: ValueId(0), value: 1 }]);
        pure_lambda.name = "pure_lambda".into();
        let mut main2 = func(vec![Op::FuncRef { dst: ValueId(0), name: "pure_lambda".into() }]);
        main2.name = "main".into();
        let mut p2: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [pure_lambda, main2] {
            p2.insert(f.name.clone(), f);
        }
        let mut v2 = BTreeSet::new();
        assert_eq!(
            reachable_caps_or_tainted("main", &p2, &none_free, &not_elided, &mut v2),
            Some(Vec::new()),
            "a main holding a pure lifted lambda reaches no capability"
        );
    }

    #[test]
    fn every_plus_one_event_is_backed_by_a_real_op() {
        fn backed(f: &MirFunction) -> bool {
            let cert = ownership_certificate(f);
            let i = cert.chars().filter(|c| *c == 'i').count();
            let a = cert.chars().filter(|c| *c == 'a').count();
            let allocs = f
                .ops
                .iter()
                .filter(|o| matches!(o, Op::Alloc { .. } | Op::ListLit { .. }))
                .count();
            let heap_results = f
                .ops
                .iter()
                .filter(|o| match o {
                    Op::Call { dst: Some(_), result: Some(r), .. }
                    | Op::CallFn { dst: Some(_), result: Some(r), .. } => r.is_heap(),
                    _ => false,
                })
                .count();
            let dups = f.ops.iter().filter(|o| matches!(o, Op::Dup { .. })).count();
            if i != allocs + heap_results {
                return false;
            }
            a == dups
        }
        for seed in 0u64..500 {
            let f = gen_wellformed(seed);
            assert!(backed(&f), "seed {seed} has an unbacked +1\nops: {:?}", f.ops);
        }
        assert!(backed(&param_fn("b", vec![Op::Borrow { v: ValueId(0) }], None)));
        assert!(backed(&param_fn(
            "ar",
            vec![Op::Dup { dst: ValueId(1), src: ValueId(0) }],
            Some(ValueId(1)),
        )));
    }

    #[test]
    fn manifest_caps_refine_the_effect_bound_and_never_grant_a_pure_fn() {
        let allow = |s: &[&str]| s.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        assert_eq!(manifest_caps(&allow(&["IO"])), vec![Capability::Stdin, Capability::Stdout]);
        assert_eq!(manifest_caps(&allow(&["FS"])), vec![Capability::FsRead, Capability::FsWrite]);
        assert_eq!(manifest_caps(&allow(&["FS.read"])), vec![Capability::FsRead]);
        assert_eq!(manifest_caps(&allow(&["Rand", "Net"])), vec![Capability::Entropy, Capability::Net]);
        assert_eq!(manifest_caps(&allow(&["Rand", "Fan"])), vec![Capability::Entropy]);
        assert_eq!(manifest_caps(&allow(&["Env"])), vec![Capability::CliArgs]);
        assert_eq!(manifest_caps(&allow(&["Env.write"])), vec![Capability::CliArgs]);
        assert_eq!(manifest_caps(&allow(&["IO.stderr"])), vec![Capability::Stdout]);
        assert_eq!(manifest_caps(&allow(&["Proc"])), vec![Capability::Process]);

        let mut eff = func(vec![]);
        eff.declared_caps = vec![Capability::Stdout, Capability::Entropy];
        apply_manifest_caps(&mut eff, &allow(&["Rand"]));
        assert_eq!(eff.declared_caps, vec![Capability::Entropy]);

        let mut pure = func(vec![]);
        apply_manifest_caps(&mut pure, &allow(&["IO"]));
        assert!(pure.declared_caps.is_empty());
    }

    #[test]
    fn call_modes_witness_matches_the_coq_parser_format() {
        use std::collections::BTreeMap;
        let no = |_: &str| false;
        let use_it = param_fn("use_it", vec![Op::Borrow { v: ValueId(0) }], None);
        let mut main = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Opaque },
            Op::CallFn {
                dst: None,
                name: "use_it".into(),
                args: vec![CallArg::Handle(ValueId(0))],
                result: None,
            },
            Op::Drop { v: ValueId(0) },
        ]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [main.clone(), use_it] {
            program.insert(f.name.clone(), f);
        }
        assert_eq!(call_modes_witness(&program, &no), ";0|1 0");

        let mut m2 = main;
        m2.ops[1] = Op::CallFn {
            dst: None,
            name: "list.len".into(),
            args: vec![CallArg::Handle(ValueId(0))],
            result: None,
        };
        let mut prog2: BTreeMap<String, MirFunction> = BTreeMap::new();
        prog2.insert(m2.name.clone(), m2);
        assert_eq!(call_modes_witness(&prog2, &no), "|1 0");
        assert_eq!(call_modes_witness(&prog2, &|n: &str| n.contains('.')), "|");
    }

    #[test]
    fn an_unserved_callee_is_rejected_whatever_its_spelling() {
        use std::collections::BTreeMap;
        let site = |callee: &str| {
            let mut main = func(vec![
                Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Opaque },
                Op::CallFn { dst: None, name: callee.into(), args: vec![CallArg::Handle(ValueId(0))], result: None },
                Op::Drop { v: ValueId(0) },
            ]);
            main.name = "main".into();
            let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
            program.insert(main.name.clone(), main);
            call_modes_witness(&program, &render_served_callee)
        };
        assert_eq!(site("__unknown_helper_4828"), "|1 0");
        assert_eq!(site("zq_mod_4828.f"), "|1 0");
        let served = crate::lower::registry_sig::registered_call_names()[0];
        assert_eq!(site(served), "|", "{served} is served by the self-host registry");
    }

    #[test]
    fn branch_grouping_accepts_agreement_and_rejects_cross_arm_compensation() {
        let (x, y, z, c) = (ValueId(0), ValueId(1), ValueId(2), ValueId(3));
        let agree = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Dup { dst: y, src: x },
            Op::Else { val: None },
            Op::Dup { dst: z, src: x },
            Op::EndIf { val: None },
            Op::Drop { v: x },
            Op::Drop { v: y },
        ]);
        assert_eq!(ownership_certificate(&agree), "i{a|a}d\nbd\n");
        assert!(verify_ownership(&agree).is_err());
        let m = ValueId(4);
        let merged = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: Some(m) },
            Op::Dup { dst: y, src: x },
            Op::Else { val: Some(y) },
            Op::Dup { dst: z, src: x },
            Op::EndIf { val: Some(z) },
            Op::Drop { v: x },
            Op::Drop { v: m },
        ]);
        assert!(cert_all_balanced(&ownership_certificate(&merged)));
        assert_eq!(verify_ownership(&merged), Ok(()));
        let released = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: y, src: x },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Drop { v: y },
            Op::Else { val: None },
            Op::Drop { v: y },
            Op::EndIf { val: None },
            Op::Drop { v: x },
        ]);
        assert_eq!(ownership_certificate(&released), "ia{d|d}d\n");
        assert_eq!(verify_ownership(&released), Ok(()));

        let cross = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Dup { dst: y, src: x },
            Op::Else { val: None },
            Op::Drop { v: x },
            Op::EndIf { val: None },
            Op::Drop { v: x },
        ]);
        assert_eq!(ownership_certificate(&cross), "i{a|d}d\n");
        let errs = verify_ownership(&cross).unwrap_err();
        assert!(
            errs.iter().any(|v| v.kind == crate::ViolationKind::BranchDisagreement),
            "expected a BranchDisagreement, got {errs:?}"
        );

        let flat = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Dup { dst: y, src: x },
            Op::Drop { v: y },
            Op::Else { val: None },
            Op::Dup { dst: z, src: x },
            Op::Drop { v: z },
            Op::EndIf { val: None },
            Op::Drop { v: x },
        ]);
        assert_eq!(ownership_certificate(&flat), "iadadd\n");
        assert_eq!(verify_ownership(&flat), Ok(()));
    }

    #[test]
    fn make_unique_is_a_liveness_guarded_borrow_event() {
        let a = ValueId(0);
        let live = func(vec![
            Op::Alloc { dst: a, repr: heap(), init: Init::Opaque },
            Op::MakeUnique { v: a },
            Op::Drop { v: a },
        ]);
        assert_eq!(ownership_certificate(&live), "ibd\n");
        assert_eq!(verify_ownership(&live), Ok(()));

        let uaf = func(vec![
            Op::Alloc { dst: a, repr: heap(), init: Init::Opaque },
            Op::Drop { v: a },
            Op::MakeUnique { v: a },
        ]);
        assert_eq!(ownership_certificate(&uaf), "idb\n");
        assert!(verify_ownership(&uaf).is_err());
        assert!(!cert_all_balanced(&ownership_certificate(&uaf)));
    }

    #[test]
    fn call_indirect_witness_expands_the_possible_callee_set() {
        use std::collections::BTreeMap;
        let no = |_: &str| false;
        let mut lam = func(vec![]);
        lam.name = "lam".into();
        lam.params = vec![MirParam {
            value: ValueId(9),
            repr: Repr::Scalar { width: crate::ScalarWidth::Double },
        }];
        let mut main = func(vec![
            Op::FuncRef { dst: ValueId(1), name: "lam".into() },
            Op::CallIndirect {
                dst: None,
                table_idx: ValueId(1),
                args: vec![CallArg::Imm(5)],
                result: None,
            },
        ]);
        main.name = "main".into();
        let mut program: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [lam.clone(), main] {
            program.insert(f.name.clone(), f);
        }
        assert_eq!(call_modes_witness(&program, &no), ";|0");

        let mut main2 = func(vec![
            Op::Alloc { dst: ValueId(0), repr: heap(), init: Init::Opaque },
            Op::FuncRef { dst: ValueId(1), name: "lam".into() },
            Op::CallIndirect {
                dst: None,
                table_idx: ValueId(1),
                args: vec![CallArg::Handle(ValueId(0))],
                result: None,
            },
            Op::Drop { v: ValueId(0) },
        ]);
        main2.name = "main".into();
        let mut prog2: BTreeMap<String, MirFunction> = BTreeMap::new();
        for f in [lam, main2] {
            prog2.insert(f.name.clone(), f);
        }
        assert_eq!(call_modes_witness(&prog2, &no), ";|2 0");
    }

    #[test]
    fn return_divergence_certifies_and_verifies() {
        let (x, c, y) = (ValueId(0), ValueId(1), ValueId(2));
        let mut ret_scalar = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Drop { v: x },
            Op::Return { val: Some(c) },
            Op::Else { val: None },
            Op::EndIf { val: None },
            Op::Drop { v: x },
        ]);
        ret_scalar.ret = Some(c);
        assert_eq!(ownership_certificate(&ret_scalar), "i{dx|}d\n");
        assert_eq!(verify_ownership(&ret_scalar), Ok(()));
        assert!(crate::mir_wellformed::check_return_terminal(&ret_scalar).is_ok());

        let mut ret_heap = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Return { val: Some(x) },
            Op::Else { val: None },
            Op::EndIf { val: None },
            Op::Dup { dst: y, src: x },
            Op::Drop { v: x },
        ]);
        ret_heap.ret = Some(y);
        assert_eq!(ownership_certificate(&ret_heap), "i{mx|}adm\n");
        assert_eq!(verify_ownership(&ret_heap), Ok(()));

        let mut leaky = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Return { val: Some(c) },
            Op::Else { val: None },
            Op::EndIf { val: None },
            Op::Drop { v: x },
        ]);
        leaky.ret = Some(c);
        assert_eq!(ownership_certificate(&leaky), "i{x|}d\n");
        let errs = verify_ownership(&leaky).unwrap_err();
        fn leak_at_return_of(v: &crate::Violation, x: crate::ValueId) -> bool {
            if v.kind != crate::ViolationKind::Leak {
                return false;
            }
            if v.op_index != 3 {
                return false;
            }
            v.value == x
        }
        assert!(
            errs.iter().any(|v| leak_at_return_of(v, x)),
            "expected a Leak at the Return, got {errs:?}"
        );

        let mut borrowed_ret = func(vec![
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Return { val: Some(x) },
            Op::Else { val: None },
            Op::EndIf { val: None },
        ]);
        borrowed_ret.params = vec![MirParam { value: x, repr: heap() }];
        borrowed_ret.ret = Some(x);
        let errs = verify_ownership(&borrowed_ret).unwrap_err();
        assert!(
            errs.iter().any(|v| v.kind == crate::ViolationKind::UseAfterMove),
            "expected the borrowed-return UseAfterMove, got {errs:?}"
        );
    }

    #[test]
    fn return_terminal_discipline_rejects_malformed_shapes() {
        let (x, c) = (ValueId(0), ValueId(1));
        let trailing = func(vec![
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Return { val: None },
            Op::Const { dst: x },
            Op::EndIf { val: None },
        ]);
        assert!(crate::mir_wellformed::check_return_terminal(&trailing).is_err());

        let toplevel = func(vec![Op::Const { dst: c }, Op::Return { val: None }]);
        assert!(crate::mir_wellformed::check_return_terminal(&toplevel).is_err());

        let both = func(vec![
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Return { val: None },
            Op::Else { val: None },
            Op::Return { val: None },
            Op::EndIf { val: None },
        ]);
        assert!(crate::mir_wellformed::check_return_terminal(&both).is_err());

        let mut mismatched = func(vec![
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Return { val: None },
            Op::Else { val: None },
            Op::EndIf { val: None },
        ]);
        mismatched.ret = Some(c);
        assert!(crate::mir_wellformed::check_return_terminal(&mismatched).is_err());
    }
