use crate::lower::layout::{BLOCK_HEADER, BLOCK_LEN_OFFSET, SLOT_SIZE};
use crate::lower::LowerError;
use crate::render_native::{var, wall, NTy};
use crate::{Init, IntOp, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

#[path = "render_native_carrier.rs"]
pub(crate) mod carrier;
#[path = "render_native_map.rs"]
mod map;
#[path = "render_native_slots.rs"]
mod slots;
#[path = "render_native_heap_slot.rs"]
mod heap_slot;
pub(crate) use heap_slot::{store_text, take_text};
#[path = "render_native_value.rs"]
mod value;
#[path = "render_native_byte_slots.rs"]
mod byte_slots;
#[path = "render_native_scalar_slots.rs"]
mod scalar_slots;
#[path = "render_native_env_slots.rs"]
mod env_slots;
#[path = "render_native_cell_slots.rs"]
mod cell_slots;
#[path = "render_native_option_tags.rs"]
mod option_tags;
#[path = "render_native_list_literal.rs"]
mod list_literal;
pub(crate) use carrier::{carrier_values, is_carrier, sink_guarded_payload_reads, CarrierSig};
pub(crate) use slots::flag_exits;

#[derive(Clone, Copy, Debug)]
enum Idx {
    Bytes(ValueId),
    Elem(ValueId),
}

#[derive(Clone, Copy, Debug)]
struct Addr {
    base: ValueId,
    off: i64,
    idx: Option<Idx>,
}

include!("render_native_addr_state.rs");

fn owned_ty_of(t: Option<NTy>) -> String {
    t.map(crate::render_native_rec::owned_ty).unwrap_or_default()
}

fn note_signature_recs(func: &MirFunction, sigs: &crate::render_native::NativeSigs, alloc_rec: &mut BTreeMap<ValueId, u16>) {
    use crate::render_native::NativeSigKind;
    let rec_kind = |k: Option<&NativeSigKind>| match k {
        Some(NativeSigKind::Rec(i)) => Some(*i),
        _ => None,
    };
    let own_ret = rec_kind(sigs.get(func.name.as_str()).and_then(|(_, r)| r.as_ref()));
    let mut note = |v: ValueId, i: Option<u16>| {
        if let Some(i) = i {
            alloc_rec.entry(v).or_insert(i);
        }
    };
    if let Some(r) = func.ret {
        note(r, own_ret);
    }
    let empty = empty_list_blocks(func);
    for op in &func.ops {
        match op {
            Op::DropVariant { v, ty } => note(*v, crate::render_native_rec::rec_index(ty)),
            Op::Return { val: Some(v) } => note(*v, own_ret),
            Op::CallFn { name, args, .. } => {
                if let Some((ps, _)) = sigs.get(name.as_str()) {
                    for (a, k) in args.iter().zip(ps) {
                        if let crate::CallArg::Handle(v) = a {
                            note(*v, rec_kind(Some(k)));
                        }
                    }
                } else if let Some(f) = crate::native_floor::declared(name) {
                    for (a, p) in args.iter().zip(&f.params) {
                        if let crate::CallArg::Handle(v) = a {
                            if empty.contains(v) {
                                note(*v, crate::native_floor::generated_list_of(*p));
                            }
                        }
                    }
                }
            }
            _ => {}
        }
    }
}

fn pushes_onto_own_kind(func: &MirFunction, b: ValueId, alloc_rec: &BTreeMap<ValueId, u16>) -> bool {
    (0..func.ops.len()).any(|j| {
        crate::render_native_append::self_append_window(func, j).is_some_and(|(s, x, d)| {
            x == b && alloc_rec.get(&s) == alloc_rec.get(&b) && func.ret != Some(d) && crate::render_native_append::touches(func, d) == 2
        })
    })
}

fn appended_to_untyped(func: &MirFunction, b: ValueId, alloc_rec: &BTreeMap<ValueId, u16>) -> Option<ValueId> {
    (0..func.ops.len()).find_map(|j| {
        crate::render_native_append::self_append_window(func, j).filter(|(s, x, d)| {
            *x == b && !alloc_rec.contains_key(s) && func.ret != Some(*d) && crate::render_native_append::touches(func, *d) == 2
        })
    }).map(|(s, _, _)| s)
}

fn empty_list_blocks(func: &MirFunction) -> BTreeSet<ValueId> {
    let zeros: BTreeSet<ValueId> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::ConstInt { dst, value: 0 } => Some(*dst),
            _ => None,
        })
        .collect();
    func.ops
        .iter()
        .filter_map(|op| match op {
            Op::Alloc { dst, init: Init::DynList { len } | Init::DynListStr { len }, .. } if zeros.contains(len) => Some(*dst),
            Op::Alloc { dst, init: Init::Empty, .. } => Some(*dst),
            Op::Alloc { dst, init: Init::IntList(vs), .. } if vs.is_empty() => Some(*dst),
            Op::ListLit { dst, elems } if elems.is_empty() => Some(*dst),
            _ => None,
        })
        .collect()
}

