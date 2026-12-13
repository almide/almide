struct ReadGen {
    st: u64,
    next: u32,
    ops: Vec<Op>,
    live: Vec<ValueId>,
    obj: std::collections::BTreeMap<ValueId, ValueId>,
    param: Option<ValueId>,
    addrs: Vec<ValueId>,
    children: Vec<ValueId>,
    carriers: Vec<ValueId>,
}

impl ReadGen {
    fn fresh(&mut self) -> ValueId {
        let v = ValueId(self.next);
        self.next += 1;
        v
    }

    fn pick(&mut self, pool: &[ValueId]) -> Option<ValueId> {
        if pool.is_empty() {
            return None;
        }
        Some(pool[(next_rand(&mut self.st) as usize) % pool.len()])
    }

    fn handles(&self) -> Vec<ValueId> {
        self.obj.keys().copied().collect()
    }

    fn call_arg_pool(&self) -> Vec<ValueId> {
        let mut pool = self.handles();
        pool.extend(self.children.iter().copied());
        pool.extend(self.carriers.iter().copied());
        pool
    }

    fn alloc(&mut self) {
        let v = self.fresh();
        self.ops.push(Op::Alloc { dst: v, repr: heap(), init: Init::Opaque });
        self.obj.insert(v, v);
        self.live.push(v);
    }

    fn dup(&mut self) {
        let mut pool = self.live.clone();
        pool.extend(self.param);
        pool.extend(self.children.iter().copied());
        let Some(src) = self.pick(&pool) else { return };
        let v = self.fresh();
        self.ops.push(Op::Dup { dst: v, src });
        let o = self.obj.get(&src).copied().unwrap_or(src);
        self.obj.insert(v, o);
        self.live.push(v);
    }

    fn drop_one(&mut self) {
        if self.live.is_empty() {
            return;
        }
        let i = (next_rand(&mut self.st) as usize) % self.live.len();
        let v = self.live.remove(i);
        self.ops.push(Op::Drop { v });
    }

    fn address(&mut self) {
        let mut pool = self.handles();
        pool.extend(self.children.iter().copied());
        let Some(src) = self.pick(&pool) else { return };
        let (h, k, a) = (self.fresh(), self.fresh(), self.fresh());
        self.ops.push(Op::ConstInt { dst: k, value: 8 });
        if next_rand(&mut self.st) % 3 == 0 {
            self.ops.push(Op::Prim { kind: PrimKind::ElemAddr, dst: Some(a), args: vec![src, k] });
        } else {
            self.ops.push(Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![src] });
            self.ops.push(Op::IntBinOp { dst: a, op: crate::IntOp::Add, a: h, b: k });
            self.carriers.push(h);
        }
        self.addrs.push(a);
    }

    fn deref(&mut self) {
        let mut pool = self.addrs.clone();
        pool.extend(self.handles());
        pool.extend(self.children.iter().copied());
        pool.extend(self.carriers.iter().copied());
        let Some(a) = self.pick(&pool) else { return };
        let d = self.fresh();
        match next_rand(&mut self.st) % 3 {
            0 => {
                self.ops.push(Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args: vec![a] });
                self.children.push(d);
            }
            1 => self.ops.push(Op::Prim { kind: PrimKind::Load { width: 8 }, dst: Some(d), args: vec![a] }),
            _ => {
                self.ops.push(Op::ConstInt { dst: d, value: 1 });
                self.ops.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![a, d] });
            }
        }
    }

    fn call(&mut self) {
        let Some(v) = self.pick(&self.call_arg_pool()) else { return };
        self.ops.push(Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(v)], result: None });
    }

    fn make_unique(&mut self) {
        let Some(v) = self.pick(&self.live.clone()) else { return };
        self.ops.push(Op::MakeUnique { v });
    }

    fn borrow(&mut self) {
        let mut pool = self.live.clone();
        pool.extend(self.children.iter().copied());
        let Some(v) = self.pick(&pool) else { return };
        self.ops.push(Op::Borrow { v });
    }

    fn rebind(&mut self) {
        let slots: Vec<ValueId> = self
            .live
            .iter()
            .copied()
            .filter(|&l| self.obj.get(&l) == Some(&l) && self.obj.iter().all(|(&h, &o)| h == l || o != l))
            .collect();
        let Some(l) = self.pick(&slots) else { return };
        let new = self.fresh();
        self.ops.push(Op::Alloc { dst: new, repr: heap(), init: Init::Opaque });
        self.ops.push(Op::Drop { v: l });
        self.ops.push(Op::SetLocal { local: l, src: new });
    }

    fn step(&mut self) {
        match (next_rand(&mut self.st) >> 33) % 9 {
            0 => self.alloc(),
            1 => self.dup(),
            2 => self.drop_one(),
            3 => self.address(),
            4 => self.deref(),
            5 => self.borrow(),
            6 => self.rebind(),
            7 => self.make_unique(),
            _ => self.call(),
        }
    }
}

