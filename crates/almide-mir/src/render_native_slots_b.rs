enum BuildStep<'o> {
    Go(bool),
    Store(&'o [ValueId]),
}

fn build_step<'o>(later: &'o Op, b: &ValueId, base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>) -> BuildStep<'o> {
    let rooted = |v: &ValueId, b: ValueId| base_of.get(v).is_some_and(|(r, _)| *r == b);
    match later {
        Op::IfThen { .. } | Op::Else { .. } | Op::EndIf { .. } | Op::LoopStart | Op::LoopEnd | Op::LoopBreakUnless { .. } | Op::Return { .. } => BuildStep::Go(false),
        Op::Prim { kind: PrimKind::Handle, args, .. } if args.first() == Some(b) => BuildStep::Go(true),
        Op::IntBinOp { op: crate::IntOp::Add, a, b: y, .. } if rooted(a, *b) || rooted(y, *b) => BuildStep::Go(true),
        Op::Prim { kind: PrimKind::Store { width: 8 }, args, .. } if args.first().is_some_and(|a| rooted(a, *b)) => {
            BuildStep::Store(args.as_slice())
        }
        other => {
            let mut reads = Vec::new();
            crate::mir_ops::op_reads(other, &mut reads);
            BuildStep::Go(!reads.iter().any(|v| v == b || rooted(v, *b)))
        }
    }
}

pub(super) fn movable_loads(
    func: &MirFunction,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
) -> (BTreeSet<ValueId>, BTreeSet<ValueId>, BTreeSet<ValueId>, BTreeSet<ValueId>) {
    let mut out = BTreeSet::new();
    let mut last = BTreeSet::new();
    let mut first = BTreeSet::new();
    let mut partial = BTreeSet::new();
    let mut since_bind: BTreeSet<(ValueId, usize)> = BTreeSet::new();
    let consts: BTreeMap<ValueId, i64> = func
        .ops
        .iter()
        .filter_map(|o| match o {
            Op::ConstInt { dst, value } => Some((*dst, *value)),
            _ => None,
        })
        .collect();
    let deferred = deferred_ops(func);
    let index = crate::mir_liveness::uses(func);
    let mut rooted_at: BTreeMap<ValueId, Vec<ValueId>> = BTreeMap::new();
    for (v, (r, _)) in base_of {
        rooted_at.entry(*r).or_default().push(*v);
    }
    let mut loops: Vec<usize> = Vec::new();
    let mut def_at: BTreeMap<ValueId, usize> = BTreeMap::new();
    let mut seen: BTreeMap<(ValueId, usize), Vec<ValueId>> = BTreeMap::new();
    for (i, op) in func.ops.iter().enumerate() {
        match op {
            Op::LoopStart => loops.push(i),
            Op::LoopEnd => {
                loops.pop();
            }
            _ => {}
        }
        if let Some(v) = crate::mir_ops::defined_value(op) {
            def_at.entry(v).or_insert(i);
        }
        if let Op::SetLocal { local, .. } = op {
            since_bind.retain(|(b, _)| b != local);
        }
        let Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } = op else { continue };
        let Some(&(b, Some(off))) = args.first().and_then(|a| base_of.get(a)) else { continue };
        let Some(k) = slot_of(Some(off)) else { continue };
        let earlier = seen.entry((b, k)).or_default().clone();
        seen.get_mut(&(b, k)).expect("just inserted").push(*d);
        let first_read = since_bind.insert((b, k));
        let read = SlotRead { func, base_of, consts: &consts, index: &index, rooted_at: &rooted_at, b, k };
        let Some((rebound, end)) = read.scan_end(i, loops.last().copied(), &def_at) else { continue };
        if !rebound && func.ret == Some(b) {
            continue;
        }
        let Some(other_slot) = read.scan((i, end), &earlier) else { continue };
        partial.insert(*d);
        out.insert(*d);
        if !other_slot && !rebound {
            last.insert(*d);
        }
        if first_live(first_read, func, &deferred, i, &earlier) {
            first.insert(*d);
        }
    }
    (out, last, first, partial)
}

