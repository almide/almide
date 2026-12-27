use crate::{CallArg, IntOp, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn borrow_reads(func: &MirFunction) -> BTreeSet<ValueId> {
    (*crate::mir_liveness::per_function(func, "borrow_reads", || borrow_reads_of(func))).clone()
}

fn borrow_reads_of(func: &MirFunction) -> BTreeSet<ValueId> {
    let root = roots(func);
    let readers = readers_of(func, &root);
    let mut out: BTreeMap<ValueId, ValueId> = BTreeMap::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } = op else { continue };
        let Some(&base) = args.first().and_then(|a| root.get(a)) else { continue };
        if func.ret == Some(*d) {
            continue;
        }
        let Some(last) = last_borrowing_use_at(func, i, *d, &root, &readers) else { continue };
        let end = through_enclosing_loops(func, i, last);
        if !block_untouched(func, i, end, base, &root) {
            continue;
        }
        let mut held = base;
        let mut chain_ok = true;
        let mut seen = BTreeSet::from([*d]);
        while let Some(&up) = out.get(&held).filter(|_| seen.insert(held)) {
            if !block_untouched(func, i, end, up, &root) {
                chain_ok = false;
                break;
            }
            held = up;
        }
        if chain_ok {
            out.insert(*d, base);
        }
    }
    out.into_keys().collect()
}

pub(crate) fn moved_index_reads(func: &MirFunction) -> BTreeSet<ValueId> {
    let root = roots(func);
    let defs: BTreeMap<ValueId, &Op> = func.ops.iter().filter_map(|o| match o {
        Op::Prim { dst: Some(d), .. } | Op::IntBinOp { dst: d, .. } => Some((*d, o)),
        _ => None,
    }).collect();
    let mut out = BTreeSet::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } = op else { continue };
        let Some(addr) = args.first() else { continue };
        let indices = index_values(&defs, *addr, &root);
        let end = through_enclosing_loops(func, i, borrow_span(func, i, *d).0);
        if func.ops[i + 1..=end].iter().any(|o| matches!(o, Op::SetLocal { local, .. } if indices.contains(local))) {
            out.insert(*d);
        }
    }
    out
}

fn index_values(defs: &BTreeMap<ValueId, &Op>, addr: ValueId, root: &BTreeMap<ValueId, ValueId>) -> BTreeSet<ValueId> {
    let mut out = BTreeSet::new();
    let mut todo = vec![addr];
    while let Some(v) = todo.pop() {
        let read: &[ValueId] = match defs.get(&v) {
            Some(Op::Prim { kind: PrimKind::ElemAddr, args, .. }) => args,
            Some(Op::IntBinOp { a, b, .. }) => &[*a, *b],
            _ => &[],
        };
        for x in read {
            let base = matches!(defs.get(x), Some(Op::Prim { kind: PrimKind::Handle, .. }));
            if !base && (root.contains_key(x) || out.insert(*x)) {
                todo.push(*x);
            }
        }
    }
    out
}

pub(crate) fn ref_dups(func: &MirFunction) -> BTreeMap<ValueId, BTreeSet<ValueId>> {
    let root = roots(func);
    let reads = borrow_reads(func);
    let moved: BTreeSet<ValueId> = func.ops.iter().filter_map(|o| match o {
        Op::SetLocal { local: x, .. } | Op::Consume { v: x } | Op::MakeUnique { v: x } => Some(*x),
        _ => None,
    }).collect();
    let readers = readers_of(func, &root);
    let mut out: BTreeMap<ValueId, BTreeSet<ValueId>> = BTreeMap::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } = op else { continue };
        let (true, Some(&base)) = (reads.contains(d), args.first().and_then(|a| root.get(a))) else { continue };
        let (last, dups) = borrow_span(func, i, *d);
        let fixed = |v: &ValueId| func.ret != Some(*v) && !moved.contains(v);
        let borrowing = |(j, v): &(usize, ValueId)| fixed(v) && last_borrowing_use_at(func, *j, *v, &root, &readers).is_some();
        if dups.iter().all(borrowing) && sources_untouched(func, i, last, base, (&root, &reads)) {
            for (_, v) in dups {
                out.entry(v).or_default().insert(*d);
            }
        }
    }
    for (i, op) in func.ops.iter().enumerate() {
        if let (Some(copy), Op::Dup { src, .. }) = (lent_param_copy(func, i, &root), op) {
            out.entry(copy).or_default().insert(*src);
        }
    }
    out
}

