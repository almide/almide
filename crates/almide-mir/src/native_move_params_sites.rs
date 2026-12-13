thread_local! {
    static DYING_SITES: std::cell::RefCell<BTreeSet<(String, usize)>> = const { std::cell::RefCell::new(BTreeSet::new()) };
}

thread_local! {
    static NATIVE_RESULTS: std::cell::RefCell<BTreeSet<(String, usize)>> = const { std::cell::RefCell::new(BTreeSet::new()) };
}

thread_local! {
    static BODIES: std::cell::RefCell<BTreeSet<String>> = const { std::cell::RefCell::new(BTreeSet::new()) };
}

fn has_body(name: &str) -> bool {
    BODIES.with(|d| d.borrow().contains(name))
}

pub(crate) fn has_program_body(name: &str) -> bool {
    has_body(name)
}

fn lent_copy(func: &MirFunction, at: usize, root: &BTreeMap<ValueId, ValueId>, closure_lent: &BTreeSet<ValueId>) -> bool {
    crate::render_native_borrow_read::lent_param_copy(func, at, root).is_some()
        || matches!(func.ops.get(at), Some(Op::Dup { dst, .. }) if closure_lent.contains(dst))
}

fn native_result(name: &str, k: usize) -> bool {
    NATIVE_RESULTS.with(|d| d.borrow().contains(&(name.to_string(), k)))
}

fn dying_at_every_site(name: &str, k: usize) -> bool {
    DYING_SITES.with(|d| d.borrow().contains(&(name.to_string(), k)))
}

fn dying_sites(functions: &[MirFunction]) -> BTreeSet<(String, usize)> {
    let mut seen: BTreeMap<(String, usize), bool> = BTreeMap::new();
    for f in functions {
        let depth = depths(f);
        for (i, op) in f.ops.iter().enumerate() {
            let Op::CallFn { name, args, .. } = op else { continue };
            for (k, a) in args.iter().enumerate() {
                let dies = matches!(a, crate::CallArg::Handle(v) if release_after(f, i, *v, &depth).is_some());
                *seen.entry((name.clone(), k)).or_insert(true) &= dies;
            }
        }
    }
    seen.into_iter().filter(|(_, d)| *d).map(|(s, _)| s).collect()
}

fn taken_functions(functions: &[MirFunction]) -> BTreeSet<String> {
    functions
        .iter()
        .flat_map(|f| f.ops.iter())
        .filter_map(|op| match op {
            Op::FuncRef { name, .. } => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn native_result_params(sigs: &crate::render_native::NativeSigs) -> BTreeSet<(String, usize)> {
    sigs.iter()
        .flat_map(|(name, (params, _))| {
            params
                .iter()
                .enumerate()
                .filter(|(_, p)| matches!(p, crate::render_native::NativeSigKind::Res | crate::render_native::NativeSigKind::ResStr))
                .map(move |(k, _)| (name.clone(), k))
        })
        .collect()
}

fn reached_otherwise(functions: &[MirFunction]) -> BTreeSet<String> {
    functions
        .iter()
        .flat_map(|f| f.ops.iter())
        .filter_map(|op| match op {
            Op::DropVariant { ty, .. } => Some(format!("__drop_{}", crate::lower::drop_fn_ident(ty))),
            Op::DropWrapperRec { drop_fn, .. } => Some(format!("__drop_{}", crate::lower::drop_fn_ident(drop_fn))),
            Op::CallFn { name, .. } if crate::fan_native::arm(name).is_some() => Some(name.clone()),
            _ => None,
        })
        .collect()
}

fn closure_table(functions: &[MirFunction], taken: &BTreeSet<String>) -> Vec<(String, Vec<bool>)> {
    functions
        .iter()
        .filter(|f| taken.contains(&f.name))
        .map(|f| (f.name.clone(), f.params.iter().map(|p| p.repr.is_heap()).collect()))
        .collect()
}

fn lent_only_values(f: &MirFunction) -> BTreeSet<ValueId> {
    let rebound: BTreeSet<ValueId> = f
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::SetLocal { local, .. } => Some(*local),
            _ => None,
        })
        .collect();
    let scalars: BTreeSet<ValueId> = f
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ConstInt { dst, .. } | Op::IntBinOp { dst, .. } => Some(*dst),
            _ => None,
        })
        .collect();
    let literals = f.ops.iter().filter_map(|op| match op {
        Op::ListLit { dst, elems } if !elems.is_empty() && !rebound.contains(dst) && elems.iter().all(|e| scalars.contains(e)) => Some(*dst),
        _ => None,
    });
    let untracked: BTreeSet<ValueId> = match crate::verify_ownership(f) {
        Ok(()) => BTreeSet::new(),
        Err(found) => found.iter().map(|v| v.value).collect(),
    };
    untracked.into_iter().chain(literals).collect()
}

fn site_callees<'o>(op: &'o Op, table: &[(String, Vec<bool>)]) -> Option<(Vec<String>, &'o [crate::CallArg])> {
    match op {
        Op::CallFn { name, args, .. } => Some((vec![name.clone()], args)),
        Op::CallIndirect { args, .. } => Some((
            table
                .iter()
                .filter(|(_, shape)| {
                    shape.len() == args.len() && shape.iter().zip(args.iter()).all(|(h, a)| *h == matches!(a, crate::CallArg::Handle(_)))
                })
                .map(|(n, _)| n.clone())
                .collect(),
            args,
        )),
        _ => None,
    }
}