fn gen_reads(seed: u64) -> MirFunction {
    let mut st = seed.wrapping_add(7);
    let with_param = next_rand(&mut st) % 4 == 0;
    let mut g = ReadGen {
        st,
        next: 0,
        ops: Vec::new(),
        live: Vec::new(),
        obj: std::collections::BTreeMap::new(),
        param: None,
        addrs: Vec::new(),
        children: Vec::new(),
        carriers: Vec::new(),
    };
    if with_param {
        let p = g.fresh();
        g.param = Some(p);
        g.obj.insert(p, p);
    }
    let steps = 3 + (next_rand(&mut g.st) % 12) as usize;
    for _ in 0..steps {
        g.step();
    }
    if next_rand(&mut g.st) % 4 != 0 {
        for v in std::mem::take(&mut g.live) {
            g.ops.push(Op::Drop { v });
        }
    }
    let params = g.param.map(|p| vec![MirParam { value: p, repr: heap() }]).unwrap_or_default();
    MirFunction { name: "reads".into(), params, ops: g.ops, ..Default::default() }
}

fn whole_rebind_cut(ops: &[Op], mut k: usize) -> usize {
    let is_set = |i: usize| matches!(ops.get(i), Some(Op::SetLocal { .. }));
    if is_set(k + 1) {
        k += 2;
    } else if is_set(k) {
        k += 1;
    }
    k.min(ops.len())
}

fn gen_branch_reads(seed: u64) -> MirFunction {
    let mut f = gen_reads(seed);
    let mut st = seed.wrapping_add(11);
    let n = f.ops.len();
    let mut cuts: Vec<usize> = (0..3).map(|_| whole_rebind_cut(&f.ops, (next_rand(&mut st) as usize) % (n + 1))).collect();
    cuts.sort_unstable();
    let c = ValueId(10_000);
    let mut ops = vec![Op::ConstInt { dst: c, value: 1 }];
    ops.extend_from_slice(&f.ops[..cuts[0]]);
    ops.push(Op::IfThen { cond: c, dst: None });
    ops.extend_from_slice(&f.ops[cuts[0]..cuts[1]]);
    ops.push(Op::Else { val: None });
    ops.extend_from_slice(&f.ops[cuts[1]..cuts[2]]);
    ops.push(Op::EndIf { val: None });
    ops.extend_from_slice(&f.ops[cuts[2]..]);
    f.ops = ops;
    f
}

#[test]
fn certificate_verdict_matches_verify_ownership_around_a_branch() {
    let (mut accepted, mut rejected) = (0, 0);
    for seed in 0u64..4000 {
        let f = gen_branch_reads(seed);
        let cert = ownership_certificate(&f);
        let cert_ok = cert_all_balanced(&cert);
        let verify_ok = verify_ownership(&f).is_ok();
        assert_eq!(
            cert_ok, verify_ok,
            "seed {seed}: certificate says {cert_ok}, verify_ownership says {verify_ok}\ncert: {cert:?}\nops: {:?}",
            f.ops
        );
        if verify_ok {
            accepted += 1;
        } else {
            rejected += 1;
        }
    }
    assert!(accepted > 200 && rejected > 400, "accepted {accepted}, rejected {rejected}");
}

#[test]
fn certificate_verdict_matches_verify_ownership_on_reads() {
    let (mut accepted, mut rejected) = (0, 0);
    for seed in 0u64..4000 {
        let f = gen_reads(seed);
        let cert = ownership_certificate(&f);
        let cert_ok = cert_all_balanced(&cert);
        let verify_ok = verify_ownership(&f).is_ok();
        assert_eq!(
            cert_ok, verify_ok,
            "seed {seed}: certificate says {cert_ok}, verify_ownership says {verify_ok}\ncert: {cert:?}\nops: {:?}",
            f.ops
        );
        if verify_ok {
            accepted += 1;
        } else {
            rejected += 1;
        }
    }
    assert!(accepted > 400 && rejected > 400, "accepted {accepted}, rejected {rejected}");
}