fn sources_untouched(
    func: &MirFunction,
    from: usize,
    to: usize,
    base: ValueId,
    (root, views): (&BTreeMap<ValueId, ValueId>, &BTreeSet<ValueId>),
) -> bool {
    let mut held = base;
    let mut seen = BTreeSet::new();
    while seen.insert(held) {
        if !block_untouched(func, from, to, held, root) {
            return false;
        }
        let read_from = func.ops[..from].iter().rev().find_map(|op| match op {
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } if *d == held => args.first().and_then(|a| root.get(a)),
            _ => None,
        });
        match read_from.filter(|_| views.contains(&held)) {
            Some(&up) => held = up,
            None => break,
        }
    }
    true
}

pub(crate) fn lent_param_copy(func: &MirFunction, at: usize, root: &BTreeMap<ValueId, ValueId>) -> Option<ValueId> {
    let Op::Dup { dst, src } = func.ops[at] else { return None };
    if !func.params.iter().any(|p| p.value == src && p.repr.is_heap()) || func.owned_params.contains(&src) || func.ret == Some(dst) {
        return None;
    }
    let held = |x: ValueId| x == dst || x == src;
    if func.ops.iter().any(|o| matches!(o, Op::SetLocal { local: x, .. } | Op::Consume { v: x } | Op::MakeUnique { v: x } if held(*x))) {
        return None;
    }
    let grows = |name: &str, k: usize| k == 0 && (crate::native_list_ops::is_list_concat(name) || name == "__str_concat");
    let given = |o: &Op| matches!(o, Op::CallFn { name, args, .. }
        if args.iter().enumerate().any(|(k, a)| matches!(a, CallArg::Handle(v) if *v == dst)
            && (crate::native_move_params::by_value(name, k) || grows(name, k))));
    let slots = |o: &Op| matches!(o, Op::Prim { kind: PrimKind::Handle, args, .. } if args.as_slice() == [dst]);
    if func.ops.iter().any(|o| given(o) || slots(o)) {
        return None;
    }
    last_borrowing_use(func, at, dst, root).map(|_| dst)
}

pub(crate) fn borrow_span(func: &MirFunction, at: usize, d: ValueId) -> (usize, Vec<(usize, ValueId)>) {
    use crate::mir_liveness::ops_after;
    let index = crate::mir_liveness::uses(func);
    let mut dups = Vec::new();
    let mut last = at;
    let mut next: BTreeSet<usize> = ops_after(&index.readers, d, at).iter().copied().collect();
    while let Some(j) = next.pop_first() {
        let op = &func.ops[j];
        if crate::render_native_move::bookkeeping(op) {
            continue;
        }
        last = j;
        let borrowed = match op {
            Op::Dup { dst, .. } => {
                dups.push((j, *dst));
                Some(*dst)
            }
            Op::Prim { kind: PrimKind::Handle | PrimKind::ElemAddr | PrimKind::LoadHandle, dst, .. } => *dst,
            Op::IntBinOp { dst, op: IntOp::Add, .. } => Some(*dst),
            _ => None,
        };
        if let Some(b) = borrowed {
            next.extend(ops_after(&index.readers, b, j));
        }
    }
    (last, dups)
}

