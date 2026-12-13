use crate::render_native::{NativeSigKind, NativeSigs};
use crate::{CallArg, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static SLOTS: std::cell::RefCell<BTreeMap<String, BTreeSet<ValueId>>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub(crate) fn of(f: &MirFunction) -> BTreeSet<ValueId> {
    SLOTS.with(|m| m.borrow().get(&f.name).cloned().unwrap_or_default())
}

pub(crate) fn rewrite(functions: &mut [MirFunction], sigs: &NativeSigs) {
    SLOTS.with(|m| m.borrow_mut().clear());
    for f in functions.iter_mut() {
        let Some((kinds, _)) = sigs.get(&f.name) else { continue };
        if !f.owned_params.is_empty() || !f.inout_params.is_empty() || kinds.len() != f.params.len() {
            continue;
        }
        for (k, kind) in kinds.iter().enumerate() {
            if !matches!(kind, NativeSigKind::Rec(_)) {
                continue;
            }
            let Some((g, s, payloads)) = borrow_slot(f, k) else { continue };
            let before = of(f);
            let mut slots = before.clone();
            slots.insert(s);
            SLOTS.with(|m| m.borrow_mut().insert(f.name.clone(), slots));
            let reads = crate::render_native_borrow_read::borrow_reads(&g);
            if payloads.iter().all(|p| reads.contains(p)) {
                *f = g;
            } else {
                SLOTS.with(|m| m.borrow_mut().insert(f.name.clone(), before));
            }
        }
    }
}

fn values(op: &Op) -> Vec<ValueId> {
    let mut out = Vec::new();
    crate::mir_ops::op_values(op, &mut out);
    out
}

fn depths(f: &MirFunction) -> Vec<i32> {
    let mut d = 0i32;
    f.ops
        .iter()
        .map(|op| {
            if matches!(op, Op::EndIf { .. } | Op::LoopEnd) {
                d -= 1;
            }
            let here = if matches!(op, Op::Else { .. }) { d - 1 } else { d };
            if matches!(op, Op::IfThen { .. } | Op::LoopStart) {
                d += 1;
            }
            here
        })
        .collect()
}

fn borrow_slot(f: &MirFunction, k: usize) -> Option<(MirFunction, ValueId, Vec<ValueId>)> {
    let p = f.params[k].value;
    let named: Vec<usize> = (0..f.ops.len()).filter(|&i| values(&f.ops[i]).contains(&p)).collect();
    let [entry] = named.as_slice() else { return None };
    let Op::Dup { dst: s, src } = f.ops[*entry] else { return None };
    if src != p || depths(f)[*entry] != 0 || f.ret == Some(s) {
        return None;
    }
    let plan = plan(f, s)?;
    let mut remove: BTreeSet<usize> = plan.removed;
    remove.insert(*entry);
    let mut ops = Vec::with_capacity(f.ops.len());
    for (i, op) in f.ops.iter().enumerate() {
        if remove.contains(&i) {
            continue;
        }
        match (op, plan.rebinds.get(&i)) {
            (Op::SetLocal { local, .. }, Some(&payload)) => ops.push(Op::SetLocal { local: *local, src: payload }),
            _ => ops.push(op.clone()),
        }
    }
    let mut g = f.clone();
    g.ops = ops;
    g.params[k].value = s;
    Some((g, s, plan.rebinds.values().copied().collect()))
}

struct Plan {
    removed: BTreeSet<usize>,
    rebinds: BTreeMap<usize, ValueId>,
}

fn plan(f: &MirFunction, s: ValueId) -> Option<Plan> {
    let roots = crate::render_native_borrow_read::roots(f);
    let guarded = crate::native_borrowed_tco::slot_guarded_reads(f, &BTreeSet::from([s]), &BTreeMap::new());
    let defs: BTreeMap<ValueId, usize> = f
        .ops
        .iter()
        .enumerate()
        .filter_map(|(i, op)| crate::mir_ops::defined_value(op).map(|v| (v, i)))
        .collect();
    let mut removed = BTreeSet::new();
    let mut rebinds = BTreeMap::new();
    let mut chain_values = BTreeSet::new();
    for (i, op) in f.ops.iter().enumerate() {
        if !values(op).contains(&s) {
            continue;
        }
        match op {
            Op::Dup { dst, .. } if *dst == s => {}
            Op::Prim { kind: PrimKind::Handle, args, .. } if args.as_slice() == [s] => {}
            Op::ListGetScalar { list, idx, .. } if *list == s && *idx != s => {}
            Op::CallFn { name, args, .. } if only_lends(name, args, s) => {}
            Op::SetLocal { local, src } if *local == s => {
                let (payload, chain) = payload_chain(f, *src, &defs)?;
                let Op::Prim { args, .. } = &f.ops[defs[&payload]] else { return None };
                if args.first().and_then(|a| roots.get(a)) != Some(&s) || !guarded.contains_key(&payload) {
                    return None;
                }
                rebinds.insert(i, payload);
                for v in chain {
                    removed.insert(defs[&v]);
                    chain_values.insert(v);
                }
            }
            op if crate::native_move_params::is_release(op, s) => {
                removed.insert(i);
            }
            _ => return None,
        }
    }
    chain_releases(f, &chain_values, &rebinds, &mut removed)?;
    (!rebinds.is_empty()).then_some(Plan { removed, rebinds })
}

fn only_lends(name: &str, args: &[CallArg], s: ValueId) -> bool {
    args.iter().enumerate().all(|(k, a)| match a {
        CallArg::Scalar(v) => *v != s,
        CallArg::Handle(v) => *v != s || !crate::native_hof::mutable_argument(name, k),
        CallArg::Imm(_) | CallArg::Label(_) => true,
    })
}

fn chain_releases(
    f: &MirFunction,
    chain_values: &BTreeSet<ValueId>,
    rebinds: &BTreeMap<usize, ValueId>,
    removed: &mut BTreeSet<usize>,
) -> Option<()> {
    for (i, op) in f.ops.iter().enumerate() {
        let named: Vec<ValueId> = values(op).into_iter().filter(|v| chain_values.contains(v)).collect();
        if named.is_empty() || removed.contains(&i) || rebinds.contains_key(&i) {
            continue;
        }
        if named.len() == 1 && crate::native_move_params::is_release(op, named[0]) {
            removed.insert(i);
            continue;
        }
        return None;
    }
    Some(())
}

fn payload_chain(f: &MirFunction, mut v: ValueId, defs: &BTreeMap<ValueId, usize>) -> Option<(ValueId, Vec<ValueId>)> {
    let mut chain = Vec::new();
    loop {
        match &f.ops[*defs.get(&v)?] {
            Op::Dup { dst, src } if *dst == v => {
                chain.push(v);
                v = *src;
            }
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } if *d == v && args.len() == 1 => {
                return (!chain.is_empty()).then_some((v, chain));
            }
            _ => return None,
        }
    }
}
