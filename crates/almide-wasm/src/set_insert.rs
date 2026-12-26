use almide_ir::IrExpr;
use wasm_encoder::{BlockType, MemArg};

use crate::arm::{ArgMode, Lowered};
use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn try_set_insert_owned(&mut self, s: &IrExpr, x: &IrExpr) -> Result<Option<Lowered>, EmitError> {
        let Some(dying) = self.judged_receiver(s, &[x]) else { return Ok(None) };
        self.owned_call_marks.set_moving(s, dying.is_some());
        let got = self.lower_arg(s, None, ArgMode::Retain)?;
        self.owned_call_marks.set_moving(s, false);
        let SliceTy::Set(h) = got else {
            return unsup(&format!("set-op-of:{got:?}"));
        };
        let e = self.types.el(h);
        let sh = self.hold_i32()?;
        self.f.instructions().local_set(sh);
        if let Some((id, idx, _)) = dying {
            self.empty_dying(id, idx);
        }
        let scan = self.keyed_find(e)?;
        let append = self.keyed_append(e);
        let reserve = self.work.helper(crate::work::Helper::MapReserve);
        let drop_set = self.dec_fn_of(got);
        let xh = self.hold_for(e)?;
        self.lower_arg(x, Some(e), ArgMode::Retain)?;
        self.f.instructions().local_set(xh);
        let stride = e.slot_size() as i32;
        let rc = MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let oh = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_get(sh).i32_const(stride).i32_const(0).local_get(xh).call(scan).i32_const(0).i32_ne();
            i.if_(BlockType::Empty);
        }
        self.arm_release_hold(xh, e, x);
        {
            let mut i = self.f.instructions();
            i.else_();
            i.local_get(sh).global_get(G_LINE_END).i32_ge_u();
            i.local_get(sh).i32_load(rc).i32_const(1).i32_eq();
            i.i32_and().if_(BlockType::Empty);
            i.local_get(sh).local_set(oh);
            i.local_get(sh).i32_const(stride).call(reserve).local_tee(sh);
            i.i32_const(almide_layout::PAYLOAD as i32).i32_add().local_get(sh).i32_load(len_memarg()).i32_add();
            i.local_get(xh);
        }
        self.store_ty_slot_raw(e);
        {
            let mut i = self.f.instructions();
            i.local_get(sh).local_get(sh).i32_load(len_memarg()).i32_const(stride).i32_add().i32_store(len_memarg());
            if let Some(append) = append {
                i.local_get(oh).local_get(sh).i32_const(stride).i32_const(0).call(append).drop();
            }
            i.else_();
        }
        let (len_h, rh) = self.emit_copy_grow(sh, stride as u32)?;
        self.emit_inc_entries(rh, got, Some(len_h));
        self.f
            .instructions()
            .local_get(rh)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(len_h)
            .i32_add()
            .local_get(xh);
        self.store_ty_slot_raw(e);
        {
            let mut i = self.f.instructions();
            i.local_get(sh).call(drop_set);
            i.local_get(rh).local_set(sh);
        }
        self.arm_retained_released(s);
        self.release_i32();
        self.release_i32();
        self.f.instructions().end().end();
        self.f.instructions().local_get(sh);
        self.release_i32();
        self.release_for(e);
        self.release_i32();
        Ok(Some(Lowered::owned(got)))
    }
}
