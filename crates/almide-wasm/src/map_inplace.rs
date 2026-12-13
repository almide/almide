use almide_ir::{IrExpr, VarId};
use wasm_encoder::{BlockType, MemArg, ValType};

use crate::emitter::Emitter;
use crate::work::Helper;
use crate::*;

#[path = "dying_move.rs"]
pub(crate) mod dying_move;

pub(crate) struct MapSetHolds {
    pub(crate) mh: u32,
    pub(crate) kh: u32,
    pub(crate) eh: u32,
    pub(crate) vh: u32,
}

#[derive(Clone, Copy)]
pub(crate) struct MapSetFns {
    scan: u32,
    append: Option<u32>,
    reserve: u32,
    drop_map: u32,
}

impl Emitter<'_> {
    pub(crate) fn emit_release_hold(&mut self, hold: u32, ty: SliceTy) {
        if self.elem_is_handle(ty) {
            let dec = self.dec_fn_of(ty);
            self.f.instructions().local_get(hold).call(dec);
        }
    }

    pub(crate) fn emit_release_slot_at(&mut self, ty: SliceTy) {
        if self.elem_is_handle(ty) {
            let dec = self.dec_fn_of(ty);
            self.f.instructions().i32_load(MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }).call(dec);
        } else {
            self.f.instructions().drop();
        }
    }

    pub(crate) fn emit_map_set_copy(
        &mut self,
        h: MapSetHolds,
        k: SliceTy,
        v: SliceTy,
        lay: (u32, u32, u32),
    ) -> Result<(), EmitError> {
        let MapSetHolds { mh, kh, eh, vh } = h;
        let mt = SliceTy::Map(self.types.intern(k), self.types.intern(v));
        self.f
            .instructions()
            .local_get(eh)
            .i32_const(0)
            .i32_ne()
            .if_(BlockType::Result(ValType::I32));
        let (len_h, rh) = self.emit_copy_grow(mh, 0)?;
        self.emit_inc_entries(rh, mt, None);
        for _ in 0..2 {
            self.f
                .instructions()
                .local_get(rh)
                .local_get(eh)
                .i32_add()
                .local_get(mh)
                .i32_sub()
                .i32_const(lay.1 as i32)
                .i32_add();
        }
        if self.elem_is_handle(v) {
            self.slot_release(|em| {
                em.emit_release_slot_at(v);
                Ok(())
            })?;
        } else {
            self.emit_release_slot_at(v);
        }
        self.f.instructions().local_get(vh);
        self.store_ty_slot_raw(v);
        self.emit_release_hold(kh, k);
        self.f.instructions().local_get(rh);
        let _ = len_h;
        self.release_i32();
        self.release_i32();
        self.f.instructions().else_();
        let (len_h2, rh2) = self.emit_copy_grow(mh, lay.2)?;
        self.emit_inc_entries(rh2, mt, Some(len_h2));
        self.f
            .instructions()
            .local_get(rh2)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(len_h2)
            .i32_add()
            .i32_const(lay.0 as i32)
            .i32_add()
            .local_get(kh);
        self.store_ty_slot_raw(k);
        self.f
            .instructions()
            .local_get(rh2)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(len_h2)
            .i32_add()
            .i32_const(lay.1 as i32)
            .i32_add()
            .local_get(vh);
        self.store_ty_slot_raw(v);
        self.f.instructions().local_get(rh2);
        self.release_i32();
        self.release_i32();
        self.f.instructions().end();
        Ok(())
    }

    pub(crate) fn map_set_fns(&mut self, k: SliceTy, v: SliceTy) -> Result<MapSetFns, EmitError> {
        let scan = self.keyed_find(k)?;
        let append = self.keyed_append(k);
        let reserve = self.work.helper(Helper::MapReserve);
        let drop_map = self.dec_fn_of(SliceTy::Map(self.types.intern(k), self.types.intern(v)));
        Ok(MapSetFns { scan, append, reserve, drop_map })
    }

    pub(crate) fn try_map_set_in_place(
        &mut self,
        id: &VarId,
        key: &IrExpr,
        value: &IrExpr,
    ) -> Result<bool, EmitError> {
        if self.metered || self.cells.contains(id) {
            return Ok(false);
        }
        let Some((idx, ty, global)) = self.mut_var(id) else {
            return Ok(false);
        };
        if !global && idx < self.rc_param_ceiling && !self.rc_frame_params.contains(&idx) {
            return Ok(false);
        }
        let SliceTy::Map(kt, vt) = ty else {
            return Ok(false);
        };
        let (k, v) = (self.types.el(kt), self.types.el(vt));
        let fns = self.map_set_fns(k, v)?;
        let kh = self.hold_for(k)?;
        self.lower_arg(key, Some(k), ArgMode::Retain)?;
        self.f.instructions().local_set(kh);
        if self.witness_src_local(key).is_none() && self.rc_droppable(k) {
            self.witness_rc_hold_move(kh);
        }
        let vh = self.hold_for(v)?;
        self.lower_arg(value, Some(v), ArgMode::Retain)?;
        self.f.instructions().local_set(vh);
        let mh = self.hold_i32()?;
        self.emit_read_mut_var(id, idx, ty, global);
        self.f.instructions().local_set(mh);
        self.emit_map_set_judged(mh, kh, vh, (k, v), fns)?;
        self.f.instructions().local_get(mh);
        self.emit_store_mut_var(*id, idx, ty, global)?;
        self.witness_mut_rebind(*id, global);
        self.release_i32();
        self.release_for(v);
        self.release_for(k);
        Ok(true)
    }

    pub(crate) fn emit_map_set_judged(
        &mut self,
        mh: u32,
        kh: u32,
        vh: u32,
        (k, v): (SliceTy, SliceTy),
        MapSetFns { scan, append, reserve, drop_map }: MapSetFns,
    ) -> Result<(), EmitError> {
        let fns = MapSetFns { scan, append, reserve, drop_map };
        let oh = self.hold_i32()?;
        let eh = self.hold_i32()?;
        self.emit_map_scan_into(mh, kh, eh, (k, v), fns);
        self.emit_map_set_judged_at(MapSetHolds { mh, kh, eh, vh }, oh, (k, v), fns)?;
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn emit_map_scan_into(&mut self, mh: u32, kh: u32, eh: u32, (k, v): (SliceTy, SliceTy), fns: MapSetFns) {
        let lay = crate::collections::entry_layout(k, v);
        self.f
            .instructions()
            .local_get(mh)
            .i32_const(lay.2 as i32)
            .i32_const(lay.0 as i32)
            .local_get(kh)
            .call(fns.scan)
            .local_set(eh);
    }

    pub(crate) fn emit_map_set_judged_at(
        &mut self,
        MapSetHolds { mh, kh, eh, vh }: MapSetHolds,
        oh: u32,
        (k, v): (SliceTy, SliceTy),
        MapSetFns { append, reserve, drop_map, .. }: MapSetFns,
    ) -> Result<(), EmitError> {
        let lay = crate::collections::entry_layout(k, v);
        let (koff, voff, esz) = (lay.0 as i32, lay.1 as i32, lay.2 as i32);
        let rc = MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        {
            let mut i = self.f.instructions();
            i.local_get(mh).global_get(G_LINE_END).i32_ge_u();
            i.local_get(mh).i32_load(rc).i32_const(1).i32_eq();
            i.i32_and().if_(BlockType::Empty);
            i.local_get(eh).if_(BlockType::Empty);
            i.local_get(eh).i32_const(voff).i32_add();
        }
        if self.elem_is_handle(v) {
            self.slot_release(|em| {
                em.emit_release_slot_at(v);
                Ok(())
            })?;
        } else {
            self.emit_release_slot_at(v);
        }
        self.f.instructions().local_get(eh).i32_const(voff).i32_add().local_get(vh);
        self.store_ty_slot_raw(v);
        self.emit_release_hold(kh, k);
        {
            let mut i = self.f.instructions();
            i.else_();
            i.local_get(mh).local_set(oh);
            i.local_get(mh).i32_const(esz).call(reserve).local_set(mh);
            i.local_get(mh)
                .i32_const(almide_layout::PAYLOAD as i32)
                .i32_add()
                .local_get(mh)
                .i32_load(len_memarg())
                .i32_add()
                .local_set(eh);
            i.local_get(eh).i32_const(koff).i32_add().local_get(kh);
        }
        self.store_ty_slot_raw(k);
        self.f.instructions().local_get(eh).i32_const(voff).i32_add().local_get(vh);
        self.store_ty_slot_raw(v);
        {
            let mut i = self.f.instructions();
            i.local_get(mh)
                .local_get(mh)
                .i32_load(len_memarg())
                .i32_const(esz)
                .i32_add()
                .i32_store(len_memarg());
            if let Some(append) = append {
                i.local_get(oh).local_get(mh).i32_const(esz).i32_const(koff).call(append).drop();
            }
            i.end();
            i.else_();
        }
        self.emit_map_set_copy(MapSetHolds { mh, kh, eh, vh }, k, v, lay)?;
        self.f.instructions().local_set(oh);
        self.f.instructions().local_get(mh).call(drop_map);
        self.f.instructions().local_get(oh).local_set(mh);
        self.f.instructions().end();
        Ok(())
    }
}
