use crate::{MirFunction, Op, ValueId};
use std::collections::{BTreeSet, HashMap};

pub(crate) fn successors(func: &MirFunction) -> Option<Succ> {
    let cached = FLOW.with(|f| f.borrow().as_ref().filter(|c| c.key == flow_key(func)).map(|c| c.succ.clone()));
    cached.unwrap_or_else(|| compute_successors(func).map(std::rc::Rc::new))
}

pub(crate) type Succ = std::rc::Rc<Vec<Vec<usize>>>;

fn compute_successors(func: &MirFunction) -> Option<Vec<Vec<usize>>> {
    let n = func.ops.len();
    let mut succ: Vec<Vec<usize>> = (0..n).map(|i| if i + 1 < n { vec![i + 1] } else { Vec::new() }).collect();
    let mut ifs: Vec<(usize, Option<usize>)> = Vec::new();
    let mut loops: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut extents: Vec<(usize, usize)> = Vec::new();
    for (i, op) in func.ops.iter().enumerate() {
        match op {
            Op::IfThen { .. } => ifs.push((i, None)),
            Op::Else { .. } => ifs.last_mut()?.1 = Some(i),
            Op::EndIf { .. } => {
                let (start, els) = ifs.pop()?;
                match els {
                    Some(e) => {
                        succ[e] = vec![i];
                        succ[start].push(e + 1);
                    }
                    None => succ[start].push(i),
                }
            }
            Op::LoopStart => loops.push((i, Vec::new())),
            Op::LoopBreakUnless { .. } => loops.last_mut()?.1.push(i),
            Op::LoopEnd => {
                let (start, breaks) = loops.pop()?;
                extents.push((start, i));
                succ[i] = vec![start + 1];
                for b in breaks {
                    if i + 1 < n {
                        succ[b].push(i + 1);
                    }
                }
            }
            Op::Return { .. } => succ[i].clear(),
            op if ends_process(op) => succ[i].clear(),
            _ => {}
        }
    }
    if !(ifs.is_empty() && loops.is_empty()) {
        return None;
    }
    for i in crate::render_native_addr::flag_exits(func) {
        let (_, end) = extents.iter().filter(|(s, e)| *s < i && i < *e).min_by_key(|(s, e)| e - s)?;
        succ[i] = if end + 1 < n { vec![end + 1] } else { Vec::new() };
    }
    Some(succ)
}

/// The values each op mentions, defines or releases, by value: what every scan for one value's
/// uses reads instead of walking the whole function again.
pub(crate) struct UseIndex {
    pub(crate) readers: HashMap<ValueId, Vec<usize>>,
    pub(crate) names: HashMap<ValueId, Vec<usize>>,
    pub(crate) binds: HashMap<ValueId, Vec<usize>>,
    pub(crate) preds: Vec<Vec<usize>>,
}

fn note(index: &mut HashMap<ValueId, Vec<usize>>, v: ValueId, at: usize) {
    let ops = index.entry(v).or_default();
    if ops.last() != Some(&at) {
        ops.push(at);
    }
}

fn index_uses(func: &MirFunction) -> UseIndex {
    let (mut readers, mut names, mut binds) = (HashMap::new(), HashMap::new(), HashMap::new());
    let mut vs = Vec::new();
    for (i, op) in func.ops.iter().enumerate() {
        vs.clear();
        crate::mir_ops::op_reads(op, &mut vs);
        vs.iter().for_each(|v| note(&mut readers, *v, i));
        vs.clear();
        crate::mir_ops::op_values(op, &mut vs);
        vs.iter().for_each(|v| note(&mut names, *v, i));
        if let Op::SetLocal { local, .. } = op {
            note(&mut binds, *local, i);
        }
        if let Some(d) = crate::mir_ops::defined_value(op) {
            note(&mut binds, d, i);
        }
    }
    let mut preds = vec![Vec::new(); func.ops.len()];
    if let Some(succ) = successors(func) {
        for (i, to) in succ.iter().enumerate() {
            to.iter().for_each(|&s| preds[s].push(i));
        }
    }
    UseIndex { readers, names, binds, preds }
}

pub(crate) fn uses(func: &MirFunction) -> std::rc::Rc<UseIndex> {
    per_function(func, "uses", || index_uses(func))
}

/// [`uses`] inside a [`FlowScope`] of `func`; outside one it would be built for a single answer.
pub(crate) fn scoped_uses(func: &MirFunction) -> Option<std::rc::Rc<UseIndex>> {
    let scoped = FLOW.with(|f| f.borrow().as_ref().is_some_and(|c| c.key == flow_key(func)));
    scoped.then(|| uses(func))
}

