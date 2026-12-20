use almide_ir::IrExpr;
use wasm_encoder::{BlockType, MemArg, ValType};

use crate::bytes::BYTES;
use crate::emitter::Emitter;
use crate::*;

pub(crate) const MEM_INDEX: u32 = 1;
pub(crate) const MEM_EXPORT: &str = "mem";
pub(crate) const MEM_MAX_PAGES: u64 = 65536;

fn mem_k(k: u8) -> MemArg {
    MemArg { offset: u64::from(k), align: 0, target: wasm_encoder::MemArgTarget::Memory(MEM_INDEX), ordering: None }
}

fn read_shape(f: &str) -> Option<(u8, bool, bool)> {
    let f = f.strip_prefix("__read_")?;
    let signed = f.starts_with('i');
    let width = match &f[1..f.find('_').unwrap_or(f.len())] {
        "8" => 1,
        "16" => 2,
        "32" => 4,
        "64" => 8,
        _ => return None,
    };
    Some((width, signed, f.ends_with("_be")))
}

fn set_shape(f: &str) -> Option<(u8, bool)> {
    let f = f.strip_prefix("__set_")?;
    let width = match f.split('_').next()? {
        "8" => 1,
        "16" => 2,
        "32" => 4,
        "64" => 8,
        _ => return None,
    };
    Some((width, f.ends_with("_be")))
}

