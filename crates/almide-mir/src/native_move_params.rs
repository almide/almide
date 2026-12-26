use crate::{MirFunction, Op, ValueId};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn by_value(name: &str, k: usize) -> bool {
    match crate::native_floor::declared(name) {
        Some(_) => crate::native_floor::takes_by_value(name, k),
        None => crate::native_hof::takes_by_value(name, k) || (!has_body(name) && crate::native_hof::served_by_value(name, k)),
    }
}

fn values(op: &Op) -> Vec<ValueId> {
    let mut out = Vec::new();
    crate::mir_ops::op_values(op, &mut out);
    out
}

pub(crate) fn is_release(op: &Op, v: ValueId) -> bool {
    crate::render_native_move::bookkeeping(op)
        && !matches!(op, Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. })
        && values(op) == [v]
}

fn depths(func: &MirFunction) -> Vec<i32> {
    let mut d = 0i32;
    func.ops
        .iter()
        .map(|op| {
            match op {
                Op::EndIf { .. } | Op::LoopEnd => d -= 1,
                _ => {}
            }
            let here = if matches!(op, Op::Else { .. }) { d - 1 } else { d };
            if matches!(op, Op::IfThen { .. } | Op::LoopStart) {
                d += 1;
            }
            here
        })
        .collect()
}

fn movable_params(func: &MirFunction, takes: &dyn Fn(usize) -> bool, owned: &Modes<'_>) -> Vec<(usize, usize)> {
    let index = crate::mir_liveness::uses(func);
    let depth = depths(func);
    let mut out = Vec::new();
    for (k, p) in func.params.iter().enumerate() {
        if !p.repr.is_heap() {
            continue;
        }
        let named: Vec<usize> =
            crate::mir_liveness::ops_of(&index.names, p.value).to_vec();
        let [at] = named.as_slice() else { continue };
        let Op::Dup { src, dst } = func.ops[*at] else { continue };
        let lent = lent_copy(func, *at, &crate::render_native_borrow_read::roots(func),
            &crate::native_capture_borrow::closure_lent_copies(func))
            && !handed_to_move(func, dst, owned);
        if depth[*at] == 0 && src == p.value && takes(k) && !lent {
            out.push((k, *at));
        }
    }
    out
}

fn handed_to_move(func: &MirFunction, v: ValueId, owned: &Modes<'_>) -> bool {
    func.ops.iter().any(|op| match op {
        Op::CallFn { args, .. } | Op::CallIndirect { args, .. } => args
            .iter()
            .enumerate()
            .any(|(k, a)| matches!(a, crate::CallArg::Handle(x) if *x == v) && owned.moves(op, k)),
        _ => false,
    })
}