pub(crate) fn ops_of(index: &HashMap<ValueId, Vec<usize>>, v: ValueId) -> &[usize] {
    index.get(&v).map_or(&[], |ops| ops.as_slice())
}

/// The ops after `at` that mention `v`.
pub(crate) fn ops_after(index: &HashMap<ValueId, Vec<usize>>, v: ValueId, at: usize) -> &[usize] {
    let ops = ops_of(index, v);
    &ops[ops.partition_point(|&k| k <= at)..]
}

fn referring(func: &MirFunction, src: ValueId) -> BTreeSet<ValueId> {
    let index = uses(func);
    let mut set: BTreeSet<ValueId> = std::iter::once(src).collect();
    let mut work = vec![src];
    while let Some(v) = work.pop() {
        for &k in ops_of(&index.readers, v) {
            let named = match &func.ops[k] {
                Op::Dup { .. } | Op::CallFn { .. } | Op::Call { .. } => None,
                Op::SetLocal { local, .. } => Some(*local),
                op => crate::mir_ops::defined_value(op),
            };
            work.extend(named.filter(|d| set.insert(*d)));
        }
    }
    set
}

pub(crate) fn live_after(func: &MirFunction, at: usize, src: ValueId) -> bool {
    cached_after(func, at, src, false).unwrap_or_else(|| live_after_sites(func, src)(at))
}

struct FlowCache {
    key: (usize, usize),
    succ: Option<Succ>,
    live: std::collections::HashMap<(ValueId, bool), std::rc::Rc<Live>>,
    facts: std::collections::HashMap<&'static str, std::rc::Rc<dyn std::any::Any>>,
}

thread_local! {
    static FLOW: std::cell::RefCell<Option<FlowCache>> = const { std::cell::RefCell::new(None) };
}

fn flow_key(func: &MirFunction) -> (usize, usize) {
    (func.ops.as_ptr() as usize, func.ops.len())
}

pub(crate) struct FlowScope(Option<FlowCache>);

impl FlowScope {
    pub(crate) fn enter(func: &MirFunction) -> FlowScope {
        let succ = compute_successors(func).map(std::rc::Rc::new);
        let cache = FlowCache { key: flow_key(func), succ, live: Default::default(), facts: Default::default() };
        FlowScope(FLOW.with(|f| f.borrow_mut().replace(cache)))
    }
}

impl Drop for FlowScope {
    fn drop(&mut self) {
        let outer = self.0.take();
        FLOW.with(|f| *f.borrow_mut() = outer);
    }
}

pub(crate) fn per_function<T: 'static>(func: &MirFunction, name: &'static str, make: impl FnOnce() -> T) -> std::rc::Rc<T> {
    let scoped = |f: &Option<FlowCache>| f.as_ref().is_some_and(|c| c.key == flow_key(func));
    let hit = FLOW.with(|f| f.borrow().as_ref().filter(|c| c.key == flow_key(func)).and_then(|c| c.facts.get(name).cloned()));
    if let Some(Ok(fact)) = hit.map(|any| any.downcast::<T>()) {
        return fact;
    }
    let made = std::rc::Rc::new(make());
    FLOW.with(|f| {
        let mut f = f.borrow_mut();
        if scoped(&f) {
            f.as_mut().expect("scoped").facts.insert(name, made.clone());
        }
    });
    made
}

fn cached_after(func: &MirFunction, at: usize, src: ValueId, def_ends: bool) -> Option<bool> {
    let (succ, known) = FLOW.with(|f| {
        let f = f.borrow();
        let cache = f.as_ref().filter(|c| c.key == flow_key(func))?;
        Some((cache.succ.clone(), cache.live.get(&(src, def_ends)).cloned()))
    })?;
    let Some(succ) = succ else { return Some(true) };
    let live = known.unwrap_or_else(|| {
        let live = std::rc::Rc::new(live_in(func, src, def_ends));
        FLOW.with(|f| {
            if let Some(cache) = f.borrow_mut().as_mut() {
                cache.live.insert((src, def_ends), live.clone());
            }
        });
        live
    });
    Some(succ[at].iter().any(|s| live.contains(s)))
}

pub(crate) fn live_after_sites(func: &MirFunction, src: ValueId) -> impl Fn(usize) -> bool {
    let flow = successors(func).map(|succ| {
        let live = live_in(func, src, false);
        (succ, live)
    });
    move |at| match &flow {
        None => true,
        Some((succ, live)) => succ[at].iter().any(|s| live.contains(s)),
    }
}

