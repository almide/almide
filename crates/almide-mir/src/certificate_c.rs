fn call_modes_witness_sigs(program: &BTreeMap<String, MirFunction>, names: &[&str]) -> Vec<String> {
    names
        .iter()
        .map(|name| {
            program[*name]
                .params
                .iter()
                .filter(|p| p.repr.is_heap())
                .map(|_| MODE_BORROW.to_string())
                .collect::<Vec<_>>()
                .join(" ")
        })
        .collect()
}

fn call_modes_witness_func_table<'p>(
    program: &'p BTreeMap<String, MirFunction>,
    names: &[&str],
) -> (Vec<&'p str>, bool) {
    let mut table_targets: Vec<&str> = Vec::new();
    let mut table_unseeable = false;
    for name in names {
        for op in &program[*name].ops {
            if let Op::FuncRef { name: target, .. } = op {
                if program.contains_key(target.as_str()) {
                    if !table_targets.contains(&target.as_str()) {
                        table_targets.push(target.as_str());
                    }
                } else {
                    table_unseeable = true;
                }
            }
        }
    }
    (table_targets, table_unseeable)
}

fn call_modes_witness_sites(
    program: &BTreeMap<String, MirFunction>,
    names: &[&str],
    index_of: &BTreeMap<&str, usize>,
    unknown: usize,
    is_known_convention: &dyn Fn(&str) -> bool,
    func_table: (&[&str], bool),
) -> Vec<String> {
    let mut sites: Vec<String> = Vec::new();
    for name in names {
        for op in &program[*name].ops {
            match op {
                Op::CallFn { name: callee, args, .. } => {
                    let Some(idx) = direct_callee_index(callee, index_of, unknown, is_known_convention)
                    else {
                        continue;
                    };
                    sites.push(site_row(idx, &borrow_modes(args)));
                }
                Op::CallIndirect { args, .. } => {
                    let actual = borrow_modes(args);
                    let possible = indirect_callee_indices(program, index_of, args, func_table);
                    if possible.is_empty() {
                        sites.push(site_row(unknown, &actual));
                    } else {
                        sites.extend(possible.into_iter().map(|idx| site_row(idx, &actual)));
                    }
                }
                _ => {}
            }
        }
    }
    sites
}

fn site_row(idx: usize, modes: &[String]) -> String {
    let mut site = vec![idx.to_string()];
    site.extend(modes.iter().cloned());
    site.join(" ")
}

fn borrow_modes(args: &[CallArg]) -> Vec<String> {
    args.iter()
        .filter_map(|a| match a {
            CallArg::Handle(_) => Some(MODE_BORROW.to_string()),
            CallArg::Scalar(_) | CallArg::Imm(_) | CallArg::Label(_) => None,
        })
        .collect()
}

fn direct_callee_index(
    callee: &str,
    index_of: &BTreeMap<&str, usize>,
    unknown: usize,
    is_known_convention: &dyn Fn(&str) -> bool,
) -> Option<usize> {
    match index_of.get(callee) {
        Some(&i) => Some(i),
        None if is_known_convention(callee) => None,
        None => Some(unknown),
    }
}

fn indirect_callee_indices(
    program: &BTreeMap<String, MirFunction>,
    index_of: &BTreeMap<&str, usize>,
    args: &[CallArg],
    func_table: (&[&str], bool),
) -> Vec<usize> {
    let (table_targets, table_unseeable) = func_table;
    if table_unseeable {
        return Vec::new();
    }
    table_targets
        .iter()
        .filter(|t| shape_matches(&program[**t], args))
        .filter_map(|t| index_of.get(*t).copied())
        .collect()
}