thread_local! {
    static REF_DUPS: std::cell::RefCell<BTreeMap<ValueId, BTreeSet<ValueId>>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub(crate) fn ref_dup(v: ValueId) -> bool {
    REF_DUPS.with(|m| m.borrow().contains_key(&v))
}

pub(crate) fn ref_dup_of_a_view(v: ValueId, tys: &BTreeMap<ValueId, crate::render_native::NTy>) -> bool {
    use crate::render_native::NTy;
    let view = |s: &ValueId| matches!(tys.get(s), Some(NTy::RecRef(_) | NTy::VecRef | NTy::VecStrRef | NTy::StrRef));
    REF_DUPS.with(|m| m.borrow().get(&v).is_some_and(|sources| sources.iter().any(view)))
}

pub(crate) fn roots_shared(func: &MirFunction) -> std::rc::Rc<BTreeMap<ValueId, ValueId>> {
    crate::mir_liveness::per_function(func, "roots", || roots(func))
}

pub(crate) fn roots(func: &MirFunction) -> BTreeMap<ValueId, ValueId> {
    let mut root: BTreeMap<ValueId, ValueId> = BTreeMap::new();
    for op in &func.ops {
        match op {
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 => {
                root.insert(*d, args[0]);
            }
            Op::IntBinOp { dst, op: IntOp::Add, a, b } => {
                if let Some(r) = root.get(a).or_else(|| root.get(b)).copied() {
                    root.insert(*dst, r);
                }
            }
            Op::Prim { kind: PrimKind::ElemAddr, dst: Some(d), args } if args.len() == 2 => {
                if let Some(r) = root.get(&args[0]).copied() {
                    root.insert(*d, r);
                }
            }
            _ => {}
        }
    }
    root
}

fn call_lends(name: &str, args: &[CallArg], d: ValueId) -> bool {
    args.iter().enumerate().all(|(k, a)| match a {
        CallArg::Scalar(v) if *v == d => false,
        CallArg::Handle(v) if *v == d => !crate::native_hof::mutable_argument(name, k),
        _ => true,
    })
}

fn readers_of(func: &MirFunction, root: &BTreeMap<ValueId, ValueId>) -> BTreeMap<ValueId, Vec<usize>> {
    let mut out: BTreeMap<ValueId, Vec<usize>> = BTreeMap::new();
    let mut reads = Vec::new();
    for (j, op) in func.ops.iter().enumerate() {
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        for v in reads.iter().copied().chain(reads.iter().filter_map(|v| root.get(v).copied())) {
            let at = out.entry(v).or_default();
            if at.last() != Some(&j) {
                at.push(j);
            }
        }
    }
    out
}

fn last_borrowing_use_at(func: &MirFunction, at: usize, d: ValueId, root: &BTreeMap<ValueId, ValueId>, readers: &BTreeMap<ValueId, Vec<usize>>) -> Option<usize> {
    let mut last = at;
    let mut reads = Vec::new();
    for &j in readers.get(&d).map_or(&[][..], |v| v.as_slice()).iter().filter(|&&j| j > at) {
        let op = &func.ops[j];
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        let names_root = reads.iter().any(|v| root.get(v) == Some(&d));
        if !(crate::render_native_move::bookkeeping(op) || borrowing_op(func, (j, op), d, root, names_root)) {
            return None;
        }
        last = j;
    }
    Some(last)
}

pub(crate) fn last_borrowing_use(func: &MirFunction, at: usize, d: ValueId, root: &BTreeMap<ValueId, ValueId>) -> Option<usize> {
    let mut last = at;
    let mut reads = Vec::new();
    for (j, op) in func.ops.iter().enumerate().skip(at + 1) {
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        let names_root = reads.iter().any(|v| root.get(v) == Some(&d));
        if !reads.contains(&d) && !names_root {
            continue;
        }
        let ok = crate::render_native_move::bookkeeping(op) || borrowing_op(func, (j, op), d, root, names_root);
        if !ok {
            return None;
        }
        last = j;
    }
    Some(last)
}

fn borrowing_op(func: &MirFunction, (j, op): (usize, &Op), d: ValueId, root: &BTreeMap<ValueId, ValueId>, names_root: bool) -> bool {
    match op {
        Op::CallFn { name, args, .. } => call_lends(name, args, d),
        Op::CallIndirect { args, .. } => {
            !handed_over(func, j, d) && !args.iter().any(|a| matches!(a, CallArg::Scalar(v) if *v == d))
        }
        Op::Dup { src, .. } => *src == d,
        Op::Prim { kind: PrimKind::Handle, args, .. } => args.as_slice() == [d],
        Op::IntBinOp { op: IntOp::Add, .. } => names_root,
        Op::Prim { kind: PrimKind::ElemAddr, args, .. } => {
            args.len() == 2 && root.get(&args[0]) == Some(&d) && args[1] != d
        }
        Op::Prim { kind: PrimKind::Load { .. } | PrimKind::LoadHandle, args, .. } => {
            args.len() == 1 && root.get(&args[0]) == Some(&d)
        }
        Op::ListGetScalar { list, idx, .. } => *list == d && *idx != d,
        Op::SetLocal { local, src } => *src == d && crate::native_borrowed_slots::of(func).contains(local),
        _ => false,
    }
}

fn handed_over(func: &MirFunction, at: usize, d: ValueId) -> bool {
    let mut reads = Vec::new();
    (at + 1..func.ops.len()).take_while(|k| func.call_moves.contains(k)).any(|k| {
        reads.clear();
        crate::mir_ops::op_reads(&func.ops[k], &mut reads);
        reads.contains(&d)
    })
}

fn through_enclosing_loops(func: &MirFunction, from: usize, last: usize) -> usize {
    let loops = crate::mir_liveness::per_function(func, "loops", || crate::render_native_move::loop_of(func));
    let ends = crate::mir_liveness::per_function(func, "loop_ends", || -> BTreeMap<usize, usize> {
        func.ops.iter().enumerate().filter(|(_, op)| matches!(op, Op::LoopEnd)).filter_map(|(i, _)| loops[i].map(|s| (s, i))).collect()
    });
    let around = |at: usize| std::iter::successors(loops[at], |s| loops[*s]);
    let shared: BTreeSet<usize> = around(from).collect();
    around(last).filter(|s| !shared.contains(s)).last().and_then(|s| ends.get(&s).copied()).unwrap_or(last)
}

fn block_untouched(func: &MirFunction, from: usize, to: usize, base: ValueId, root: &BTreeMap<ValueId, ValueId>) -> bool {
    let mut reads = Vec::new();
    let slots = crate::native_borrowed_slots::of(func);
    for op in &func.ops[from + 1..=to] {
        if matches!(op, Op::SetLocal { local, .. } if *local == base) {
            if slots.contains(&base) {
                continue;
            }
            return false;
        }
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        let touches = reads.iter().any(|v| *v == base || root.get(v) == Some(&base));
        if !touches || crate::render_native_move::bookkeeping(op) {
            continue;
        }
        let ok = match op {
            Op::Prim { kind: PrimKind::Handle, args, .. } => args.as_slice() == [base],
            Op::IntBinOp { op: IntOp::Add, .. } => true,
            Op::Prim { kind: PrimKind::ElemAddr | PrimKind::Load { .. } | PrimKind::LoadHandle, .. } => true,
            Op::ListGetScalar { list, .. } => *list == base,
            _ => false,
        };
        if !ok {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod mutation_tests {
    use super::*;
    #[test]
    fn a_mutating_runtime_receiver_is_not_a_read_only_payload_view() {
        let v = ValueId;
        let mut f = MirFunction { ops: vec![
            Op::Prim { kind: PrimKind::Handle, dst: Some(v(1)), args: vec![v(0)] },
            Op::ConstInt { dst: v(2), value: 12 },
            Op::IntBinOp { dst: v(3), op: IntOp::Add, a: v(1), b: v(2) },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(v(4)), args: vec![v(3)] },
            Op::CallFn { dst: None, name: "read_only".into(), args: vec![CallArg::Handle(v(4))], result: None },
        ], ..Default::default() };
        assert!(borrow_reads(&f).contains(&v(4)));
        let Op::CallFn { name, .. } = &mut f.ops[4] else { unreachable!() };
        *name = "list_pop".into();
        assert!(!borrow_reads(&f).contains(&v(4)));
    }
}

pub(crate) fn borrowed_results(func: &MirFunction) -> BTreeSet<ValueId> {
    let root = roots(func);
    let reads = borrow_reads(func);
    let readers = readers_of(func, &root);
    let rebound: BTreeSet<ValueId> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::SetLocal { local, .. } => Some(*local),
            _ => None,
        })
        .collect();
    let borrowed_param = |v: ValueId| {
        func.params.iter().any(|p| p.value == v) && !func.owned_params.contains(&v) && !rebound.contains(&v)
    };
    let mut out = BTreeSet::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::CallFn { dst: Some(d), name, args, .. } = op else { continue };
        let Some(floor) = crate::native_floor::declared(name) else { continue };
        let value_twin = floor.borrow_twin.is_some() && floor.ret == crate::native_floor::FloorRet::ResValue;
        if !value_twin || func.ret == Some(*d) || args.len() != floor.params.len() {
            continue;
        }
        let sources_borrowed = floor.params.iter().zip(args).all(|(p, a)| match (p, a) {
            (crate::native_floor::FloorParam::Value(_), a) => matches!(a, CallArg::Handle(v) if borrowed_param(*v)),
            _ => true,
        });
        if sources_borrowed && only_borrowed_reads(func, i, *d, &root, &reads, &readers) {
            out.insert(*d);
        }
    }
    out
}

