/// The number of `i` events [`ownership_certificate`] credits to branch-MERGE
/// dsts: the RELEASED merges (the arm's moved-in reference, later Consumed/
/// Dropped/val-flowed/returned) plus the slot-FEEDER merges (`acc = if c then
/// acc + [x] else acc`, whose `i` routes into the loop-carried slot stream).
/// Both are backed by the arm value's real producer — the merge is a reference
/// changing hands (the wasm merge local.set), not a synthetic `+1`. classify's
/// borrow-by-default backing gate uses THIS count so the gate and the emission
/// stay in lockstep by construction (one credit per IfThen op occurrence,
/// mirroring `CertScan::step`'s pre-region emission exactly).
pub fn merge_dst_i_credits(func: &MirFunction) -> usize {
    let (feeder_to_slot, _, _) = loop_carried_slots(func);
    let mut merge_dsts: std::collections::HashSet<crate::ValueId> = std::collections::HashSet::new();
    let mut released: std::collections::HashSet<crate::ValueId> = std::collections::HashSet::new();
    for op in &func.ops {
        match op {
            Op::IfThen { dst: Some(d), .. } => {
                merge_dsts.insert(*d);
            }
            Op::Else { val: Some(v) } | Op::EndIf { val: Some(v) } if merge_dsts.contains(v) => {
                released.insert(*v);
            }
            _ => released.extend(merge_release_value(op).filter(|v| merge_dsts.contains(v))),
        }
    }
    if let Some(r) = func.ret {
        if merge_dsts.contains(&r) {
            released.insert(r);
        }
    }
    let heap_objs = loop_carried_slots_heap_objs(func);
    released.retain(|d| heap_objs.contains(d));
    func.ops
        .iter()
        .filter(|op| match op {
            Op::IfThen { dst: Some(d), .. } => {
                if feeder_to_slot.contains_key(d) {
                    true
                } else {
                    released.contains(d)
                }
            }
            _ => false,
        })
        .count()
}

fn merge_slot_chain(
    func: &MirFunction,
    feeder_to_slot: &BTreeMap<ValueId, ValueId>,
    moved_slots: &BTreeSet<ValueId>,
) -> BTreeMap<ValueId, ValueId> {
    let mut arm_vals: BTreeMap<ValueId, Vec<ValueId>> = BTreeMap::new();
    let mut merges: BTreeSet<ValueId> = BTreeSet::new();
    let mut stack: Vec<Option<ValueId>> = Vec::new();
    for op in &func.ops {
        match op {
            Op::IfThen { dst, .. } => {
                merges.extend(*dst);
                stack.push(*dst);
            }
            Op::Else { val } | Op::EndIf { val } => {
                if let (Some(Some(d)), Some(v)) = (stack.last(), val) {
                    arm_vals.entry(*d).or_default().push(*v);
                }
                if matches!(op, Op::EndIf { .. }) {
                    stack.pop();
                }
            }
            _ => {}
        }
    }
    let mut chain: BTreeMap<ValueId, ValueId> = feeder_to_slot
        .iter()
        .filter(|(d, s)| merges.contains(d) && moved_slots.contains(s))
        .map(|(d, s)| (*d, *s))
        .collect();
    let mut work: Vec<ValueId> = chain.keys().copied().collect();
    while let Some(d) = work.pop() {
        let slot = chain[&d];
        for v in arm_vals.get(&d).into_iter().flatten() {
            if merges.contains(v) && !chain.contains_key(v) {
                chain.insert(*v, slot);
                work.push(*v);
            }
        }
    }
    chain
}

fn drop_family_value(op: &Op) -> Option<ValueId> {
    match op {
        Op::Prim { kind: PrimKind::RegionRestore, args, .. } => args.first().copied(),
        _ => typed_drop_value(op),
    }
}

fn merge_release_value(op: &Op) -> Option<ValueId> {
    match op {
        Op::Consume { v } => Some(*v),
        _ => typed_drop_value(op),
    }
}

fn typed_drop_value(op: &Op) -> Option<ValueId> {
    match op {
        Op::Drop { v }
        | Op::DropListStr { v }
        | Op::DropValue { v }
        | Op::DropListValue { v }
        | Op::DropListStrValue { v }
        | Op::DropListStrStr { v }
        | Op::DropListIntStr { v }
        | Op::DropListStrInt { v }
        | Op::DropResultListValue { v }
        | Op::DropResultValue { v }
        | Op::DropResultStrInt { v }
        | Op::DropResultValueInt { v }
        | Op::DropResultListValueInt { v }
        | Op::DropResultListStrInt { v }
        | Op::DropResultListStr { v }
        | Op::DropListListStr { v }
        | Op::DropVariant { v, .. }
        | Op::DropWrapperRec { v, .. } => Some(*v),
        _ => None,
    }
}

fn alloc_class_prim_dst(op: &Op) -> Option<ValueId> {
    match op {
        Op::Prim { kind, dst: Some(d), .. } if kind.births_native_carrier() => Some(*d),
        Op::Prim {
            kind:
                PrimKind::ArgsGetList
                | PrimKind::EnvGet
                | PrimKind::ReadTextFile
                | PrimKind::ReadBytesFile
                | PrimKind::ReadDir
                | PrimKind::WriteTextFile
                | PrimKind::MakeDir
                | PrimKind::RemoveAll
                | PrimKind::Rename
                | PrimKind::ReadLine
                | PrimKind::ReadNBytes
                | PrimKind::RegionSave,
            dst: Some(d),
            ..
        } => Some(*d),
        _ => None,
    }
}

fn heap_call_dst(op: &Op) -> Option<ValueId> {
    match op {
        Op::Call { dst: Some(d), result: Some(r), .. }
        | Op::CallFn { dst: Some(d), result: Some(r), .. }
        | Op::CallImport { dst: Some(d), result: Some(r), .. }
        | Op::CallIndirect { dst: Some(d), result: Some(r), .. }
            if r.is_heap() =>
        {
            Some(*d)
        }
        _ => None,
    }
}
