use wasm_encoder::ValType;

use crate::emitter::Emitter;
use crate::*;

type HandleSlots = Vec<(u32, u32)>;
type TagSlots = (u32, Vec<(u32, HandleSlots)>);

impl Emitter<'_> {
    pub(crate) fn elem_is_handle(&self, elem: SliceTy) -> bool {
        match elem {
            SliceTy::Scalar(Scalar::Str | Scalar::Bytes)
            | SliceTy::List(_)
            | SliceTy::Option(_)
            | SliceTy::Result(..)
            | SliceTy::Tuple(_) => true,
            SliceTy::Named(ti) => self.named_has_layout(ti),
            SliceTy::Map(..) | SliceTy::Set(_) => true,
            SliceTy::Fn(_) => true,
            SliceTy::Value => true,
            SliceTy::Matrix => true,
            _ => false,
        }
    }

    pub(crate) fn is_http_call(&self, t: SliceTy) -> bool {
        let SliceTy::Named(ti) = t else { return false };
        matches!(
            self.types.def(ti),
            crate::types_table::NamedDef::Record(r)
                if r.fields.len() == 1 && r.fields[0].name == crate::ty::HTTP_CALL_FIELD
        )
    }

    fn named_has_layout(&self, ti: u32) -> bool {
        matches!(self.types.def(ti), crate::types_table::NamedDef::Record(_) | crate::types_table::NamedDef::Variant(_))
    }

    fn shape_slots(&self, t: SliceTy) -> (HandleSlots, Option<TagSlots>) {
        let slot = |ft: SliceTy, off: u32| self.elem_is_handle(ft).then(|| (off, self.dec_fn_of(ft)));
        match t {
            SliceTy::Option(h) => (slot(self.types.el(h), almide_layout::OPTION_FIELD).into_iter().collect(), None),
            SliceTy::Result(a, b) => {
                let cases = [(0u32, self.types.el(a)), (1u32, self.types.el(b))]
                    .into_iter()
                    .filter_map(|(tag, pt)| slot(pt, almide_layout::SUM_FIELD).map(|s| (tag, vec![s])))
                    .collect();
                (Vec::new(), Some((almide_layout::SUM_TAG, cases)))
            }
            SliceTy::Tuple(h) => {
                let fields = self.types.tuple_def(h).fields.clone();
                (fields.iter().filter_map(|&(ft, off)| slot(ft, off)).collect(), None)
            }
            SliceTy::Named(ti) => match self.types.def(ti) {
                crate::types_table::NamedDef::Record(def) => {
                    (def.fields.iter().filter_map(|fi| slot(fi.ty, fi.offset)).collect(), None)
                }
                crate::types_table::NamedDef::Variant(def) => {
                    let cases = def
                        .cases
                        .iter()
                        .map(|c| (c.tag, c.fields.iter().filter_map(|fi| slot(fi.ty, fi.offset)).collect::<Vec<_>>()))
                        .filter(|(_, v)| !v.is_empty())
                        .collect();
                    (Vec::new(), Some((almide_layout::SUM_TAG, cases)))
                }
                crate::types_table::NamedDef::Excluded => (Vec::new(), None),
            },
            SliceTy::Value => {
                let items = SliceTy::List(self.types.intern(SliceTy::Value));
                let pair = self.types.tuple(vec![STR, SliceTy::Value]);
                let pairs = SliceTy::List(self.types.intern(SliceTy::Tuple(pair)));
                let cases = vec![
                    (crate::value::VT_STR as u32, vec![(almide_layout::SUM_FIELD, F_DEC_FLAT)]),
                    (crate::value::VT_ARRAY as u32, vec![(almide_layout::SUM_FIELD, self.dec_fn_of(items))]),
                    (
                        crate::value::VT_OBJECT as u32,
                        vec![(almide_layout::SUM_FIELD, self.dec_fn_of(pairs)), (crate::value::OBJECT_INDEX, F_DEC_FLAT)],
                    ),
                ];
                (Vec::new(), Some((almide_layout::SUM_TAG, cases)))
            }
            _ => (Vec::new(), None),
        }
    }

    fn shape_has_handles(&self, t: SliceTy) -> bool {
        let has = |ft: SliceTy| self.elem_is_handle(ft);
        match t {
            SliceTy::Option(h) => has(self.types.el(h)),
            SliceTy::Result(a, b) => has(self.types.el(a)) || has(self.types.el(b)),
            SliceTy::Tuple(h) => self.types.tuple_def(h).fields.iter().any(|&(ft, _)| has(ft)),
            SliceTy::Named(ti) => match self.types.def(ti) {
                crate::types_table::NamedDef::Record(def) => def.fields.iter().any(|fi| has(fi.ty)),
                crate::types_table::NamedDef::Variant(def) => {
                    def.cases.iter().any(|c| c.fields.iter().any(|fi| has(fi.ty)))
                }
                crate::types_table::NamedDef::Excluded => false,
            },
            SliceTy::Value => true,
            _ => false,
        }
    }

    fn shape_helper(&self, h: crate::work::Helper, ty: SliceTy) -> u32 {
        let idx = self.work.helper(h.clone());
        if self.work.drop_bodies.borrow().iter().any(|(k, _)| *k == h) {
            return idx;
        }
        self.work.drop_bodies.borrow_mut().push((h.clone(), None));
        let (slots, tagged) = self.shape_slots(ty);
        let deep = matches!(ty, SliceTy::Named(ti) if self.types.named_on_cycle(ti));
        if matches!(h, crate::work::Helper::DropShape { .. }) && !deep {
            crate::witness::rc::drop_layout(idx, crate::runtime_alloc::drop_shape_items(&slots, tagged.as_ref()));
        }
        let body = match (h.clone(), ty) {
            (crate::work::Helper::IncShape { .. }, _) => crate::runtime_alloc::emit_inc_shape(&slots, tagged),
            (_, SliceTy::Named(ti)) if self.types.named_on_cycle(ti) => {
                let slot_of = |dec: u32| if dec == F_DEC_FLAT { 0 } else { self.work.slot(TableEntry::Direct(dec)) };
                let deep = |s: &[(u32, u32)]| s.iter().map(|&(off, dec)| (off, dec, slot_of(dec))).collect::<Vec<_>>();
                let slots = deep(&slots);
                let tagged = tagged.map(|(off, cases)| (off, cases.into_iter().map(|(tag, cs)| (tag, deep(&cs))).collect()));
                let globals = (
                    crate::deep_walk::global(self.work, crate::deep_walk::DROP_Q),
                    crate::deep_walk::global(self.work, crate::deep_walk::DROP_DEPTH),
                );
                let drop_ty = self.work.itype(vec![ValType::I32], None);
                let (gq, gd) = globals;
                let shared = (
                    self.work.helper(crate::work::Helper::DeepDropPush { gq }),
                    self.work.helper(crate::work::Helper::DeepDropDrain { gq, gd, drop_ty }),
                );
                crate::deep_walk::emit_drop_shape_deep(&slots, tagged, globals, shared)
            }
            _ => crate::runtime_alloc::emit_drop_shape(&slots, tagged),
        };
        let mut bodies = self.work.drop_bodies.borrow_mut();
        if let Some(entry) = bodies.iter_mut().find(|(k, _)| *k == h) {
            entry.1 = Some(body);
        }
        idx
    }

    pub(crate) fn dec_fn_of(&self, t: SliceTy) -> u32 {
        let f = self.dec_fn_of_ty(t);
        crate::witness::rc::release_fn(f);
        f
    }

    fn dec_fn_of_ty(&self, t: SliceTy) -> u32 {
        if self.is_http_call(t) {
            self.note_host_op(crate::fs_meta::OP_HTTP_CALL_DROP);
            return self.work.helper(crate::work::Helper::DropHttpCall);
        }
        match t {
            SliceTy::List(h) => {
                let elem = self.types.el(h);
                if self.elem_is_handle(elem) {
                    let elem_dec = self.dec_fn_of(elem);
                    self.work.helper(crate::work::Helper::DropList { elem_dec })
                } else {
                    F_DEC_FLAT
                }
            }
            SliceTy::Option(_) | SliceTy::Result(..) | SliceTy::Tuple(_) | SliceTy::Named(_) | SliceTy::Value => {
                if self.shape_has_handles(t) {
                    self.shape_helper(crate::work::Helper::DropShape { ty: t }, t)
                } else {
                    F_DEC_FLAT
                }
            }
            SliceTy::Map(..) | SliceTy::Set(_) => {
                let raw = self.work.helper(crate::work::Helper::MapIdxSideRaw);
                let side_set = self.work.helper(crate::work::Helper::MapIdxSideSet { raw });
                let side_get = self.work.helper(crate::work::Helper::MapIdxSideGet);
                let side_clear = self.work.helper(crate::work::Helper::MapIdxForget { side_get, side_set });
                let (stride, decs) = self.entry_slots(t);
                let slots: [Option<(u32, u32)>; 2] =
                    [decs[0].map(|(off, ft)| (off, self.dec_fn_of(ft))), decs[1].map(|(off, ft)| (off, self.dec_fn_of(ft)))];
                if slots.iter().all(Option::is_none) {
                    self.work.helper(crate::work::Helper::DropMapSpine { side_clear })
                } else {
                    self.work.helper(crate::work::Helper::DropEntries { stride, slots, side_clear })
                }
            }
            SliceTy::Fn(_) => {
                let ti = self.work.itype(vec![ValType::I32], None);
                self.work.helper(crate::work::Helper::DropFn { ti })
            }
            _ => F_DEC_FLAT,
        }
    }

    pub(crate) fn dec_cell_fn(&self, t: SliceTy) -> u32 {
        let elem_dec = self.elem_is_handle(t).then(|| self.dec_fn_of(t));
        self.work.helper(crate::work::Helper::DropCell { elem_dec })
    }

    fn entry_slots(&self, t: SliceTy) -> (u32, [Option<(u32, SliceTy)>; 2]) {
        let handle = |ft: SliceTy, off: u32| self.elem_is_handle(ft).then_some((off, ft));
        match t {
            SliceTy::Map(kh, vh) => {
                let (k, v) = (self.types.el(kh), self.types.el(vh));
                let (koff, voff, stride) = crate::collections::entry_layout(k, v);
                (stride, [handle(k, koff), handle(v, voff)])
            }
            SliceTy::Set(h) => {
                let e = self.types.el(h);
                (e.slot_size(), [handle(e, 0), None])
            }
            _ => (0, [None, None]),
        }
    }

    pub(crate) fn inc_entries_fn(&self, t: SliceTy) -> Option<u32> {
        let (stride, decs) = self.entry_slots(t);
        let slots = [decs[0].map(|(off, _)| off), decs[1].map(|(off, _)| off)];
        (!slots.iter().all(Option::is_none)).then(|| self.work.helper(crate::work::Helper::IncEntries { stride, slots }))
    }

    pub(crate) fn emit_inc_entries(&mut self, h: u32, t: SliceTy, nbytes_local: Option<u32>) {
        if let Some(f) = self.inc_entries_fn(t) {
            let mut i = self.f.instructions();
            i.local_get(h);
            match nbytes_local {
                Some(n) => i.local_get(n),
                None => i.local_get(h).i32_load(len_memarg()),
            };
            i.call(f);
        }
    }

    pub(crate) fn dec_fn_of_local(&self, idx: u32) -> u32 {
        if let Some(t) = self.arm_rests.ty_of(idx) {
            return self.dec_fn_of(t);
        }
        let Some(&t) = self.owned_ty.get(&idx) else {
            crate::witness::rc::release_fn(F_DEC_FLAT);
            return F_DEC_FLAT;
        };
        let is_cell = self.locals.iter().any(|(v, &(i, _))| i == idx && self.cells.contains(v));
        if is_cell {
            let f = self.dec_cell_fn(t);
            crate::witness::rc::release_fn(f);
            f
        } else {
            self.dec_fn_of(t)
        }
    }

    pub(crate) fn inc_elems_fn(&self, elem: SliceTy) -> Option<u32> {
        self.elem_is_handle(elem).then(|| self.work.helper(crate::work::Helper::IncElems))
    }

    pub(crate) fn emit_inc_elems(&mut self, h: u32, elem: SliceTy) {
        if let Some(f) = self.inc_elems_fn(elem) {
            self.f.instructions().local_get(h).call(f);
        }
    }

    pub(crate) fn copy_fn_of(&self, t: SliceTy) -> u32 {
        match t {
            SliceTy::List(h) => match self.inc_elems_fn(self.types.el(h)) {
                Some(inc_elems) => self.work.helper(crate::work::Helper::CopyElems { inc_elems }),
                None => F_BLOCK_COPY,
            },
            SliceTy::Option(_) | SliceTy::Result(..) | SliceTy::Tuple(_) | SliceTy::Named(_) | SliceTy::Value
                if self.shape_has_handles(t) =>
            {
                let inc_elems = self.shape_helper(crate::work::Helper::IncShape { ty: t }, t);
                self.work.helper(crate::work::Helper::CopyElems { inc_elems })
            }
            SliceTy::Map(..) | SliceTy::Set(_) => match self.inc_entries_fn(t) {
                Some(inc_entries) => self.work.helper(crate::work::Helper::CopyEntries { inc_entries }),
                None => F_BLOCK_COPY,
            },
            _ => F_BLOCK_COPY,
        }
    }

    pub(crate) fn cow_fn_of(&self, t: SliceTy) -> u32 {
        match t {
            SliceTy::List(h) => match self.inc_elems_fn(self.types.el(h)) {
                Some(inc_elems) => self.work.helper(crate::work::Helper::CowElems { inc_elems }),
                None => F_COW,
            },
            SliceTy::Option(_) | SliceTy::Result(..) | SliceTy::Tuple(_) | SliceTy::Named(_) | SliceTy::Value
                if self.shape_has_handles(t) =>
            {
                let inc_elems = self.shape_helper(crate::work::Helper::IncShape { ty: t }, t);
                self.work.helper(crate::work::Helper::CowElems { inc_elems })
            }
            _ => F_COW,
        }
    }

    pub(crate) fn rc_droppable(&self, t: SliceTy) -> bool {
        rc_droppable_ty(self.types, t)
    }
}

pub(crate) fn rc_droppable_ty(types: &crate::types_table::TypeTable, t: SliceTy) -> bool {
    {
        match t {
            SliceTy::Scalar(Scalar::Str | Scalar::Bytes) => true,
            SliceTy::List(_) => true,
            SliceTy::Option(_) | SliceTy::Result(..) | SliceTy::Tuple(_) => true,
            SliceTy::Named(ti) => matches!(
                types.def(ti),
                crate::types_table::NamedDef::Record(_) | crate::types_table::NamedDef::Variant(_)
            ),
            SliceTy::Map(..) | SliceTy::Set(_) => true,
            SliceTy::Fn(_) => true,
            SliceTy::Value => true,
            SliceTy::Matrix => true,
            _ => false,
        }
    }
}
