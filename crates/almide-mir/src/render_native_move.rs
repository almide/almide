use crate::render_native::NTy;
use crate::{MirFunction, Op, ValueId};

pub(crate) fn bookkeeping(op: &Op) -> bool {
    matches!(
        op,
        Op::Drop { .. }
            | Op::DropListStr { .. }
            | Op::DropValue { .. }
            | Op::DropListValue { .. }
            | Op::DropListStrValue { .. }
            | Op::DropResultValue { .. }
            | Op::DropResultListValue { .. }
            | Op::DropResultValueInt { .. }
            | Op::DropResultListValueInt { .. }
            | Op::DropListStrStr { .. }
            | Op::DropListIntStr { .. }
            | Op::DropListStrInt { .. }
            | Op::DropResultStrInt { .. }
            | Op::DropResultListStrInt { .. }
            | Op::DropResultListStr { .. }
            | Op::DropListListStr { .. }
            | Op::DropVariant { .. }
            | Op::DropWrapperRec { .. }
            | Op::Consume { .. }
            | Op::Borrow { .. }
            | Op::MakeUnique { .. }
    )
}

pub(crate) fn drill_no_moves() -> bool {
    almide_base::env::flag("ALMIDE_NATIVE_DRILL_NO_MOVES")
}

pub(crate) fn loop_of(func: &MirFunction) -> Vec<Option<usize>> {
    let mut stack: Vec<usize> = Vec::new();
    func.ops
        .iter()
        .enumerate()
        .map(|(i, op)| {
            let here = stack.last().copied();
            match op {
                Op::LoopStart => stack.push(i),
                Op::LoopEnd => {
                    stack.pop();
                }
                _ => {}
            }
            here
        })
        .collect()
}

pub(crate) fn last_use(
    func: &MirFunction,
    at: usize,
    src: ValueId,
    t: NTy,
    borrow_arms: &std::collections::BTreeSet<ValueId>,
) -> bool {
    if drill_no_moves() || aliases::read_after(func, at, src) || !matches!(t, NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_) | NTy::Res | NTy::ResStr) {
        return false;
    }
    if matches!(t, NTy::Res | NTy::ResStr) && func.params.iter().any(|p| p.value == src) {
        let mut derived: std::collections::BTreeSet<ValueId> = [src].into_iter().collect();
        let mut reads = Vec::new();
        for op in &func.ops {
            let d = match op {
                Op::Prim { kind: crate::PrimKind::Handle | crate::PrimKind::LoadHandle, dst: Some(d), .. } => *d,
                Op::IntBinOp { dst, .. } => *dst,
                _ => continue,
            };
            reads.clear();
            crate::mir_ops::op_reads(op, &mut reads);
            if reads.iter().any(|r| derived.contains(r)) {
                derived.insert(d);
            }
        }
        let dead = crate::mir_liveness::per_function(func, "loops", || loop_of(func))[at].is_none()
            && !func.ops.iter().any(|op| matches!(op, Op::SetLocal { local, .. } if *local == src))
            && func.ret != Some(src)
            && func.ops[at + 1..].iter().all(|op| {
                if bookkeeping(op) {
                    return true;
                }
                reads.clear();
                crate::mir_ops::op_reads(op, &mut reads);
                !reads.iter().any(|r| derived.contains(r))
            });
        if dead {
            CARRIER_PARAMS.with(|m| m.borrow_mut().insert(src));
        }
        return dead;
    }
    (crate::render_native_rec::has_default(t) || moves_as_itself(src))
        && (dying_after(func, at, src, borrow_arms) || crate::mir_liveness::dead_after(func, at, src, borrow_arms))
}

fn released(op: &Op, v: ValueId) -> bool {
    if matches!(op, Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. }) {
        return false;
    }
    let mut vs = Vec::new();
    crate::mir_ops::op_values(op, &mut vs);
    vs == [v]
}