struct SlotRead<'a> {
    func: &'a MirFunction,
    base_of: &'a BTreeMap<ValueId, (ValueId, Option<i64>)>,
    consts: &'a BTreeMap<ValueId, i64>,
    index: &'a crate::mir_liveness::UseIndex,
    rooted_at: &'a BTreeMap<ValueId, Vec<ValueId>>,
    b: ValueId,
    k: usize,
}

impl SlotRead<'_> {
    fn rooted(&self, v: &ValueId) -> bool {
        self.base_of.get(v).is_some_and(|(r, _)| *r == self.b)
    }

    fn scan_end(&self, i: usize, innermost_loop: Option<usize>, def_at: &BTreeMap<ValueId, usize>) -> Option<(bool, usize)> {
        let (func, b) = (self.func, self.b);
        let whole = (false, func.ops.len());
        let Some(ls) = innermost_loop else { return Some(whole) };
        let fresh = def_at.get(&b).is_some_and(|d| *d > ls)
            && !crate::mir_liveness::ops_of(&self.index.binds, b).iter().any(|&o| matches!(&func.ops[o], Op::SetLocal { local, .. } if *local == b));
        if fresh {
            return Some(whole);
        }
        rebound_in_block(func, i, b).map(|at| (true, at))
    }

    fn spares_slot(&self, later: &Op) -> bool {
        let (b, k) = (self.b, self.k);
        match later {
            Op::Drop { v } | Op::DropListStr { v } | Op::DropVariant { v, .. } | Op::DropWrapperRec { v, .. } => *v == b,
            Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. } => true,
            Op::ListGetScalar { list, idx, .. } => {
                *list == b && self.consts.get(idx).is_some_and(|x| usize::try_from(*x).is_ok_and(|x| x != k))
            }
            Op::Prim { kind: PrimKind::Handle, args, .. } => args.first() == Some(&b),
            Op::IntBinOp { op: crate::IntOp::Add, a, b: y, .. } => self.rooted(a) || self.rooted(y),
            Op::Prim { kind: PrimKind::Load { .. } | PrimKind::LoadHandle, args, .. } => args.first().is_some_and(|a| {
                self.base_of.get(a).is_some_and(|(r, o)| *r == b && o.is_some() && slot_of(*o).is_some_and(|s| s != k))
            }),
            _ => false,
        }
    }

    fn scan(&self, (i, end): (usize, usize), earlier: &[ValueId]) -> Option<bool> {
        let mut other_slot = false;
        let rooted = self.rooted_at.get(&self.b).into_iter().flatten();
        let touching = std::iter::once(&self.b).chain(rooted).chain(earlier);
        for &at in touching.flat_map(|v| crate::mir_liveness::ops_after(&self.index.readers, *v, i)).filter(|at| **at < end) {
            let later = &self.func.ops[at];
            if self.spares_slot(later) {
                other_slot |= matches!(later, Op::Prim { kind: PrimKind::Load { .. } | PrimKind::LoadHandle, .. });
                continue;
            }
            let mut reads = Vec::new();
            crate::mir_ops::op_reads(later, &mut reads);
            let earlier_live = !crate::render_native_move::bookkeeping(later) && reads.iter().any(|v| earlier.contains(v));
            if earlier_live || reads.iter().any(|v| *v == self.b || self.rooted(v)) {
                return None;
            }
        }
        Some(other_slot)
    }
}

fn deferred_ops(func: &MirFunction) -> BTreeSet<usize> {
    let chains = crate::render_native_interp::chains(func);
    let (scalar_defs, _) = crate::render_native_interp::printed_scalars(func);
    chains.skip.iter().chain(chains.finals.keys()).chain(scalar_defs.iter()).copied().collect()
}

fn first_live(first_read: bool, func: &MirFunction, deferred: &BTreeSet<usize>, i: usize, earlier: &[ValueId]) -> bool {
    first_read || earlier_reads_dead(func, deferred, i, earlier)
}