fn consumed_params(
    func: &MirFunction,
    takes: &dyn Fn(usize) -> bool,
    hands: &dyn Fn(usize) -> bool,
    owned: &Modes<'_>,
) -> Vec<(usize, usize)> {
    let index = crate::mir_liveness::uses(func);
    let depth = depths(func);
    let root = crate::render_native_borrow_read::roots(func);
    let lambda = crate::lambda_sigs::get(&func.name).is_some();
    let closure_lent = std::cell::OnceCell::new();
    let mut out = Vec::new();
    for (k, p) in func.params.iter().enumerate() {
        if !p.repr.is_heap() || !takes(k) {
            continue;
        }
        let named: Vec<usize> =
            crate::mir_liveness::ops_of(&index.names, p.value).to_vec();
        let Some(&last) = named.last() else { continue };
        let at_top = named.iter().all(|&i| depth[i] == 0);
        let grows = matches!(&func.ops[last], Op::CallFn { name, args, .. }
            if (((crate::native_list_ops::is_list_concat(name) || name == "__str_concat")
                && matches!(args.first(), Some(crate::CallArg::Handle(v)) if *v == p.value))
                || args.iter().position(|a| matches!(a, crate::CallArg::Handle(v) if *v == p.value))
                    .is_some_and(|k| by_value(name, k)
                        || owned.moves(&func.ops[last], k)))
                && values(&func.ops[last]).iter().filter(|x| **x == p.value).count() == 1)
            || matches!(&func.ops[last], Op::CallIndirect { args, .. }
                if args.iter().position(|a| matches!(a, crate::CallArg::Handle(v) if *v == p.value))
                    .is_some_and(|k| owned.moves(&func.ops[last], k))
                && values(&func.ops[last]).iter().filter(|x| **x == p.value).count() == 1);
        let plain = named.iter().all(|&i| !matches!(func.ops[i], Op::Dup { .. } | Op::SetLocal { .. }));
        let early_exit = func.ops[..last].iter().any(|op| matches!(op, Op::Return { .. }));
        if at_top && grows && plain && !early_exit && func.ret != Some(p.value) {
            out.push((k, last));
            continue;
        }
        let gives = |i: usize| match &func.ops[i] {
            Op::Dup { src, .. } => *src == p.value
                && !lent_copy(func, i, &root, closure_lent.get_or_init(|| crate::native_capture_borrow::closure_lent_copies(func))),
            Op::CallFn { name, args, .. } => {
                values(&func.ops[i]).iter().filter(|x| **x == p.value).count() == 1
                    && args.iter().position(|a| matches!(a, crate::CallArg::Handle(v) if *v == p.value)).is_some_and(|j| {
                        (by_value(name, j) && (hands(k) || lambda || !crate::native_floor::by_value_only_through_twin(name, j)))
                            || owned.moves(&func.ops[i], j)
                            || (j == 0 && (crate::native_list_ops::is_list_concat(name) || name == "__str_concat"))
                    })
            }
            Op::CallIndirect { args, .. } => {
                values(&func.ops[i]).iter().filter(|x| **x == p.value).count() == 1
                    && args
                        .iter()
                        .position(|a| matches!(a, crate::CallArg::Handle(v) if *v == p.value))
                        .is_some_and(|k| owned.moves(&func.ops[i], k))
            }
            _ => false,
        };
        let (live, liveness) = (std::cell::OnceCell::new(), || crate::mir_liveness::live_after_sites(func, p.value));
        let given: Vec<usize> = named.iter().copied().filter(|&i| gives(i) && !live.get_or_init(liveness)(i)).collect();
        if !given.is_empty() && func.ret != Some(p.value) && crate::mir_liveness::last_use_on_every_path(func, p.value, &given) {
            out.extend(given.iter().map(|&i| (k, i)));
            continue;
        }
        if let Some(releases) = dead_arm_releases(func, p.value, &given) {
            out.extend(releases.into_iter().map(|i| (k, i)));
            continue;
        }
        if !given.is_empty() && func.ret != Some(p.value) && hands(k) {
            if let Some(at) = arm_release(func, p.value, &given, &depth) {
                out.extend(given.iter().map(|&i| (k, i)));
                out.push((k, at));
                continue;
            }
        }
        let exits_before = |end: usize| func.ops[..end].iter().any(|op| matches!(op, Op::Return { .. }));
        if plain && func.ret != Some(p.value) {
            if let Some(end) = field_given(func, p.value, owned)
                .and_then(|(end, gives)| branch_close(func, &depth, end, k, at_top, &gives))
                .filter(|&end| !exits_before(end))
            {
                out.push((k, end));
            }
        }
    }
    out
}