pub(crate) fn dying_after(
    func: &MirFunction,
    at: usize,
    src: ValueId,
    borrow_arms: &std::collections::BTreeSet<ValueId>,
) -> bool {
    if drill_no_moves() || aliases::read_after(func, at, src) {
        return false;
    }
    let owned = func.owned_params.contains(&src);
    if func.params.iter().any(|p| p.value == src) && !owned {
        return false;
    }
    let index = crate::mir_liveness::uses(func);
    let owned_param = owned
        && !crate::mir_liveness::ops_of(&index.binds, src).iter().any(|&i| matches!(&func.ops[i], Op::SetLocal { local, .. } if *local == src));
    let joined = crate::mir_liveness::joined_copy(func, src, borrow_arms);
    if joined {
        return false;
    }
    if let Some(verdict) = scan_after_copy(func, at, src, owned_param) {
        return verdict;
    }
    if func.ret == Some(src) {
        return false;
    }
    let loops = crate::mir_liveness::per_function(func, "loops", || loop_of(func));
    let defs = crate::mir_liveness::ops_of(&index.binds, src);
    let within = |d: usize| {
        let mut l = loops[d];
        loop {
            if l == loops[at] {
                return true;
            }
            match l {
                Some(start) => l = loops[start],
                None => return false,
            }
        }
    };
    if owned_param {
        return loops[at].is_none() && defs.is_empty();
    }
    defs.iter().any(|&d| d < at && loops[d] == loops[at]) && defs.iter().all(|&d| d < at && within(d))
}

pub(crate) fn carrier_dies_after(func: &MirFunction, at: usize, src: ValueId, borrow_arms: &std::collections::BTreeSet<ValueId>) -> bool {
    !func.inout_params.contains(&src) && carrier_dies_after_reading(func, at, src, borrow_arms, false)
}

/// The ops that only read a scalar out of `src`'s block, each with the last read of `src` it
/// starts from: past `at`, such an op is no use of the block if that read is itself past `at`.
type ScalarReads = std::collections::HashMap<usize, usize>;

fn scalar_reads(func: &MirFunction, src: ValueId, slots: bool) -> ScalarReads {
    let index = crate::mir_liveness::uses(func);
    let readers = &index.readers;
    let of_src = crate::mir_liveness::ops_of(readers, src);
    let mut out = ScalarReads::new();
    let mut note = |op: usize, from: usize| {
        let last = out.entry(op).or_insert(from);
        *last = from.max(*last);
    };
    for &j in of_src {
        let direct = match &func.ops[j] {
            Op::ListGetScalar { list, .. } => *list == src,
            Op::Prim { kind: crate::PrimKind::Handle, dst: Some(d), args } => args.as_slice() == [src] && !readers.contains_key(d),
            _ => false,
        };
        if direct {
            note(j, j);
        }
    }
    let scalar_slot = |j: usize, d: ValueId| -> Vec<usize> {
        let mut ops = vec![j];
        let mut next: std::collections::BTreeSet<usize> = readers.get(&d).into_iter().flatten().copied().collect();
        while let Some(k) = next.pop_first() {
            ops.push(k);
            match &func.ops[k] {
                Op::IntBinOp { dst, op: crate::IntOp::Add, .. } => {
                    next.extend(readers.get(dst).into_iter().flatten().copied().filter(|r| *r > k));
                }
                Op::Prim { kind: crate::PrimKind::Load { .. }, .. } => {}
                _ => return Vec::new(),
            }
        }
        ops
    };
    for &j in of_src.iter().filter(|_| slots) {
        if let Op::Prim { kind: crate::PrimKind::Handle, dst: Some(d), args } = &func.ops[j] {
            if args.as_slice() == [src] {
                scalar_slot(j, *d).into_iter().for_each(|k| note(k, j));
            }
        }
    }
    out
}

