use almide_ir::IrExpr;
use wasm_encoder::MemArg;

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn mat_elem() -> MemArg {
    MemArg { offset: u64::from(almide_layout::PAYLOAD) + 8, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

impl Emitter<'_> {
    pub(crate) fn mat_open(&mut self, m: &IrExpr) -> Result<(u32, u32, u32), EmitError> {
        match self.lower_arg(m, None, ArgMode::Borrow)? {
            SliceTy::Matrix => {}
            other => return unsup(&format!("matrix-kernel-of:{other:?}")),
        }
        let hm = self.hold_i32()?;
        let hr = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hm);
        i.local_get(hm).i32_load(slot_memarg(0)).local_set(hr);
        i.local_get(hm).i32_load(slot_memarg(4)).local_set(hc);
        let _ = i;
        Ok((hm, hr, hc))
    }

    pub(crate) fn mat_alloc_out(&mut self, hr: u32, hc: u32) -> Result<u32, EmitError> {
        let ho = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_get(hr).local_get(hc).i32_mul().i32_const(8).i32_mul();
        i.i32_const(8).i32_add().call(F_ALLOC).local_set(ho);
        i.local_get(ho).local_get(hr).i32_store(slot_memarg(0));
        i.local_get(ho);
        i.i32_const(0).local_get(hc).local_get(hr).i32_eqz().select();
        i.i32_store(slot_memarg(4));
        let _ = i;
        Ok(ho)
    }

}