fn arm_release(func: &MirFunction, p: ValueId, given: &[usize], depth: &[i32]) -> Option<usize> {
    let &first = given.first()?;
    if given.iter().any(|&g| depth[g] < 1) {
        return None;
    }
    let start = (0..first).rev().find(|&i| depth[i] == 0 && matches!(func.ops[i], Op::IfThen { .. }))?;
    let mut els = None;
    let mut end = None;
    for (j, op) in func.ops.iter().enumerate().skip(start + 1) {
        if depth[j] != 0 {
            continue;
        }
        match op {
            Op::Else { .. } => els = Some(j),
            Op::EndIf { .. } => {
                end = Some(j);
                break;
            }
            _ => return None,
        }
    }
    let (els, end) = (els?, end?);
    let (at, other) = if given.iter().all(|&g| g > start && g < els) {
        (end - 1, els + 1..end)
    } else if given.iter().all(|&g| g > els && g < end) {
        (els - 1, start + 1..els)
    } else {
        return None;
    };
    let exits = func.ops[other].iter().any(|op| matches!(op, Op::Return { .. } | Op::LoopBreakUnless { .. }));
    if exits || crate::mir_liveness::live_after(func, end, p) {
        return None;
    }
    let mut f = func.clone();
    f.ops.insert(at + 1, Op::Drop { v: p });
    let moved: Vec<usize> = given.iter().map(|&g| if g > at { g + 1 } else { g }).chain([at + 1]).collect();
    crate::mir_liveness::last_use_on_every_path(&f, p, &moved).then_some(at)
}

fn field_given(func: &MirFunction, p: ValueId, owned: &Modes<'_>) -> Option<(usize, FieldGives)> {
    let mut derived: BTreeSet<ValueId> = [p].into_iter().collect();
    let mut children: BTreeSet<ValueId> = BTreeSet::new();
    let mut end = None;
    let mut gives = FieldGives::default();
    for (i, op) in func.ops.iter().enumerate() {
        let vs = values(op);
        if !vs.iter().any(|v| derived.contains(v)) {
            continue;
        }
        end = Some(i);
        match op {
            Op::Prim { kind: crate::PrimKind::Handle, dst: Some(d), args } if args.len() == 1 => {
                derived.insert(*d);
            }
            Op::IntBinOp { dst, op: crate::IntOp::Add, .. } => {
                derived.insert(*dst);
            }
            Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(c), .. } => {
                derived.insert(*c);
                children.insert(*c);
                gives.loads.push(i);
            }
            Op::Prim { kind: crate::PrimKind::Load { .. }, .. } | Op::ListGetScalar { .. } => {}
            Op::Dup { src, .. } if children.contains(src) => {
                if !crate::mir_liveness::live_after(func, i, *src) {
                    gives.at.push(i);
                    gives.stored.push(i);
                }
            }
            Op::CallFn { name, args, .. } => {
                let at = args.iter().position(|a| matches!(a, crate::CallArg::Handle(v) if children.contains(v)))?;
                let crate::CallArg::Handle(c) = args[at] else { return None };
                if vs.iter().filter(|v| derived.contains(v)).count() != 1 {
                    return None;
                }
                let keeps = by_value(name, at)
                    || (at == 0 && (crate::native_list_ops::is_list_concat(name) || name == "__str_concat"));
                if (keeps || owned.moves(op, at)) && !crate::mir_liveness::live_after(func, i, c) {
                    gives.at.push(i);
                    if keeps {
                        gives.stored.push(i);
                    }
                }
            }
            _ => return None,
        }
    }
    (!gives.at.is_empty()).then_some(end).flatten().map(|end| (end, gives))
}

fn own_params(
    func: &MirFunction,
    takes: &dyn Fn(usize) -> bool,
    hands: &dyn Fn(usize) -> bool,
    owned: &Modes<'_>,
) -> Option<MirFunction> {
    let _flow = crate::mir_liveness::FlowScope::enter(func);
    let movable = movable_params(func, takes, owned);
    let consumed: Vec<(usize, usize)> = consumed_params(func, takes, hands, owned)
        .into_iter()
        .filter(|(k, _)| !movable.iter().any(|m| m.0 == *k))
        .collect();
    if movable.is_empty() && consumed.is_empty() {
        return None;
    }
    let mut f = func.clone();
    let mut releases: Vec<(usize, crate::ValueId)> =
        consumed.iter().map(|&(k, at)| (at, func.params[k].value)).collect();
    releases.sort_unstable_by_key(|r| std::cmp::Reverse(r.0));
    for &(at, p) in &releases {
        f.ops.insert(at + 1, Op::Drop { v: p });
        f.owned_params.insert(p);
    }
    let movable: Vec<(usize, usize)> = movable
        .into_iter()
        .map(|(k, at)| (k, at + releases.iter().filter(|(r, _)| *r < at).count()))
        .collect();
    for &(k, at) in &movable {
        let Op::Dup { dst, .. } = f.ops[at] else { unreachable!("a movable param's Dup") };
        f.params[k].value = dst;
        f.owned_params.insert(dst);
    }
    let mut at: Vec<usize> = movable.iter().map(|m| m.1).collect();
    at.sort_unstable();
    for i in at.into_iter().rev() {
        f.ops.remove(i);
    }
    let (verified, poisoned) = judged(func, &f, &movable, &consumed);
    if !verified { return None; } else if poisoned { return own_unnested(func, takes, hands, owned); }
    Some(f)
}