pub(crate) fn bound_read_after(func: &MirFunction, at: usize, src: ValueId) -> bool {
    if let Some(answer) = cached_after(func, at, src, true) {
        return answer;
    }
    let Some(succ) = successors(func) else { return true };
    let live = live_in(func, src, true);
    succ[at].iter().any(|s| live.contains(s))
}

fn rebinding_def(func: &MirFunction, src: ValueId, refs: &BTreeSet<ValueId>, index: &UseIndex) -> Option<usize> {
    let mut defs = ops_of(&index.binds, src).iter().copied().filter(|&i| crate::mir_ops::defined_value(&func.ops[i]) == Some(src));
    let at = defs.next()?;
    let bound_to_local =
        refs.iter().any(|r| ops_of(&index.binds, *r).iter().any(|&i| matches!(&func.ops[i], Op::SetLocal { local, .. } if local == r)));
    let mut reads = Vec::new();
    crate::mir_ops::op_reads(&func.ops[at], &mut reads);
    (defs.next().is_none() && !bound_to_local && !reads.iter().any(|r| refs.contains(r))).then_some(at)
}

type Live = std::collections::HashSet<usize>;

fn live_in(func: &MirFunction, src: ValueId, def_ends: bool) -> Live {
    let index = uses(func);
    let refs = referring(func, src);
    let def = if def_ends { rebinding_def(func, src, &refs, &index) } else { None };
    let kills = |i: usize| {
        let op = &func.ops[i];
        if def == Some(i) || matches!(op, Op::SetLocal { local, src: s } if *local == src && *s != src) {
            return true;
        }
        let mut vs = Vec::new();
        crate::render_native_move::bookkeeping(op)
            && !matches!(op, Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. })
            && {
                crate::mir_ops::op_values(op, &mut vs);
                vs == [src]
            }
    };
    let killed: Live = ops_of(&index.names, src).iter().chain(ops_of(&index.binds, src)).copied().filter(|&i| kills(i)).collect();
    let named = ops_of(&index.names, src).iter().copied().filter(|&i| crate::mir_ops::defined_value(&func.ops[i]) != Some(src));
    let read = refs.iter().flat_map(|r| ops_of(&index.readers, *r).iter().copied());
    let mut live = Live::new();
    let mut work: Vec<usize> = named.chain(read).filter(|i| !killed.contains(i)).filter(|&i| live.insert(i)).collect();
    while let Some(i) = work.pop() {
        for &p in &index.preds[i] {
            if !killed.contains(&p) && live.insert(p) {
                work.push(p);
            }
        }
    }
    live
}

pub(crate) fn dead_arm_starts(func: &MirFunction, src: ValueId) -> Vec<usize> {
    if successors(func).is_none() {
        return Vec::new();
    }
    let live = live_in(func, src, false);
    let mut ifs: Vec<usize> = Vec::new();
    let mut out = Vec::new();
    for (i, op) in func.ops.iter().enumerate() {
        match op {
            Op::IfThen { .. } => {
                ifs.push(i);
                if live.contains(&i) && !live.contains(&(i + 1)) {
                    out.push(i + 1);
                }
            }
            Op::Else { .. } => {
                if ifs.last().is_some_and(|b| live.contains(b)) && !live.contains(&(i + 1)) {
                    out.push(i + 1);
                }
            }
            Op::EndIf { .. } => {
                ifs.pop();
            }
            _ => {}
        }
    }
    out
}

pub(crate) fn dead_after(
    func: &MirFunction,
    at: usize,
    src: ValueId,
    borrow_arms: &std::collections::BTreeSet<ValueId>,
) -> bool {
    if crate::render_native_move::drill_no_moves() || force_moves() {
        return force_moves();
    }
    let borrowed_param = func.params.iter().any(|p| p.value == src) && !func.owned_params.contains(&src);
    let joined = joined_copy(func, src, borrow_arms);
    !borrowed_param && !joined && func.ret != Some(src) && !live_after(func, at, src)
}

/// Whether a branch that lends its result copies `src`.
pub(crate) fn joined_copy(func: &MirFunction, src: ValueId, borrow_arms: &BTreeSet<ValueId>) -> bool {
    !borrow_arms.is_empty()
        && ops_of(&uses(func).readers, src)
            .iter()
            .any(|&k| matches!(&func.ops[k], Op::Dup { dst, src: s } if *s == src && borrow_arms.contains(dst)))
}

fn force_moves() -> bool {
    almide_base::env::flag("ALMIDE_NATIVE_DRILL_FORCE_MOVES")
}

