use crate::{IntOp, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

pub(crate) fn arm_releases(func: &MirFunction, flag_exits: &BTreeSet<usize>) -> BTreeMap<usize, ValueId> {
    let ops = &func.ops;
    let mut first_def: std::collections::HashMap<ValueId, usize> = std::collections::HashMap::new();
    for (k, op) in ops.iter().enumerate() {
        if let Some(d) = crate::mir_ops::defined_value(op) {
            first_def.entry(d).or_insert(k);
        }
    }
    let def = |v: ValueId| first_def.get(&v).map(|&k| &ops[k]);
    let mut out = BTreeMap::new();
    for (k, op) in ops.iter().enumerate() {
        let Some((t, c)) = tag_of(&def, op) else { continue };
        if let Some((i1, i2)) = dispatch(ops, k, t, c, flag_exits) {
            out.insert(i1, c);
            out.insert(i2, c);
        }
    }
    out
}

fn tag_of<'o>(def: &dyn Fn(ValueId) -> Option<&'o Op>, op: &Op) -> Option<(ValueId, ValueId)> {
    match op {
        Op::Prim { kind: PrimKind::ResTag, dst: Some(t), args } => match args.as_slice() {
            [c] => Some((*t, *c)),
            _ => None,
        },
        Op::Prim { kind: PrimKind::Load { width: 4 }, dst: Some(t), args } => {
            let [a] = args.as_slice() else { return None };
            let Some(Op::IntBinOp { op: IntOp::Add, a: h, b: off, .. }) = def(*a) else { return None };
            let tag_words = [crate::render_native_addr::carrier::RESULT_TAG_OFFSET, i64::from(crate::lower::layout::BLOCK_LEN_OFFSET)];
            if !matches!(def(*off), Some(Op::ConstInt { value, .. }) if tag_words.contains(value)) {
                return None;
            }
            match def(*h)? {
                Op::Prim { kind: PrimKind::Handle, args, .. } => match args.as_slice() {
                    [c] => Some((*t, *c)),
                    _ => None,
                },
                _ => None,
            }
        }
        _ => None,
    }
}

fn views_of(ops: &[Op], c: ValueId) -> (BTreeSet<ValueId>, BTreeSet<ValueId>) {
    let mut addrs: BTreeSet<ValueId> = BTreeSet::new();
    let mut loaded = BTreeSet::new();
    for op in ops {
        match op {
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.as_slice() == [c] => {
                addrs.insert(*d);
            }
            Op::IntBinOp { dst, op: IntOp::Add, a, .. } if addrs.contains(a) => {
                addrs.insert(*dst);
            }
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } if args.iter().any(|a| addrs.contains(a)) => {
                loaded.insert(*d);
            }
            _ => {}
        }
    }
    (addrs, loaded)
}

fn dispatch(ops: &[Op], k: usize, t: ValueId, c: ValueId, flag_exits: &BTreeSet<usize>) -> Option<(usize, usize)> {
    let i0 = (k + 1..ops.len()).find(|&i| matches!(ops[i], Op::IfThen { .. }))?;
    if !matches!(ops[i0], Op::IfThen { cond, dst: None } if cond == t) {
        return None;
    }
    let (i1, i2) = arms(ops, i0, flag_exits)?;
    let (addrs, loaded) = views_of(ops, c);
    let carrier = Carrier { c, addrs: &addrs, loaded: &loaded };
    let release = release_at(ops, i2, &carrier)?;
    only_views_before(ops, (k, i2, release), &carrier).then_some((i1, i2))
}

struct Carrier<'a> {
    c: ValueId,
    addrs: &'a BTreeSet<ValueId>,
    loaded: &'a BTreeSet<ValueId>,
}

impl Carrier<'_> {
    fn read_by(&self, op: &Op, reads: &mut Vec<ValueId>) -> bool {
        reads.clear();
        crate::mir_ops::op_reads(op, reads);
        reads.iter().any(|r| *r == self.c || self.addrs.contains(r) || self.loaded.contains(r))
    }
}