fn newly_poisoned(before: &MirFunction, after: &MirFunction) -> bool {
    crate::certificate::ownership_certificate_with_poison(after).1
        && !crate::certificate::ownership_certificate_with_poison(before).1
}

fn release_after(func: &MirFunction, call: usize, v: ValueId, depth: &[i32]) -> Option<usize> {
    let ops = &func.ops;
    if values(&ops[call]).iter().filter(|x| **x == v).count() != 1 {
        return None;
    }
    let named = match crate::mir_liveness::scoped_uses(func) {
        None => ops.len(),
        Some(index) => match crate::mir_liveness::ops_after(&index.names, v, call).first() {
            Some(next) => next + 1,
            None => return None,
        },
    };
    let base = depth[call];
    let mut vs = Vec::new();
    let mut release = None;
    for j in call + 1..named {
        if depth[j] < base || matches!(ops[j], Op::Return { .. } | Op::LoopBreakUnless { .. }) {
            return None;
        }
        vs.clear();
        crate::mir_ops::op_values(&ops[j], &mut vs);
        if vs.contains(&v) {
            release = (depth[j] == base && is_release(&ops[j], v)).then_some(j);
            break;
        }
    }
    let release = release?;
    if let Some(index) = crate::mir_liveness::scoped_uses(func) {
        let clear = derived_within(func, &index, call, v)
            .iter()
            .all(|d| crate::mir_liveness::ops_after(&index.names, *d, call).first().is_none_or(|k| *k > release));
        return clear.then_some(release);
    }
    let between: BTreeSet<ValueId> = ops[call + 1..=release].iter().flat_map(values).filter(|x| *x != v).collect();
    (between.is_empty() || between.is_disjoint(&derived_before(ops, call, v))).then_some(release)
}

/// [`derived_before`] read off the function's use index.
fn derived_within(func: &MirFunction, index: &crate::mir_liveness::UseIndex, call: usize, v: ValueId) -> BTreeSet<ValueId> {
    use crate::mir_liveness::{ops_after, ops_of};
    let mut derived = BTreeSet::from([v]);
    let mut next: BTreeSet<usize> = ops_of(&index.names, v).iter().copied().filter(|k| *k < call).collect();
    while let Some(k) = next.pop_first() {
        let op = &func.ops[k];
        if crate::render_native_move::bookkeeping(op) {
            continue;
        }
        let Some(d) = crate::mir_ops::defined_value(op) else { continue };
        if values(op).iter().any(|x| *x != d && derived.contains(x)) && derived.insert(d) {
            next.extend(ops_after(&index.names, d, k).iter().copied().filter(|j| *j < call));
        }
    }
    derived.remove(&v);
    derived
}

fn derived_before(ops: &[Op], call: usize, v: ValueId) -> BTreeSet<ValueId> {
    let mut derived: BTreeSet<ValueId> = [v].into_iter().collect();
    let mut vs = Vec::new();
    for op in &ops[..call] {
        if crate::render_native_move::bookkeeping(op) {
            continue;
        }
        if let Some(d) = crate::mir_ops::defined_value(op) {
            vs.clear();
            crate::mir_ops::op_values(op, &mut vs);
            if vs.iter().any(|x| *x != d && derived.contains(x)) {
                derived.insert(d);
            }
        }
    }
    derived.remove(&v);
    derived
}