impl Emitter<'_> {
    pub(crate) fn lower_mem_call(&mut self, func: &str, args: &[IrExpr], tail: bool, target: &almide_ir::CallTarget, ret_hint: Option<SliceTy>) -> ArmResult {
        if let (Some((width, signed, be)), [m, at]) = (read_shape(func), args) {
            self.note_mem_use();
            self.lower_mem_read(m, at, width, signed, be)?;
            return Ok(Some(Lowered::scalar(INT)));
        }
        if let (Some((width, be)), [m, at, v]) = (set_shape(func), args) {
            self.note_mem_use();
            self.lower_mem_set(m, at, v, width, be)?;
            return Ok(None);
        }
        match (func, args) {
            ("reserve", [pages]) => {
                self.note_mem_use();
                self.lower_mem_reserve(pages)
            }
            ("len", [m]) => {
                self.note_mem_use();
                self.drop_mem_handle(m)?;
                self.f.instructions().memory_size(MEM_INDEX).i64_extend_i32_u().i64_const(16).i64_shl();
                Ok(Some(Lowered::scalar(INT)))
            }
            ("grow", [m, pages]) => {
                self.note_mem_use();
                self.drop_mem_handle(m)?;
                self.lower_arg(pages, Some(INT), ArgMode::Borrow)?;
                let hp = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_set(hp);
                i.local_get(hp).i64_const(MEM_MAX_PAGES as i64).i64_le_u();
                i.if_(BlockType::Result(ValType::I32));
                i.local_get(hp).i32_wrap_i64().memory_grow(MEM_INDEX).i32_const(-1).i32_ne();
                i.else_().i32_const(0).end();
                let _ = i;
                self.release_i64();
                Ok(Some(Lowered::scalar(BOOL)))
            }
            ("__copy_within", [m, from, to, n]) => {
                self.note_mem_use();
                self.drop_mem_handle(m)?;
                self.lower_arg(to, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i32_wrap_i64();
                self.lower_arg(from, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i32_wrap_i64();
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i32_wrap_i64().memory_copy(MEM_INDEX, MEM_INDEX);
                Ok(None)
            }
            ("__zero", [m, at, n]) => {
                self.note_mem_use();
                self.drop_mem_handle(m)?;
                self.lower_arg(at, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i32_wrap_i64().i32_const(0);
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                self.f.instructions().i32_wrap_i64().memory_fill(MEM_INDEX);
                Ok(None)
            }
            ("__copy_from", [m, at, src]) => {
                self.note_mem_use();
                self.drop_mem_handle(m)?;
                self.lower_arg(at, Some(INT), ArgMode::Borrow)?;
                let ha = self.hold_i64()?;
                self.f.instructions().local_set(ha);
                self.lower_arg(src, Some(BYTES), ArgMode::Borrow)?;
                let hs = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_set(hs);
                i.local_get(ha).i32_wrap_i64();
                i.local_get(hs).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(hs).i32_load(len_memarg());
                i.memory_copy(MEM_INDEX, 0);
                let _ = i;
                self.release_i32();
                self.release_i64();
                Ok(None)
            }
            ("__copy_into", [m, at, dst, dst_at, n]) => {
                self.note_mem_use();
                self.drop_mem_handle(m)?;
                self.lower_arg(at, Some(INT), ArgMode::Borrow)?;
                let ha = self.hold_i64()?;
                self.f.instructions().local_set(ha);
                self.bytes_in_place("mem.copy_into", dst, |e, hb| {
                    e.lower_arg(dst_at, Some(INT), ArgMode::Borrow)?;
                    let hd = e.hold_i64()?;
                    e.f.instructions().local_set(hd);
                    e.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                    let hn = e.hold_i64()?;
                    let mut i = e.f.instructions();
                    i.local_set(hn);
                    i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                    i.local_get(hd).i32_wrap_i64().i32_add();
                    i.local_get(ha).i32_wrap_i64();
                    i.local_get(hn).i32_wrap_i64();
                    i.memory_copy(0, MEM_INDEX);
                    let _ = i;
                    e.release_i64();
                    e.release_i64();
                    Ok(())
                })?;
                self.release_i64();
                Ok(None)
            }
            _ => self.lower_module_call_c(target, args, tail, ret_hint),
        }
    }

    fn note_mem_use(&mut self) {
        self.work.mem_used.set(true);
        self.witness_decline("mem:second-memory");
    }

    fn drop_mem_handle(&mut self, m: &IrExpr) -> Result<(), EmitError> {
        self.lower_arg(m, Some(BYTES), ArgMode::Borrow)?;
        self.f.instructions().drop();
        Ok(())
    }

    fn lower_mem_reserve(&mut self, pages: &IrExpr) -> ArmResult {
        let range = self.pool.intern("mem.reserve: pages is outside 1..=65536");
        let twice = self.pool.intern("mem.reserve: a program reserves its Mem once");
        let oom = self.pool.intern("Error: out of memory");
        self.lower_arg(pages, Some(INT), ArgMode::Borrow)?;
        let hp = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.local_set(hp);
        i.local_get(hp).i64_const(1).i64_lt_s();
        i.local_get(hp).i64_const(MEM_MAX_PAGES as i64).i64_gt_s().i32_or();
        i.if_(BlockType::Empty);
        i.i32_const(range as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.memory_size(MEM_INDEX).i32_const(0).i32_ne();
        i.if_(BlockType::Empty);
        i.i32_const(twice as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.local_get(hp).i32_wrap_i64().memory_grow(MEM_INDEX).i32_const(-1).i32_eq();
        i.if_(BlockType::Empty);
        i.i32_const(oom as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.i32_const(0).call(F_ALLOC);
        let _ = i;
        self.release_i64();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_mem_read(&mut self, m: &IrExpr, at: &IrExpr, width: u8, signed: bool, be: bool) -> Result<(), EmitError> {
        self.drop_mem_handle(m)?;
        self.lower_arg(at, Some(INT), ArgMode::Borrow)?;
        let mut i = self.f.instructions();
        i.i32_wrap_i64();
        if be {
            let _ = i;
            let ha = self.hold_i32()?;
            let mut i = self.f.instructions();
            i.local_set(ha);
            i.local_get(ha).i64_load8_u(mem_k(0));
            for k in 1..width {
                i.i64_const(8).i64_shl();
                i.local_get(ha).i64_load8_u(mem_k(k)).i64_or();
            }
            if signed {
                match width {
                    1 => {
                        i.i64_extend8_s();
                    }
                    2 => {
                        i.i64_extend16_s();
                    }
                    4 => {
                        i.i64_extend32_s();
                    }
                    _ => {}
                }
            }
            let _ = i;
            self.release_i32();
            return Ok(());
        }
        match (width, signed) {
            (1, true) => i.i64_load8_s(mem_k(0)),
            (1, false) => i.i64_load8_u(mem_k(0)),
            (2, true) => i.i64_load16_s(mem_k(0)),
            (2, false) => i.i64_load16_u(mem_k(0)),
            (4, true) => i.i64_load32_s(mem_k(0)),
            (4, false) => i.i64_load32_u(mem_k(0)),
            _ => i.i64_load(mem_k(0)),
        };
        Ok(())
    }

    fn lower_mem_set(&mut self, m: &IrExpr, at: &IrExpr, v: &IrExpr, width: u8, be: bool) -> Result<(), EmitError> {
        self.drop_mem_handle(m)?;
        self.lower_arg(at, Some(INT), ArgMode::Borrow)?;
        let ha = self.hold_i32()?;
        self.f.instructions().i32_wrap_i64().local_set(ha);
        self.lower_arg(v, Some(INT), ArgMode::Borrow)?;
        let hv = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.local_set(hv);
        if be {
            for k in 0..width {
                i.local_get(ha).local_get(hv);
                let sh = i64::from(width - 1 - k) * 8;
                if sh > 0 {
                    i.i64_const(sh).i64_shr_u();
                }
                i.i64_store8(mem_k(k));
            }
        } else {
            i.local_get(ha).local_get(hv);
            match width {
                1 => i.i64_store8(mem_k(0)),
                2 => i.i64_store16(mem_k(0)),
                4 => i.i64_store32(mem_k(0)),
                _ => i.i64_store(mem_k(0)),
            };
        }
        let _ = i;
        self.release_i64();
        self.release_i32();
        Ok(())
    }
}