fn earlier_reads_dead(func: &MirFunction, deferred: &BTreeSet<usize>, i: usize, earlier: &[ValueId]) -> bool {
    let index = crate::mir_liveness::uses(func);
    let mut derived: BTreeSet<ValueId> = earlier.iter().copied().collect();
    let mut next: BTreeSet<usize> = earlier.iter().flat_map(|v| crate::mir_liveness::ops_of(&index.names, *v)).copied().collect();
    let mut vs = Vec::new();
    while let Some(j) = next.pop_first() {
        let op = &func.ops[j];
        if crate::render_native_move::bookkeeping(op) {
            continue;
        }
        if j >= i || deferred.contains(&j) {
            return false;
        }
        if matches!(op, Op::Prim { .. } | Op::IntBinOp { .. } | Op::Dup { .. } | Op::SetLocal { .. }) {
            vs.clear();
            crate::mir_ops::op_values(op, &mut vs);
            for v in vs.iter().filter(|v| derived.insert(**v)) {
                next.extend(crate::mir_liveness::ops_after(&index.names, *v, j));
            }
        }
    }
    true
}

pub(super) fn rebound_in_block(func: &MirFunction, at: usize, b: ValueId) -> Option<usize> {
    let mut depth = 0usize;
    for (k, op) in func.ops.iter().enumerate().skip(at + 1) {
        match op {
            Op::IfThen { .. } | Op::LoopStart => depth += 1,
            Op::EndIf { .. } | Op::LoopEnd | Op::Else { .. } if depth == 0 => return None,
            Op::EndIf { .. } | Op::LoopEnd => depth -= 1,
            Op::Return { .. } | Op::LoopBreakUnless { .. } => return None,
            Op::SetLocal { local, src } if depth == 0 && *local == b => return (*src != b).then_some(k),
            _ => {}
        }
    }
    None
}

pub(super) fn struct_width(i: u16) -> Option<usize> {
    if rec::list_elem(i).is_some() || rec::enum_cases(i).is_some() || carrier::is_carrier(i) {
        return None;
    }
    let n = (0..).take_while(|k| rec::rec_field(i, *k).is_some()).count();
    (n > 0).then_some(n)
}

pub(super) fn dense_loop_fills(func: &MirFunction, consts: &BTreeMap<ValueId, i64>) -> BTreeSet<ValueId> {
    let ops = &func.ops;
    let mut out = BTreeSet::new();
    let lts: BTreeMap<usize, (ValueId, ValueId, ValueId)> = ops
        .iter()
        .enumerate()
        .filter_map(|(k, o)| match o {
            Op::IntBinOp { dst, op: crate::IntOp::Lt, a, b } => Some((k, (*dst, *a, *b))),
            _ => None,
        })
        .collect();
    for (i, op) in ops.iter().enumerate() {
        if let Some(b) = dense_fill_at(ops, i, op, consts, &lts) {
            out.insert(b);
        }
    }
    out
}

fn dense_fill_at(ops: &[Op], i: usize, op: &Op, consts: &BTreeMap<ValueId, i64>, lts: &BTreeMap<usize, (ValueId, ValueId, ValueId)>) -> Option<ValueId> {
    let Op::Alloc { dst: b, init: Init::DynList { len } | Init::DynListStr { len }, .. } = op else { return None };
    let (h, j) = handle_up_to_loop(ops, i, *b)?;
    let (c, end) = counted_loop(ops, j, *len, consts, lts)?;
    fills_each_slot_once(&ops[j + 3..end], *b, h, c, consts).then_some(*b)
}