fn next_value(func: &MirFunction) -> u32 {
    let mut max = func.params.iter().map(|p| p.value.0).max().unwrap_or(0);
    for op in &func.ops {
        for v in values(op) {
            max = max.max(v.0);
        }
    }
    max + 1
}

fn region_of(ops: &[Op], end: usize) -> Option<(usize, Option<usize>)> {
    let mut depth = 0i32;
    let mut els = None;
    for k in (0..=end).rev() {
        match ops[k] {
            Op::EndIf { .. } => depth += 1,
            Op::Else { .. } if depth == 1 => els = Some(k),
            Op::IfThen { .. } => {
                depth -= 1;
                if depth == 0 {
                    return Some((k, els));
                }
            }
            _ => {}
        }
    }
    None
}

fn hands_over(ops: &[Op], s: ValueId, owned: &Modes<'_>) -> bool {
    ops.iter().any(|op| match op {
        Op::CallFn { args, .. } | Op::CallIndirect { args, .. } => {
            args.iter().enumerate().any(|(k, a)| matches!(a, crate::CallArg::Handle(v) if *v == s) && owned.moves(op, k))
        }
        _ => false,
    })
}

fn sink_join_releases(func: &MirFunction, owned: &Modes<'_>) -> MirFunction {
    let mut f = func.clone();
    'again: loop {
        for j in 1..f.ops.len() {
            let Op::Drop { v: s } = f.ops[j] else { continue };
            if !matches!(f.ops[j - 1], Op::EndIf { .. }) {
                continue;
            }
            let Some((start, Some(els))) = region_of(&f.ops, j - 1) else { continue };
            let Op::IfThen { dst: Some(merge), .. } = f.ops[start] else { continue };
            let joins = match f.ops.get(j + 1) {
                Some(Op::SetLocal { local, src }) => *local == s && *src == merge,
                Some(Op::Else { val } | Op::EndIf { val }) => *val == Some(merge),
                _ => false,
            };
            let region = &f.ops[start..j];
            let exits = region.iter().any(|op| matches!(op, Op::Return { .. } | Op::LoopBreakUnless { .. }));
            let yields_s = [els, j - 1].iter().any(|&k| matches!(f.ops[k], Op::Else { val } | Op::EndIf { val } if val == Some(s)));
            if !joins || exits || yields_s || !hands_over(region, s, owned) {
                continue;
            }
            f.ops.remove(j);
            f.ops.insert(j - 1, Op::Drop { v: s });
            f.ops.insert(els, Op::Drop { v: s });
            continue 'again;
        }
        return f;
    }
}

fn move_at_sites(func: &MirFunction, owned: &Modes<'_>) -> MirFunction {
    let mut f = func.clone();
    let mut fresh = next_value(&f);
    let mut depth = depths(&f);
    let mut i = 0;
    while i < f.ops.len() {
        let (Op::CallFn { args, .. } | Op::CallIndirect { args, .. }) = &f.ops[i] else {
            i += 1;
            continue;
        };
        let Some(modes) = owned.of(&f.ops[i]) else {
            i += 1;
            continue;
        };
        let moved: Vec<(usize, ValueId)> = args
            .iter()
            .enumerate()
            .filter_map(|(k, a)| match a {
                crate::CallArg::Handle(v) if modes.get(k).copied().unwrap_or(false) => Some((k, *v)),
                _ => None,
            })
            .collect();
        let mut call = i;
        let mut consumes = Vec::new();
        for (k, v) in moved {
            match release_after(&f, call, v, &depth) {
                Some(j) => {
                    f.ops.remove(j);
                    depth.remove(j);
                    consumes.push(v);
                }
                None => {
                    let t = ValueId(fresh);
                    fresh += 1;
                    f.ops.insert(call, Op::Dup { dst: t, src: v });
                    depth.insert(call, depth[call]);
                    call += 1;
                    if let Op::CallFn { args, .. } | Op::CallIndirect { args, .. } = &mut f.ops[call] {
                        args[k] = crate::CallArg::Handle(t);
                    }
                    consumes.push(t);
                }
            }
        }
        for (n, v) in consumes.into_iter().enumerate() {
            f.ops.insert(call + 1 + n, Op::Consume { v });
            depth.insert(call + 1 + n, depth[call]);
            f.call_moves.insert(call + 1 + n);
        }
        i = call + 1;
    }
    f
}