#[test]
fn loaded_child_reads_agree_with_verify_ownership() {
    let (o, h, off, addr, c, d) = (ValueId(0), ValueId(1), ValueId(2), ValueId(3), ValueId(4), ValueId(5));
    let head = || vec![
        Op::Alloc { dst: o, repr: heap(), init: Init::Opaque },
        Op::Prim { kind: PrimKind::Handle, dst: Some(h), args: vec![o] },
        Op::ConstInt { dst: off, value: 12 },
        Op::IntBinOp { dst: addr, op: crate::IntOp::Add, a: h, b: off },
        Op::Prim { kind: PrimKind::LoadHandle, dst: Some(c), args: vec![addr] },
    ];
    let read = || Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(c)], result: None };
    let case = |tail: Vec<Op>| {
        let mut ops = head();
        ops.extend(tail);
        func(ops)
    };
    let raw = case(vec![Op::Drop { v: o }, read()]);
    assert_eq!(ownership_certificate(&raw), "ibdb\n");
    assert!(!cert_all_balanced(&ownership_certificate(&raw)));
    assert!(verify_ownership(&raw).is_err());
    let kept = case(vec![Op::Dup { dst: d, src: c }, Op::Drop { v: o }, read(), Op::Drop { v: d }]);
    assert_eq!(ownership_certificate(&kept), "ibbd\nabd\n");
    assert!(cert_all_balanced(&ownership_certificate(&kept)));
    assert_eq!(verify_ownership(&kept), Ok(()));
    let gone = case(vec![Op::Dup { dst: d, src: c }, Op::Drop { v: d }, Op::Drop { v: o }, read()]);
    assert_eq!(ownership_certificate(&gone), "ibbdb\nad\n");
    assert!(!cert_all_balanced(&ownership_certificate(&gone)));
    assert!(verify_ownership(&gone).is_err());
    let late = case(vec![Op::Drop { v: o }, Op::Dup { dst: d, src: c }, Op::Drop { v: d }]);
    assert_eq!(ownership_certificate(&late), "ibdb\nad\n");
    assert!(!cert_all_balanced(&ownership_certificate(&late)));
    assert!(verify_ownership(&late).is_err());
    assert_eq!(
        ownership_certificate(&gone),
        include_str!("../../../proofs/poisoned-certs/3261-loaded-child-after-parent-free.cert")
    );
}

#[test]
fn a_grandchild_dup_does_not_keep_the_child() {
    let v = ValueId;
    let f = func(vec![
        Op::Alloc { dst: v(0), repr: heap(), init: Init::Opaque },
        Op::Prim { kind: PrimKind::Handle, dst: Some(v(1)), args: vec![v(0)] },
        Op::ConstInt { dst: v(2), value: 12 },
        Op::IntBinOp { dst: v(3), op: crate::IntOp::Add, a: v(1), b: v(2) },
        Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v(4)), args: vec![v(3)] },
        Op::Prim { kind: PrimKind::Handle, dst: Some(v(5)), args: vec![v(4)] },
        Op::IntBinOp { dst: v(6), op: crate::IntOp::Add, a: v(5), b: v(2) },
        Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v(7)), args: vec![v(6)] },
        Op::Dup { dst: v(8), src: v(7) },
        Op::Drop { v: v(0) },
        Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(v(4))], result: None },
        Op::Drop { v: v(8) },
    ]);
    assert_eq!(ownership_certificate(&f), "ibbbdb\nad\n");
    assert!(!cert_all_balanced(&ownership_certificate(&f)));
    assert!(verify_ownership(&f).is_err());
    let mut ok = f.clone();
    ok.ops[10] = Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(v(7))], result: None };
    assert!(cert_all_balanced(&ownership_certificate(&ok)));
    assert_eq!(verify_ownership(&ok), Ok(()));
}