fn arms(ops: &[Op], i0: usize, flag_exits: &BTreeSet<usize>) -> Option<(usize, usize)> {
    let (mut depth, mut loops) = (0i32, 0i32);
    let mut i1 = None;
    for (i, op) in ops.iter().enumerate().skip(i0 + 1) {
        match op {
            Op::IfThen { .. } => depth += 1,
            Op::Else { val } if depth == 0 => {
                if val.is_some() {
                    return None;
                }
                i1 = Some(i);
            }
            Op::EndIf { val } if depth == 0 => return if val.is_some() { None } else { Some((i1?, i)) },
            Op::EndIf { .. } => depth -= 1,
            Op::LoopStart => loops += 1,
            Op::LoopEnd => loops -= 1,
            Op::LoopBreakUnless { .. } if loops == 0 => return None,
            Op::Return { .. } => return None,
            Op::Prim { kind: PrimKind::Die | PrimKind::ProcExit, .. } => return None,
            _ => {}
        }
        if flag_exits.contains(&i) {
            return None;
        }
    }
    None
}

fn release_at(ops: &[Op], i2: usize, carrier: &Carrier) -> Option<usize> {
    let (mut depth, mut loops) = (0i32, 0i32);
    let mut reads = Vec::new();
    for (i, op) in ops.iter().enumerate().skip(i2 + 1) {
        if carrier.read_by(op, &mut reads) {
            let dropped = matches!(op, Op::Drop { v } | Op::DropListStr { v } if *v == carrier.c);
            return (dropped && depth == 0 && loops == 0).then_some(i);
        }
        match op {
            Op::IfThen { .. } => depth += 1,
            Op::Else { .. } | Op::EndIf { .. } if depth == 0 => return None,
            Op::EndIf { .. } => depth -= 1,
            Op::LoopStart => loops += 1,
            Op::LoopEnd if loops == 0 => return None,
            Op::LoopEnd => loops -= 1,
            _ => {}
        }
    }
    None
}

fn only_views_before(ops: &[Op], (k, i2, release): (usize, usize, usize), carrier: &Carrier) -> bool {
    let c = carrier.c;
    let mut reads = Vec::new();
    for (i, op) in ops.iter().enumerate().skip(k + 1) {
        if i == release || !carrier.read_by(op, &mut reads) {
            continue;
        }
        let views = matches!(op, Op::Prim { kind: PrimKind::ResTag | PrimKind::ResOkScalar | PrimKind::ResErrStr, .. })
            || matches!(op, Op::Prim { kind: PrimKind::Handle, args, .. } if args.as_slice() == [c])
            || (!reads.contains(&c)
                && !reads.iter().any(|r| carrier.loaded.contains(r))
                && matches!(
                    op,
                    Op::IntBinOp { op: IntOp::Add, .. } | Op::Prim { kind: PrimKind::Load { .. } | PrimKind::LoadHandle, .. }
                ));
        if i > i2 || !views {
            return false;
        }
    }
    true
}

pub(crate) fn release_line(text: &str, name: &str) -> Option<String> {
    let b = text.as_bytes();
    let mut bound = false;
    let mut upto = text.len();
    // From the end back to the declaration, ahead of which nothing can name the local.
    while let Some(at) = text[..upto].rfind(name).filter(|_| !bound) {
        let end = at + name.len();
        upto = at;
        let word = (at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_'))
            && (end == b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_'));
        if !word {
            continue;
        }
        let before = &text[..at];
        let after = &text[end..];
        let line = &before[before.rfind('\n').map_or(0, |n| n + 1)..];
        if line.trim_start().starts_with("//") {
            continue;
        }
        if before.ends_with("let mut ") && after.starts_with(':') {
            bound = true;
        } else if before.ends_with("drop(") && after.starts_with(");") {
        } else if !(before.ends_with('&') || before.ends_with("&*") || before.ends_with("&mut ") || after.starts_with(".is_err()")) {
            return None;
        }
    }
    bound.then(|| format!("drop({name});"))
}

#[cfg(test)]
#[path = "render_native_arm_drop_test.rs"]
mod tests;