pub(crate) struct Modes<'t> {
    by_name: BTreeMap<String, Vec<bool>>,
    table: &'t [(String, Vec<bool>)],
}

impl Modes<'_> {
    fn possible<'a>(&'a self, args: &'a [crate::CallArg]) -> impl Iterator<Item = &'a str> + 'a {
        self.table
            .iter()
            .filter(move |(_, shape)| {
                shape.len() == args.len()
                    && shape.iter().zip(args).all(|(h, a)| *h == matches!(a, crate::CallArg::Handle(_)))
            })
            .map(|(n, _)| n.as_str())
    }

    fn of(&self, op: &Op) -> Option<Vec<bool>> {
        match op {
            Op::CallFn { name, .. } => self.by_name.get(name.as_str()).cloned(),
            Op::CallIndirect { args, .. } => match self.possible(args).collect::<Vec<_>>().as_slice() {
                [one] => self.by_name.get(*one).cloned(),
                _ => None,
            },
            _ => None,
        }
    }

    fn moves(&self, op: &Op, k: usize) -> bool {
        self.of(op).is_some_and(|m| m.get(k).copied().unwrap_or(false))
    }

    fn disagreeing(&self, functions: &[MirFunction]) -> BTreeSet<String> {
        let mut out = BTreeSet::new();
        for op in functions.iter().flat_map(|f| f.ops.iter()) {
            let Op::CallIndirect { args, .. } = op else { continue };
            let callees: Vec<&str> = self.possible(args).collect();
            if callees.len() > 1 {
                out.extend(callees.iter().filter(|c| self.by_name.contains_key(**c)).map(|c| c.to_string()));
            }
        }
        out
    }
}

pub(crate) fn rewrite(functions: &mut [MirFunction], own: &BTreeSet<String>, sigs: &crate::render_native::NativeSigs) {
    if crate::render_native_move::drill_no_moves() {
        return;
    }
    let taken = taken_functions(functions);
    let (dying, kept) = dying_and_kept(functions);
    DYING_SITES.with(|d| *d.borrow_mut() = dying); JUDGED.with(|j| j.borrow_mut().clear());
    BODIES.with(|d| *d.borrow_mut() = functions.iter().map(|f| f.name.clone()).collect());
    NATIVE_RESULTS.with(|d| *d.borrow_mut() = native_result_params(sigs));
    let reached_otherwise = reached_otherwise(functions);
    let table = closure_table(functions, &taken);
    let not_handle = not_handle_positions(functions, &table);
    let hands_at = |f: &MirFunction, k: usize| !taken.contains(&f.name) && !kept.contains(&(f.name.clone(), k));
    let representation_pinned = crate::native_hof::representation_adapters_needed(functions, sigs);
    let mut pinned: BTreeSet<String> = BTreeSet::new();
    loop {
        let closure = |f: &MirFunction| {
            taken.contains(&f.name) && crate::lambda_sigs::get(&f.name).is_some() && !pinned.contains(&f.name)
        };
        let eligible = |f: &MirFunction| {
            f.name != "main" && !representation_pinned.contains(&f.name)
                && crate::fan_native::arm(&f.name).is_none()
                && (!f.name.contains('.') || own.contains(&f.name))
                && (closure(f) || (!taken.contains(&f.name) && !reached_otherwise.contains(&f.name)))
                && crate::native_hof::of(&f.name).is_none()
        };
        let takes_at = |f: &MirFunction, k: usize| {
            !not_handle.contains(&(f.name.clone(), k)) && !(closure(f) && k == 0) && !native_result(&f.name, k)
        };
        let Some((best, owned)) = solve_modes(functions, &table, &eligible, &takes_at, &hands_at) else {
            let closures: Vec<String> = functions.iter().filter(|f| closure(f)).map(|f| f.name.clone()).collect();
            if closures.is_empty() {
                return;
            }
            pinned.extend(closures);
            continue;
        };
        let disagree = owned.disagreeing(&best);
        if disagree.is_empty() {
            functions.clone_from_slice(&best);
            return;
        }
        pinned.extend(disagree);
    }
}