#[test]
fn a_child_carrier_call_arg_is_probed_on_the_child() {
    let v = ValueId;
    let call = Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(v(2))], result: None };
    let head = vec![
        Op::Alloc { dst: v(0), repr: heap(), init: Init::Opaque },
        Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v(1)), args: vec![v(0)] },
        Op::Prim { kind: PrimKind::Handle, dst: Some(v(2)), args: vec![v(1)] },
    ];
    let live = func([head.clone(), vec![call.clone(), Op::Drop { v: v(0) }]].concat());
    assert_eq!(ownership_certificate(&live), "ibbd\n");
    assert_eq!(verify_ownership(&live), Ok(()));
    let freed = func([head, vec![Op::Drop { v: v(0) }, call]].concat());
    assert_eq!(
        ownership_certificate(&freed),
        include_str!("../../../proofs/poisoned-certs/3263-child-carrier-callarg-after-free.cert")
    );
    assert!(!cert_all_balanced(&ownership_certificate(&freed)));
    assert!(verify_ownership(&freed).is_err());
}

#[test]
fn an_elem_addr_child_is_tracked() {
    let v = ValueId;
    let call = Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(v(3))], result: None };
    let load = |list: ValueId| {
        vec![
            Op::ConstInt { dst: v(1), value: 0 },
            Op::Prim { kind: PrimKind::ElemAddr, dst: Some(v(2)), args: vec![list, v(1)] },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v(3)), args: vec![v(2)] },
        ]
    };
    let mut borrowed = func([load(v(0)), vec![call.clone()]].concat());
    borrowed.params = vec![MirParam { value: v(0), repr: heap() }];
    assert!(cert_all_balanced(&ownership_certificate(&borrowed)));
    assert_eq!(verify_ownership(&borrowed), Ok(()));
    let alloc = Op::Alloc { dst: v(0), repr: heap(), init: Init::Opaque };
    let owned = func([vec![alloc.clone()], load(v(0)), vec![call.clone(), Op::Drop { v: v(0) }]].concat());
    assert!(cert_all_balanced(&ownership_certificate(&owned)));
    assert_eq!(verify_ownership(&owned), Ok(()));
    let freed = func([vec![alloc], load(v(0)), vec![Op::Drop { v: v(0) }, call]].concat());
    assert!(!cert_all_balanced(&ownership_certificate(&freed)));
    assert!(verify_ownership(&freed).is_err());
}

#[test]
fn a_handle_from_the_other_arm_is_not_defined() {
    let v = ValueId;
    let (p, c) = (v(0), v(9));
    let f = |else_src: ValueId| {
        let mut f = func(vec![
            Op::ConstInt { dst: c, value: 1 },
            Op::IfThen { cond: c, dst: None },
            Op::Dup { dst: v(1), src: p },
            Op::Drop { v: v(1) },
            Op::Else { val: None },
            Op::Dup { dst: v(2), src: else_src },
            Op::Drop { v: v(2) },
            Op::EndIf { val: None },
        ]);
        f.params = vec![MirParam { value: p, repr: heap() }];
        f
    };
    let cross = f(v(1));
    assert_eq!(
        ownership_certificate(&cross),
        include_str!("../../../proofs/poisoned-certs/3267-cross-arm-handle.cert")
    );
    assert!(!cert_all_balanced(&ownership_certificate(&cross)));
    assert!(verify_ownership(&cross).is_err());
    let own = f(p);
    assert!(cert_all_balanced(&ownership_certificate(&own)));
    assert_eq!(verify_ownership(&own), Ok(()));
}

#[test]
fn a_child_of_a_rebound_slot_dies_with_the_old_block() {
    let v = ValueId;
    let (xs, child, new, kept) = (v(0), v(1), v(2), v(3));
    let read = Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(child)], result: None };
    let f = |keep: bool, in_branch: bool| {
        let mut ops = vec![
            Op::Alloc { dst: xs, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(child), args: vec![xs] },
        ];
        if keep {
            ops.push(Op::Dup { dst: kept, src: child });
        }
        let rebind = vec![
            Op::Alloc { dst: new, repr: heap(), init: Init::Opaque },
            Op::Drop { v: xs },
            Op::SetLocal { local: xs, src: new },
        ];
        if in_branch {
            ops.push(Op::ConstInt { dst: v(9), value: 1 });
            ops.push(Op::IfThen { cond: v(9), dst: None });
            ops.extend(rebind);
            ops.push(Op::Else { val: None });
            ops.push(Op::EndIf { val: None });
        } else {
            ops.extend(rebind);
        }
        ops.push(read.clone());
        if keep {
            ops.push(Op::Drop { v: kept });
        }
        ops.push(Op::Drop { v: xs });
        func(ops)
    };
    for in_branch in [false, true] {
        let gone = f(false, in_branch);
        let cert = ownership_certificate(&gone);
        assert!(!cert_all_balanced(&cert), "in_branch {in_branch}: {cert:?}");
        assert!(verify_ownership(&gone).is_err(), "in_branch {in_branch}");
        let held = f(true, in_branch);
        assert!(cert_all_balanced(&ownership_certificate(&held)), "in_branch {in_branch}: {:?}", ownership_certificate(&held));
        assert_eq!(verify_ownership(&held), Ok(()), "in_branch {in_branch}");
    }
    assert_eq!(
        ownership_certificate(&f(false, false)),
        include_str!("../../../proofs/poisoned-certs/3269-child-after-slot-rebind.cert")
    );
}

