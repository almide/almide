use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::bytes::BYTES;
use crate::emitter::Emitter;
use crate::*;

struct PieceSink {
    hb: u32,
    ho: u32,
    hw: u32,
    hp: u32,
}

impl Emitter<'_> {
    fn emit_bytes_piece(&mut self, sink: &PieceSink, start: u32, end: u32) {
        let PieceSink { hb, ho, hw, hp } = *sink;
        let mut i = self.f.instructions();
        i.local_get(end).local_get(start).i32_sub().call(F_ALLOC).local_set(hp);
        i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_get(start).i32_add();
        i.local_get(hp).i32_load(len_memarg());
        i.memory_copy(0, 0);
        i.local_get(ho).local_get(hw).i32_add().local_get(hp).i32_store(slot_memarg(0));
        i.local_get(hw).i32_const(4).i32_add().local_set(hw);
    }

    pub(crate) fn lower_bytes_split(&mut self, b: &IrExpr, sep: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(sep, Some(BYTES), ArgMode::Borrow)?;
        let hsep = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hm = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let hi = self.hold_i32()?;
        let hj = self.hold_i32()?;
        let hf = self.hold_i32()?;
        let hs = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hp = self.hold_i32()?;
        let ht = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let hx = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hsep);
        i.local_get(hb).i32_load(len_memarg()).local_set(hn);
        i.local_get(hsep).i32_load(len_memarg()).local_set(hm);
        i.local_get(hm).i32_eqz().if_(BlockType::Empty);
        i.i32_const(4).call(F_ALLOC).local_set(ho);
        i.local_get(ho).local_get(hb).call(F_BLOCK_COPY).i32_store(slot_memarg(0));
        i.else_();
        let kmp = crate::kmp::Kmp { hay: hb, n: hn, pat: hsep, m: hm, tbl: ht, k: hk, c: hx, q: hj };
        kmp.emit_table(&mut i);
        i.i32_const(0).local_set(hc);
        i.i32_const(0).local_set(hi);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hi).local_set(hj);
        kmp.emit_find(&mut i, hf);
        i.local_get(hf).i32_const(0).i32_lt_s().br_if(1);
        i.local_get(hc).i32_const(1).i32_add().local_set(hc);
        i.local_get(hf).local_get(hm).i32_add().local_set(hi);
        i.br(0).end().end();
        i.local_get(hc).i32_const(1).i32_add().i32_const(4).i32_mul().call(F_ALLOC).local_set(ho);
        i.i32_const(0).local_set(hw);
        i.i32_const(0).local_set(hs);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hs).local_set(hj);
        kmp.emit_find(&mut i, hf);
        i.local_get(hf).i32_const(0).i32_lt_s().br_if(1);
        let _ = i;
        let sink = PieceSink { hb, ho, hw, hp };
        self.emit_bytes_piece(&sink, hs, hf);
        let mut i = self.f.instructions();
        i.local_get(hf).local_get(hm).i32_add().local_set(hs);
        i.br(0).end().end();
        kmp.emit_free(&mut i);
        let _ = i;
        self.emit_bytes_piece(&sink, hs, hn);
        let mut i = self.f.instructions();
        i.end();
        i.local_get(ho);
        let _ = i;
        for _ in 0..15 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(BYTES)))))
    }
}