fn no_new_violations(before: &MirFunction, after: &MirFunction) -> bool {
    if before == after {
        return true;
    }
    if crate::certificate::ownership_certificate_with_poison(after).1
        && !crate::certificate::ownership_certificate_with_poison(before).1 { return false; }
    let Err(found) = crate::verify_ownership(after) else { return true };
    if before.ops == after.ops && before.owned_params == after.owned_params {
        return true;
    }
    let known: BTreeSet<(ValueId, String)> = match crate::verify_ownership(before) {
        Ok(()) => BTreeSet::new(),
        Err(vs) => vs.iter().map(|v| (v.value, format!("{:?}", v.kind))).collect(),
    };
    found.iter().all(|v| known.contains(&(v.value, format!("{:?}", v.kind))))
}

fn solve_modes<'t>(
    functions: &[MirFunction],
    table: &'t [(String, Vec<bool>)],
    eligible: &dyn Fn(&MirFunction) -> bool,
    takes_at: &dyn Fn(&MirFunction, usize) -> bool,
    hands_at: &dyn Fn(&MirFunction, usize) -> bool,
) -> Option<(Vec<MirFunction>, Modes<'t>)> {
    let solve = |start: BTreeMap<String, Vec<bool>>, strict: bool| -> Option<(Vec<MirFunction>, Modes<'t>)> {
        let mut owned = Modes { by_name: start, table };
        let mut next: Vec<MirFunction>;
        let mut rounds = 0;
        loop {
            next = functions
                .iter()
                .map(|f| {
                    let takes = |k: usize| takes_at(f, k);
                    let hands = |k: usize| hands_at(f, k);
                    if eligible(f) { own_params(f, &takes, &hands, &owned).unwrap_or_else(|| f.clone()) } else { f.clone() }
                })
                .collect();
            let modes: BTreeMap<String, Vec<bool>> = next
                .iter()
                .filter(|f| !f.owned_params.is_empty())
                .map(|f| (f.name.clone(), f.params.iter().map(|p| f.owned_params.contains(&p.value)).collect()))
                .collect();
            if modes == owned.by_name {
                break;
            }
            if rounds == 8 {
                if strict {
                    return None;
                }
                break;
            }
            rounds += 1;
            owned.by_name = modes;
        }
        if owned.by_name.is_empty() {
            return Some((functions.to_vec(), owned));
        }
        for (f, before) in next.iter_mut().zip(functions) {
            let sunk = move_at_sites(&sink_join_releases(f, &owned), &owned);
            let accepted = no_new_violations(before, &sunk) && !newly_poisoned(before, &sunk);
            let moved = if accepted { sunk } else { move_at_sites(f, &owned) };
            if !accepted && !no_new_violations(before, &moved) {
                return None;
            }
            *f = moved;
        }
        Some((next, owned))
    };
    let up = solve(BTreeMap::new(), false)?;
    let top: BTreeMap<String, Vec<bool>> = functions
        .iter()
        .filter(|f| eligible(f))
        .map(|f| (f.name.clone(), (0..f.params.len()).map(|k| f.params[k].repr.is_heap() && takes_at(f, k)).collect()))
        .collect();
    let owned_count = |fs: &[MirFunction]| fs.iter().map(|f| f.owned_params.len()).sum::<usize>();
    Some(match solve(top, true) {
        Some(down) if owned_count(&down.0) > owned_count(&up.0) => down,
        _ => up,
    })
}

include!("native_move_params_sites.rs");