fn handle_up_to_loop(ops: &[Op], i: usize, b: ValueId) -> Option<(ValueId, usize)> {
    let mut j = i + 1;
    let mut handle: Option<ValueId> = None;
    while j < ops.len() && !matches!(ops[j], Op::LoopStart) {
        let mut reads = Vec::new();
        crate::mir_ops::op_reads(&ops[j], &mut reads);
        match &ops[j] {
            Op::Prim { kind: PrimKind::Handle, dst: Some(h), args } if args.as_slice() == [b] => handle = Some(*h),
            Op::IfThen { .. } | Op::Else { .. } | Op::EndIf { .. } | Op::LoopEnd | Op::LoopBreakUnless { .. } | Op::Return { .. } => return None,
            _ if reads.contains(&b) || handle.is_some_and(|h| reads.contains(&h)) => return None,
            _ => {}
        }
        j += 1;
    }
    matches!(ops.get(j), Some(Op::LoopStart)).then_some(())?;
    Some((handle?, j))
}

fn counted_loop(ops: &[Op], j: usize, len: ValueId, consts: &BTreeMap<ValueId, i64>, lts: &BTreeMap<usize, (ValueId, ValueId, ValueId)>) -> Option<(ValueId, usize)> {
    let &(t, c, n) = lts.get(&(j + 1))?;
    (n == len).then_some(())?;
    matches!(ops.get(j + 2), Some(Op::LoopBreakUnless { cond }) if *cond == t).then_some(())?;
    ops[..j].iter().any(|o| matches!(o, Op::ConstInt { dst, value: 0 } if *dst == c)).then_some(())?;
    let end = loop_end(ops, j)?;
    let body = &ops[j + 3..end];
        let step = body.len() >= 2
            && matches!(body[body.len() - 1], Op::SetLocal { local, src } if local == c && matches!(body[body.len() - 2], Op::IntBinOp { dst, op: crate::IntOp::Add, a, b: one } if dst == src && a == c && consts.get(&one) == Some(&1)));
    step.then_some((c, end))
}

fn fills_each_slot_once(body: &[Op], b: ValueId, h: ValueId, c: ValueId, consts: &BTreeMap<ValueId, i64>) -> bool {
    let mut scaled: BTreeSet<ValueId> = BTreeSet::new();
    let mut base12: BTreeSet<ValueId> = BTreeSet::new();
    let mut slot_c: BTreeSet<ValueId> = BTreeSet::new();
    let mut stores = 0usize;
    let mut d = 0i32;
    for o in body {
        match o {
            Op::IfThen { .. } | Op::LoopStart => d += 1,
            Op::EndIf { .. } | Op::LoopEnd => d -= 1,
            _ => {}
        }
        let fine = match o {
            Op::LoopBreakUnless { .. } | Op::Return { .. } => false,
            Op::SetLocal { local, .. } if *local == c => matches!(body.last(), Some(l) if std::ptr::eq(l, o)),
            Op::IntBinOp { dst, op: crate::IntOp::Mul, a, b: w } if *a == c && consts.get(w) == Some(&8) => {
                scaled.insert(*dst);
                true
            },
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b: k } if *a == h && consts.get(k) == Some(&12) => {
                base12.insert(*dst);
                true
            },
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b: x } if base12.contains(a) && scaled.contains(x) => {
                slot_c.insert(*dst);
                true
            },
            Op::Prim { kind: PrimKind::Store { width: 8 }, args, .. } if args.first().is_some_and(|a| slot_c.contains(a)) => {
                stores += 1;
                d == 0
            }
            other => {
                let mut reads = Vec::new();
                crate::mir_ops::op_reads(other, &mut reads);
                !(reads.contains(&b) || reads.iter().any(|v| *v == h || base12.contains(v) || slot_c.contains(v)))
            }
        };
        if !fine {
            return false;
        }
    }
    stores == 1
}

