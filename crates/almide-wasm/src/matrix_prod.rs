use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::matrix_kernels::mat_elem;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn matrix_shape_eq(&mut self, applies: u32, a: u32, b: u32) {
        let msg = self.pool.intern("matrix shape mismatch");
        {
            let mut i = self.f.instructions();
            i.local_get(applies);
            i.local_get(a).local_get(b).i32_ne();
            i.i32_and().if_(BlockType::Empty);
            i.i32_const(msg as i32);
        }
        self.emit_error_frame_abort();
        self.f.instructions().end();
    }

    pub(crate) fn mat_alloc_guarded(&mut self, hr: u32, hc: u32) -> Result<u32, EmitError> {
        let r64 = self.hold_i64()?;
        let c64 = self.hold_i64()?;
        {
            let mut i = self.f.instructions();
            i.local_get(hr).i64_extend_i32_u().local_set(r64);
            i.local_get(hc).i64_extend_i32_u().local_set(c64);
        }
        let ho = self.mat_alloc_out64(r64, c64)?;
        self.release_i64();
        self.release_i64();
        Ok(ho)
    }

    pub(crate) fn lower_matrix_mul(&mut self, a: &IrExpr, b: &IrExpr) -> ArmResult {
        let (ha, ra, ca) = self.mat_open(a)?;
        let (hb, rb, cb) = self.mat_open(b)?;
        let hn = self.hold_i32()?;
        let hk = self.hold_i32()?;
        self.zero_cols_if_no_rows(rb, cb);
        self.f.instructions().local_get(cb).local_set(hn);
        self.zero_cols_if_no_rows(ra, hn);
        let happ = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_get(ra).i32_eqz().local_get(ca).i32_eqz().i32_or();
            i.local_get(hn).i32_eqz().i32_or().i32_eqz().local_set(happ);
        }
        self.matrix_shape_eq(happ, ca, rb);
        self.min_u32(hk, ca, rb);
        let ho = self.mat_alloc_guarded(ra, hn)?;
        let hi = self.hold_i32()?;
        let hj = self.hold_i32()?;
        let hkk = self.hold_i32()?;
        let hacc = self.hold_f64()?;
        self.loop_begin(hi, ra);
        self.loop_begin(hj, hn);
        self.f.instructions().f64_const(0.0f64.into()).local_set(hacc);
        self.loop_begin(hkk, hk);
        self.f.instructions().local_get(hacc);
        self.elem_at(ha, hi, ca, hkk);
        self.f.instructions().f64_load(mat_elem());
        self.elem_at(hb, hkk, cb, hj);
        self.f.instructions().f64_load(mat_elem()).f64_mul().f64_add().local_set(hacc);
        self.loop_end(hkk);
        self.elem_at(ho, hi, hn, hj);
        self.f.instructions().local_get(hacc).f64_store(mat_elem());
        self.loop_end(hj);
        self.loop_end(hi);
        self.f.instructions().local_get(ho);
        self.release_f64();
        for _ in 0..13 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::Matrix)))
    }
}

