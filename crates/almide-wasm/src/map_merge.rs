use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::arm::{ArgMode, Lowered};
use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn try_map_merge_owned(&mut self, a: &IrExpr, b: &IrExpr) -> Result<Option<Lowered>, EmitError> {
        let Some(dying) = self.owned_receiver(a, &[b]) else { return Ok(None) };
        self.owned_call_marks.set_moving(a, dying.is_some());
        let got = self.lower_arg(a, None, ArgMode::Retain)?;
        self.owned_call_marks.set_moving(a, false);
        let SliceTy::Map(kt, vt) = got else {
            return unsup(&format!("map-op-of:{got:?}"));
        };
        let (k, v) = (self.types.el(kt), self.types.el(vt));
        let mh = self.hold_i32()?;
        self.f.instructions().local_set(mh);
        if let Some((id, idx, _)) = dying {
            self.empty_dying_into_hold(id, idx);
        }
        self.witness_rc_hold_move(mh);
        let fns = self.map_set_fns(k, v)?;
        if self.lower_arg(b, None, ArgMode::Borrow)? != got {
            return unsup("map-merge-ty");
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.emit_map_merge_into(mh, bh, (k, v), fns)?;
        self.release_i32();
        self.f.instructions().local_get(mh);
        self.release_i32();
        Ok(Some(Lowered::owned(got)))
    }

    fn emit_map_merge_into(
        &mut self,
        mh: u32,
        bh: u32,
        (k, v): (SliceTy, SliceTy),
        fns: crate::map_inplace::MapSetFns,
    ) -> Result<(), EmitError> {
        let (koff, voff, esz) = crate::collections::entry_layout(k, v);
        let (cur, end) = (self.hold_i32()?, self.hold_i32()?);
        let (kh, vh) = (self.hold_for(k)?, self.hold_for(v)?);
        {
            let mut i = self.f.instructions();
            i.local_get(bh).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_tee(cur);
            i.local_get(bh).i32_load(len_memarg()).i32_add().local_set(end);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
        }
        for (hold, ty, off) in [(kh, k, koff), (vh, v, voff)] {
            self.f.instructions().local_get(cur).i32_const(off as i32).i32_add();
            self.load_ty_slot_at(ty);
            self.arm_share_handle_top(ty);
            self.f.instructions().local_set(hold);
        }
        if self.elem_is_handle(k) {
            self.witness_rc_hold_move(kh);
        }
        self.emit_map_set_judged(mh, kh, vh, (k, v), fns)?;
        let mut i = self.f.instructions();
        i.local_get(cur).i32_const(esz as i32).i32_add().local_set(cur);
        i.br(0).end().end();
        self.release_for(v);
        self.release_for(k);
        self.release_i32();
        self.release_i32();
        Ok(())
    }
}