pub(crate) fn carrier_dies_after_reading(
    func: &MirFunction,
    at: usize,
    src: ValueId,
    borrow_arms: &std::collections::BTreeSet<ValueId>,
    slots: bool,
) -> bool {
    type Skips = std::cell::RefCell<std::collections::HashMap<(ValueId, bool), std::rc::Rc<ScalarReads>>>;
    let known = crate::mir_liveness::per_function(func, "scalar_reads", Skips::default);
    let cached = known.borrow().get(&(src, slots)).cloned();
    let skips = cached.unwrap_or_else(|| {
        let made = std::rc::Rc::new(scalar_reads(func, src, slots));
        known.borrow_mut().insert((src, slots), made.clone());
        made
    });
    SKIP_READS.with(|m| *m.borrow_mut() = Some((skips, at)));
    CARRIER_SCAN.with(|m| m.set(true));
    let dies = dying_after(func, at, src, borrow_arms);
    CARRIER_SCAN.with(|m| m.set(false));
    SKIP_READS.with(|m| *m.borrow_mut() = None);
    dies
}

thread_local! {
    static CARRIER_SCAN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

fn addresses_into(func: &MirFunction, src: ValueId) -> std::collections::BTreeSet<ValueId> {
    if CARRIER_SCAN.with(|m| m.get()) {
        return std::collections::BTreeSet::new();
    }
    let addresses = crate::mir_liveness::per_function(func, "addresses", || {
        let mut of: std::collections::BTreeMap<ValueId, std::collections::BTreeSet<ValueId>> = std::collections::BTreeMap::new();
        for (a, r) in crate::render_native_borrow_read::roots_shared(func).iter() {
            of.entry(*r).or_default().insert(*a);
        }
        of
    });
    addresses.get(&src).cloned().unwrap_or_default()
}

thread_local! {
    static SKIP_READS: std::cell::RefCell<Option<(std::rc::Rc<ScalarReads>, usize)>> = const { std::cell::RefCell::new(None) };
}

pub(crate) fn else_arm_after(func: &MirFunction, at: usize) -> Option<std::ops::Range<usize>> {
    crate::mir_liveness::per_function(func, "else_arms", || else_arms(func))[at].clone()
}

/// For each op, the `else` arm of the branch whose `then` arm it is in, outside every loop.
fn else_arms(func: &MirFunction) -> Vec<Option<std::ops::Range<usize>>> {
    let loops = crate::mir_liveness::per_function(func, "loops", || loop_of(func));
    let arms = nested_else_arms(func);
    (0..func.ops.len())
        .map(|at| match (loops[at], &arms) {
            (Some(_), _) => None,
            (None, Some(arms)) => arms[at].clone(),
            (None, None) => else_arm_from(func, at),
        })
        .collect()
}

/// `None` when the branches do not nest.
fn nested_else_arms(func: &MirFunction) -> Option<Vec<Option<std::ops::Range<usize>>>> {
    let mut stack: Vec<(usize, Option<usize>)> = Vec::new();
    let mut then_of: Vec<Option<usize>> = Vec::with_capacity(func.ops.len());
    let mut arm_of: std::collections::HashMap<usize, std::ops::Range<usize>> = std::collections::HashMap::new();
    for (i, op) in func.ops.iter().enumerate() {
        match op {
            Op::IfThen { .. } => stack.push((i, None)),
            Op::Else { .. } => {
                let top = stack.last_mut()?;
                if top.1.replace(i + 1).is_some() {
                    return None;
                }
            }
            Op::EndIf { .. } => {
                let (start, els) = stack.pop()?;
                arm_of.extend(els.map(|e| (start, e..i)));
            }
            _ => {}
        }
        then_of.push(stack.last().filter(|(_, els)| els.is_none()).map(|(start, _)| *start));
    }
    stack.is_empty().then(|| then_of.into_iter().map(|b| b.and_then(|b| arm_of.get(&b).cloned())).collect())
}

fn else_arm_from(func: &MirFunction, at: usize) -> Option<std::ops::Range<usize>> {
    let mut depth = 0usize;
    let mut else_at = None;
    for (k, op) in func.ops.iter().enumerate().skip(at + 1) {
        match op {
            Op::IfThen { .. } => depth += 1,
            Op::EndIf { .. } if depth > 0 => depth -= 1,
            Op::EndIf { .. } => return else_at.map(|e| e..k),
            Op::Else { .. } if depth == 0 => else_at = Some(k + 1),
            _ => {}
        }
    }
    None
}

/// For each op, the straight run of ops it ends in: an op after `at` in the same run is reached
/// from `at` with no way out in between.
fn straight_runs(func: &MirFunction) -> Vec<usize> {
    let mut runs = vec![0usize];
    let mut fresh = 0usize;
    func.ops
        .iter()
        .map(|op| {
            match op {
                Op::IfThen { .. } | Op::LoopStart => {
                    fresh += 1;
                    runs.push(fresh);
                }
                Op::EndIf { .. } | Op::LoopEnd => {
                    runs.pop();
                    if runs.is_empty() {
                        fresh += 1;
                        runs.push(fresh);
                    }
                }
                Op::Else { .. } | Op::Return { .. } | Op::LoopBreakUnless { .. } => {
                    fresh += 1;
                    runs.pop();
                    runs.push(fresh);
                }
                _ => {}
            }
            *runs.last().expect("a run")
        })
        .collect()
}

fn scan_after_copy(func: &MirFunction, at: usize, src: ValueId, owned_param: bool) -> Option<bool> {
    let skips = SKIP_READS.with(|m| m.borrow().clone());
    let skip = |j: usize| skips.as_ref().is_some_and(|(from, at)| from.get(&j).is_some_and(|last| last > at));
    let addrs = addresses_into(func, src);
    let index = crate::mir_liveness::uses(func);
    let runs = crate::mir_liveness::per_function(func, "runs", || straight_runs(func));
    let else_arm = else_arm_after(func, at);
    let after = |v: ValueId| crate::mir_liveness::ops_after(&index.readers, v, at).iter().copied();
    let first = |v: ValueId, src: ValueId| {
        after(v).find_map(|j| {
            if skip(j) || else_arm.as_ref().is_some_and(|r| r.contains(&j)) {
                return None;
            }
            let op = &func.ops[j];
            if bookkeeping(op) {
                let ends = v == src && runs[j] == runs[at] && !owned_param && released(op, src);
                return ends.then_some((j, true));
            }
            Some((j, false))
        })
    };
    std::iter::once(src).chain(addrs).filter_map(|v| first(v, src)).min().map(|(_, dies)| dies)
}

pub(crate) fn moves_at_call(
    func: &MirFunction,
    at: usize,
    src: ValueId,
    t: NTy,
    borrow_arms: &std::collections::BTreeSet<ValueId>,
) -> bool {
    if last_use(func, at, src, t, borrow_arms) {
        return true;
    }
    if drill_no_moves() || !matches!(t, NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_)) || !(crate::render_native_rec::has_default(t) || moves_as_itself(src)) {
        return false;
    }
    if func.inout_params.contains(&src) {
        return rebind::rebound_before_read(func, at, src, true);
    }
    if func.params.iter().any(|p| p.value == src) && !func.owned_params.contains(&src) {
        return false;
    }
    let joined = crate::mir_liveness::joined_copy(func, src, borrow_arms);
    !joined && rebind::rebound_before_read(func, at, src, false)
}

