use crate::{Init, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

/// Rewrite every recognized scalar-Option window in `f`.
///
/// `carriers` are the values whose declared type is a generated heap Option
/// carrier (`render_native_carrier`): their `OptNone` is that carrier's.
pub fn rewrite_option_ops(
    f: &mut MirFunction,
    option_fns: &BTreeSet<String>,
    opt_params: &[ValueId],
    carriers: &BTreeSet<ValueId>,
    filled: &BTreeSet<ValueId>,
) {
    let ops = std::mem::take(&mut f.ops);
    let mut out: Vec<Op> = Vec::with_capacity(ops.len());
    let mut t = OptionTracker { fresh: next_value(f, &ops), filled: filled.clone(), ..OptionTracker::default() };
    let mut heap_payloads = heap_payload_roots(&ops);
    heap_payloads.extend(carriers.iter().copied());
    t.opt_vals.extend(opt_params.iter().copied());
    t.reassigned = ops.iter().filter_map(|op| match op { Op::SetLocal { local, .. } => Some(*local), _ => None }).collect();
    t.slot_of = ops.iter().filter_map(|op| match op { Op::SetLocal { local, src } => Some((*src, *local)), _ => None }).collect();
    t.heap_payloads = heap_payloads.clone();
    for op in ops {
        let Some(op) = t.carrier_op(op, &mut out, carriers) else { continue };
        t.flow_op(op, &mut out, option_fns, &heap_payloads);
    }
    f.ops = out;
}

impl OptionTracker {
    fn notes_scalar_slot_read(&mut self, op: &Op) -> bool {
        let Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } = op else { return false };
        let slot = args.len() == 1
            && self.const_vals.get(&args[0]).is_some_and(|a| crate::native_slot_rewrite::scalar_option_slot_at(*a));
        if slot {
            self.opt_vals.insert(*d);
            self.minted.insert(*d);
        }
        slot
    }

    fn filled_block_op(&mut self, op: &Op, out: &mut Vec<Op>) -> bool {
        match op {
            Op::Alloc { dst, init: Init::DynList { len }, .. } if self.filled.contains(dst) && self.const_vals.get(len) == Some(&1) => {
                out.push(Op::Prim { kind: PrimKind::OptMakeNone, dst: Some(*dst), args: vec![] });
                self.opt_vals.insert(*dst);
                self.minted.insert(*dst);
                self.filling.insert(*dst);
            }
            Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args }
                if args.len() == 2 && self.addrs.get(&args[0]).is_some_and(|(o, off)| *off == 12 && self.filling.contains(o)) =>
            {
                self.pending.insert(self.addrs[&args[0]].0, args[1]);
            }
            Op::Prim { kind: PrimKind::Store { width: 4 }, dst: None, args }
                if args.len() == 2 && self.addrs.get(&args[0]).is_some_and(|(o, off)| *off == 4 && self.filling.contains(o)) =>
            {
                let o = self.addrs[&args[0]].0;
                let made = match self.const_vals.get(&args[1]) {
                    Some(0) => {
                        self.pending.remove(&o);
                        Some(Op::Prim { kind: PrimKind::OptMakeNone, dst: Some(ValueId(self.fresh)), args: vec![] })
                    }
                    Some(1) => self.pending.remove(&o).map(|p| Op::Prim { kind: PrimKind::OptMakeSome, dst: Some(ValueId(self.fresh)), args: vec![p] }),
                    None if self.pending.contains_key(&o) => {
                        let p = self.pending.remove(&o).expect("the guard saw the payload");
                        let (j, s, n) = (ValueId(self.fresh), ValueId(self.fresh + 1), ValueId(self.fresh + 2));
                        self.fresh += 3;
                        out.push(Op::IfThen { cond: args[1], dst: Some(j) });
                        out.push(Op::Prim { kind: PrimKind::OptMakeSome, dst: Some(s), args: vec![p] });
                        out.push(Op::Else { val: Some(s) });
                        out.push(Op::Prim { kind: PrimKind::OptMakeNone, dst: Some(n), args: vec![] });
                        out.push(Op::EndIf { val: Some(n) });
                        self.opt_vals.extend([j, s, n]);
                        self.minted.extend([j, s, n]);
                        out.push(Op::SetLocal { local: o, src: j });
                        return true;
                    }
                    _ => None,
                };
                let Some(made) = made else { return false };
                out.push(made);
                out.push(Op::SetLocal { local: o, src: ValueId(self.fresh) });
                self.fresh += 1;
            }
            _ => return false,
        }
        true
    }

    fn carrier_op(&mut self, op: Op, out: &mut Vec<Op>, carriers: &BTreeSet<ValueId>) -> Option<Op> {
        if self.filled_block_op(&op, out) {
            return None;
        }
        if self.notes_scalar_slot_read(&op) {
            out.push(op);
            return None;
        }
        match &op {
            Op::ConstInt { dst, value } => {
                if !self.reassigned.contains(dst) {
                    self.const_vals.insert(*dst, *value);
                }
                out.push(op);
            }
            Op::Alloc { dst, init: Init::OptSome { payload }, .. } => {
                out.push(Op::Prim { kind: PrimKind::OptMakeSome, dst: Some(*dst), args: vec![*payload] });
                self.opt_vals.insert(*dst);
                self.minted.insert(*dst);
            }
            Op::Alloc { dst, init: Init::OptNone, .. } if !carriers.contains(dst) => {
                out.push(Op::Prim { kind: PrimKind::OptMakeNone, dst: Some(*dst), args: vec![] });
                self.opt_vals.insert(*dst);
                self.minted.insert(*dst);
            }
            Op::Dup { dst, src } if self.copies_as_value(*dst, *src) => {
                out.push(Op::Prim { kind: PrimKind::OptCopy, dst: Some(*dst), args: vec![*src] });
                self.opt_vals.insert(*dst);
                self.minted.insert(*dst);
            }
            Op::Drop { v } | Op::DropListStr { v } if self.minted.contains(v) => {}
            Op::Consume { v } if self.minted.contains(v) => {}
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 && self.opt_vals.contains(&args[0]) => {
                self.handles.insert(*d, args[0]);
            }
            Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args }
                if args.len() == 2 && self.handles.contains_key(&args[1]) && !self.addrs.contains_key(&args[0]) =>
            {
                out.push(Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args: vec![args[0], self.handles[&args[1]]] });
            }
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b } if self.handles.contains_key(a) && self.const_vals.contains_key(b) => {
                self.addrs.insert(*dst, (self.handles[a], self.const_vals[b]));
            }
            Op::Prim { kind, dst: Some(d), args } if args.len() == 1 && self.addrs.contains_key(&args[0]) => {
                let (o, off) = self.addrs[&args[0]];
                let load = load_window(kind, off, *d, o);
                out.push(load.unwrap_or(op));
            }
            _ => return Some(op),
        }
        None
    }

    fn copies_as_value(&self, dst: ValueId, src: ValueId) -> bool {
        self.minted.contains(&src)
            || (self.opt_vals.contains(&src)
                && !self.heap_payloads.contains(&src)
                && self.slot_of.get(&dst).is_some_and(|l| self.minted.contains(l)))
    }

    fn flow_op(&mut self, op: Op, out: &mut Vec<Op>, option_fns: &BTreeSet<String>, heap_payloads: &BTreeSet<ValueId>) {
        match &op {
            Op::CallFn { dst, name, args, result } => {
                if let Some(d) = dst {
                    if !heap_payloads.contains(d)
                        && (option_fns.contains(name) || crate::native_floor::declared_scalar_option(name)) {
                        self.opt_vals.insert(*d);
                    }
                }
                let args = args
                    .iter()
                    .map(|a| match a {
                        crate::CallArg::Handle(v) if self.minted.contains(v) => crate::CallArg::Scalar(*v),
                        other => other.clone(),
                    })
                    .collect();
                out.push(Op::CallFn { dst: *dst, name: name.clone(), args, result: *result });
            }
            Op::IfThen { dst, .. } => {
                self.if_dsts.push((*dst, true));
                out.push(op);
            }
            Op::Else { val } | Op::EndIf { val } => {
                if let Some((_, all_minted)) = self.if_dsts.last_mut() {
                    *all_minted &= val.is_some_and(|v| self.minted.contains(&v));
                }
                if let (Some(v), Some((Some(d), _))) = (val, self.if_dsts.last()) {
                    if self.opt_vals.contains(v) {
                        self.opt_vals.insert(*d);
                    }
                }
                if matches!(op, Op::EndIf { .. }) {
                    if let Some((Some(d), true)) = self.if_dsts.pop() { self.minted.insert(d); }
                }
                out.push(op);
            }
            _ => out.push(op),
        }
    }
}