pub(crate) fn reinit_reads(func: &MirFunction, at: usize) -> BTreeSet<ValueId> {
    let mut reads = Vec::new();
    crate::mir_ops::op_reads(&func.ops[at], &mut reads);
    let rebound = per_function(func, "rebound", || -> BTreeSet<ValueId> {
        func.params
            .iter()
            .map(|p| p.value)
            .chain(func.ops.iter().filter_map(|op| match op {
                Op::SetLocal { local, .. } => Some(*local),
                _ => None,
            }))
            .collect()
    });
    let candidates: BTreeSet<ValueId> = reads.into_iter().filter(|v| rebound.contains(v)).collect();
    if candidates.is_empty() {
        return candidates;
    }
    let Some(succ) = successors(func) else { return BTreeSet::new() };
    candidates.into_iter().filter(|v| rebound_before_named(func, &succ, at, *v)).collect()
}

fn rebound_before_named(func: &MirFunction, succ: &[Vec<usize>], at: usize, v: ValueId) -> bool {
    let refs = referring(func, v);
    let returned = func.ret == Some(v);
    if returned && succ[at].is_empty() {
        return false;
    }
    let mut seen = vec![false; func.ops.len()];
    let mut work: Vec<usize> = succ[at].clone();
    while let Some(i) = work.pop() {
        if std::mem::replace(&mut seen[i], true) {
            continue;
        }
        let op = &func.ops[i];
        let mut vs = Vec::new();
        crate::mir_ops::op_values(op, &mut vs);
        if crate::render_native_move::bookkeeping(op)
            && !matches!(op, Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. })
            && vs == [v]
        {
            work.extend(succ[i].iter().copied());
            continue;
        }
        match op {
            Op::SetLocal { local, src } if *local == v => {
                if refs.contains(src) || crate::render_native_inplace::refills(func, i) {
                    return false;
                }
                continue;
            }
            _ if crate::mir_ops::defined_value(op) == Some(v) && !matches!(op, Op::SetLocal { .. }) => {
                let mut reads = Vec::new();
                crate::mir_ops::op_reads(op, &mut reads);
                if reads.iter().any(|r| refs.contains(r)) {
                    return false;
                }
                continue;
            }
            _ => {}
        }
        let mut reads = Vec::new();
        crate::mir_ops::op_reads(op, &mut reads);
        if vs.contains(&v) || reads.iter().any(|r| refs.contains(r)) || (returned && succ[i].is_empty()) {
            return false;
        }
        work.extend(succ[i].iter().copied());
    }
    true
}

pub(crate) fn last_use_on_every_path(func: &MirFunction, p: ValueId, at: &[usize]) -> bool {
    let Some(succ) = successors(func) else { return false };
    if func.ops.is_empty() {
        return false;
    }
    let live = live_in(func, p, false);
    if at.iter().any(|&i| succ[i].iter().any(|s| live.contains(s))) {
        return false;
    }
    let mut seen = vec![false; func.ops.len()];
    let mut work = vec![0usize];
    while let Some(i) = work.pop() {
        if std::mem::replace(&mut seen[i], true) || at.contains(&i) {
            continue;
        }
        if ends_process(&func.ops[i]) {
            continue;
        }
        if succ[i].is_empty() {
            return false;
        }
        work.extend(succ[i].iter().copied());
    }
    true
}

fn ends_process(op: &Op) -> bool {
    matches!(op, Op::Prim { kind: crate::PrimKind::Die | crate::PrimKind::ProcExit, dst: None, .. })
}

#[cfg(test)]
mod dying_arm_tests {
    use super::*;
    use crate::{CallArg, PrimKind};

    fn fallible_fold(failing_arm: Op) -> MirFunction {
        let v = ValueId;
        MirFunction {
            name: "f".into(),
            ops: vec![
                Op::LoopStart,
                Op::Dup { dst: v(2), src: v(1) },
                Op::CallFn { dst: Some(v(3)), name: "step".into(), args: vec![CallArg::Handle(v(2))], result: None },
                Op::IfThen { cond: v(9), dst: None },
                failing_arm,
                Op::Else { val: None },
                Op::Drop { v: v(1) },
                Op::SetLocal { local: v(1), src: v(3) },
                Op::EndIf { val: None },
                Op::LoopEnd,
            ],
            ..Default::default()
        }
    }

    #[test]
    fn a_dying_arm_does_not_keep_the_accumulator_live_into_the_next_round() {
        let dies = fallible_fold(Op::Prim { kind: PrimKind::Die, dst: None, args: vec![ValueId(8)] });
        assert!(!live_after(&dies, 1, ValueId(1)), "the copy is the accumulator's last read");
        let falls = fallible_fold(Op::ConstInt { dst: ValueId(8), value: 0 });
        assert!(live_after(&falls, 1, ValueId(1)));
    }
}