thread_local! {
    static MOVING: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) use static_strs::{is_static_str, set_static_strs, static_str_operand};

thread_local! {
    static STACK_LITS: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn set_stack_lits(func: &MirFunction, user_fns: &std::collections::BTreeSet<&str>) {
    let mut lits: std::collections::BTreeSet<ValueId> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ListLit { dst, .. } => Some(*dst),
            Op::Alloc { dst, init: crate::Init::IntList(vs), .. }
                if !vs.is_empty() && vs.len() <= STACK_TABLE_MAX =>
            {
                Some(*dst)
            }
            _ => None,
        })
        .collect();
    lits.retain(|l| func.ret != Some(*l));
    for &i in &func.call_moves {
        if let Some(Op::Consume { v }) = func.ops.get(i) {
            lits.remove(v);
        }
    }
    let mut reads = Vec::new();
    for op in &func.ops {
        if bookkeeping(op) {
            continue;
        }
        let allowed: Vec<ValueId> = match op {
            Op::ListLit { dst, .. } | Op::Alloc { dst, init: crate::Init::IntList(_), .. } => vec![*dst],
            Op::CallFn { name, args, .. } if user_fns.contains(name.as_str()) => args
                .iter()
                .enumerate()
                .filter_map(|(k, a)| match a {
                    crate::CallArg::Handle(v) if !crate::native_inout::is_inout_position(name, k) => Some(*v),
                    _ => None,
                })
                .collect(),
            Op::CallFn { name, args, .. } if crate::native_list_ops::is_list_concat(name) => match args.as_slice() {
                [crate::CallArg::Handle(a), crate::CallArg::Handle(b)] if a != b => vec![*b],
                _ => vec![],
            },
            Op::CallIndirect { args, .. } => match args.first() {
                Some(crate::CallArg::Handle(env)) => vec![*env],
                _ => vec![],
            },
            Op::ListGetScalar { list, .. } => vec![*list],
            _ => vec![],
        };
        reads.clear();
        crate::mir_ops::op_values(op, &mut reads);
        for v in &reads {
            if !allowed.contains(v) {
                lits.remove(v);
            }
        }
        if let Op::ListGetScalar { list, idx, .. } = op {
            if list == idx {
                lits.remove(list);
            }
        }
    }
    let single = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ListLit { dst, elems } if elems.len() == 1 && lits.contains(dst) => Some(*dst),
            _ => None,
        })
        .collect();
    STACK_SINGLES.with(|m| *m.borrow_mut() = single);
    STACK_LITS.with(|m| *m.borrow_mut() = lits);
}