fn only_borrowed_reads(func: &MirFunction, at: usize, d: ValueId, root: &BTreeMap<ValueId, ValueId>, reads: &BTreeSet<ValueId>, readers: &BTreeMap<ValueId, Vec<usize>>) -> bool {
    let mut vs = Vec::new();
    for op in readers.get(&d).map_or(&[][..], |v| v.as_slice()).iter().filter(|&&j| j > at).map(|&j| &func.ops[j]) {
        vs.clear();
        crate::mir_ops::op_reads(op, &mut vs);
        let names_root = vs.iter().any(|v| root.get(v) == Some(&d));
        let ok = crate::render_native_move::bookkeeping(op)
            || match op {
                Op::Prim { kind: PrimKind::Handle, args, .. } => args.as_slice() == [d],
                Op::IntBinOp { op: IntOp::Add, a, b, .. } => names_root && *a != d && *b != d,
                Op::Prim { kind: PrimKind::Load { .. }, args, .. } => args.len() == 1 && root.get(&args[0]) == Some(&d),
                Op::Prim { kind: PrimKind::LoadHandle, dst: Some(x), args } => {
                    args.len() == 1 && root.get(&args[0]) == Some(&d) && reads.contains(x)
                }
                _ => false,
            };
        if !ok {
            return false;
        }
    }
    true
}