#[allow(clippy::type_complexity)]
pub(crate) fn block_bases(func: &MirFunction) -> (BTreeMap<ValueId, ValueId>, BTreeMap<ValueId, i64>, BTreeMap<ValueId, (ValueId, Option<i64>)>) {
    let mut handle_of: BTreeMap<ValueId, ValueId> = BTreeMap::new();
    let mut consts: BTreeMap<ValueId, i64> = BTreeMap::new();
    let mut base_of: BTreeMap<ValueId, (ValueId, Option<i64>)> = BTreeMap::new();
    for op in &func.ops {
        match op {
            Op::ConstInt { dst, value } => {
                consts.insert(*dst, *value);
            }
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 => {
                handle_of.insert(*d, args[0]);
                base_of.insert(*d, (args[0], Some(0)));
            }
            Op::IntBinOp { dst, op: IntOp::Add, a, b } => {
                let (x, y) = if base_of.contains_key(a) { (a, b) } else { (b, a) };
                if let Some(&(r, off)) = base_of.get(x) {
                    base_of.insert(*dst, (r, off.and_then(|o| consts.get(y).map(|c| o + c))));
                }
            }
            _ => {}
        }
    }
    (handle_of, consts, base_of)
}

fn addr_operands_of(func: &MirFunction) -> BTreeSet<ValueId> {
    let mut addr_operands = BTreeSet::new();
    for op in &func.ops {
        match op {
            Op::IntBinOp { op: IntOp::Add, a, b, .. } => {
                addr_operands.insert(*a);
                addr_operands.insert(*b);
            }
            Op::Prim {
                kind: PrimKind::ElemAddr | PrimKind::Load { .. } | PrimKind::LoadHandle | PrimKind::Store { .. },
                args,
                ..
            } if !args.is_empty() => {
                addr_operands.insert(args[0]);
            }
            _ => {}
        }
    }
    addr_operands
}

fn is_block(t: NTy) -> bool {
    matches!(t, NTy::Vec | NTy::VecRef | NTy::VecStr | NTy::VecStrRef | NTy::Rec(_) | NTy::RecRef(_))
}

fn is_list_block(t: NTy) -> bool {
    match t {
        NTy::Vec | NTy::VecRef | NTy::VecStr | NTy::VecStrRef => true,
        NTy::Rec(i) | NTy::RecRef(i) => crate::render_native_rec::list_elem(i).is_some(),
        _ => false,
    }
}

fn list_of(t: Option<NTy>) -> Option<NTy> {
    match t {
        Some(NTy::Rec(i) | NTy::RecRef(i)) => crate::render_native_rec::list_elem(i),
        _ => None,
    }
}

fn rec_slot(a: &Addr) -> Option<usize> {
    let (h, w) = (i64::from(BLOCK_HEADER), i64::from(SLOT_SIZE));
    (a.idx.is_none() && a.off >= h && (a.off - h) % w == 0).then(|| ((a.off - h) / w) as usize)
}

fn enum_read(i: u16, k: usize, scalar: bool) -> Option<(String, NTy)> {
    use crate::render_native_rec::{enum_slot_kinds, kind_suffix};
    if k == 0 {
        return scalar.then(|| ("tag()".to_string(), NTy::I64));
    }
    let kinds = enum_slot_kinds(i, k);
    if scalar {
        return kinds.contains(&NTy::I64).then(|| (format!("s{k}_i()"), NTy::I64));
    }
    let heap: Vec<NTy> = kinds.into_iter().filter(|t| *t != NTy::I64).collect();
    match heap.as_slice() {
        [one] => Some((format!("s{k}_{}()", kind_suffix(*one)), *one)),
        _ => None,
    }
}