thread_local! {
    static STACK_SINGLES: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn is_stack_single(v: ValueId) -> bool {
    STACK_SINGLES.with(|m| m.borrow().contains(&v))
}

pub(crate) const STACK_TABLE_MAX: usize = 256;

pub(crate) fn is_stack_lit(v: ValueId) -> bool {
    STACK_LITS.with(|m| m.borrow().contains(&v))
}

pub(crate) fn set_moving_args(
    func: &MirFunction,
    at: usize,
    tys: &std::collections::BTreeMap<ValueId, NTy>,
    borrow_arms: &std::collections::BTreeSet<ValueId>,
) {
    let rebinds_next = |v: &ValueId| func.ops[at + 1..].iter().find(|o| !bookkeeping(o)).is_some_and(|o| matches!(o, Op::SetLocal { local, .. } if local == v));
    let (later_reinit, mut reads) = (crate::mir_liveness::reinit_reads(func, at), Vec::new());
    crate::mir_ops::op_reads(&func.ops[at], &mut reads);
    REINIT.with(|m| *m.borrow_mut() = reads.iter().copied().filter(|v| rebinds_next(v)).chain(later_reinit.iter().copied()).collect());
    let moving: std::collections::BTreeSet<ValueId> = match &func.ops[at] {
        Op::CallFn { args, .. } => {
            let handles: Vec<ValueId> = args
                .iter()
                .filter_map(|a| match a {
                    crate::CallArg::Handle(v) => Some(*v),
                    _ => None,
                })
                .collect();
            handles
                .iter()
                .copied()
                .filter(|v| handles.iter().filter(|x| *x == v).count() == 1)
                .filter(|v| tys.get(v).is_some_and(|t| moves_at_call(func, at, *v, *t, borrow_arms)))
                .collect()
        }
        Op::Prim { kind: crate::PrimKind::ResStrMake, args, .. } => args
            .first()
            .copied()
            .filter(|v| tys.get(v) == Some(&NTy::Str) && last_use(func, at, *v, NTy::Str, borrow_arms))
            .into_iter()
            .collect(),
        _ => Default::default(),
    };
    let mut reinit: std::collections::BTreeSet<ValueId> = moving.iter().copied().filter(rebinds_next).collect();
    reinit.extend(later_reinit);
    REINIT.with(|m| *m.borrow_mut() = reinit);
    let taken: std::collections::BTreeMap<ValueId, String> = match &func.ops[at] {
        Op::CallFn { args, .. } if !drill_no_moves() => args
            .iter()
            .filter_map(|a| match a {
                crate::CallArg::Handle(v) => Some(*v),
                _ => None,
            })
            .filter(|v| !moving.contains(v) && args.iter().filter(|a| matches!(a, crate::CallArg::Handle(x) if x == v)).count() == 1)
            .filter_map(|v| {
                if !matches!(tys.get(&v), Some(NTy::StrRef | NTy::VecRef | NTy::VecStrRef | NTy::RecRef(_))) {
                    return None;
                }
                let (base, take, reads) = match crate::render_native_addr::payload_take_of(v) {
                    Some((base, take)) => {
                        if crate::render_native_addr::other_payload_live(func, at, base, &take) { return None; }
                        let reads = crate::render_native_addr::reads_of_take(&take);
                        (base, take, reads)
                    }
                    None => {
                        let (base, place) = crate::render_native_addr::field_of(v)?;
                        let reads = crate::render_native_addr::reads_of_place(&place);
                        (base, format!("std::mem::take(&mut {place})"), reads)
                    }
                };
                let inout = crate::native_inout::field_moves_out(func, at, base, take.trim_start_matches("std::mem::take(&mut ").trim_end_matches(')'));
                let ok = payload_carrier(tys.get(&base).copied())
                    && (inout || carrier_dies_after_reading(func, at, base, borrow_arms, true))
                    && reads.iter().all(|r| dying_after(func, at, *r, borrow_arms) && !view_read_after(func, at, *r, tys));
                ok.then(|| (v, payload_move(func, at, base, tys.get(&base).copied(), take)))
            })
            .collect(),
        _ => Default::default(),
    };
    TAKEN_ARGS.with(|m| *m.borrow_mut() = taken);
    MOVING.with(|m| *m.borrow_mut() = moving);
}

fn view_read_after(func: &MirFunction, at: usize, src: ValueId, tys: &std::collections::BTreeMap<ValueId, NTy>) -> bool {
    let view = |d: &ValueId| matches!(tys.get(d), Some(NTy::StrRef | NTy::VecRef | NTy::VecStrRef | NTy::RecRef(_)));
    let index = crate::mir_liveness::uses(func);
    let mut derived = std::collections::BTreeSet::from([src]);
    let mut next: std::collections::BTreeSet<usize> = crate::mir_liveness::ops_of(&index.readers, src).iter().copied().collect();
    while let Some(k) = next.pop_first() {
        let into = match &func.ops[k] {
            Op::Prim { kind: crate::PrimKind::Handle | crate::PrimKind::ElemAddr, dst: Some(d), args } => args.first().filter(|a| derived.contains(a)).map(|_| *d),
            Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(d), args } => args.first().filter(|a| derived.contains(a) && view(d)).map(|_| *d),
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b } => (derived.contains(a) || derived.contains(b)).then_some(*dst),
            Op::Dup { dst, src: s } => derived.contains(s).then_some(*dst),
            _ => None,
        };
        if let Some(d) = into.filter(|d| derived.insert(*d)) {
            next.extend(crate::mir_liveness::ops_after(&index.readers, d, k));
        }
    }
    derived.into_iter().filter(|d| *d != src && view(d)).any(|d| crate::mir_liveness::bound_read_after(func, at, d))
}