fn heap_payload_roots(ops: &[Op]) -> BTreeSet<ValueId> {
    let mut roots = BTreeMap::new();
    let mut heap = BTreeSet::new();
    for op in ops {
        match op {
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 => {
                roots.insert(*d, args[0]);
            }
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b } => {
                if let Some(root) = roots.get(a).or_else(|| roots.get(b)).copied() {
                    roots.insert(*dst, root);
                }
            }
            Op::Prim { kind: PrimKind::LoadHandle, args, .. } if args.len() == 1 => {
                if let Some(root) = roots.get(&args[0]) { heap.insert(*root); }
            }
            _ => {}
        }
    }
    heap
}

pub(crate) fn load_window(kind: &PrimKind, off: i64, d: ValueId, o: ValueId) -> Option<Op> {
    match (kind, off) {
        (PrimKind::Load { width: 4 }, 4) => Some(Op::Prim { kind: PrimKind::OptTag, dst: Some(d), args: vec![o] }),
        (PrimKind::Load { width: 8 }, 12) => Some(Op::Prim { kind: PrimKind::OptPayload, dst: Some(d), args: vec![o] }),
        _ => None,
    }
}

#[derive(Default)]
struct OptionTracker {
    const_vals: BTreeMap<ValueId, i64>,
    reassigned: BTreeSet<ValueId>,
    slot_of: BTreeMap<ValueId, ValueId>,
    heap_payloads: BTreeSet<ValueId>,
    opt_vals: BTreeSet<ValueId>,
    minted: BTreeSet<ValueId>,
    handles: BTreeMap<ValueId, ValueId>,
    addrs: BTreeMap<ValueId, (ValueId, i64)>,
    if_dsts: Vec<(Option<ValueId>, bool)>,
    filled: BTreeSet<ValueId>,
    filling: BTreeSet<ValueId>,
    pending: BTreeMap<ValueId, ValueId>,
    fresh: u32,
}