fn shape_matches(f: &MirFunction, args: &[CallArg]) -> bool {
    if f.params.len() != args.len() {
        return false;
    }
    f.params
        .iter()
        .zip(args)
        .all(|(p, a)| p.repr.is_heap() == matches!(a, CallArg::Handle(_)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        verify_ownership, CallArg, Capability, Init, MirFunction, MirParam, Op, PrimKind, Repr, RtFn,
        ValueId, PLACEHOLDER_LAYOUT,
    };

    fn heap() -> Repr {
        Repr::Ptr { layout: PLACEHOLDER_LAYOUT }
    }
    fn func(ops: Vec<Op>) -> MirFunction {
        MirFunction { name: "f".into(), ops, ..Default::default() }
    }

    #[test]
    fn value_rc_carrier_balance_is_certified() {
        let (o, h) = (ValueId(0), ValueId(1));
        let unbalanced = func(vec![
            Op::Alloc { dst: o, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![o] },
            Op::Prim { kind: PrimKind::RcInc, dst: None, args: vec![h] },
            Op::Drop { v: o },
        ]);
        assert_eq!(ownership_certificate(&unbalanced), "iad\n");
        assert!(verify_ownership(&unbalanced).is_err());

        let balanced = func(vec![
            Op::Alloc { dst: o, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![o] },
            Op::Prim { kind: PrimKind::RcInc, dst: None, args: vec![h] },
            Op::Prim { kind: PrimKind::RcDec, dst: None, args: vec![h] },
            Op::Drop { v: o },
        ]);
        assert_eq!(ownership_certificate(&balanced), "iadd\n");
        assert_eq!(verify_ownership(&balanced), Ok(()));

        let load_fed = func(vec![
            Op::Alloc { dst: o, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(h), args: vec![o] },
            Op::Prim { kind: PrimKind::RcInc, dst: None, args: vec![h] },
            Op::Drop { v: o },
        ]);
        assert_eq!(ownership_certificate(&load_fed), "ibd\n");
        assert_eq!(verify_ownership(&load_fed), Ok(()));
    }

    #[test]
    fn alias_then_drops_is_one_balanced_object() {
        let (a, b) = (ValueId(0), ValueId(1));
        let f = func(vec![
            Op::Alloc { dst: a, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: b, src: a },
            Op::Drop { v: a },
            Op::Drop { v: b },
        ]);
        assert_eq!(ownership_certificate(&f), "iadd\n");
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn two_objects_each_balanced() {
        let (a, b) = (ValueId(0), ValueId(1));
        let f = func(vec![
            Op::Alloc { dst: a, repr: heap(), init: Init::Opaque },
            Op::Alloc { dst: b, repr: heap(), init: Init::Opaque },
            Op::Drop { v: a },
            Op::Drop { v: b },
        ]);
        assert_eq!(ownership_certificate(&f), "id\nid\n");
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn loop_carried_accumulator_folds_to_one_slot_stream() {
        let (acc, new) = (ValueId(0), ValueId(1));
        let mut f = func(vec![
            Op::Alloc { dst: acc, repr: heap(), init: Init::Opaque },
            Op::LoopStart,
            Op::Alloc { dst: new, repr: heap(), init: Init::Opaque },
            Op::Drop { v: acc },
            Op::SetLocal { local: acc, src: new },
            Op::LoopEnd,
        ]);
        f.ret = Some(acc);
        assert_eq!(ownership_certificate(&f), "i(id)m\n");
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn loop_carried_leaky_body_is_rejected() {
        let (acc, new) = (ValueId(0), ValueId(1));
        let mut f = func(vec![
            Op::Alloc { dst: acc, repr: heap(), init: Init::Opaque },
            Op::LoopStart,
            Op::Alloc { dst: new, repr: heap(), init: Init::Opaque },
            Op::SetLocal { local: acc, src: new },
            Op::LoopEnd,
        ]);
        f.ret = Some(acc);
        assert_eq!(ownership_certificate(&f), "i(i)m\n");
        assert!(verify_ownership(&f).is_err());
    }

    #[test]
    fn swap_carried_buffer_folds_dup_feeder_into_the_slot_stream() {
        let (cur, merged, tmp) = (ValueId(0), ValueId(1), ValueId(2));
        let f = func(vec![
            Op::Alloc { dst: cur, repr: heap(), init: Init::Opaque },
            Op::LoopStart,
            Op::Alloc { dst: merged, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: tmp, src: merged },
            Op::Drop { v: cur },
            Op::SetLocal { local: cur, src: tmp },
            Op::Drop { v: merged },
            Op::LoopEnd,
            Op::Drop { v: cur },
        ]);
        assert_eq!(ownership_certificate(&f), "i(ad)d\nid\n");
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn swap_carry_without_drop_old_is_rejected() {
        let (cur, merged, tmp) = (ValueId(0), ValueId(1), ValueId(2));
        let f = func(vec![
            Op::Alloc { dst: cur, repr: heap(), init: Init::Opaque },
            Op::LoopStart,
            Op::Alloc { dst: merged, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: tmp, src: merged },
            Op::SetLocal { local: cur, src: tmp },
            Op::Drop { v: merged },
            Op::LoopEnd,
            Op::Drop { v: cur },
        ]);
        assert_eq!(ownership_certificate(&f), "i(a)d\nid\n");
        assert!(verify_ownership(&f).is_err());
    }

    #[test]
    fn leak_shows_as_unbalanced_object() {
        let a = ValueId(0);
        let f = func(vec![Op::Alloc { dst: a, repr: heap(), init: Init::Opaque }]);
        assert_eq!(ownership_certificate(&f), "i\n");
        assert!(verify_ownership(&f).is_err());
    }

    fn cert_all_balanced(cert: &str) -> bool {
        fn fold(seg: &str, mut rc: i64, owned: bool) -> Option<i64> {
            for c in seg.chars() {
                match c {
                    'a' if owned && rc == 0 => return None,
                    'i' | 'a' => rc += 1,
                    'd' | 'm' => {
                        if rc == 0 {
                            return None;
                        }
                        rc -= 1;
                    }
                    'b' => {
                        if rc == 0 {
                            return None;
                        }
                    }
                    _ => {}
                }
            }
            Some(rc)
        }
        cert.lines().all(|line| {
            let owned = line.starts_with('i');
            let mut rc: i64 = 0;
            let mut rest = line;
            while let Some(open) = rest.find('{') {
                rc = match fold(&rest[..open], rc, owned) {
                    Some(r) => r,
                    None => return false,
                };
                let close = match rest[open..].find('}') {
                    Some(c) => open + c,
                    None => return false,
                };
                let (t, e) = match rest[open + 1..close].split_once('|') {
                    Some(p) => p,
                    None => return false,
                };
                match (fold(t, rc, owned), fold(e, rc, owned)) {
                    (Some(rt), Some(re)) if rt == re => rc = rt,
                    _ => return false,
                }
                rest = &rest[close + 1..];
            }
            match fold(rest, rc, owned) {
                Some(r) => r == 0,
                None => false,
            }
        })
    }

    fn next_rand(state: &mut u64) -> u64 {
        *state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        *state
    }

    fn gen_wellformed(seed: u64) -> MirFunction {
        let mut st = seed.wrapping_add(1);
        let mut live: Vec<ValueId> = Vec::new();
        let mut next: u32 = 0;
        let mut ops: Vec<Op> = Vec::new();
        let steps = 3 + (next_rand(&mut st) % 9) as usize;
        for _ in 0..steps {
            let choice = next_rand(&mut st) % 6;
            match choice {
                0 => {
                    let v = ValueId(next);
                    next += 1;
                    ops.push(Op::Alloc { dst: v, repr: heap(), init: Init::Opaque });
                    live.push(v);
                }
                1 if !live.is_empty() => {
                    let src = live[(next_rand(&mut st) as usize) % live.len()];
                    let v = ValueId(next);
                    next += 1;
                    ops.push(Op::Dup { dst: v, src });
                    live.push(v);
                }
                2 if !live.is_empty() => {
                    let i = (next_rand(&mut st) as usize) % live.len();
                    let v = live.remove(i);
                    ops.push(Op::Drop { v });
                }
                3 if !live.is_empty() => {
                    let v = live[(next_rand(&mut st) as usize) % live.len()];
                    ops.push(Op::Borrow { v });
                }
                4 if !live.is_empty() => {
                    let x = live[(next_rand(&mut st) as usize) % live.len()];
                    let (c, y, z) = (ValueId(next), ValueId(next + 1), ValueId(next + 2));
                    next += 3;
                    ops.push(Op::Const { dst: c });
                    ops.push(Op::IfThen { cond: c, dst: None });
                    ops.push(Op::Dup { dst: y, src: x });
                    ops.push(Op::Else { val: None });
                    ops.push(Op::Dup { dst: z, src: x });
                    ops.push(Op::EndIf { val: None });
                    live.push(y);
                }
                5 if !live.is_empty() && next_rand(&mut st) % 3 == 0 => {
                    let x = live[(next_rand(&mut st) as usize) % live.len()];
                    let (c, y) = (ValueId(next), ValueId(next + 1));
                    next += 2;
                    ops.push(Op::Const { dst: c });
                    ops.push(Op::IfThen { cond: c, dst: None });
                    ops.push(Op::Dup { dst: y, src: x });
                    ops.push(Op::Else { val: None });
                    ops.push(Op::EndIf { val: None });
                }
                _ => {}
            }
        }
        func(ops)
    }

    #[test]
    fn certificate_verdict_matches_verify_ownership() {
        for seed in 0u64..500 {
            let f = gen_wellformed(seed);
            let cert_ok = cert_all_balanced(&ownership_certificate(&f));
            let verify_ok = verify_ownership(&f).is_ok();
            assert_eq!(
                cert_ok, verify_ok,
                "seed {seed}: certificate says {cert_ok}, verify_ownership says {verify_ok}\nops: {:?}",
                f.ops
            );
        }
    }

    #[test]
    fn alias_after_free_is_rejected_by_both() {
        let (a, b) = (ValueId(0), ValueId(1));
        let f = func(vec![
            Op::Alloc { dst: a, repr: heap(), init: Init::Opaque },
            Op::Drop { v: a },
            Op::Dup { dst: b, src: a },
            Op::Consume { v: b },
        ]);
        let cert = ownership_certificate(&f);
        assert_eq!(cert, "idam\n");
        assert!(verify_ownership(&f).is_err());
        assert!(!cert_all_balanced(&cert));
        assert!(cert_all_balanced("amam\n"));
    }

    #[test]
    fn handle_reads_after_free_are_witnessed() {
        let (o, h, off, addr, p) = (ValueId(0), ValueId(1), ValueId(2), ValueId(3), ValueId(4));
        let load = || Op::Prim { kind: PrimKind::LoadHandle, dst: Some(p), args: vec![addr] };
        let mut ops = vec![
            Op::Alloc { dst: o, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![o] },
            Op::ConstInt { dst: off, value: 12 },
            Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off },
            load(),
            Op::Drop { v: o },
        ];
        let live = func(ops.clone());
        assert_eq!(ownership_certificate(&live), "ibd\n");
        assert!(cert_all_balanced(&ownership_certificate(&live)));
        ops.push(load());
        let after_free = func(ops);
        assert_eq!(ownership_certificate(&after_free), "ibdb\n");
        assert!(!cert_all_balanced(&ownership_certificate(&after_free)));

        let call_after_free = func(vec![
            Op::Alloc { dst: o, repr: heap(), init: Init::Opaque },
            Op::Drop { v: o },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(o)], result: None },
        ]);
        assert_eq!(ownership_certificate(&call_after_free), "idb\n");
        assert!(verify_ownership(&call_after_free).is_err());
        assert!(!cert_all_balanced(&ownership_certificate(&call_after_free)));

        let (xs, v, hx, hv) = (ValueId(5), ValueId(6), ValueId(7), ValueId(8));
        let store_move = func(vec![
            Op::Alloc { dst: xs, repr: heap(), init: Init::Opaque },
            Op::Alloc { dst: v, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(hx), args: vec![xs] },
            Op::Consume { v },
            Op::Prim { kind: PrimKind::Handle, dst: Some(hv), args: vec![v] },
            Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![hx, hv] },
            Op::Drop { v: xs },
        ]);
        assert_eq!(ownership_certificate(&store_move), "ibd\nim\n");

        let param = param_fn("pass_param_on", vec![
            Op::Dup { dst: h, src: o },
            Op::Consume { v: h },
            Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(o)], result: None },
        ], None);
        assert_eq!(ownership_certificate(&param), "am\n");
    }

    #[test]
    fn verify_ownership_rejects_a_load_through_a_freed_address() {
        let (o, h, off, addr, p) = (ValueId(0), ValueId(1), ValueId(2), ValueId(3), ValueId(4));
        let load = || Op::Prim { kind: PrimKind::LoadHandle, dst: Some(p), args: vec![addr] };
        let mut ops = vec![
            Op::Alloc { dst: o, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![o] },
            Op::ConstInt { dst: off, value: 12 },
            Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off },
            load(),
            Op::Drop { v: o },
        ];
        assert_eq!(verify_ownership(&func(ops.clone())), Ok(()));
        ops.push(load());
        let errs = verify_ownership(&func(ops)).unwrap_err();
        assert_eq!(errs[0].kind, crate::ViolationKind::UseAfterFree);
        assert_eq!(errs[0].op_index, 6);

        let (xs, idx, e) = (ValueId(0), ValueId(1), ValueId(2));
        let elem = func(vec![
            Op::Alloc { dst: xs, repr: heap(), init: Init::Opaque },
            Op::ConstInt { dst: idx, value: 0 },
            Op::Prim { kind: PrimKind::ElemAddr, dst: Some(e), args: vec![xs, idx] },
            Op::Drop { v: xs },
            Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(ValueId(3)), args: vec![e] },
        ]);
        assert_eq!(ownership_certificate(&elem), "ibdb\n");
        assert!(verify_ownership(&elem).is_err());
    }

    include!("certificate_c_gen.rs");
    include!("certificate_p2.rs");
}