pub(super) fn filled_in_order(
    func: &MirFunction,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
    consts: &BTreeMap<ValueId, i64>,
) -> BTreeSet<ValueId> {
    let rooted = |v: &ValueId, b: ValueId| base_of.get(v).is_some_and(|(r, _)| *r == b);
    let mut out = BTreeSet::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Alloc { dst: b, init: Init::DynList { len } | Init::DynListStr { len }, .. } = op else { continue };
        let Some(n) = consts.get(len).and_then(|n| usize::try_from(*n).ok()).filter(|n| *n > 0) else { continue };
        let mut next = 0usize;
        for later in &func.ops[i + 1..] {
            let ok = match build_step(later, b, base_of) {
                BuildStep::Go(ok) => ok,
                BuildStep::Store(args) => {
                    let k = base_of.get(&args[0]).and_then(|(_, o)| slot_of(*o));
                    if k == Some(next) && !rooted(&args[1], *b) {
                        next += 1;
                        true
                    } else {
                        false
                    }
                }
            };
            if !ok {
                break;
            }
            if next == n {
                out.insert(*b);
                break;
            }
        }
    }
    out
}

pub(super) fn const_str_lists(
    func: &MirFunction,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
    consts: &BTreeMap<ValueId, i64>,
) -> BTreeMap<ValueId, Vec<String>> {
    let filled = filled_in_order(func, base_of, consts);
    let rooted = |v: &ValueId, b: ValueId| base_of.get(v).is_some_and(|(r, _)| *r == b);
    let lits: BTreeMap<ValueId, &String> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Alloc { dst, init: Init::Str(s), .. } => Some((*dst, s)),
            _ => None,
        })
        .collect();
    let handle_of: BTreeMap<ValueId, ValueId> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 => Some((*d, args[0])),
            _ => None,
        })
        .collect();
    let mut out = BTreeMap::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Alloc { dst: b, init: Init::DynListStr { len }, .. } = op else { continue };
        let Some(n) = consts.get(len).and_then(|n| usize::try_from(*n).ok()).filter(|_| filled.contains(b)) else { continue };
        let mut elems: Vec<String> = Vec::new();
        let mut ok = true;
        for later in &func.ops[i + 1..] {
            let mut reads = Vec::new();
            crate::mir_ops::op_reads(later, &mut reads);
            let touches = reads.iter().any(|v| v == b || rooted(v, *b));
            let fine = match later {
                Op::Prim { kind: PrimKind::Store { width: 8 }, args, .. } if args.first().is_some_and(|a| rooted(a, *b)) => {
                    match handle_of.get(&args[1]).and_then(|s| lits.get(s)) {
                        Some(s) if elems.len() < n => {
                            elems.push((*s).clone());
                            true
                        }
                        _ => false,
                    }
                }
                Op::Prim { kind: PrimKind::Handle, args, .. } if args.first() == Some(b) => true,
                Op::IntBinOp { op: crate::IntOp::Add, .. } if touches => true,
                Op::DropListStr { v } if v == b => true,
                Op::CallFn { name, args, .. } if touches => args.iter().enumerate().all(|(k, a)| match a {
                    crate::CallArg::Handle(v) if v == b => crate::native_floor::borrows_list(name, k),
                    crate::CallArg::Handle(v) | crate::CallArg::Scalar(v) => !rooted(v, *b),
                    _ => true,
                }),
                _ => !touches,
            };
            if !fine {
                ok = false;
                break;
            }
        }
        if ok && elems.len() == n {
            out.insert(*b, elems);
        }
    }
    out
}

pub(super) fn built_whole(
    func: &MirFunction,
    alloc_rec: &BTreeMap<ValueId, u16>,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
) -> BTreeSet<ValueId> {
    let rooted = |v: &ValueId, b: ValueId| base_of.get(v).is_some_and(|(r, _)| *r == b);
    let mut out = BTreeSet::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Alloc { dst: b, init: Init::DynList { .. }, .. } = op else { continue };
        let Some(n) = alloc_rec.get(b).and_then(|r| struct_width(*r)) else { continue };
        let mut stored = vec![false; n];
        let mut whole = false;
        for later in &func.ops[i + 1..] {
            let ok = match build_step(later, b, base_of) {
                BuildStep::Go(ok) => ok,
                BuildStep::Store(args) => {
                    match base_of.get(&args[0]).and_then(|(_, o)| slot_of(*o)).filter(|k| *k < n) {
                        Some(k) if !stored[k] && !rooted(&args[1], *b) => {
                            stored[k] = true;
                            true
                        }
                        _ => false,
                    }
                }
            };
            if !ok {
                break;
            }
            if stored.iter().all(|s| *s) {
                whole = true;
                break;
            }
        }
        if whole {
            out.insert(*b);
        }
    }
    out
}

