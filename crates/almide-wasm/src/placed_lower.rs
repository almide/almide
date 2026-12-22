use almide_ir::IrExpr;
use wasm_encoder::{BlockType, InstructionSink, MemArg, ValType};

use crate::bytes::BYTES;
use crate::emitter::Emitter;
use crate::*;

fn at(mem: u32, k: u32) -> MemArg {
    MemArg {
        offset: u64::from(almide_layout::PAYLOAD) + u64::from(k),
        align: 0,
        target: wasm_encoder::MemArgTarget::Memory(mem),
        ordering: None,
    }
}

fn payload(i: &mut InstructionSink<'_>, base: u32, off: u32) {
    i.local_get(base).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.local_get(off).i32_wrap_i64().i32_add();
}

fn len64(i: &mut InstructionSink<'_>, base: u32) {
    i.local_get(base).i32_load(len_memarg()).i64_extend_i32_u();
}

fn width_of(f: &str) -> u8 {
    if f.ends_with("u8") || f.ends_with("i8") || f == "get" {
        1
    } else if f.contains("16") {
        2
    } else if f.contains("32") {
        4
    } else {
        8
    }
}

impl Emitter<'_> {
    fn placed_base(&mut self, b: &IrExpr) -> Result<(u32, u32), EmitError> {
        let mem = self.placed_mem(b).unwrap_or(0);
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let h = self.hold_i32()?;
        self.f.instructions().local_set(h);
        Ok((h, mem))
    }

    fn placed_int(&mut self, e: &IrExpr) -> Result<u32, EmitError> {
        self.lower_arg(e, Some(INT), ArgMode::Borrow)?;
        let h = self.hold_i64()?;
        self.f.instructions().local_set(h);
        Ok(h)
    }

    fn placed_fits(&mut self, base: u32, pos: u32, width: u8) {
        let mut i = self.f.instructions();
        i.local_get(pos);
        len64(&mut i, base);
        i.i64_const(i64::from(width)).i64_sub();
        i.local_get(pos).i64_sub().i64_or();
        i.i64_const(32).i64_shr_u().i64_eqz();
    }

    fn placed_read(&mut self, func: &str, b: &IrExpr, pos: &IrExpr) -> Result<(), EmitError> {
        let width = width_of(func);
        let signed = func.starts_with("read_i");
        let be = func.ends_with("_be");
        let (hb, mem) = self.placed_base(b)?;
        let hp = self.placed_int(pos)?;
        let ha = self.hold_i32()?;
        self.placed_fits(hb, hp, width);
        let mut i = self.f.instructions();
        i.if_(BlockType::Result(ValType::I64));
        i.local_get(hb).local_get(hp).i32_wrap_i64().i32_add();
        if be {
            i.local_set(ha);
            i.local_get(ha).i64_load8_u(at(mem, 0));
            for k in 1..width {
                i.i64_const(8).i64_shl();
                i.local_get(ha).i64_load8_u(at(mem, u32::from(k))).i64_or();
            }
            if signed {
                match width {
                    2 => {
                        i.i64_extend16_s();
                    }
                    4 => {
                        i.i64_extend32_s();
                    }
                    _ => {}
                }
            }
        } else {
            match (width, signed) {
                (1, true) => i.i64_load8_s(at(mem, 0)),
                (1, false) => i.i64_load8_u(at(mem, 0)),
                (2, true) => i.i64_load16_s(at(mem, 0)),
                (2, false) => i.i64_load16_u(at(mem, 0)),
                (4, true) => i.i64_load32_s(at(mem, 0)),
                (4, false) => i.i64_load32_u(at(mem, 0)),
                _ => i.i64_load(at(mem, 0)),
            };
        }
        i.else_().i64_const(0).end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i32();
        Ok(())
    }

    fn placed_get(&mut self, b: &IrExpr, pos: &IrExpr) -> ArmResult {
        let (hb, mem) = self.placed_base(b)?;
        let hp = self.placed_int(pos)?;
        let hr = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_get(hp);
        len64(&mut i, hb);
        i.i64_lt_u();
        i.if_(BlockType::Result(ValType::I32));
        i.i32_const(8).call(F_ALLOC).local_tee(hr);
        i.local_get(hb).local_get(hp).i32_wrap_i64().i32_add();
        i.i64_load8_u(at(mem, 0));
        i.i64_store(slot_memarg(almide_layout::OPTION_FIELD));
        i.local_get(hr);
        i.else_();
        i.i32_const(0);
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(INT)))))
    }

    fn placed_set(&mut self, func: &str, b: &IrExpr, pos: &IrExpr, v: &IrExpr) -> Result<(), EmitError> {
        let width = width_of(func);
        let be = func.ends_with("_be");
        let (hb, mem) = self.placed_base(b)?;
        let hp = self.placed_int(pos)?;
        let hv = self.placed_int(v)?;
        let ha = self.hold_i32()?;
        self.placed_fits(hb, hp, width);
        let mut i = self.f.instructions();
        i.if_(BlockType::Empty);
        i.local_get(hb).local_get(hp).i32_wrap_i64().i32_add();
        if be {
            i.local_set(ha);
            for k in 0..width {
                i.local_get(ha).local_get(hv);
                let sh = i64::from(width - 1 - k) * 8;
                if sh > 0 {
                    i.i64_const(sh).i64_shr_u();
                }
                i.i64_store8(at(mem, u32::from(k)));
            }
        } else {
            i.local_get(hv);
            match width {
                1 => i.i64_store8(at(mem, 0)),
                2 => i.i64_store16(at(mem, 0)),
                4 => i.i64_store32(at(mem, 0)),
                _ => i.i64_store(at(mem, 0)),
            };
        }
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(())
    }

    fn placed_copy_from(&mut self, dst: &IrExpr, src: &IrExpr, doff: &IrExpr, soff: &IrExpr, n: &IrExpr) -> ArmResult {
        let recv = match self.placed_mem(dst) {
            Some(_) => None,
            None => {
                let recv = self.bytes_recv("copy-from", dst)?;
                self.emit_read_bytes_recv(&recv, dst)?;
                Some(recv)
            }
        };
        let dmem = self.placed_mem(dst).unwrap_or(0);
        let dh = self.hold_i32()?;
        if recv.is_some() {
            self.f.instructions().local_set(dh);
        } else {
            self.lower_arg(dst, Some(BYTES), ArgMode::Borrow)?;
            self.f.instructions().local_set(dh);
        }
        let (sh, smem) = self.placed_base(src)?;
        let hdo = self.placed_int(doff)?;
        let hso = self.placed_int(soff)?;
        let hn = self.placed_int(n)?;
        let hl = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.block(BlockType::Empty);
        i.local_get(hdo);
        len64(&mut i, dh);
        i.i64_ge_u().br_if(0);
        i.local_get(hso);
        len64(&mut i, sh);
        i.i64_ge_u().br_if(0);
        i.local_get(hn).i64_const(0).i64_lt_s().br_if(0);
        let room = |i: &mut InstructionSink<'_>, base: u32, off: u32| {
            i.local_get(base).i32_load(len_memarg()).local_get(off).i32_wrap_i64().i32_sub();
        };
        room(&mut i, dh, hdo);
        i.local_get(hn).i32_wrap_i64();
        i.local_get(hn).i32_wrap_i64();
        room(&mut i, dh, hdo);
        i.i32_gt_u().select().local_set(hl);
        room(&mut i, sh, hso);
        i.local_get(hl);
        i.local_get(hl);
        room(&mut i, sh, hso);
        i.i32_gt_u().select().local_set(hl);
        payload(&mut i, dh, hdo);
        payload(&mut i, sh, hso);
        i.local_get(hl);
        i.memory_copy(dmem, smem);
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        if let Some(recv) = recv {
            self.f.instructions().local_get(dh);
            self.release_i32();
            self.emit_bytes_writeback(&recv)?;
        } else {
            self.release_i32();
        }
        Ok(None)
    }

    fn placed_copy_within(&mut self, b: &IrExpr, s: &IrExpr, e: &IrExpr, d: &IrExpr) -> ArmResult {
        let (hb, mem) = self.placed_base(b)?;
        let hs = self.placed_int(s)?;
        let he = self.placed_int(e)?;
        let hd = self.placed_int(d)?;
        let mut i = self.f.instructions();
        i.local_get(he);
        len64(&mut i, hb);
        i.local_get(he);
        len64(&mut i, hb);
        i.i64_lt_u().select().local_set(he);
        i.local_get(hs).local_get(he).i64_lt_u();
        i.local_get(hd).i64_const(0).i64_ge_s().i32_and();
        i.local_get(hd);
        len64(&mut i, hb);
        i.local_get(he).local_get(hs).i64_sub().i64_sub();
        i.i64_le_s();
        i.i32_and().if_(BlockType::Empty);
        payload(&mut i, hb, hd);
        payload(&mut i, hb, hs);
        i.local_get(he).local_get(hs).i64_sub().i32_wrap_i64();
        i.memory_copy(mem, mem);
        i.end();
        let _ = i;
        self.release_i64();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(None)
    }

    fn placed_append_zeros(&mut self, b: &IrExpr, n: &IrExpr) -> ArmResult {
        let (hb, mem) = self.placed_base(b)?;
        let hn = self.placed_int(n)?;
        let old = self.hold_i64()?;
        let end = self.hold_i64()?;
        let size = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.block(BlockType::Empty);
        i.local_get(hn).i64_const(0).i64_lt_s().br_if(0);
        len64(&mut i, hb);
        i.local_tee(old).local_get(hn).i64_add();
        i.i64_const(crate::placed_bufs::MAX_LEN).i64_gt_u().br_if(0);
        i.local_get(hb).i64_extend_i32_u().i64_const(i64::from(almide_layout::PAYLOAD)).i64_add();
        i.local_get(old).i64_add().local_get(hn).i64_add().local_set(end);
        i.memory_size(mem).i64_extend_i32_u().i64_const(16).i64_shl().local_set(size);
        i.local_get(end).local_get(size).i64_gt_u().if_(BlockType::Empty);
        i.local_get(end).local_get(size).i64_sub().i64_const(0xFFFF).i64_add().i64_const(16).i64_shr_u();
        i.i32_wrap_i64().memory_grow(mem).i32_const(-1).i32_eq().br_if(1);
        i.end();
        i.local_get(end).local_get(size).local_get(end).local_get(size).i64_lt_u().select().local_set(size);
        i.local_get(hb).i64_extend_i32_u().i64_const(i64::from(almide_layout::PAYLOAD)).i64_add().local_get(old).i64_add().local_set(end);
        i.local_get(size).local_get(end).i64_gt_u().if_(BlockType::Empty);
        i.local_get(end).i32_wrap_i64().i32_const(0).local_get(size).local_get(end).i64_sub().i32_wrap_i64();
        i.memory_fill(mem);
        i.end();
        i.local_get(hb).local_get(old).local_get(hn).i64_add().i32_wrap_i64().i32_store(len_memarg());
        i.end();
        let _ = i;
        self.release_i64();
        self.release_i64();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(None)
    }

    /// Moves the bytes a placed Buf starts with into its own memory, at the
    /// address they had in the first.
    pub(crate) fn emit_placed_init(&mut self, gidx: u32, mem: u32) -> Result<(), EmitError> {
        let hb = self.hold_i32()?;
        let end = self.hold_i64()?;
        let size = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.global_get(gidx).local_set(hb);
        i.local_get(hb).i32_load(len_memarg()).if_(BlockType::Empty);
        i.local_get(hb).i64_extend_i32_u().i64_const(i64::from(almide_layout::PAYLOAD)).i64_add();
        len64(&mut i, hb);
        i.i64_add().local_set(end);
        i.memory_size(mem).i64_extend_i32_u().i64_const(16).i64_shl().local_set(size);
        i.local_get(end).local_get(size).i64_gt_u().if_(BlockType::Empty);
        i.local_get(end).local_get(size).i64_sub().i64_const(0xFFFF).i64_add().i64_const(16).i64_shr_u();
        i.i32_wrap_i64().memory_grow(mem).i32_const(-1).i32_eq().if_(BlockType::Empty).unreachable().end();
        i.end();
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_load(len_memarg());
        i.memory_copy(mem, 0);
        i.end();
        let _ = i;
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(())
    }

    /// The leaves of [`crate::placed_bufs::is_leaf`] and
    /// [`crate::placed_bufs::is_mut_leaf`] when an operand is a placed Buf:
    /// the same checks, with the reads, writes and copies naming its memory.
    pub(crate) fn lower_placed_call(&mut self, func: &str, args: &[IrExpr]) -> ArmResult {
        let f = func.strip_prefix("__").unwrap_or(func);
        match (f, args) {
            ("len", [b]) => {
                let (hb, _) = self.placed_base(b)?;
                let mut i = self.f.instructions();
                len64(&mut i, hb);
                let _ = i;
                self.release_i32();
                Ok(Some(Lowered::scalar(INT)))
            }
            ("get", [b, p]) => self.placed_get(b, p),
            (r, [b, p]) if r.starts_with("read_") => {
                self.placed_read(r, b, p)?;
                Ok(Some(Lowered::scalar(INT)))
            }
            (s, [b, p, v]) if s.starts_with("set_") => {
                self.placed_set(s, b, p, v)?;
                Ok(None)
            }
            ("copy_from", [d, s, o1, o2, n]) => self.placed_copy_from(d, s, o1, o2, n),
            ("copy_within", [b, s, e, d]) => self.placed_copy_within(b, s, e, d),
            ("append_zeros", [b, n]) => self.placed_append_zeros(b, n),
            _ => unsup(&format!("buf-memory: bytes.{func}")),
        }
    }
}
