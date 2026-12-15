use super::{AddrState, NTy};
use crate::lower::LowerError;
use crate::render_native::{var, wall};
use crate::{CallArg, Op, PrimKind, ValueId};
use std::collections::BTreeMap;
use std::fmt::Write as _;

pub(crate) fn take_text(snap: bool) -> &'static str {
    if snap {
        "{ let mut c = s.borrow_mut(); match std::rc::Rc::get_mut(&mut c) { Some(v) => std::mem::take(v), None => (**c).clone() } }"
    } else {
        "std::mem::take(&mut *s.borrow_mut())"
    }
}

pub(crate) fn store_text(snap: bool, rhs: &str) -> String {
    if snap {
        format!("{{ let mut c = s.borrow_mut(); match std::rc::Rc::get_mut(&mut c) {{ Some(v) => *v = {rhs}, None => *c = std::rc::Rc::new({rhs}) }} }}")
    } else {
        format!("*s.borrow_mut() = {rhs}")
    }
}

fn render_slot_take(dropped: bool, d: ValueId, slot: u32, t: NTy, out: &mut String, pad: &str) -> Result<(), LowerError> {
    if dropped {
        let _ = writeln!(out, "{pad}// {}: the old value, dropped by the store that follows", var(d));
        return Ok(());
    }
    if !crate::render_native_rec::has_default(t) {
        return Err(wall("native: a read take of a slot whose type has no default"));
    }
    let snap = crate::native_slot_takes::snapshot_slot(slot);
    let _ = writeln!(
        out,
        "{pad}let mut {}: {} = ALMD_HSLOT_{slot}.with(|s| {});",
        var(d),
        crate::render_native_rec::owned_ty(t),
        take_text(snap)
    );
    Ok(())
}

fn slot_store_rhs(st: &AddrState, tys: &BTreeMap<ValueId, NTy>, t: NTy, src: ValueId) -> Result<String, LowerError> {
    if t == NTy::Opt && tys.get(&src) == Some(&NTy::Opt) {
        return Ok(var(src).to_string());
    }
    let Some(base) = st.addrs.get(&src).copied().filter(|h| h.off == 0 && h.idx.is_none()).map(|h| h.base) else {
        return Err(wall("native: a heap slot stored with something other than a block's handle"));
    };
    let got = tys.get(&base).copied();
    if got == Some(t) {
        Ok(crate::render_native_move::take_expr(&var(base)))
    } else if got.is_some() && st.still_empty_list(&base) {
        Ok(format!("<{}>::default()", crate::render_native_rec::owned_ty(t)))
    } else {
        Err(wall(format!("native: a {got:?} value stored into a {t:?} heap slot")))
    }
}

pub(super) fn render_heap_slot_op(
    op: &Op,
    st: &mut AddrState,
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Option<Result<bool, LowerError>> {
    let slot_of = |st: &AddrState, v: &ValueId| st.consts.get(v).and_then(|a| crate::native_slot_rewrite::heap_slot_at(*a));
    let pad = "    ".repeat(indent);
    match op {
        Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } if args.len() == 1 => {
            let (slot, t) = slot_of(st, &args[0])?;
            let snap = crate::native_slot_takes::snapshot_slot(slot);
            let vacant = !crate::render_native_rec::has_default(t);
            let take = st.slot_reads.takes.contains(d) && crate::render_native_rec::has_default(t);
            if snap && !take && st.slot_reads.borrows.contains(d) {
                let Some((rt, spelled, whole)) = super::borrowed_kind(t) else {
                    return Some(Err(wall("native: a snapshot slot without a borrowed representation")));
                };
                tys.insert(*d, rt);
                let source = if vacant { "s.borrow().as_ref().expect(\"initialized global slot\")" } else { "&*s.borrow()" };
                let _ = writeln!(
                    out,
                    "{pad}let {v}_rc: std::rc::Rc<{ty}> = ALMD_HSLOT_{slot}.with(|s| std::rc::Rc::clone({source})); let mut {v}: {spelled} = &(*{v}_rc){whole};",
                    v = var(*d),
                    ty = crate::render_native_rec::owned_ty(t)
                );
                return Some(Ok(true));
            }
            tys.insert(*d, t);
            let read = if vacant {
                if snap { "(**s.borrow().as_ref().expect(\"initialized global slot\")).clone()" }
                else { "s.borrow().as_ref().expect(\"initialized global slot\").clone()" }
            } else if take { take_text(snap) } else if snap { "(**s.borrow()).clone()" } else { "s.borrow().clone()" };
            let _ = writeln!(
                out,
                "{pad}let mut {}: {} = ALMD_HSLOT_{slot}.with(|s| {read});",
                var(*d),
                crate::render_native_rec::owned_ty(t)
            );
            Some(Ok(true))
        }
        Op::CallFn { dst: Some(d), name, args, .. } if name == crate::mir_ops::MG_TAKE => {
            let [CallArg::Scalar(a)] = args.as_slice() else {
                return Some(Err(wall("native: a slot take whose address is not one scalar")));
            };
            let (slot, t) = slot_of(st, a)?;
            tys.insert(*d, t);
            Some(render_slot_take(st.slot_reads.dropped_takes.contains(d), *d, slot, t, out, &pad).map(|()| true))
        }
        Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args } if args.len() == 2 => {
            let (slot, t) = slot_of(st, &args[0])?;
            let rhs = match slot_store_rhs(st, tys, t, args[1]) {
                Ok(rhs) => rhs,
                Err(e) => return Some(Err(e)),
            };
            let snap = crate::native_slot_takes::snapshot_slot(slot);
            let store = if crate::render_native_rec::has_default(t) { store_text(snap, &rhs) }
                else if snap { format!("*s.borrow_mut() = Some(std::rc::Rc::new({rhs}))") }
                else { format!("*s.borrow_mut() = Some({rhs})") };
            let _ = writeln!(out, "{pad}ALMD_HSLOT_{slot}.with(|s| {store});");
            Some(Ok(true))
        }
        _ => None,
    }
}

pub(super) fn note_heap_slot_recs(func: &crate::MirFunction, alloc_rec: &mut BTreeMap<ValueId, u16>) {
    let base = i64::from(crate::mg_slot_addr(0));
    let mut consts: BTreeMap<ValueId, i64> = BTreeMap::new();
    let mut handles: BTreeMap<ValueId, ValueId> = BTreeMap::new();
    for op in &func.ops {
        match op {
            Op::ConstInt { dst, value } => {
                consts.insert(*dst, *value);
            }
            Op::Prim { kind: PrimKind::Handle, dst: Some(h), args } if args.len() == 1 => {
                handles.insert(*h, args[0]);
            }
            Op::Prim { kind: PrimKind::Store { width: 8 }, dst: None, args } if args.len() == 2 => {
                let slot = consts.get(&args[0]).copied().filter(|a| *a >= base && (*a - base) % 8 == 0);
                let Some(slot) = slot.and_then(|a| u32::try_from((a - base) / 8).ok()) else { continue };
                if let (Some(NTy::Rec(i)), Some(x)) = (crate::native_slot_rewrite::heap_slot(slot), handles.get(&args[1])) {
                    alloc_rec.entry(*x).or_insert(i);
                }
            }
            _ => {}
        }
    }
}
