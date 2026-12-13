use crate::lower::layout::{BLOCK_HEADER, SLOT_SIZE};
use crate::native_floor::FloorParam;
use crate::render_native::{var, NTy};
use crate::{CallArg, Init, IntOp, MirFunction, Op, PrimKind, ValueId};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[derive(Default)]
struct Entries {
    lists: BTreeMap<ValueId, Vec<ValueId>>,
    pairs: BTreeSet<ValueId>,
    handles: BTreeMap<ValueId, ValueId>,
    deferred: BTreeSet<ValueId>,
    unbuilt: BTreeMap<ValueId, NTy>,
}

thread_local! {
    static ENTRIES: RefCell<Entries> = RefCell::new(Entries::default());
}

pub(crate) fn begin(func: &MirFunction) {
    let found = entries(func);
    ENTRIES.with(|e| *e.borrow_mut() = found);
}

pub(crate) fn defer_pair(v: ValueId) -> bool {
    ENTRIES.with(|e| {
        let mut e = e.borrow_mut();
        let pair = e.pairs.contains(&v);
        if pair {
            e.deferred.insert(v);
        }
        pair
    })
}

pub(crate) fn is_deferred(v: ValueId) -> bool {
    ENTRIES.with(|e| e.borrow().deferred.contains(&v))
}

pub(crate) fn pair_of(h: ValueId) -> Option<String> {
    let p = ENTRIES.with(|e| {
        let e = e.borrow();
        e.handles.get(&h).copied().filter(|p| e.deferred.contains(p))
    })?;
    Some(format!("({0}_e0, {0}_e1)", var(p)))
}

pub(crate) fn leave_unbuilt(v: ValueId, elem: Option<NTy>) -> bool {
    ENTRIES.with(|e| {
        let mut e = e.borrow_mut();
        let ok = e.lists.get(&v).is_some_and(|pairs| match elem {
            Some(NTy::VecStr) => pairs.iter().all(|p| e.deferred.contains(p)),
            Some(NTy::Rec(j)) => crate::render_native_rec::field_count(j) == 2,
            _ => false,
        });
        if let (true, Some(t)) = (ok, elem) {
            e.unbuilt.insert(v, t);
        }
        ok
    })
}

pub(crate) fn unbuilt(v: ValueId) -> bool {
    ENTRIES.with(|e| e.borrow().unbuilt.contains_key(&v))
}

pub(crate) fn array_of(code: &str) -> Option<String> {
    ENTRIES.with(|e| {
        let e = e.borrow();
        let (v, t) = e.unbuilt.iter().find(|(v, _)| var(**v) == code)?;
        let n = e.lists.get(v)?.len();
        let pair = |k: usize| match t {
            NTy::VecStr => format!("{code}_e{k}"),
            _ => format!("({code}_e{k}.f0, {code}_e{k}.f1)"),
        };
        Some(format!("[{}]", (0..n).map(pair).collect::<Vec<_>>().join(", ")))
    })
}

fn entries(func: &MirFunction) -> Entries {
    let root = crate::render_native_borrow_read::roots(func);
    let consts: BTreeMap<ValueId, i64> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ConstInt { dst, value } => Some((*dst, *value)),
            _ => None,
        })
        .collect();
    let mut slot_of: BTreeMap<ValueId, (ValueId, i64)> = BTreeMap::new();
    for op in &func.ops {
        if let Op::IntBinOp { dst, op: IntOp::Add, a, b } = op {
            let (h, c) = if consts.contains_key(b) { (a, b) } else { (b, a) };
            if let (Some(base), Some(off)) = (root.get(h), consts.get(c)) {
                let k = (off - i64::from(BLOCK_HEADER)) / i64::from(SLOT_SIZE);
                slot_of.insert(*dst, (*base, k));
            }
        }
    }
    let mut stores: BTreeMap<ValueId, Vec<(usize, i64, ValueId)>> = BTreeMap::new();
    let mut stored: BTreeMap<usize, ValueId> = BTreeMap::new();
    for (j, op) in func.ops.iter().enumerate() {
        if let Op::Prim { kind: PrimKind::Store { width: 8 }, args, .. } = op {
            if let ([_, v], Some((b, k))) = (args.as_slice(), args.first().and_then(|a| slot_of.get(a))) {
                stores.entry(*b).or_default().push((j, *k, root.get(v).copied().unwrap_or(*v)));
                stored.insert(j, *v);
            }
        }
    }
    let alloc = |b: &ValueId| {
        func.ops.iter().enumerate().find_map(|(j, op)| match op {
            Op::Alloc { dst, init: Init::DynList { len } | Init::DynListStr { len }, .. } if dst == b => consts.get(len).map(|n| (j, *n)),
            _ => None,
        })
    };
    let other_reads = |b: ValueId| -> Vec<usize> {
        let mut reads = Vec::new();
        let mut out = Vec::new();
        for (j, op) in func.ops.iter().enumerate() {
            reads.clear();
            crate::mir_ops::op_reads(op, &mut reads);
            if !reads.iter().any(|v| *v == b || root.get(v) == Some(&b)) {
                continue;
            }
            let own = match op {
                Op::Prim { kind: PrimKind::Handle, args, .. } => args.as_slice() == [b],
                Op::IntBinOp { .. } => true,
                Op::Prim { kind: PrimKind::Store { .. }, args, .. } => args.first().and_then(|a| root.get(a)) == Some(&b),
                op => crate::render_native_move::bookkeeping(op),
            };
            if !own {
                out.push(j);
            }
        }
        out
    };
    let slots_once = |b: ValueId, n: i64| {
        let ks: Vec<i64> = stores.get(&b).map(|s| s.iter().map(|(_, k, _)| *k).collect()).unwrap_or_default();
        ks == (0..n).collect::<Vec<_>>()
    };
    let flow = |op: &Op| {
        matches!(
            op,
            Op::IfThen { .. } | Op::Else { .. } | Op::EndIf { .. } | Op::LoopStart | Op::LoopBreakUnless { .. } | Op::LoopEnd
        )
    };
    let mut out = Entries::default();
    for (j, op) in func.ops.iter().enumerate() {
        let Op::CallFn { name, args, .. } = op else { continue };
        let Some(floor) = crate::native_floor::declared(name) else { continue };
        for (p, a) in floor.params.iter().zip(args) {
            let (FloorParam::MapPairs, CallArg::Handle(arg)) = (p, a) else { continue };
            let list = root.get(arg).unwrap_or(arg);
            let Some((at, _)) = alloc(list).filter(|(_, n)| *n > 0 && slots_once(*list, *n)) else { continue };
            let held: Vec<(usize, ValueId)> = stores[list].iter().map(|(s, _, v)| (*s, *v)).collect();
            let pair = |(s, pb): &(usize, ValueId)| {
                alloc(pb).filter(|(pa, n)| *n == 2 && *pa < at && slots_once(*pb, 2)).map(|(pa, _)| pa)
                    .filter(|_| other_reads(*pb) == [*s])
            };
            let pair_at: Option<Vec<usize>> = held.iter().map(pair).collect();
            let Some(first) = pair_at.and_then(|v| v.into_iter().chain([at]).min()) else { continue };
            let fixed = func.ret != Some(*list) && !func.ops[first..j].iter().any(flow);
            if fixed && other_reads(*list) == [j] {
                out.pairs.extend(held.iter().map(|(_, v)| *v));
                out.handles.extend(held.iter().map(|(s, v)| (stored[s], *v)));
                out.lists.insert(*list, held.into_iter().map(|(_, v)| v).collect());
            }
        }
    }
    out
}