pub(crate) fn borrowed_options(
    func: &MirFunction,
    param_tys: &BTreeMap<ValueId, crate::render_native::NTy>,
    linked: &dyn Fn(&str) -> bool,
) -> BTreeSet<ValueId> {
    use crate::native_floor::{ElemRet, FloorParam, FloorRet, ListElem};
    use crate::render_native::NTy;
    let root = roots(func);
    let rebound: BTreeSet<ValueId> =
        func.ops.iter().filter_map(|op| if let Op::SetLocal { local, .. } = op { Some(*local) } else { None }).collect();
    let lent_elem = |v: ValueId| {
        let borrowed = func.params.iter().any(|p| p.value == v) && !func.owned_params.contains(&v) && !rebound.contains(&v);
        let elem = match param_tys.get(&v) {
            Some(NTy::VecStrRef) => Some(NTy::Str),
            Some(NTy::RecRef(i)) => crate::render_native_rec::list_elem(*i),
            _ => None,
        };
        borrowed && matches!(elem, Some(NTy::Rec(_) | NTy::Str | NTy::Vec | NTy::VecStr))
    };
    let reads = borrow_reads(func);
    let lent_field = |v: ValueId| -> bool {
        if !reads.contains(&v) {
            return false;
        }
        let Some(addr) = func.ops.iter().find_map(|op| match op {
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } if *d == v && args.len() == 1 => Some(args[0]),
            _ => None,
        }) else {
            return false;
        };
        let Some(&p) = root.get(&addr) else { return false };
        let borrowed = func.params.iter().any(|q| q.value == p) && !func.owned_params.contains(&p) && !rebound.contains(&p);
        let Some(NTy::RecRef(r)) = param_tys.get(&p).copied() else { return false };
        let off = func.ops.iter().find_map(|op| match op {
            Op::IntBinOp { dst, op: IntOp::Add, a, b } if *dst == addr => {
                let c = if root.get(a) == Some(&p) { *b } else { *a };
                func.ops.iter().find_map(|o| match o {
                    Op::ConstInt { dst, value } if *dst == c => Some(*value),
                    _ => None,
                })
            }
            _ => None,
        });
        let Some(off) = off.filter(|o| *o >= 12 && (*o - 12) % 8 == 0) else { return false };
        let Some(NTy::Rec(l)) = crate::render_native_rec::rec_field(r, ((off - 12) / 8) as usize) else { return false };
        borrowed && matches!(crate::render_native_rec::list_elem(l), Some(NTy::Rec(_) | NTy::Str | NTy::Vec | NTy::VecStr))
    };
    let mut out = BTreeSet::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::CallFn { dst: Some(d), name, args, .. } = op else { continue };
        let Some(floor) = crate::native_floor::declared(name) else { continue };
        if floor.borrow_twin.is_none() || floor.ret != FloorRet::Elem(ElemRet::Opt) || func.ret == Some(*d) || args.len() != floor.params.len() {
            continue;
        }
        let mut lists = 0;
        let sources_lent = floor.params.iter().zip(args).all(|(p, a)| match (p, a) {
            (FloorParam::List(ListElem::Any), CallArg::Handle(v)) => {
                lists += 1;
                lent_elem(*v) || lent_field(*v) || (heap_payload(func, *d, &root) && crate::native_held_list::held_while_lent(func, *v, i, *d, &root))
            }
            (FloorParam::Int, _) => true,
            _ => false,
        });
        if sources_lent && lists == 1 && only_word_and_payload_reads(func, i, *d, &root, linked) {
            out.insert(*d);
        }
    }
    out
}

