use crate::{IntOp, MirFunction, Op, PrimKind, ValueId};
use std::collections::BTreeSet;

pub(crate) fn elide(f: &mut MirFunction) {
    while let Some(dead) = (0..f.ops.len()).find_map(|i| unread_block(f, i)) {
        let kept: Vec<usize> = (0..f.ops.len()).filter(|i| !dead.contains(i)).collect();
        f.call_moves = f.call_moves.iter().filter_map(|m| kept.iter().position(|k| k == m)).collect();
        let mut k = 0;
        f.ops.retain(|_| {
            let keep = !dead.contains(&k);
            k += 1;
            keep
        });
    }
}

fn is_closure_block(f: &MirFunction, v: ValueId) -> bool {
    f.aggregate_blocks.get(&v).is_some_and(|k| k.starts_with("Fn {"))
}

fn unread_block(f: &MirFunction, i: usize) -> Option<BTreeSet<usize>> {
    let root = match &f.ops[i] {
        Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => *dst,
        _ => return None,
    };
    if !is_closure_block(f, root) || f.ret == Some(root) {
        return None;
    }
    let mut material: BTreeSet<ValueId> = BTreeSet::from([root]);
    let mut ops: BTreeSet<usize> = BTreeSet::from([i]);
    let mut vals = Vec::new();
    loop {
        let before = (material.len(), ops.len());
        for (j, op) in f.ops.iter().enumerate() {
            if ops.contains(&j) {
                continue;
            }
            vals.clear();
            crate::mir_ops::op_values(op, &mut vals);
            if !vals.iter().any(|v| material.contains(v)) {
                continue;
            }
            if !absorb(f, op, &mut material)? {
                return None;
            }
            ops.insert(j);
        }
        if (material.len(), ops.len()) == before {
            break;
        }
    }
    Some(ops)
}

fn absorb(f: &MirFunction, op: &Op, material: &mut BTreeSet<ValueId>) -> Option<bool> {
    match op {
        Op::Prim { kind: PrimKind::Handle, dst: Some(h), args } if args.len() == 1 && material.contains(&args[0]) => {
            material.insert(*h);
        }
        Op::IntBinOp { dst, op: IntOp::Add, a, b } if material.contains(a) != material.contains(b) => {
            material.insert(*dst);
        }
        Op::Prim { kind: PrimKind::Store { .. }, dst: None, args }
            if args.len() == 2 && material.contains(&args[0]) && !material.contains(&args[1]) =>
        {
            if let Some(c) = handle_of(f, args[1]) {
                if !fresh_copy(f, c) {
                    return None;
                }
                material.insert(c);
                material.insert(args[1]);
            } else if is_address(f, args[1]) {
                return None;
            }
        }
        Op::Prim { kind: PrimKind::Store { .. }, dst: None, args } if args.len() == 2 && material.contains(&args[0]) && material.contains(&args[1]) => {}
        Op::Dup { dst, src } if material.contains(dst) && !material.contains(src) => {}
        op if is_release(op) => {}
        _ => return None,
    }
    Some(true)
}

fn handle_of(f: &MirFunction, v: ValueId) -> Option<ValueId> {
    f.ops.iter().find_map(|op| match op {
        Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if *d == v && args.len() == 1 => Some(args[0]),
        _ => None,
    })
}

fn is_address(f: &MirFunction, v: ValueId) -> bool {
    f.ops.iter().any(|op| matches!(op, Op::IntBinOp { dst, op: IntOp::Add, a, b } if *dst == v && (handle_of(f, *a).is_some() || handle_of(f, *b).is_some())))
}

fn fresh_copy(f: &MirFunction, c: ValueId) -> bool {
    let defs = f.ops.iter().filter(|op| match op {
        Op::Dup { dst, .. } | Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => *dst == c,
        Op::SetLocal { local, .. } => *local == c,
        _ => false,
    });
    let mut defs = defs.peekable();
    matches!(defs.next(), Some(Op::Dup { .. })) && defs.next().is_none() && !f.params.iter().any(|p| p.value == c)
}

fn is_release(op: &Op) -> bool {
    matches!(
        op,
        Op::Drop { .. }
            | Op::DropListStr { .. }
            | Op::DropValue { .. }
            | Op::DropListValue { .. }
            | Op::DropListStrValue { .. }
            | Op::DropListStrStr { .. }
            | Op::DropListIntStr { .. }
            | Op::DropListStrInt { .. }
            | Op::DropResultListValue { .. }
            | Op::DropResultValue { .. }
            | Op::DropResultStrInt { .. }
            | Op::DropResultValueInt { .. }
            | Op::DropResultListValueInt { .. }
            | Op::DropResultListStrInt { .. }
            | Op::DropResultListStr { .. }
            | Op::DropListListStr { .. }
            | Op::DropVariant { .. }
            | Op::DropWrapperRec { .. }
            | Op::Consume { .. }
    )
}