#[test]
fn a_global_slot_load_is_a_borrowed_root() {
    let v = ValueId;
    let slot = |dst: u32| Op::ConstInt { dst: v(dst), value: 8192 };
    let load = Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v(1)), args: vec![v(0)] };
    let read = func(vec![slot(0), load.clone(), Op::Dup { dst: v(2), src: v(1) }, Op::Drop { v: v(2) }]);
    assert!(cert_all_balanced(&ownership_certificate(&read)));
    assert_eq!(verify_ownership(&read), Ok(()));
    let call = |h: u32| Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(v(h))], result: None };
    let write = func(vec![
        slot(0),
        load.clone(),
        Op::MakeUnique { v: v(1) },
        slot(2),
        Op::Prim { kind: PrimKind::Handle, dst: Some(v(3)), args: vec![v(1)] },
        Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![v(2), v(3)] },
        call(1),
    ]);
    assert!(cert_all_balanced(&ownership_certificate(&write)));
    assert_eq!(verify_ownership(&write), Ok(()));
    let after_call = func(vec![slot(0), load.clone(), call(9), Op::Dup { dst: v(2), src: v(1) }, Op::Drop { v: v(2) }]);
    assert!(verify_ownership(&after_call).is_err());
    let after_store = func(vec![
        slot(0),
        load,
        slot(2),
        Op::ConstInt { dst: v(3), value: 0 },
        Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![v(2), v(3)] },
        Op::Dup { dst: v(4), src: v(1) },
        Op::Drop { v: v(4) },
    ]);
    assert!(verify_ownership(&after_store).is_err());
}

#[test]
fn a_merge_stored_into_a_container_holds_no_reference() {
    let v = ValueId;
    let arms = |merge: u32| {
        vec![
            Op::ConstInt { dst: v(9), value: 1 },
            Op::IfThen { cond: v(9), dst: Some(v(merge)) },
            Op::Alloc { dst: v(2), repr: heap(), init: Init::Opaque },
            Op::Consume { v: v(2) },
            Op::Else { val: Some(v(2)) },
            Op::Alloc { dst: v(3), repr: heap(), init: Init::Opaque },
            Op::Consume { v: v(3) },
            Op::EndIf { val: Some(v(3)) },
        ]
    };
    let list = Op::Alloc { dst: v(0), repr: heap(), init: Init::Opaque };
    let mut stored = vec![list.clone()];
    stored.extend(arms(4));
    stored.extend([
        Op::Prim { kind: PrimKind::Handle, dst: Some(v(5)), args: vec![v(4)] },
        Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![v(0), v(5)] },
        Op::DropListStr { v: v(0) },
    ]);
    let stored = func(stored);
    assert!(cert_all_balanced(&ownership_certificate(&stored)));
    assert_eq!(verify_ownership(&stored), Ok(()));
    let mut released = vec![list];
    released.extend(arms(4));
    released.extend([Op::Drop { v: v(4) }, Op::Drop { v: v(0) }]);
    let released = func(released);
    assert!(cert_all_balanced(&ownership_certificate(&released)));
    assert_eq!(verify_ownership(&released), Ok(()));
}