fn heap_payload(func: &MirFunction, d: ValueId, root: &BTreeMap<ValueId, ValueId>) -> bool {
    let through = |args: &[ValueId]| args.first().is_some_and(|a| root.get(a) == Some(&d));
    let handle = func.ops.iter().any(|op| matches!(op, Op::Prim { kind: PrimKind::LoadHandle, args, .. } if through(args)));
    let word = func.ops.iter().any(|op| matches!(op, Op::Prim { kind: PrimKind::Load { width: 8 }, args, .. } if through(args)));
    handle && !word
}

fn only_word_and_payload_reads(
    func: &MirFunction,
    at: usize,
    d: ValueId,
    root: &BTreeMap<ValueId, ValueId>,
    linked: &dyn Fn(&str) -> bool,
) -> bool {
    let mut vs = Vec::new();
    for op in &func.ops[at + 1..] {
        vs.clear();
        crate::mir_ops::op_reads(op, &mut vs);
        let names_root = vs.iter().any(|v| root.get(v) == Some(&d));
        if !vs.contains(&d) && !names_root {
            continue;
        }
        let ok = crate::render_native_move::bookkeeping(op)
            || match op {
                Op::Prim { kind: PrimKind::Handle, args, .. } => args.as_slice() == [d],
                Op::IntBinOp { op: IntOp::Add, a, b, .. } => names_root && *a != d && *b != d,
                Op::Prim { kind: PrimKind::Load { width: 4 } | PrimKind::LoadHandle, args, .. } => {
                    args.len() == 1 && root.get(&args[0]) == Some(&d)
                }
                Op::CallFn { name, args, .. } => {
                    !linked(name)
                        && args.iter().enumerate().all(|(k, a)| match a {
                            CallArg::Handle(v) if *v == d => crate::native_hof::lends_receiver(name, k),
                            CallArg::Scalar(v) => *v != d,
                            _ => true,
                        })
                }
                _ => false,
            };
        if !ok {
            return false;
        }
    }
    true
}

thread_local! {
    static BORROWED_RESULTS: std::cell::RefCell<BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(BTreeSet::new()) };
    static BORROWED_OPTIONS: std::cell::RefCell<BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(BTreeSet::new()) };
    static LENT_STR_READS: std::cell::RefCell<BTreeMap<ValueId, String>> =
        const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub(crate) fn note_lent_str_read(v: ValueId, carrier: &str) {
    LENT_STR_READS.with(|m| m.borrow_mut().insert(v, carrier.to_string()));
}

pub(crate) fn lent_str_copy(v: ValueId) -> Option<String> {
    let carrier = LENT_STR_READS.with(|m| m.borrow().get(&v).cloned())?;
    Some(format!("match {carrier} {{ Some(v) => v.clone(), None => AlmideString::new() }}"))
}

pub(crate) fn borrowed_option(v: ValueId) -> bool {
    BORROWED_OPTIONS.with(|m| m.borrow().contains(&v))
}

pub(crate) fn set_borrowed_results(func: &MirFunction, options: BTreeSet<ValueId>) {
    BORROWED_OPTIONS.with(|m| *m.borrow_mut() = options);
    LENT_STR_READS.with(|m| m.borrow_mut().clear());
    let set = borrowed_results(func);
    crate::native_decode_hint::set(func, &set);
    BORROWED_RESULTS.with(|m| *m.borrow_mut() = set);
    let dups = ref_dups(func);
    REF_DUPS.with(|m| *m.borrow_mut() = dups);
}

pub(crate) fn borrowed_result(v: ValueId) -> bool {
    BORROWED_RESULTS.with(|m| m.borrow().contains(&v))
}
