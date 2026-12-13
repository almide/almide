use crate::{CallArg, MirFunction, Op, PrimKind, ValueId};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

#[path = "native_slot_publish.rs"]
mod publish;

pub(crate) fn delay_publications(functions: &mut [MirFunction]) -> Result<(), crate::lower::LowerError> {
    set_quiet(functions);
    for f in functions { publish::delay(f)?; }
    Ok(())
}

struct Quiet {
    noisy: BTreeSet<String>,
}

impl Quiet {
    fn call(&self, name: &str) -> bool {
        !name.starts_with("__mg_") && !self.noisy.contains(name)
    }
}

thread_local! {
    static QUIET: RefCell<Option<Quiet>> = const { RefCell::new(None) };
    static SNAPSHOT_SLOTS: RefCell<BTreeSet<u32>> = const { RefCell::new(BTreeSet::new()) };
}

pub(crate) fn snapshot_slot(slot: u32) -> bool {
    SNAPSHOT_SLOTS.with(|s| s.borrow().contains(&slot))
}

pub(crate) fn set_quiet(functions: &[MirFunction]) {
    SNAPSHOT_SLOTS.with(|s| s.borrow_mut().clear());
    if functions.is_empty() {
        QUIET.with(|q| *q.borrow_mut() = None);
        return;
    }
    let mut q = Quiet { noisy: BTreeSet::new() };
    loop {
        let noisy: Vec<String> =
            functions.iter().filter(|f| !q.noisy.contains(&f.name) && touches(f, &q)).map(|f| f.name.clone()).collect();
        if noisy.is_empty() {
            break;
        }
        q.noisy.extend(noisy);
    }
    QUIET.with(|c| *c.borrow_mut() = Some(q));
    let snapshots: BTreeSet<u32> = functions.iter().flat_map(|f| slot_reads(f).aliases.into_values()).collect();
    SNAPSHOT_SLOTS.with(|s| *s.borrow_mut() = snapshots);
}

fn consts_of(func: &MirFunction) -> BTreeMap<ValueId, i64> {
    func.ops
        .iter()
        .filter_map(|op| match op {
            Op::ConstInt { dst, value } => Some((*dst, *value)),
            _ => None,
        })
        .collect()
}

fn slot_addr(consts: &BTreeMap<ValueId, i64>, v: &ValueId) -> Option<i64> {
    let base = i64::from(crate::mg_slot_addr(0));
    let a = consts.get(v).copied().filter(|a| *a >= base && (*a - base) % 8 == 0)?;
    crate::native_slot_rewrite::heap_slot(u32::try_from((a - base) / 8).ok()?).map(|_| a)
}

fn accessed(op: &Op, consts: &BTreeMap<ValueId, i64>) -> Option<i64> {
    match op {
        Op::Prim { kind: PrimKind::LoadHandle | PrimKind::Load { .. } | PrimKind::Store { .. }, args, .. } => {
            args.first().and_then(|a| slot_addr(consts, a))
        }
        Op::CallFn { name, args, .. } if name == crate::mir_ops::MG_TAKE => match args.as_slice() {
            [CallArg::Scalar(a)] => slot_addr(consts, a),
            _ => None,
        },
        _ => None,
    }
}

fn touches(func: &MirFunction, quiet: &Quiet) -> bool {
    let consts = consts_of(func);
    func.ops.iter().any(|op| match op {
        Op::CallIndirect { .. } | Op::CallImport { .. } => true,
        Op::CallFn { name, .. } => !quiet.call(name),
        _ => accessed(op, &consts).is_some(),
    })
}

fn blocks(op: &Op, a: i64, consts: &BTreeMap<ValueId, i64>, quiet: &Quiet) -> bool {
    match op {
        Op::IfThen { .. }
        | Op::Else { .. }
        | Op::EndIf { .. }
        | Op::LoopStart
        | Op::LoopBreakUnless { .. }
        | Op::LoopEnd
        | Op::Return { .. }
        | Op::CallIndirect { .. }
        | Op::CallImport { .. } => true,
        Op::CallFn { name, .. } if name == crate::mir_ops::MG_TAKE => accessed(op, consts).is_none_or(|b| b == a),
        Op::CallFn { name, .. } => !quiet.call(name),
        _ => accessed(op, consts) == Some(a),
    }
}

pub(crate) fn released(op: &Op) -> Option<ValueId> {
    match op {
        Op::Drop { v, .. }
        | Op::DropListStr { v, .. }
        | Op::DropValue { v, .. }
        | Op::DropListValue { v, .. }
        | Op::DropListStrValue { v, .. }
        | Op::DropResultValue { v, .. }
        | Op::DropResultListValue { v, .. }
        | Op::DropResultValueInt { v, .. }
        | Op::DropResultListValueInt { v, .. }
        | Op::DropListStrStr { v, .. }
        | Op::DropListIntStr { v, .. }
        | Op::DropListStrInt { v, .. }
        | Op::DropResultStrInt { v, .. }
        | Op::DropResultListStrInt { v, .. }
        | Op::DropResultListStr { v, .. }
        | Op::DropListListStr { v, .. }
        | Op::DropVariant { v, .. }
        | Op::DropWrapperRec { v, .. } => Some(*v),
        _ => None,
    }
}