#[test]
fn a_slot_rebound_onto_a_pre_branch_payload_balances() {
    let v = ValueId;
    let case = |release_old: bool| {
        let mut ops = vec![
            Op::Alloc { dst: v(0), repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v(1)), args: vec![v(0)] },
            Op::Alloc { dst: v(2), repr: heap(), init: Init::Opaque },
            Op::ConstInt { dst: v(9), value: 1 },
            Op::IfThen { cond: v(9), dst: None },
            Op::Else { val: None },
            Op::Dup { dst: v(3), src: v(1) },
        ];
        if release_old {
            ops.push(Op::DropListStr { v: v(2) });
        }
        ops.extend([
            Op::SetLocal { local: v(2), src: v(3) },
            Op::EndIf { val: None },
            Op::Drop { v: v(2) },
            Op::Drop { v: v(0) },
        ]);
        func(ops)
    };
    let ok = case(true);
    assert!(cert_all_balanced(&ownership_certificate(&ok)), "{}", ownership_certificate(&ok));
    assert_eq!(verify_ownership(&ok), Ok(()));
    let leak = case(false);
    assert!(!cert_all_balanced(&ownership_certificate(&leak)));
    assert!(verify_ownership(&leak).is_err());
}

fn borrowed_slot_loop(precopy: bool) -> MirFunction {
    let v = ValueId;
    let (p, c, n) = (v(0), v(1), v(2));
    let slot = if precopy { v(3) } else { p };
    let mut ops = Vec::new();
    if precopy {
        ops.push(Op::Dup { dst: slot, src: p });
    }
    ops.extend([
        Op::LoopStart,
        Op::ConstInt { dst: c, value: 1 },
        Op::LoopBreakUnless { cond: c },
        Op::Alloc { dst: n, repr: heap(), init: Init::Opaque },
        Op::Drop { v: slot },
        Op::SetLocal { local: slot, src: n },
        Op::LoopEnd,
    ]);
    if precopy {
        ops.push(Op::Drop { v: slot });
    }
    let mut f = func(ops);
    f.params = vec![MirParam { value: p, repr: heap() }];
    f
}

#[test]
fn a_loop_slot_rooted_at_a_borrowed_param_is_not_folded() {
    let bad = borrowed_slot_loop(false);
    assert_eq!(
        ownership_certificate(&bad),
        include_str!("../../../proofs/poisoned-certs/3298-borrowed-param-loop-slot.cert")
    );
    assert!(!cert_all_balanced(&ownership_certificate(&bad)));
    assert!(verify_ownership(&bad).is_err());
    let good = borrowed_slot_loop(true);
    assert!(cert_all_balanced(&ownership_certificate(&good)), "{}", ownership_certificate(&good));
    assert_eq!(verify_ownership(&good), Ok(()));
}

include!("certificate_c_gen_loops.rs");

#[test]
fn a_released_copy_on_write_dup_is_not_read() {
    let v = ValueId;
    let (p, copy, again) = (v(0), v(1), v(2));
    let f = |tail: Vec<Op>| {
        let mut ops = vec![Op::Dup { dst: copy, src: p }, Op::MakeUnique { v: copy }];
        ops.extend(tail);
        let mut f = func(ops);
        f.params = vec![MirParam { value: p, repr: heap() }];
        f
    };
    let read = |h: ValueId| Op::Call { dst: None, func: RtFn::PrintStr, args: vec![CallArg::Handle(h)], result: None };
    let live = f(vec![read(copy), Op::Drop { v: copy }]);
    assert!(cert_all_balanced(&ownership_certificate(&live)), "{:?}", ownership_certificate(&live));
    assert_eq!(verify_ownership(&live), Ok(()));
    let late_read = f(vec![Op::Drop { v: copy }, read(copy)]);
    assert!(!cert_all_balanced(&ownership_certificate(&late_read)), "{:?}", ownership_certificate(&late_read));
    assert!(verify_ownership(&late_read).is_err());
    let late_dup = f(vec![Op::Drop { v: copy }, Op::Dup { dst: again, src: copy }, Op::Consume { v: again }]);
    assert!(!cert_all_balanced(&ownership_certificate(&late_dup)), "{:?}", ownership_certificate(&late_dup));
    assert!(verify_ownership(&late_dup).is_err());
    let param_read = f(vec![Op::Drop { v: copy }, read(p)]);
    assert!(cert_all_balanced(&ownership_certificate(&param_read)), "{:?}", ownership_certificate(&param_read));
    assert_eq!(verify_ownership(&param_read), Ok(()));
    let both = f(vec![
        read(p),
        Op::Drop { v: copy },
        read(copy),
        Op::Dup { dst: again, src: copy },
        Op::Consume { v: again },
    ]);
    assert!(verify_ownership(&both).is_err());
    assert_eq!(
        ownership_certificate(&both),
        include_str!("../../../proofs/poisoned-certs/3321-copy-on-write-dup-read-after-release.cert")
    );
}