pub(super) fn enum_built_whole(
    func: &MirFunction,
    alloc_rec: &BTreeMap<ValueId, u16>,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
    consts: &BTreeMap<ValueId, i64>,
) -> BTreeMap<ValueId, (u32, usize)> {
    let rooted = |v: &ValueId, b: ValueId| base_of.get(v).is_some_and(|(r, _)| *r == b);
    let mut out = BTreeMap::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Alloc { dst: b, init: Init::DynList { .. }, .. } = op else { continue };
        let Some(cases) = alloc_rec.get(b).and_then(|r| rec::enum_cases(*r)) else { continue };
        let mut case: Option<(u32, Vec<bool>)> = None;
        let mut whole = false;
        for later in &func.ops[i + 1..] {
            let ok = match build_step(later, b, base_of) {
                BuildStep::Go(ok) => ok,
                BuildStep::Store(args) => {
                    let k = base_of.get(&args[0]).and_then(|(_, o)| slot_of(*o));
                    enum_store(&mut case, k, consts.get(&args[1]).copied(), &cases, rooted(&args[1], *b))
                }
            };
            if !ok {
                break;
            }
            if case.as_ref().is_some_and(|(_, s)| s.iter().all(|x| *x)) {
                whole = true;
                break;
            }
        }
        if let (true, Some((t, s))) = (whole, case) {
            out.insert(*b, (t, s.len()));
        }
    }
    out
}

pub(super) fn single_elem_lists(
    func: &MirFunction,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
    consts: &BTreeMap<ValueId, i64>,
) -> BTreeSet<ValueId> {
    single_blocks(func, base_of, consts, false)
}

pub(super) fn single_elem_blocks(
    func: &MirFunction,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
    consts: &BTreeMap<ValueId, i64>,
) -> BTreeSet<ValueId> {
    single_blocks(func, base_of, consts, true)
}

fn single_blocks(
    func: &MirFunction,
    base_of: &BTreeMap<ValueId, (ValueId, Option<i64>)>,
    consts: &BTreeMap<ValueId, i64>,
    any_list: bool,
) -> BTreeSet<ValueId> {
    let rooted = |v: &ValueId, b: ValueId| base_of.get(v).is_some_and(|(r, _)| *r == b);
    let mut out = BTreeSet::new();
    for (i, op) in func.ops.iter().enumerate() {
        let (b, len) = match op {
            Op::Alloc { dst, init: Init::DynListStr { len }, .. } => (dst, len),
            Op::Alloc { dst, init: Init::DynList { len }, .. } if any_list => (dst, len),
            _ => continue,
        };
        if consts.get(len) != Some(&1) {
            continue;
        }
        let mut stored = false;
        let mut window = None;
        for (j, later) in func.ops.iter().enumerate().skip(i + 1) {
            if let Some(w) = append_window_at(func, j, later, b, base_of) {
                window = stored.then_some(w);
                break;
            }
            let ok = match build_step(later, b, base_of) {
                BuildStep::Go(ok) => ok,
                BuildStep::Store(args) => {
                    let slot0 = base_of.get(&args[0]).and_then(|(_, o)| slot_of(*o)) == Some(0);
                    let fine = slot0 && !stored && !rooted(&args[1], *b) && args[1] != *b;
                    stored = true;
                    fine
                }
            };
            if !ok {
                break;
            }
        }
        let Some((_, after)) = window else { continue };
        let clean_after = func.ops[after..].iter().all(|later| bookkeeping_only(later, b, base_of));
        if clean_after && func.ret != Some(*b) {
            out.insert(*b);
        }
    }
    out
}

include!("render_native_slots_exits.rs");
