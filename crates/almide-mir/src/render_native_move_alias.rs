use crate::{IntOp, MirFunction, Op, PrimKind, ValueId};
use std::collections::BTreeSet;

/// An address made from `source`'s block: the op that makes it, the last op that reads it, itself.
type SlotAddress = (usize, usize, ValueId);

fn slot_addresses(f: &MirFunction, source: ValueId) -> Vec<SlotAddress> {
    use crate::mir_liveness::{ops_after, ops_of, uses};
    let index = uses(f);
    let mut known = BTreeSet::new();
    let mut out = Vec::new();
    let mut next: BTreeSet<usize> = ops_of(&index.readers, source).iter().copied().collect();
    while let Some(k) = next.pop_first() {
        let made = match &f.ops[k] {
            Op::Prim { kind: PrimKind::Handle | PrimKind::ElemAddr, dst: Some(d), args }
                if args.first().is_some_and(|v| *v == source || known.contains(v)) => *d,
            Op::IntBinOp { dst, op: IntOp::Add, a, b }
                if known.contains(a) || known.contains(b) => *dst,
            _ => continue,
        };
        if known.insert(made) {
            next.extend(ops_after(&index.readers, made, k).iter().copied());
            let read = ops_of(&index.readers, made).iter().rev().find(|j| !super::bookkeeping(&f.ops[**j]));
            let last = if f.ret == Some(made) { usize::MAX } else { read.copied().unwrap_or(0) };
            out.push((k, last, made));
        }
    }
    out
}

pub(super) fn read_after(f: &MirFunction, at: usize, source: ValueId) -> bool {
    type Known = std::cell::RefCell<std::collections::HashMap<ValueId, std::rc::Rc<Vec<SlotAddress>>>>;
    let known = crate::mir_liveness::per_function(f, "slot_addresses", Known::default);
    let cached = known.borrow().get(&source).cloned();
    let addresses = cached.unwrap_or_else(|| {
        let made = std::rc::Rc::new(slot_addresses(f, source));
        known.borrow_mut().insert(source, made.clone());
        made
    });
    let mut live = addresses.iter().take_while(|(made, _, _)| *made < at).filter(|(_, last, _)| *last > at).peekable();
    if live.peek().is_none() { return false; }
    let Some(skip) = super::else_arm_after(f, at) else { return true };
    let index = crate::mir_liveness::uses(f);
    live.any(|(_, last, v)| {
        *last == usize::MAX
            || crate::mir_liveness::ops_after(&index.readers, *v, at)
                .iter()
                .any(|j| !super::bookkeeping(&f.ops[*j]) && !skip.contains(j))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_preexisting_slot_address_keeps_its_owner_live() {
        let mut f = MirFunction { ops: vec![
            Op::Prim { kind: PrimKind::Handle, dst: Some(ValueId(1)), args: vec![ValueId(0)] },
            Op::ConstInt { dst: ValueId(2), value: 12 },
            Op::IntBinOp { dst: ValueId(3), op: IntOp::Add, a: ValueId(1), b: ValueId(2) },
            Op::SetLocal { local: ValueId(4), src: ValueId(0) },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(ValueId(5)), args: vec![ValueId(3)] },
        ], ..Default::default() };
        assert!(read_after(&f, 3, ValueId(0)));
        assert!(!read_after(&f, 3, ValueId(8)));
        f.ops.truncate(4);
        assert!(!read_after(&f, 3, ValueId(0)));
    }
}