pub(crate) fn result_param_dies(func: &MirFunction, at: usize, base: ValueId) -> bool {
    !drill_no_moves() && func.params.iter().any(|p| p.value == base) && !crate::mir_liveness::live_after(func, at, base)
}

pub(crate) fn payload_move(func: &MirFunction, at: usize, base: ValueId, kind: Option<NTy>, take: String) -> String {
    let b = crate::render_native::var(base);
    match kind {
        Some(NTy::ResStr) if carrier_moves_whole(func, at, base) => format!("match {b} {{ Ok(s) | Err(s) => s }}"),
        Some(NTy::Rec(_)) => match by_value_side(&take, &b) {
            Some(by_value) if carrier_moves_whole(func, at, base) => by_value,
            _ => take,
        },
        _ => take,
    }
}

fn by_value_side(take: &str, b: &str) -> Option<String> {
    let rest = take.strip_prefix(&format!("match &mut {b} {{ "))?;
    let (side, rest) = rest.split_once("(v) => std::mem::take(v), ")?;
    if !matches!(side, "Ok" | "Err") {
        return None;
    }
    let (other, absent) = rest.strip_suffix(" }")?.split_once("(_) => ")?;
    if !matches!(other, "Ok" | "Err") || other == side || !matches!(absent, "unreachable!()" | "Default::default()") {
        return None;
    }
    Some(format!("match {b} {{ {side}(v) => v, {other}(_) => {absent} }}"))
}