fn is_drop_of(op: &Op, t: ValueId) -> bool {
    match op {
        Op::Drop { v } | Op::DropListStr { v } | Op::DropVariant { v, .. } | Op::DropValue { v } => *v == t,
        _ => false,
    }
}

fn only_dropped(ops: &[Op], j: usize) -> bool {
    let Op::CallFn { dst, .. } = &ops[j] else { return false };
    let Some(t) = *dst else { return true };
    ops.iter().enumerate().all(|(k, op)| {
        if k == j || is_drop_of(op, t) {
            return true;
        }
        let mut vs = Vec::new();
        crate::mir_ops::op_values(op, &mut vs);
        !vs.contains(&t)
    })
}

#[derive(Default)]
pub(crate) struct SlotReads {
    pub(crate) takes: BTreeSet<ValueId>,
    pub(crate) borrows: BTreeSet<ValueId>,
    pub(crate) aliases: BTreeMap<ValueId, u32>,
    pub(crate) dropped_takes: BTreeSet<ValueId>,
}

fn dropped_by_store(ops: &[Op], j: usize, a: i64, consts: &BTreeMap<ValueId, i64>) -> bool {
    let Op::CallFn { dst: Some(t), .. } = &ops[j] else { return false };
    if !only_dropped(ops, j) { return false; }
    for o in &ops[j + 1..] {
        match o {
            Op::Prim { kind: PrimKind::Store { .. }, .. } => return accessed(o, consts) == Some(a),
            Op::ConstInt { .. } | Op::Prim { kind: PrimKind::Handle, .. } => {}
            _ if is_drop_of(o, *t) => {}
            _ => return false,
        }
    }
    false
}

fn borrow_only(func: &MirFunction, i: usize, d: ValueId, root: &BTreeMap<ValueId, ValueId>) -> bool {
    func.ret != Some(d)
        && !func.params.iter().any(|p| p.value == d)
        && !func.ops.iter().any(|o| matches!(o, Op::SetLocal { local, .. } if *local == d))
        && crate::render_native_borrow_read::last_borrowing_use(func, i, d, root).is_some()
}

fn snapshot_kind(a: i64) -> Option<u32> {
    use crate::render_native::NTy;
    let base = i64::from(crate::mg_slot_addr(0));
    let slot = u32::try_from((a - base) / 8).ok()?;
    matches!(crate::native_slot_rewrite::heap_slot(slot)?, NTy::Vec | NTy::VecStr | NTy::Rec(_)).then_some(slot)
}

fn take_after(ops: &[Op], i: usize, a: i64, consts: &BTreeMap<ValueId, i64>, quiet: &Quiet) -> Option<(usize, bool)> {
    let mut reread = false;
    let mut depth = 0usize;
    for (j, o) in ops.iter().enumerate().skip(i + 1) {
        match o {
            Op::CallFn { name, .. } if depth == 0 && name == crate::mir_ops::MG_TAKE && accessed(o, consts) == Some(a) => return Some((j, reread)),
            Op::Prim { kind: PrimKind::LoadHandle, .. } if accessed(o, consts) == Some(a) => reread = true,
            Op::LoopStart | Op::IfThen { .. } => depth += 1,
            Op::LoopEnd | Op::EndIf { .. } if depth > 0 => depth -= 1,
            Op::LoopBreakUnless { .. } | Op::Else { .. } if depth > 0 => {}
            _ if blocks(o, a, consts, quiet) => return None,
            _ => {}
        }
    }
    None
}

pub(crate) fn slot_reads(func: &MirFunction) -> SlotReads {
    let consts = consts_of(func);
    QUIET.with(|q| {
        let q = q.borrow();
        let mut out = SlotReads::default();
        let Some(quiet) = q.as_ref() else { return out };
        let ops = &func.ops;
        let root = crate::render_native_borrow_read::roots(func);
        let mut slot_of: BTreeMap<ValueId, u32> = BTreeMap::new();
        for (i, op) in ops.iter().enumerate() {
            let Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } = op else { continue };
            let Some(a) = args.first().and_then(|v| slot_addr(&consts, v)) else { continue };
            match take_after(ops, i, a, &consts, quiet) {
                Some((j, false)) if only_dropped(ops, j) => {
                    out.takes.insert(*d);
                }
                _ => {
                    if let (Some(slot), true) = (snapshot_kind(a), borrow_only(func, i, *d, &root)) {
                        out.borrows.insert(*d);
                        slot_of.insert(*d, slot);
                    }
                }
            }
        }
        for (j, op) in ops.iter().enumerate() {
            if let (Op::CallFn { name, dst: Some(t), .. }, Some(a)) = (op, accessed(op, &consts)) {
                if name == crate::mir_ops::MG_TAKE && dropped_by_store(ops, j, a, &consts) {
                    out.dropped_takes.insert(*t);
                }
            }
        }
        for (j, op) in ops.iter().enumerate() {
            let Op::Dup { dst, src } = op else { continue };
            let Some(slot) = slot_of.get(src) else { continue };
            let moved = ops.iter().any(|o| matches!(o, Op::Consume { v } if v == dst));
            if !moved && borrow_only(func, j, *dst, &root) {
                out.aliases.insert(*dst, *slot);
            }
        }
        out
    })
}
