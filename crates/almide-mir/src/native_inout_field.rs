use crate::{CallArg, MirFunction, Op, ValueId};
use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

thread_local! {
    static LENT: RefCell<BTreeMap<ValueId, Option<String>>> = const { RefCell::new(BTreeMap::new()) };
    static REFUSED: RefCell<BTreeSet<ValueId>> = const { RefCell::new(BTreeSet::new()) };
}

pub(crate) fn note_function(func: &MirFunction) {
    let roots = crate::render_native_borrow_read::roots(func);
    let mut lent = BTreeMap::new();
    let mut refused = BTreeSet::new();
    for (i, op) in func.ops.iter().enumerate() {
        let Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(d), args } = op else { continue };
        let Some(call) = in_out_use(func, i, *d) else { continue };
        let root = args.first().and_then(|a| roots.get(a));
        let ok = root.is_some_and(|r| untouched_between(func, i, call, &[*r]));
        if ok {
            lent.insert(*d, None);
        } else {
            refused.insert(*d);
        }
    }
    LENT.with(|m| *m.borrow_mut() = lent);
    REFUSED.with(|m| *m.borrow_mut() = refused);
}

pub(crate) fn lends(d: ValueId, place: &str) -> bool {
    LENT.with(|m| match m.borrow_mut().get_mut(&d) {
        Some(slot) => {
            *slot = Some(place.to_string());
            true
        }
        None => false,
    })
}

fn lent_place(v: ValueId) -> Option<String> {
    LENT.with(|m| m.borrow().get(&v).cloned().flatten())
}

fn refused_copy(v: ValueId) -> bool {
    REFUSED.with(|m| m.borrow().contains(&v)) || LENT.with(|m| m.borrow().get(&v).is_some_and(Option::is_none))
}

fn in_out_use(func: &MirFunction, at: usize, dst: ValueId) -> Option<usize> {
    let mut call = None;
    let mut reads = Vec::new();
    for (j, op) in func.ops.iter().enumerate().skip(at + 1) {
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        if !reads.contains(&dst) {
            continue;
        }
        match op {
            Op::CallFn { name, args, .. } if call.is_none() => {
                let at_inout = args.iter().enumerate().filter(|(_, a)| matches!(a, CallArg::Handle(v) if *v == dst));
                let ks: Vec<usize> = at_inout.map(|(k, _)| k).collect();
                if ks.len() != 1 || !crate::native_inout::is_inout_position(name, ks[0]) {
                    return None;
                }
                call = Some(j);
            }
            _ if crate::render_native_move::bookkeeping(op) && call.is_some() => {}
            _ => return None,
        }
    }
    call
}

fn untouched_between(func: &MirFunction, from: usize, to: usize, vs: &[ValueId]) -> bool {
    let mut reads = Vec::new();
    func.ops[from + 1..to].iter().all(|op| {
        reads.clear();
        crate::mir_ops::op_reads(op, &mut reads);
        !reads.iter().any(|r| vs.contains(r)) && !matches!(op, Op::SetLocal { local, .. } if vs.contains(local))
    })
}

pub(crate) fn arg(name: &str, v: ValueId) -> Option<Result<String, crate::lower::LowerError>> {
    if let Some(place) = lent_place(v) {
        return Some(Ok(format!("&mut {place}")));
    }
    refused_copy(v).then(|| {
        Err(crate::render_native::wall(format!(
            "native: in-out argument of `{name}` is a copy of a field whose place the call cannot lend"
        )))
    })
}