fn carrier_moves_whole(func: &MirFunction, at: usize, base: ValueId) -> bool {
    bound_once_this_round(func, at, base).is_some() && !crate::mir_liveness::live_after(func, at, base)
}

pub(crate) fn bound_once_this_round(func: &MirFunction, at: usize, base: ValueId) -> Option<usize> {
    if drill_no_moves() || REBOUND.with(|m| m.borrow().contains(&base)) {
        return None;
    }
    let loops = crate::mir_liveness::per_function(func, "loops", || loop_of(func));
    let mut defs = (0..func.ops.len()).filter(|d| crate::mir_ops::defined_value(&func.ops[*d]) == Some(base));
    match (defs.next(), defs.next()) {
        (Some(d), None) if d < at && loops[d] == loops[at] => Some(d),
        _ => None,
    }
}

pub(crate) fn payload_carrier(t: Option<NTy>) -> bool {
    matches!(t, Some(NTy::Rec(_) | NTy::ResStr))
}

thread_local! {
    static TAKEN_ARGS: std::cell::RefCell<std::collections::BTreeMap<ValueId, String>> =
        const { std::cell::RefCell::new(std::collections::BTreeMap::new()) };
}

pub(crate) fn taken_arg(v: ValueId) -> Option<String> {
    TAKEN_ARGS.with(|m| m.borrow().get(&v).cloned())
}

thread_local! {
    static REINIT: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn moving_arg(v: ValueId) -> bool {
    MOVING.with(|m| m.borrow().contains(&v))
}

thread_local! {
    static REBOUND: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn set_rebound(func: &MirFunction) {
    let mut set: std::collections::BTreeSet<ValueId> = func.params.iter().map(|p| p.value).collect();
    set.extend(func.ops.iter().filter_map(|op| match op {
        Op::SetLocal { local, .. } => Some(*local),
        _ => None,
    }));
    set.extend(crate::native_inout::lent_values(func));
    REBOUND.with(|m| *m.borrow_mut() = set);
    CARRIER_PARAMS.with(|m| m.borrow_mut().clear());
}

pub(crate) fn moves_as_itself(v: ValueId) -> bool {
    !REBOUND.with(|m| m.borrow().contains(&v))
        || REINIT.with(|m| m.borrow().contains(&v))
        || CARRIER_PARAMS.with(|m| m.borrow().contains(&v))
}

thread_local! {
    static CARRIER_PARAMS: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn take_expr(code: &str) -> String {
    let id = code.strip_prefix('v').and_then(|n| n.parse::<u32>().ok()).map(ValueId);
    let inout = id.is_some_and(crate::native_inout::is_rendering_inout);
    if !inout && id.is_some_and(moves_as_itself) && !drill_no_moves() {
        code.to_string()
    } else {
        take_place(code)
    }
}

pub(crate) fn take_place(code: &str) -> String {
    let id = code.strip_prefix('v').and_then(|n| n.parse::<u32>().ok()).map(ValueId);
    if id.is_some_and(crate::native_inout::is_rendering_inout) {
        format!("std::mem::take({code})")
    } else {
        format!("std::mem::take(&mut {code})")
    }
}

#[path = "render_native_move_alias.rs"]
mod aliases;
#[path = "render_native_move_rebind.rs"]
mod rebind;
#[path = "render_native_move_static_strs.rs"]
mod static_strs;
