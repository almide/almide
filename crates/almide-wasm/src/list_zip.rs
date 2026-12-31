use almide_ir::IrExpr;
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_list_zip(
        &mut self,
        a: &IrExpr,
        b: &IrExpr,
        cb: Option<&IrExpr>,
    ) -> ArmResult {
        let (params, body) = match cb {
            Some(cb) => {
                let (p, bd) = self.hof_lambda(cb, 2)?;
                (p, Some(bd))
            }
            None => (Vec::new(), None),
        };
        let ea = match self.lower_arg(a, None, ArgMode::Borrow)? {
            SliceTy::List(h) => self.types.el(h),
            other => return unsup(&format!("list-zip-of:{other:?}")),
        };
        let ha = self.hold_i32()?;
        self.f.instructions().local_set(ha);
        let eb = match self.lower_arg(b, None, ArgMode::Borrow)? {
            SliceTy::List(h) => self.types.el(h),
            other => return unsup(&format!("list-zip-of:{other:?}")),
        };
        let hb = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hi = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        let (sa, sb) = (ea.slot_size() as i32, eb.slot_size() as i32);
        let out_ty = match body {
            Some(body) => self.infer(body)?,
            None => SliceTy::Tuple(self.types.tuple(vec![ea, eb])),
        };
        {
            let mut i = self.f.instructions();
            i.local_set(hb);
            i.local_get(ha).i32_load(len_memarg()).i32_const(sa).i32_div_u();
            i.local_get(hb).i32_load(len_memarg()).i32_const(sb).i32_div_u();
            i.local_get(ha).i32_load(len_memarg()).i32_const(sa).i32_div_u();
            i.local_get(hb).i32_load(len_memarg()).i32_const(sb).i32_div_u();
            i.i32_lt_u().select().local_set(hn);
            i.i32_const(0).call(F_ALLOC).local_set(hacc);
            self.fw_empty_site();
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hi);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hi).local_get(hn).i32_ge_u().br_if(1);
        }
        let val_ty = if let Some(body) = body {
            self.f.instructions().local_get(ha).local_get(hi).i32_const(sa).i32_mul().i32_add();
            self.load_ty_slot(ea, 0);
            self.f.instructions().local_set(params[0]);
            self.f.instructions().local_get(hb).local_get(hi).i32_const(sb).i32_mul().i32_add();
            self.load_ty_slot(eb, 0);
            self.f.instructions().local_set(params[1]);
            if let Some(cb) = cb {
                self.witness_callback_open(cb, None);
            }
            self.lower(body, Some(out_ty))?;
            self.rc_share_guard(body, out_ty);
            self.witness_store(body, out_ty);
            self.witness_loop_close();
            out_ty
        } else {
            let SliceTy::Tuple(ti) = out_ty else { unreachable!() };
            let def = self.types.tuple_def(ti);
            let hp = self.hold_i32()?;
            self.f.instructions().i32_const(def.size as i32).call(F_ALLOC).local_set(hp);
            let site = self.fw_site(out_ty, None);
            self.f.instructions().local_get(hp);
            self.f.instructions().local_get(ha).local_get(hi).i32_const(sa).i32_mul().i32_add();
            self.load_ty_slot(ea, 0);
            self.arm_share_handle_top(ea);
            self.store_ty_slot(ea, def.fields[0].1);
            self.fw_store(site, 0);
            self.f.instructions().local_get(hp);
            self.f.instructions().local_get(hb).local_get(hi).i32_const(sb).i32_mul().i32_add();
            self.load_ty_slot(eb, 0);
            self.arm_share_handle_top(eb);
            self.store_ty_slot(eb, def.fields[1].1);
            self.fw_store(site, 1);
            self.f.instructions().local_get(hp);
            self.release_i32();
            out_ty
        };
        if val_ty.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        if val_ty.slot_size() == 8 {
            let hv = self.hold_i64()?;
            self.f.instructions().local_set(hv);
            self.f.instructions().local_get(hacc).local_get(hv).call(F_LIST_PUSH_8);
            self.f.instructions().local_set(hacc);
            self.release_i64();
        } else {
            let hv = self.hold_i32()?;
            self.f.instructions().local_set(hv);
            self.f.instructions().local_get(hacc).local_get(hv).call(F_LIST_PUSH_4);
            self.f.instructions().local_set(hacc);
            self.release_i32();
        }
        {
            let mut i = self.f.instructions();
            i.local_get(hi).i32_const(1).i32_add().local_set(hi);
            i.br(0).end().end();
            i.local_get(hacc);
        }
        for _ in 0..5 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(out_ty)))))
    }
}