fn next_value(f: &MirFunction, ops: &[Op]) -> u32 {
    let mut hi = f.params.iter().map(|p| p.value.0 + 1).max().unwrap_or(0);
    for op in ops {
        let mut reads = Vec::new();
        crate::mir_ops::op_reads(op, &mut reads);
        let defined = crate::mir_ops::defined_value(op);
        let set = match op {
            Op::SetLocal { local, .. } => Some(*local),
            _ => None,
        };
        for v in reads.into_iter().chain(defined).chain(set) {
            hi = hi.max(v.0 + 1);
        }
    }
    hi
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn declared_heap_option_keeps_its_handle_without_a_payload_read() {
        let v = ValueId;
        let mut f = MirFunction { ops: vec![
            Op::CallFn { dst: Some(v(0)), name: "find".into(), args: vec![],
                result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }) },
            Op::Prim { kind: PrimKind::Handle, dst: Some(v(1)), args: vec![v(0)] },
            Op::Consume { v: v(0) },
        ], ..Default::default() };
        rewrite_option_ops(&mut f, &BTreeSet::from(["find".into()]), &[],
            &BTreeSet::from([v(0)]), &Default::default());
        assert!(f.ops.iter().any(|op| matches!(op,
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), .. } if *d == v(1))));
        assert!(crate::verify_ownership(&f).is_ok());
    }
    #[test]
    fn call_returned_option_keeps_its_transfer_credit() {
        let v = ValueId;
        let mut f = MirFunction {
            name: "option_call_transfer".into(),
            ops: vec![
                Op::CallFn { dst: Some(v(0)), name: "find".into(), args: vec![],
                    result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }) },
                Op::Consume { v: v(0) },
            ],
            ..Default::default()
        };
        assert!(crate::verify_ownership(&f).is_ok());
        rewrite_option_ops(&mut f, &BTreeSet::from(["find".into()]), &[], &Default::default(), &Default::default());
        assert!(crate::verify_ownership(&f).is_ok(), "the call's owned return must still be transferred");
        f.ops.pop();
        assert!(crate::verify_ownership(&f).is_err(), "dropping the transfer leaks the call result");
    }
    #[test]
    fn option_join_is_value_only_only_when_both_arms_are_minted() {
        let v = ValueId;
        let make = |call_arm: bool| MirFunction {
            name: "option_join".into(),
            ops: vec![
                Op::ConstInt { dst: v(0), value: 1 },
                Op::IfThen { cond: v(0), dst: Some(v(1)) },
                Op::Alloc { dst: v(2), repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }, init: Init::OptSome { payload: v(0) } },
                Op::Consume { v: v(2) },
                Op::Else { val: Some(v(2)) },
                if call_arm { Op::CallFn { dst: Some(v(3)), name: "find".into(), args: vec![], result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }) } }
                else { Op::Alloc { dst: v(3), repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }, init: Init::OptNone } },
                Op::Consume { v: v(3) },
                Op::EndIf { val: Some(v(3)) },
                Op::Dup { dst: v(4), src: v(1) },
                Op::Drop { v: v(4) },
                Op::Drop { v: v(1) },
            ],
            ..Default::default()
        };
        let mut pure = make(false);
        rewrite_option_ops(&mut pure, &Default::default(), &[], &Default::default(), &Default::default());
        assert!(crate::verify_ownership(&pure).is_ok());
        assert!(pure.ops.iter().any(|op| matches!(op, Op::Prim { kind: PrimKind::OptCopy, dst: Some(d), .. } if *d == v(4))));
        let mut mixed = make(true);
        rewrite_option_ops(&mut mixed, &BTreeSet::from(["find".into()]), &[], &Default::default(), &Default::default());
        assert!(mixed.ops.iter().any(|op| matches!(op, Op::Dup { dst, src } if *dst == v(4) && *src == v(1))));
        assert!(mixed.ops.iter().any(|op| matches!(op, Op::Drop { v: d } if *d == v(1))));
    }
    #[test]
    fn a_call_option_copied_into_a_value_only_slot_is_a_value_copy() {
        let v = ValueId;
        let mut f = MirFunction {
            name: "option_slot".into(),
            ops: vec![
                Op::Alloc { dst: v(0), repr: crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }, init: Init::OptNone },
                Op::ConstInt { dst: v(1), value: 1 },
                Op::IfThen { cond: v(1), dst: None },
                Op::CallFn { dst: Some(v(2)), name: "find".into(), args: vec![],
                    result: Some(crate::Repr::Ptr { layout: crate::PLACEHOLDER_LAYOUT }) },
                Op::Dup { dst: v(3), src: v(2) },
                Op::SetLocal { local: v(0), src: v(3) },
                Op::Drop { v: v(2) },
                Op::Else { val: None },
                Op::EndIf { val: None },
                Op::Consume { v: v(0) },
            ],
            ..Default::default()
        };
        rewrite_option_ops(&mut f, &BTreeSet::from(["find".into()]), &[], &Default::default(), &Default::default());
        assert!(f.ops.iter().any(|op| matches!(op, Op::Prim { kind: PrimKind::OptCopy, dst: Some(d), .. } if *d == v(3))));
        assert!(crate::verify_ownership(&f).is_ok(), "{:?}", crate::verify_ownership(&f));
    }
}
