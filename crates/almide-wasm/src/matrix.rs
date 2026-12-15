use almide_ir::IrExpr;
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

const MAX_ELEMS: i64 = 1 << 28;

impl Emitter<'_> {
    fn lower_matrix_fill_ctor(&mut self, func: &str, r: &IrExpr, c: &IrExpr) -> ArmResult {
        Ok({
            let ones = func == "ones";
            self.lower_arg(r, Some(INT), ArgMode::Borrow)?;
            let hr = self.hold_i64()?;
            self.f.instructions().local_set(hr);
            self.lower_arg(c, Some(INT), ArgMode::Borrow)?;
            let hc = self.hold_i64()?;
            let hb = self.hold_i32()?;
            let msg = self.pool.intern("matrix dimensions too large");
            {
                let mut i = self.f.instructions();
                i.local_set(hc);
                for h in [hr, hc] {
                    i.i64_const(0)
                        .local_get(h)
                        .local_get(h)
                        .i64_const(0)
                        .i64_lt_s()
                        .select()
                        .local_set(h);
                }
                i.local_get(hr).i64_const(MAX_ELEMS).i64_gt_s();
                i.if_(BlockType::Empty);
                i.i32_const(msg as i32);
            }
            self.emit_error_frame_abort();
            {
                let mut i = self.f.instructions();
                i.end();
                i.local_get(hr).i64_const(0).i64_gt_s();
                i.local_get(hc);
                i.i64_const(MAX_ELEMS).local_get(hr).i64_const(1).local_get(hr).i64_const(0).i64_gt_s().select().i64_div_s();
                i.i64_gt_s().i32_and();
                i.if_(BlockType::Empty);
                i.i32_const(msg as i32);
            }
            self.emit_error_frame_abort();
            {
                let mut i = self.f.instructions();
                i.end();
                i.i64_const(0)
                    .local_get(hc)
                    .local_get(hr)
                    .i64_eqz()
                    .select()
                    .local_set(hc);
                i.local_get(hr)
                    .local_get(hc)
                    .i64_mul()
                    .i64_const(8)
                    .i64_mul()
                    .i64_const(8)
                    .i64_add()
                    .i32_wrap_i64()
                    .call(F_ALLOC)
                    .local_set(hb);
                i.local_get(hb).local_get(hr).i32_wrap_i64().i32_store(slot_memarg(0));
                i.local_get(hb).local_get(hc).i32_wrap_i64().i32_store(slot_memarg(4));
            }
            if !ones {
                let mut i = self.f.instructions();
                i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32 + 8).i32_add();
                i.i32_const(0);
                i.local_get(hr).local_get(hc).i64_mul().i64_const(8).i64_mul().i32_wrap_i64();
                i.memory_fill(0);
            }
            if ones {
                let cur = self.hold_i32()?;
                let end = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_get(hb)
                    .i32_const(almide_layout::PAYLOAD as i32 + 8)
                    .i32_add()
                    .local_set(cur);
                i.local_get(cur)
                    .local_get(hr)
                    .local_get(hc)
                    .i64_mul()
                    .i64_const(8)
                    .i64_mul()
                    .i32_wrap_i64()
                    .i32_add()
                    .local_set(end);
                i.block(BlockType::Empty).loop_(BlockType::Empty);
                i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
                i.local_get(cur).f64_const(1.0.into()).f64_store(
                    wasm_encoder::MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None },
                );
                i.local_get(cur).i32_const(8).i32_add().local_set(cur);
                i.br(0);
                i.end();
                i.end();
                let _ = i;
                self.release_i32();
                self.release_i32();
            }
            self.f.instructions().local_get(hb);
            self.release_i32();
            self.release_i64();
            self.release_i64();
            Some(Lowered::owned(SliceTy::Matrix))
        })
    }

    fn lower_matrix_shape(&mut self, m: &IrExpr) -> ArmResult {
        Ok({
            self.lower_arg(m, Some(SliceTy::Matrix), ArgMode::Borrow)?;
            let hm = self.hold_i32()?;
            let hb = self.hold_i32()?;
            let pair = self.types.tuple(vec![INT, INT]);
            let def = self.types.tuple_def(pair);
            let (roff, coff) = (def.fields[0].1, def.fields[1].1);
            let size = def.size;
            let mut i = self.f.instructions();
            i.local_set(hm);
            i.i32_const(size as i32).call(F_ALLOC).local_set(hb);
            i.local_get(hb);
            i.local_get(hm).i32_load(slot_memarg(0)).i64_extend_i32_u();
            i.i64_store(slot_memarg(roff));
            i.local_get(hb);
            i.local_get(hm).i32_load(slot_memarg(4)).i64_extend_i32_u();
            i.i64_store(slot_memarg(coff));
            i.local_get(hb);
            let _ = i;
            self.release_i32();
            self.release_i32();
            Some(Lowered::owned(SliceTy::Tuple(pair)))
        })
    }

    fn lower_matrix_dims_read(&mut self, func: &str, m: &IrExpr) -> ArmResult {
        Ok({
            let off = if func == "rows" { 0 } else { 4 };
            self.lower_arg(m, Some(SliceTy::Matrix), ArgMode::Borrow)?;
            self.f
                .instructions()
                .i32_load(slot_memarg(off))
                .i64_extend_i32_u();
            Some(Lowered::scalar(INT))
        })
    }

    fn lower_matrix_get(&mut self, m: &IrExpr, r: &IrExpr, c: &IrExpr) -> ArmResult {
        Ok({
            self.lower_arg(m, Some(SliceTy::Matrix), ArgMode::Borrow)?;
            let hm = self.hold_i32()?;
            self.f.instructions().local_set(hm);
            self.lower_arg(r, Some(INT), ArgMode::Borrow)?;
            let hr = self.hold_i64()?;
            self.f.instructions().local_set(hr);
            self.lower_arg(c, Some(INT), ArgMode::Borrow)?;
            let hc = self.hold_i64()?;
            self.f.instructions().local_set(hc);
            let hres = self.hold_i32()?;
            {
                let mut i = self.f.instructions();
                i.local_get(hr).i64_const(0).i64_lt_s();
                i.local_get(hr);
                i.local_get(hm).i32_load(slot_memarg(0)).i64_extend_i32_u();
                i.i64_ge_s().i32_or();
                i.local_get(hc).i64_const(0).i64_lt_s().i32_or();
                i.local_get(hc);
                i.local_get(hm).i32_load(slot_memarg(4)).i64_extend_i32_u();
                i.i64_ge_s().i32_or();
                i.if_(BlockType::Result(ValType::I32));
                i.i32_const(almide_layout::NULL_ADDR as i32);
                i.else_();
                i.i32_const(FLOAT.slot_size() as i32).call(F_ALLOC).local_tee(hres);
                i.local_get(hm);
                i.local_get(hr);
                i.local_get(hm).i32_load(slot_memarg(4)).i64_extend_i32_u();
                i.i64_mul().local_get(hc).i64_add().i32_wrap_i64();
                i.i32_const(3).i32_shl().i32_add();
                i.f64_load(slot_memarg(8));
                i.f64_store(slot_memarg(almide_layout::OPTION_FIELD));
                i.local_get(hres);
                i.end();
            }
            self.release_i32();
            self.release_i64();
            self.release_i64();
            self.release_i32();
            Some(Lowered::owned(SliceTy::Option(self.types.intern(FLOAT))))
        })
    }

    fn lower_matrix_from_lists(&mut self, rows: &IrExpr) -> ArmResult {
        Ok({
            let fh = self.types.intern(FLOAT);
            let inner = self.types.intern(SliceTy::List(fh));
            self.lower_arg(rows, Some(SliceTy::List(inner)), ArgMode::Borrow)?;
            let hl = self.hold_i32()?;
            let hr = self.hold_i32()?;
            let hc = self.hold_i32()?;
            let hb = self.hold_i32()?;
            let hi = self.hold_i32()?;
            let hsrc = self.hold_i32()?;
            let hn = self.hold_i32()?;
            let hdst = self.hold_i32()?;
            let hj = self.hold_i32()?;
            let ragged = self.pool.intern("matrix rows must have equal length");
            let mut i = self.f.instructions();
            i.local_tee(hl);
            i.i32_load(len_memarg()).i32_const(2).i32_shr_u().local_set(hr);
            i.i32_const(0).local_set(hc);
            i.local_get(hr).if_(BlockType::Empty);
            i.local_get(hl)
                .i32_load(slot_memarg(0))
                .i32_load(len_memarg())
                .i32_const(3)
                .i32_shr_u()
                .local_set(hc);
            i.end();
            i.i32_const(0).local_set(hi);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hi).local_get(hr).i32_ge_u().br_if(1);
            i.local_get(hl)
                .local_get(hi)
                .i32_const(2)
                .i32_shl()
                .i32_add()
                .i32_load(slot_memarg(0))
                .i32_load(len_memarg())
                .i32_const(3)
                .i32_shr_u()
                .local_get(hc)
                .i32_ne()
                .if_(BlockType::Empty);
            i.i32_const(ragged as i32);
            let _ = i;
            self.emit_error_frame_abort();
            let mut i = self.f.instructions();
            i.end();
            i.local_get(hi).i32_const(1).i32_add().local_set(hi);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hr)
                .i64_extend_i32_u()
                .local_get(hc)
                .i64_extend_i32_u()
                .i64_mul()
                .i64_const(8)
                .i64_mul()
                .i64_const(8)
                .i64_add()
                .i32_wrap_i64()
                .call(F_ALLOC)
                .local_set(hb);
            i.local_get(hb).local_get(hr).i32_store(slot_memarg(0));
            i.local_get(hb).local_get(hc).i32_store(slot_memarg(4));
            i.local_get(hb)
                .i32_const(almide_layout::PAYLOAD as i32 + 8)
                .i32_add()
                .local_set(hdst);
            i.i32_const(0).local_set(hi);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hi).local_get(hr).i32_ge_u().br_if(1);
            i.local_get(hl)
                .local_get(hi)
                .i32_const(2)
                .i32_shl()
                .i32_add()
                .i32_load(slot_memarg(0))
                .local_set(hsrc);
            i.local_get(hsrc).i32_load(len_memarg()).i32_const(3).i32_shr_u().local_set(hn);
            i.local_get(hn)
                .local_get(hc)
                .local_get(hn)
                .local_get(hc)
                .i32_lt_u()
                .select()
                .local_set(hn);
            i.i32_const(0).local_set(hj);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hj).local_get(hn).i32_ge_u().br_if(1);
            i.local_get(hdst).local_get(hj).i32_const(3).i32_shl().i32_add();
            i.local_get(hsrc).local_get(hj).i32_const(3).i32_shl().i32_add();
            i.f64_load(slot_memarg(0));
            i.f64_store(raw8());
            i.local_get(hj).i32_const(1).i32_add().local_set(hj);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hdst).local_get(hc).i32_const(3).i32_shl().i32_add().local_set(hdst);
            i.local_get(hi).i32_const(1).i32_add().local_set(hi);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hb);
            let _ = i;
            for _ in 0..9 {
                self.release_i32();
            }
            Some(Lowered::owned(SliceTy::Matrix))
        })
    }

    fn lower_matrix_to_lists(&mut self, m: &IrExpr) -> ArmResult {
        Ok({
            self.lower_arg(m, Some(SliceTy::Matrix), ArgMode::Borrow)?;
            let hm = self.hold_i32()?;
            let hr = self.hold_i32()?;
            let hc8 = self.hold_i32()?;
            let ho = self.hold_i32()?;
            let hi = self.hold_i32()?;
            let hrow = self.hold_i32()?;
            let hsrc = self.hold_i32()?;
            let hj = self.hold_i32()?;
            let mut i = self.f.instructions();
            i.local_tee(hm);
            i.i32_load(slot_memarg(0)).local_set(hr);
            i.local_get(hm).i32_load(slot_memarg(4)).i32_const(3).i32_shl().local_set(hc8);
            i.local_get(hr).i32_const(2).i32_shl().call(F_ALLOC).local_set(ho);
            i.local_get(hm)
                .i32_const(almide_layout::PAYLOAD as i32 + 8)
                .i32_add()
                .local_set(hsrc);
            i.i32_const(0).local_set(hi);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hi).local_get(hr).i32_ge_u().br_if(1);
            i.local_get(hc8).call(F_ALLOC).local_set(hrow);
            i.i32_const(0).local_set(hj);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hj).local_get(hc8).i32_ge_u().br_if(1);
            i.local_get(hrow).local_get(hj).i32_add();
            i.local_get(hsrc).local_get(hj).i32_add();
            i.f64_load(raw8());
            i.f64_store(slot_memarg(0));
            i.local_get(hj).i32_const(8).i32_add().local_set(hj);
            i.br(0);
            i.end();
            i.end();
            i.local_get(ho)
                .local_get(hi)
                .i32_const(2)
                .i32_shl()
                .i32_add()
                .local_get(hrow)
                .i32_store(slot_memarg(0));
            i.local_get(hsrc).local_get(hc8).i32_add().local_set(hsrc);
            i.local_get(hi).i32_const(1).i32_add().local_set(hi);
            i.br(0);
            i.end();
            i.end();
            i.local_get(ho);
            let _ = i;
            for _ in 0..8 {
                self.release_i32();
            }
            let fh = self.types.intern(FLOAT);
            let inner = self.types.intern(SliceTy::List(fh));
            Some(Lowered::owned(SliceTy::List(inner)))
        })
    }

    fn lower_matrix_transpose(&mut self, m: &IrExpr) -> ArmResult {
        Ok({
            self.lower_arg(m, Some(SliceTy::Matrix), ArgMode::Borrow)?;
            let hm = self.hold_i32()?;
            let hr = self.hold_i32()?;
            let hc = self.hold_i32()?;
            let hb = self.hold_i32()?;
            let hi = self.hold_i32()?;
            let hj = self.hold_i32()?;
            let hsrc = self.hold_i32()?;
            let mut i = self.f.instructions();
            i.local_tee(hm);
            i.i32_load(slot_memarg(0)).local_set(hr);
            i.local_get(hm).i32_load(slot_memarg(4)).local_set(hc);
            i.local_get(hr).i32_eqz().local_get(hc).i32_eqz().i32_or();
            i.if_(BlockType::Empty);
            i.i32_const(0).local_set(hr);
            i.i32_const(0).local_set(hc);
            i.end();
            i.local_get(hr)
                .local_get(hc)
                .i32_mul()
                .i32_const(3)
                .i32_shl()
                .i32_const(8)
                .i32_add()
                .call(F_ALLOC)
                .local_set(hb);
            i.local_get(hb).local_get(hc).i32_store(slot_memarg(0));
            i.local_get(hb).local_get(hr).i32_store(slot_memarg(4));
            i.local_get(hm)
                .i32_const(almide_layout::PAYLOAD as i32 + 8)
                .i32_add()
                .local_set(hsrc);
            i.i32_const(0).local_set(hi);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hi).local_get(hr).i32_ge_u().br_if(1);
            i.i32_const(0).local_set(hj);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hj).local_get(hc).i32_ge_u().br_if(1);
            i.local_get(hb);
            i.local_get(hj)
                .local_get(hr)
                .i32_mul()
                .local_get(hi)
                .i32_add()
                .i32_const(3)
                .i32_shl()
                .i32_add();
            i.local_get(hsrc).f64_load(raw8());
            i.f64_store(slot_memarg(8));
            i.local_get(hsrc).i32_const(8).i32_add().local_set(hsrc);
            i.local_get(hj).i32_const(1).i32_add().local_set(hj);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hi).i32_const(1).i32_add().local_set(hi);
            i.br(0);
            i.end();
            i.end();
            i.local_get(hb);
            let _ = i;
            for _ in 0..7 {
                self.release_i32();
            }
            Some(Lowered::owned(SliceTy::Matrix))
        })
    }

    fn lower_matrix_row_dot(&mut self, m: &IrExpr, r: &IrExpr, v: &IrExpr) -> ArmResult {
        Ok({
            self.lower_arg(m, Some(SliceTy::Matrix), ArgMode::Borrow)?;
            let hm = self.hold_i32()?;
            self.f.instructions().local_set(hm);
            self.lower_arg(r, Some(INT), ArgMode::Borrow)?;
            let hr = self.hold_i64()?;
            self.f.instructions().local_set(hr);
            let fh = self.types.intern(FLOAT);
            self.lower_arg(v, Some(SliceTy::List(fh)), ArgMode::Borrow)?;
            let hv = self.hold_i32()?;
            let hs = self.hold_f64()?;
            let hsrc = self.hold_i32()?;
            let hvp = self.hold_i32()?;
            let hn = self.hold_i32()?;
            let hk = self.hold_i32()?;
            let mut i = self.f.instructions();
            i.local_set(hv);
            i.f64_const(0.0.into()).local_set(hs);
            i.local_get(hr).i64_const(0).i64_ge_s();
            i.local_get(hr);
            i.local_get(hm).i32_load(slot_memarg(0)).i64_extend_i32_u();
            i.i64_lt_s();
            i.i32_and();
            i.if_(BlockType::Empty);
            i.local_get(hm).i32_load(slot_memarg(4)).local_set(hn);
            i.local_get(hv).i32_load(len_memarg()).i32_const(3).i32_shr_u().local_set(hk);
            i.local_get(hn)
                .local_get(hk)
                .local_get(hn)
                .local_get(hk)
                .i32_lt_u()
                .select()
                .local_set(hn);
            i.local_get(hm).i32_const(almide_layout::PAYLOAD as i32 + 8).i32_add();
            i.local_get(hr).i32_wrap_i64();
            i.local_get(hm).i32_load(slot_memarg(4)).i32_mul().i32_const(3).i32_shl();
            i.i32_add().local_set(hsrc);
            i.local_get(hv).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hvp);
            i.i32_const(0).local_set(hk);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hk).local_get(hn).i32_ge_u().br_if(1);
            i.local_get(hs);
            i.local_get(hsrc).local_get(hk).i32_const(3).i32_shl().i32_add();
            i.f64_load(raw8());
            i.local_get(hvp).local_get(hk).i32_const(3).i32_shl().i32_add();
            i.f64_load(raw8());
            i.f64_mul().f64_add().local_set(hs);
            i.local_get(hk).i32_const(1).i32_add().local_set(hk);
            i.br(0);
            i.end();
            i.end();
            i.end();
            i.local_get(hs);
            let _ = i;
            self.release_i32();
            self.release_i32();
            self.release_i32();
            self.release_i32();
            self.release_f64();
            self.release_i32();
            self.release_i64();
            self.release_i32();
            Some(Lowered::scalar(FLOAT))
        })
    }

    pub(crate) fn lower_matrix_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let out = match (func, args) {
            ("zeros" | "ones", [r, c]) => self.lower_matrix_fill_ctor(func, r, c)?,
            ("shape", [m]) => self.lower_matrix_shape(m)?,
            ("rows" | "cols", [m]) => self.lower_matrix_dims_read(func, m)?,
            ("get", [m, r, c]) => self.lower_matrix_get(m, r, c)?,
            ("from_lists", [rows]) => self.lower_matrix_from_lists(rows)?,
            ("to_lists", [m]) => self.lower_matrix_to_lists(m)?,
            ("transpose", [m]) => self.lower_matrix_transpose(m)?,
            ("row_dot" | "dot_row", [m, r, v]) => self.lower_matrix_row_dot(m, r, v)?,
            (
                "from_bytes_f32_le" | "from_bytes_f16_le" | "from_bytes_f64_le",
                [a, b, c, d],
            ) => return self.lower_matrix_loader(func, a, b, c, d).map(Some),
            _ => return self.lower_matrix_call_b(func, args),
        };
        Ok(Some(out))
    }
}

fn raw8() -> wasm_encoder::MemArg {
    wasm_encoder::MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}