fn is_enum(t: Option<NTy>) -> Option<u16> {
    let i = t?.rec()?;
    crate::render_native_rec::enum_cases(i).map(|_| i)
}

fn owned_from(code: &str, t: NTy) -> Option<String> {
    Some(match t {
        NTy::Opt => code.to_string(),
        NTy::Res | NTy::ResStr => format!("{code}.clone()"),
        NTy::Rec(_) if !crate::render_native_rec::has_default(t) => {
            let moved = crate::render_native_move::take_expr(code);
            if moved == code { moved } else { format!("{code}.clone()") }
        }
        NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_) => crate::render_native_move::take_expr(code),
        NTy::StrRef => format!("AlmideString::from({code})"),
        NTy::VecRef | NTy::VecStrRef => owned_list(code),
        NTy::RecRef(_) => format!("{code}.clone()"),
        _ => return None,
    })
}

fn field_accepts(field: NTy, got: NTy) -> bool {
    crate::native_value_repr::same_owned(field, got)
}

thread_local! {
    static STR_FIELDS: std::cell::RefCell<BTreeMap<ValueId, (ValueId, String)>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

fn note_field(v: ValueId, base: ValueId, place: String) {
    STR_FIELDS.with(|m| m.borrow_mut().insert(v, (base, place)));
}

pub(crate) fn rebound_next(func: &MirFunction, at: usize, b: ValueId) -> bool {
    slots::rebound_in_block(func, at, b).is_some()
}

pub(crate) fn str_field_of(v: ValueId) -> Option<String> {
    STR_FIELDS.with(|m| m.borrow().get(&v).map(|p| p.1.clone()))
}

pub(crate) fn owned_list(code: &str) -> String {
    let place = code.strip_prefix('v').and_then(|n| n.parse::<u32>().ok()).and_then(|n| str_field_of(ValueId(n)));
    match place {
        Some(place) => format!("{place}.clone()"),
        None => format!("{code}.to_list()"),
    }
}

pub(crate) fn field_of(v: ValueId) -> Option<(ValueId, String)> {
    STR_FIELDS.with(|m| m.borrow().get(&v).cloned())
}

pub(crate) fn alias_field(dst: ValueId, src: ValueId) {
    if let Some((base, place)) = field_of(src) {
        note_field(dst, base, place);
    }
}

pub(crate) fn reads_of_place(place: &str) -> Vec<ValueId> {
    STR_FIELDS.with(|m| m.borrow().iter().filter(|(_, p)| p.1 == place).map(|(v, _)| *v).collect())
}

pub(crate) fn clear_str_fields() {
    STR_FIELDS.with(|m| m.borrow_mut().clear());
    PAYLOAD_TAKES.with(|m| m.borrow_mut().clear());
    PAYLOAD_VIEWS.with(|m| m.borrow_mut().clear());
    FIELD_COPIES.with(|m| m.borrow_mut().clear());
}

thread_local! {
    static FIELD_COPIES: std::cell::RefCell<std::collections::BTreeSet<ValueId>> = const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn note_field_copy(v: ValueId) {
    FIELD_COPIES.with(|m| m.borrow_mut().insert(v));
}

pub(crate) fn is_field_copy(code: &str) -> bool {
    code.strip_prefix('v')
        .and_then(|n| n.parse::<u32>().ok())
        .is_some_and(|n| FIELD_COPIES.with(|m| m.borrow().contains(&ValueId(n))))
}

thread_local! {
    static PAYLOAD_TAKES: std::cell::RefCell<BTreeMap<ValueId, (ValueId, String)>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub(crate) fn note_payload_take(v: ValueId, base: ValueId, take: String) {
    PAYLOAD_TAKES.with(|m| m.borrow_mut().insert(v, (base, take)));
}

pub(crate) fn payload_take_of(v: ValueId) -> Option<(ValueId, String)> {
    PAYLOAD_TAKES.with(|m| m.borrow().get(&v).cloned())
}

pub(crate) fn reads_of_take(take: &str) -> Vec<ValueId> {
    PAYLOAD_TAKES.with(|m| m.borrow().iter().filter(|(_, p)| p.1 == take).map(|(v, _)| *v).collect())
}

pub(crate) fn other_payload_live(func: &MirFunction, at: usize, base: ValueId, take: &str) -> bool {
    let mut others: Vec<ValueId> = PAYLOAD_TAKES.with(|m| m.borrow().iter().filter(|(_, p)| p.0 == base && p.1 != take).map(|(v, _)| *v).collect());
    others.extend(PAYLOAD_VIEWS.with(|m| m.borrow().iter().filter(|(_, b)| **b == base).map(|(v, _)| *v).collect::<Vec<_>>()));
    others.into_iter().any(|v| crate::mir_liveness::bound_read_after(func, at, v))
}

thread_local! {
    static PAYLOAD_VIEWS: std::cell::RefCell<BTreeMap<ValueId, ValueId>> = const { std::cell::RefCell::new(BTreeMap::new()) };
}

pub(crate) fn may_move_payload(planned: bool, base: ValueId) -> bool {
    planned && !PAYLOAD_VIEWS.with(|m| m.borrow().values().any(|b| *b == base))
}

pub(crate) fn payload_lent(base: ValueId) -> bool {
    PAYLOAD_TAKES.with(|m| m.borrow().values().any(|p| p.0 == base)) || PAYLOAD_VIEWS.with(|m| m.borrow().values().any(|b| *b == base))
}

pub(crate) fn note_payload_view(v: ValueId, base: ValueId) {
    PAYLOAD_VIEWS.with(|m| m.borrow_mut().insert(v, base));
}

pub(crate) fn nested_field_take(
    func: &MirFunction,
    at: usize,
    src: ValueId,
    kind: impl Fn(ValueId) -> Option<NTy>,
    arms: &std::collections::BTreeSet<ValueId>,
) -> Option<String> {
    let (payload, place) = field_of(src)?;
    if !matches!(kind(payload), Some(NTy::RecRef(_))) {
        return None;
    }
    let field = place.strip_prefix(&var(payload)).filter(|f| f.starts_with('.'))?.to_owned();
    let (carrier, take) = payload_take_of(payload)?;
    let dies = |v: ValueId| crate::render_native_move::dying_after(func, at, v, arms);
    let mut refs: BTreeSet<ValueId> = reads_of_take(&take).into_iter().collect();
    refs.insert(payload);
    if !matches!(kind(carrier), Some(NTy::Rec(_)))
        || !(crate::render_native_move::carrier_dies_after(func, at, carrier, arms)
            || !crate::mir_liveness::live_after(func, at, carrier))
        || !dies(src)
        || !refs.iter().all(|r| dies(*r))
    {
        return None;
    }
    let checked = refs.clone();
    loop {
        let before = refs.len();
        STR_FIELDS.with(|m| refs.extend(m.borrow().iter().filter(|(_, p)| refs.contains(&p.0)).map(|(v, _)| *v).collect::<Vec<_>>()));
        PAYLOAD_TAKES.with(|m| refs.extend(m.borrow().iter().filter(|(_, p)| refs.contains(&p.0)).map(|(v, _)| *v).collect::<Vec<_>>()));
        for op in &func.ops {
            match op {
                Op::Dup { dst, src: s }
                    if refs.contains(s)
                        && matches!(kind(*dst), Some(NTy::VecRef | NTy::StrRef | NTy::VecStrRef | NTy::RecRef(_))) =>
                {
                    refs.insert(*dst);
                }
                _ => {}
            }
        }
        if refs.len() == before {
            break;
        }
    }
    let named_later = |v: ValueId| {
        func.ops[at + 1..].iter().any(|op| {
            let (mut reads, mut all) = (Vec::new(), Vec::new());
            crate::mir_ops::op_reads(op, &mut reads);
            crate::mir_ops::op_values(op, &mut all);
            let release = all == [v] && !matches!(op, Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. });
            reads.contains(&v) && !release
        })
    };
    refs.iter()
        .filter(|r| **r != src && !checked.contains(r))
        .all(|r| dies(*r) || !named_later(*r))
        .then(|| {
            unnamed_on_paths_after(func, at, carrier)
                .then(|| consuming_side_take(carrier, &take, &field))
                .flatten()
                .unwrap_or_else(|| format!("{{ let mut p = {take}; std::mem::take(&mut p{field}) }}"))
        })
}

fn unnamed_on_paths_after(func: &MirFunction, at: usize, c: ValueId) -> bool {
    let (Some(def), Some(succ)) =
        (crate::render_native_move::bound_once_this_round(func, at, c), crate::mir_liveness::successors(func))
    else {
        return false;
    };
    let mut names: BTreeSet<ValueId> =
        crate::render_native_borrow_read::roots_shared(func).iter().filter(|(_, r)| **r == c).map(|(a, _)| *a).collect();
    names.insert(c);
    let (mut seen, mut work) = (BTreeSet::new(), succ[at].clone());
    while let Some(j) = work.pop() {
        if j == def || !seen.insert(j) {
            continue;
        }
        let op = &func.ops[j];
        let mut all = Vec::new();
        crate::mir_ops::op_values(op, &mut all);
        let release = all == [c] && !matches!(op, Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. });
        if all.iter().any(|v| names.contains(v)) && !release {
            return false;
        }
        work.extend(succ[j].iter().copied());
    }
    true
}

pub(crate) fn consumed_carrier(src: ValueId, take: &str) -> Option<ValueId> {
    let (carrier, _) = payload_take_of(field_of(src)?.0)?;
    take.starts_with(&format!("match {} {{", var(carrier))).then_some(carrier)
}

fn consuming_side_take(carrier: ValueId, take: &str, field: &str) -> Option<String> {
    let c = var(carrier);
    let arms = take.strip_prefix(&format!("match &mut {c} {{ "))?.strip_suffix(" }")?;
    let (taken, absent) = arms.split_once(", ")?;
    let side = taken.strip_suffix("(v) => std::mem::take(v)")?;
    let other = absent.strip_suffix("(_) => unreachable!()")?;
    (matches!((side, other), ("Ok", "Err") | ("Err", "Ok")))
        .then(|| format!("match {c} {{ {side}(p) => p{field}, {other}(_) => unreachable!() }}"))
}

fn borrowed_kind(f: NTy) -> Option<(NTy, String, &'static str)> {
    match f {
        NTy::Str => Some((NTy::StrRef, "&str".to_string(), "[..]")),
        NTy::Vec => Some((NTy::VecRef, "&[i64]".to_string(), "[..]")),
        NTy::VecStr => Some((NTy::VecStrRef, "&[AlmideString]".to_string(), "[..]")),
        NTy::Rec(j) => Some((NTy::RecRef(j), format!("&{}", crate::render_native_rec::struct_name(j)), "")),
        _ => None,
    }
}

fn bounds_slot(st: &AddrState, a: &Addr) -> crate::render_native_bounds::Slot {
    let k = (a.off - i64::from(BLOCK_HEADER)) / i64::from(SLOT_SIZE);
    let idx = match a.idx {
        None => None,
        Some(Idx::Elem(i)) => Some(i),
        Some(Idx::Bytes(b)) => Some(st.scaled_src.get(&b).copied().unwrap_or(b)),
    };
    crate::render_native_bounds::Slot { base: a.base, idx, k }
}

fn bounds_guard(st: &AddrState, a: &Addr, ix: &str) -> (Option<String>, crate::render_native_bounds::Slot) {
    let s = bounds_slot(st, a);
    if matches!(a.idx, Some(Idx::Elem(_))) || crate::render_native_bounds::exit_covered(s) {
        return (None, s);
    }
    crate::render_native_bounds::check(s);
    (
        Some(format!("if {ix} >= {}.len() {{ almide_oob() }}", var(a.base))),
        s,
    )
}

const SLOT_SHIFT: u32 = {
    assert!(SLOT_SIZE.is_power_of_two(), "slot_index shifts a byte offset by log2(SLOT_SIZE)");
    SLOT_SIZE.trailing_zeros()
};

fn slot_index(a: &Addr) -> Option<String> {
    let (h, w) = (i64::from(BLOCK_HEADER), i64::from(SLOT_SIZE));
    if a.off < h || (a.off - h) % w != 0 {
        return None;
    }
    let k = (a.off - h) / w;
    Some(match a.idx {
        None => format!("{k}usize"),
        Some(Idx::Bytes(b)) => format!("({k}usize + (({} as u64) >> {SLOT_SHIFT}u32) as usize)", var(b)),
        Some(Idx::Elem(i)) => format!("({k}i64 + {}) as usize", var(i)),
    })
}

fn build_enum_slot(
    s: AddrSink<'_>,
    base: ValueId,
    i: u16,
    k: usize,
    v: ValueId,
) -> Result<bool, LowerError> {
    let AddrSink { st, tys, out, indent } = s;
    use crate::render_native_rec::{enum_cases, owned_ty, struct_name};
    let line = |out: &mut String, s: String| {
        for _ in 0..indent {
            out.push_str("    ");
        }
        out.push_str(&s);
        out.push('\n');
    };
    let b = var(base);
    let (t, _) = st.building_enum[&base];
    let fields = enum_cases(i)
        .and_then(|cs| cs.into_iter().find(|(c, _)| *c == t).map(|(_, fs)| fs))
        .ok_or_else(|| wall("native: an enum built whole at an undeclared case"))?;
    if k == 0 {
        if st.addrs.contains_key(&v) || tys.get(&v).copied() != Some(NTy::I64) {
            return Err(wall("native: a non-scalar enum tag"));
        }
        if fields.is_empty() {
            line(out, format!("{b} = {}::C{t};", struct_name(i)));
            st.building_enum.remove(&base);
        }
        return Ok(true);
    }
    let f = *fields.get(k - 1).ok_or_else(|| wall("native: a store past an enum case's payload"))?;
    let rhs = match (f, st.addrs.get(&v).copied(), tys.get(&v).copied()) {
        (f, None, Some(NTy::Opt)) if field_accepts(f, NTy::Opt) => var(v),
        (NTy::I64, None, Some(NTy::I64)) => var(v),
        (NTy::I64, None, Some(NTy::F64)) => format!("{}.to_bits() as i64", var(v)),
        (f, Some(sv), _) if sv.off == 0 && sv.idx.is_none() => match tys.get(&sv.base).copied() {
            Some(g) if field_accepts(f, g) => owned_from(&var(sv.base), g).ok_or_else(|| wall("native: an unowned enum payload"))?,
            g => return Err(wall(format!("native: a {g:?} payload stored into a {f:?} enum slot"))),
        },
        (f, _, g) => return Err(wall(format!("native: a {g:?} value stored into a {f:?} enum slot"))),
    };
    line(out, format!("let mut {b}_f{k}: {} = {rhs};", owned_ty(f)));
    let done = &mut st.building_enum.get_mut(&base).expect("building").1;
    done[k - 1] = Some(f);
    if done.iter().all(Option::is_some) {
        let args = done
            .iter()
            .enumerate()
            .map(|(j, f)| match f {
                Some(f) if crate::render_native_rec::enum_field_boxed(i, *f) => {
                    format!("{}({b}_f{})", crate::render_native_rec::box_new(i), j + 1)
                }
                _ => format!("{b}_f{}", j + 1),
            })
            .collect::<Vec<_>>()
            .join(", ");
        line(out, format!("{b} = {}::C{t}({args});", struct_name(i)));
        st.building_enum.remove(&base);
    }
    Ok(true)
}

pub(crate) fn single_concat(func: &MirFunction, i: usize, tys: &mut BTreeMap<ValueId, NTy>, st: &mut AddrState) -> Option<(String, bool)> {
    let Op::CallFn { dst: Some(d), name, args, .. } = func.ops.get(i)? else { return None };
    if !crate::native_list_ops::is_list_concat(name) {
        return None;
    }
    let [crate::CallArg::Handle(a), crate::CallArg::Handle(x)] = args.as_slice() else { return None };
    if st.single.get(x) != Some(&true) {
        return None;
    }
    let left = match tys.get(a)? {
        NTy::VecStr if crate::render_native_move::moving_arg(*a) => {
            format!("let mut r: AlmideList<AlmideString> = {}; r.push({}_e0);", crate::render_native_move::take_expr(&var(*a)), var(*x))
        }
        NTy::VecStr => format!("let mut r: AlmideList<AlmideString> = AlmideList::with_capacity({a}.len() + 1); r.extend_from_slice(&{a}[..]); r.push({}_e0);", var(*x), a = var(*a)),
        NTy::VecStrRef => format!("let mut r: AlmideList<AlmideString> = AlmideList::with_capacity({a}.len() + 1); r.extend_from_slice({a}); r.push({}_e0);", var(*x), a = var(*a)),
        _ => {
            st.single.remove(x);
            return Some((format!("let mut {x}: AlmideList<AlmideString> = almide_list![{x}_e0];", x = var(*x)), false));
        }
    };
    st.single.remove(x);
    tys.insert(*d, NTy::VecStr);
    Some((format!("let mut {}: AlmideList<AlmideString> = {{ {left} r }};", var(*d)), true))
}


include!("render_native_addr_op.rs");
include!("render_native_addr_alloc.rs");
include!("render_native_addr_recs.rs");
