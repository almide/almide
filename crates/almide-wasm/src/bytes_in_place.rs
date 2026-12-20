use almide_ir::IrExpr;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn bytes_in_place(
        &mut self,
        what: &str,
        b: &IrExpr,
        body: impl FnOnce(&mut Self, u32) -> Result<(), EmitError>,
    ) -> ArmResult {
        let recv = self.bytes_recv(what, b)?;
        self.emit_read_bytes_recv(&recv, b)?;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        body(self, hb)?;
        self.f.instructions().local_get(hb);
        self.emit_bytes_writeback(&recv)?;
        self.release_i32();
        Ok(None)
    }

    pub(crate) fn lower_bytes_fill(&mut self, b: &IrExpr, v: &IrExpr) -> ArmResult {
        self.bytes_in_place("fill", b, |e, hb| {
            e.lower_arg(v, Some(INT), ArgMode::Borrow)?;
            let hv = e.hold_i64()?;
            let mut i = e.f.instructions();
            i.local_set(hv);
            i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hv).i32_wrap_i64();
            i.local_get(hb).i32_load(len_memarg());
            i.memory_fill(0);
            e.release_i64();
            Ok(())
        })
    }

    pub(crate) fn lower_bytes_clear(&mut self, b: &IrExpr) -> ArmResult {
        if self.lower_field_clear(b)? {
            return Ok(None);
        }
        self.bytes_in_place("clear", b, |e, hb| {
            e.f.instructions().local_get(hb).i32_const(0).i32_store(len_memarg());
            Ok(())
        })
    }

    pub(crate) fn lower_bytes_copy_within(&mut self, b: &IrExpr, s: &IrExpr, e: &IrExpr, d: &IrExpr) -> ArmResult {
        self.bytes_in_place("copy-within", b, |em, hb| {
            let mut held = [0u32; 3];
            for (slot, arg) in held.iter_mut().zip([s, e, d]) {
                em.lower_arg(arg, Some(INT), ArgMode::Borrow)?;
                *slot = em.hold_i64()?;
                em.f.instructions().local_set(*slot);
            }
            let [hs, he, hd] = held;
            let window = |i: &mut wasm_encoder::InstructionSink<'_>, off: u32| {
                i.local_get(hb).local_get(off).i32_wrap_i64().i32_add();
            };
            let len = |i: &mut wasm_encoder::InstructionSink<'_>| {
                i.local_get(hb).i32_load(len_memarg()).i64_extend_i32_u();
            };
            let fixed = crate::bytes_copy::fixed_span(s, e);
            let limits = em.fixed_limits([b, b], fixed);
            let mut i = em.f.instructions();
            if let Some(l) = fixed {
                crate::bytes_copy::emit_fixed_arm(&mut i, &|i| window(i, hd), &|i| window(i, hs), ([hs, hd], [hb, hb]), limits, l);
            }
            if fixed != Some(1) {
                i.local_get(he);
                len(&mut i);
                i.local_get(he);
                len(&mut i);
                i.i64_lt_u().select().local_set(he);
                i.local_get(hs).local_get(he).i64_lt_u();
                i.local_get(hd).i64_const(0).i64_ge_s().i32_and();
                i.local_get(hd);
                len(&mut i);
                i.local_get(he).local_get(hs).i64_sub().i64_sub();
                i.i64_le_s();
                i.i32_and().if_(wasm_encoder::BlockType::Empty);
                i.local_get(he).local_get(hs).i64_sub().local_set(he);
                let count = |i: &mut wasm_encoder::InstructionSink<'_>| {
                    i.local_get(he).i32_wrap_i64();
                };
                let long = fixed.is_none().then(|| em.work.helper(crate::work::Helper::WindowMove));
                crate::bytes_copy::emit_copy_under(&mut i, &|i| window(i, hd), &|i| window(i, hs), &count, fixed, long);
                i.end();
            }
            if fixed.is_some() {
                i.end();
            }
            for _ in held {
                em.release_i64();
            }
            Ok(())
        })
    }
}