fn not_handle_positions(functions: &[MirFunction], table: &[(String, Vec<bool>)]) -> BTreeSet<(String, usize)> {
    let mut out: BTreeSet<(String, usize)> = BTreeSet::new();
    for op in functions.iter().flat_map(|f| f.ops.iter()) {
        if let Op::CallFn { name, args, .. } = op {
            out.extend(args.iter().enumerate().filter(|(_, a)| !matches!(a, crate::CallArg::Handle(_))).map(|(k, _)| (name.clone(), k)));
        }
    }
    for f in functions {
        let lent = lent_only_values(f);
        for (callees, args) in f.ops.iter().filter_map(|op| site_callees(op, table)) {
            for (k, _) in args.iter().enumerate().filter(|(_, a)| matches!(a, crate::CallArg::Handle(v) if lent.contains(v))) {
                out.extend(callees.iter().map(|c| (c.clone(), k)));
            }
        }
    }
    out
}

fn kept_positions(functions: &[MirFunction]) -> BTreeSet<(String, usize)> {
    let mut kept: BTreeSet<(String, usize)> = BTreeSet::new();
    for f in functions {
        let depth = depths(f);
        for (i, op) in f.ops.iter().enumerate() {
            let Op::CallFn { name, args, .. } = op else { continue };
            for (k, a) in args.iter().enumerate() {
                if matches!(a, crate::CallArg::Handle(v) if release_after(f, i, *v, &depth).is_none()) {
                    kept.insert((name.clone(), k));
                }
            }
        }
    }
    kept
}

fn dead_arm_releases(func: &MirFunction, p: ValueId, given: &[usize]) -> Option<Vec<usize>> {
    if given.is_empty() || func.ret == Some(p) {
        return None;
    }
    let dead = crate::mir_liveness::dead_arm_starts(func, p);
    let mut ends = given.to_vec();
    ends.extend(dead.iter().copied());
    let covered = !dead.is_empty() && crate::mir_liveness::last_use_on_every_path(func, p, &ends);
    covered.then(|| given.iter().copied().chain(dead.iter().map(|&s| s - 1)).collect())
}

#[derive(Default)]
struct FieldGives {
    loads: Vec<usize>,
    at: Vec<usize>,
    stored: Vec<usize>,
}

fn every_path_gives(func: &MirFunction, depth: &[i32], lo: usize, hi: usize, d: i32, gives: &[usize]) -> bool {
    let close = |from: usize| (from + 1..hi).find(|&j| depth[j] == d && matches!(func.ops[j], Op::EndIf { .. } | Op::LoopEnd));
    let mut i = lo;
    while i < hi {
        match &func.ops[i] {
            Op::Return { .. } | Op::LoopBreakUnless { .. } => return false,
            _ if gives.contains(&i) => return true,
            Op::IfThen { .. } => {
                let Some(end) = close(i) else { return false };
                let els = (i + 1..end).find(|&j| depth[j] == d && matches!(func.ops[j], Op::Else { .. }));
                if els.is_some_and(|els| {
                    every_path_gives(func, depth, i + 1, els, d + 1, gives)
                        && every_path_gives(func, depth, els + 1, end, d + 1, gives)
                }) {
                    return true;
                }
                i = end;
            }
            Op::LoopStart => {
                let Some(end) = close(i) else { return false };
                i = end;
            }
            _ => {}
        }
        i += 1;
    }
    false
}

fn gives_wherever_loaded(func: &MirFunction, depth: &[i32], gives: &FieldGives) -> bool {
    let Some(&first) = gives.loads.first() else { return false };
    let d = depth[first];
    let hi = (first + 1..func.ops.len()).find(|&j| depth[j] < d).unwrap_or(func.ops.len());
    gives.loads.iter().all(|&l| l < hi) && every_path_gives(func, depth, first, hi, d, &gives.stored)
}

fn branch_close(func: &MirFunction, depth: &[i32], end: usize, k: usize, at_top: bool, gives: &FieldGives) -> Option<usize> {
    if depth[end] == 0 && at_top {
        return Some(end);
    }
    if !dying_at_every_site(&func.name, k) && !gives_wherever_loaded(func, depth, gives) {
        return None;
    }
    if depth[end] == 0 {
        return Some(end);
    }
    (end + 1..func.ops.len())
        .find(|&j| depth[j] == 0 && !matches!(func.ops[j], Op::Else { .. }))
        .filter(|&j| matches!(func.ops[j], Op::EndIf { .. }))
}

fn own_unnested(
    func: &MirFunction,
    takes: &dyn Fn(usize) -> bool,
    hands: &dyn Fn(usize) -> bool,
    owned: &Modes<'_>,
) -> Option<MirFunction> {
    let flat = crate::native_tail_unnest::unnest(func).filter(|g| no_new_violations(func, g))?;
    own_params(&flat, takes, hands, owned)
}

struct Judged {
    before: MirFunction,
    movable: Vec<(usize, usize)>,
    consumed: Vec<(usize, usize)>,
    verdict: (bool, bool),
}

thread_local! {
    static JUDGED: std::cell::RefCell<Vec<Judged>> = const { std::cell::RefCell::new(Vec::new()) };
}

fn judged(func: &MirFunction, after: &MirFunction, movable: &[(usize, usize)], consumed: &[(usize, usize)]) -> (bool, bool) {
    let same = |j: &Judged| j.movable == movable && j.consumed == consumed && j.before == *func;
    if let Some(verdict) = JUDGED.with(|j| j.borrow().iter().find(|j| same(j)).map(|j| j.verdict)) {
        return verdict;
    }
    let verified = crate::verify_ownership(after).is_ok();
    let verdict = (verified, verified && newly_poisoned(func, after));
    JUDGED.with(|j| j.borrow_mut().push(Judged {
        before: func.clone(),
        movable: movable.to_vec(),
        consumed: consumed.to_vec(),
        verdict,
    }));
    verdict
}
