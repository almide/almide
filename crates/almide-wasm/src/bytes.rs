use almide_ir::IrExpr;
use wasm_encoder::{BlockType, MemArg, ValType};

use crate::emitter::Emitter;
use crate::*;

pub(crate) const BYTES: SliceTy = SliceTy::Scalar(Scalar::Bytes);

pub(crate) const READ_OR_SUFFIX: &str = "#or";

pub(crate) fn byte_at() -> MemArg {
    MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub(crate) fn byte_k(k: u8) -> MemArg {
    MemArg {
        offset: u64::from(almide_layout::PAYLOAD) + u64::from(k),
        align: 0,
        target: wasm_encoder::MemArgTarget::Memory(0), ordering: None,
    }
}

#[path = "bytes_form.rs"]
mod form;
pub(crate) use form::*;

fn byte_form_of<'e>(func: &str, args: &'e [IrExpr]) -> Option<ByteForm<'e>> {
    match (func, args) {
        ("from_string", [s]) => Some(ByteForm::Copy(s)),
        ("to_list", [b]) => Some(ByteForm::Widen(b)),
        _ => None,
    }
}

impl Emitter<'_> {
    fn lower_bytes_new(&mut self, n: &IrExpr) -> ArmResult {
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let h = self.hold_i64()?;
        let mapped = self.hold_i64()?;
        let oom = self.pool.intern("Error: out of memory");
        let mut i = self.f.instructions();
        i.local_set(h);
        i.i64_const(0).local_get(h).local_get(h).i64_const(0).i64_lt_s().select().local_set(h);
        i.local_get(h).i64_const(0x7FFF_0000).i64_gt_s().if_(BlockType::Empty);
        i.i32_const(oom as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.memory_size(0).i64_extend_i32_u().i64_const(16).i64_shl().local_set(mapped);
        i.local_get(h).i32_wrap_i64().call(F_ALLOC);
        let _ = i;
        let hb = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hb);
        i.local_get(mapped).local_get(hb).i64_extend_i32_u().i64_const(almide_layout::PAYLOAD as i64).i64_add().i64_sub().local_set(mapped);
        i.local_get(mapped).i64_const(0).local_get(mapped).i64_const(0).i64_gt_s().select().local_set(mapped);
        i.local_get(mapped).local_get(h).local_get(mapped).local_get(h).i64_lt_s().select().local_set(mapped);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.i32_const(0);
        i.local_get(mapped).i32_wrap_i64();
        i.memory_fill(0);
        i.local_get(hb);
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i64();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_get(&mut self, b: &IrExpr, idx: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(idx, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        let hr = self.hold_i32()?;
        self.f.instructions().local_set(ih);
        self.bytes_room(bh, ih, 1);
        let mut i = self.f.instructions();
        i.if_(BlockType::Result(ValType::I32));
        i.i32_const(8).call(F_ALLOC).local_tee(hr);
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add();
        i.i64_load8_u(byte_k(0));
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

    fn lower_bytes_get_or(&mut self, b: &IrExpr, i: &IrExpr, d: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(i, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        self.f.instructions().local_set(ih);
        self.lower_arg(d, Some(INT), ArgMode::Borrow)?;
        let hd = self.hold_i64()?;
        self.f.instructions().local_set(hd);
        self.room_at(b, i, bh, ih, 1);
        let mut ins = self.f.instructions();
        ins.if_(BlockType::Result(ValType::I64));
        ins.local_get(bh)
            .local_get(ih)
            .i32_wrap_i64()
            .i32_add()
            .i32_load8_u(byte_at())
            .i64_extend_i32_u();
        ins.else_().local_get(hd).end();
        let _ = ins;
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::scalar(INT)))
    }

    pub(crate) fn lower_bytes_room_test(&mut self, b: &IrExpr, i: &IrExpr, w: &IrExpr) -> ArmResult {
        let almide_ir::IrExprKind::LitInt { value: width } = w.kind else {
            return unsup("bytes-room-width");
        };
        let Ok(width) = u8::try_from(width) else { return unsup("bytes-room-width") };
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(i, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        self.f.instructions().local_set(ih);
        self.room_at(b, i, bh, ih, width);
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::scalar(BOOL)))
    }

    fn lower_bytes_set_arm(&mut self, b: &IrExpr, idx: &IrExpr, v: &IrExpr) -> ArmResult {
        if self.owned_reuse_source(b, &[idx, v], Some(BYTES))?.is_none() {
            self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
            self.f.instructions().call(F_BLOCK_COPY);
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(idx, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        self.f.instructions().local_set(ih);
        self.lower_arg(v, Some(INT), ArgMode::Borrow)?;
        let hv = self.hold_i64()?;
        self.f.instructions().local_set(hv);
        self.bytes_room(bh, ih, 1);
        let mut i = self.f.instructions();
        i.if_(BlockType::Empty);
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add();
        i.local_get(hv).i64_store8(byte_k(0));
        i.end();
        i.local_get(bh);
        let _ = i;
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_thaw(&mut self, x: &IrExpr) -> ArmResult {
        if self.owned_reuse_source(x, &[], Some(BYTES))?.is_none() {
            self.lower_arg(x, Some(BYTES), ArgMode::Borrow)?;
            self.f.instructions().call(F_BLOCK_COPY);
            return Ok(Some(Lowered::owned(BYTES)));
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        let from = self.f.byte_len();
        let mut i = self.f.instructions();
        i.local_get(bh).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
        i.local_get(bh).call(F_BLOCK_COPY).local_set(bh);
        i.end();
        i.local_get(bh);
        let _ = i;
        crate::copy_sites::unlisted(from, self.f.byte_len());
        crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::ThawShared);
        self.release_i32();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_freeze(&mut self, b: &IrExpr) -> ArmResult {
        if self.owned_reuse_source(b, &[], Some(BYTES))?.is_none() {
            self.lower_arg(b, Some(BYTES), ArgMode::Retain)?;
        }
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_drop_end(&mut self, b: &IrExpr, n: &IrExpr) -> ArmResult {
        if self.owned_reuse_source(b, &[n], Some(BYTES))?.is_none() {
            self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
            self.f.instructions().call(F_BLOCK_COPY);
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        let mut i = self.f.instructions();
        i.local_get(bh).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
        i.local_get(bh).call(F_BLOCK_COPY).local_set(bh);
        i.end();
        let _ = i;
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let hl = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.local_set(hn);
        i.local_get(hn).i64_const(0).local_get(hn).i64_const(0).i64_gt_s().select().local_set(hn);
        i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u().local_set(hl);
        i.local_get(bh);
        i.local_get(hl);
        i.local_get(hn).local_get(hl).local_get(hn).local_get(hl).i64_lt_s().select();
        i.i64_sub().i32_wrap_i64();
        i.i32_store(len_memarg());
        i.local_get(bh);
        let _ = i;
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_slice(&mut self, b: &IrExpr, s: &IrExpr, e: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(s, Some(INT), ArgMode::Borrow)?;
        let hs = self.hold_i64()?;
        self.f.instructions().local_set(hs);
        self.lower_arg(e, Some(INT), ArgMode::Borrow)?;
        let he = self.hold_i64()?;
        let ho = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(he);
        for h in [hs, he] {
            i.local_get(h).i64_const(0).local_get(h).i64_const(0).i64_gt_s().select().local_set(h);
            i.local_get(h);
            i.local_get(hb).i32_load(len_memarg()).i64_extend_i32_u();
            i.local_get(h)
                .local_get(hb)
                .i32_load(len_memarg())
                .i64_extend_i32_u()
                .i64_lt_u();
            i.select().local_set(h);
        }
        i.local_get(hs).local_get(he).i64_ge_u().if_(BlockType::Result(ValType::I32));
        i.i32_const(0).call(F_ALLOC);
        i.else_();
        i.local_get(he).local_get(hs).i64_sub().i32_wrap_i64().call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hs)
            .i32_wrap_i64()
            .i32_add();
        i.local_get(he).local_get(hs).i64_sub().i32_wrap_i64();
        i.memory_copy(0, 0);
        i.local_get(ho);
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_concat(&mut self, a: &IrExpr, b: &IrExpr) -> ArmResult {
        self.lower_arg(a, Some(BYTES), ArgMode::Borrow)?;
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        self.f.instructions().call(F_CONCAT);
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_to_string(&mut self, b: &IrExpr) -> ArmResult {
        let inv_pre = self.pool.intern("invalid UTF-8: invalid utf-8 sequence of ");
        let inv_mid = self.pool.intern(" bytes from index ");
        let inc_pre = self.pool.intern("invalid UTF-8: incomplete utf-8 byte sequence from index ");
        let h = self.work.helper(Helper::BytesToString { inv_pre, inv_mid, inc_pre });
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        self.f.instructions().call(h);
        Ok(Some(Lowered::owned(SliceTy::Result(self.types.intern(STR), self.types.intern(STR)))))
    }

    fn lower_bytes_to_list(&mut self, b: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let bh = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(bh);
        i.local_get(bh).i32_load(len_memarg()).i32_const(8).i32_mul();
        i.call(F_ALLOC).local_set(ho);
        i.i32_const(0).local_set(hc);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hc).local_get(bh).i32_load(len_memarg()).i32_ge_u().br_if(1);
        i.local_get(ho).local_get(hc).i32_const(8).i32_mul().i32_add();
        emit_widened_byte(&mut i, bh, hc);
        i.i64_store(slot_memarg(0));
        i.local_get(hc).i32_const(1).i32_add().local_set(hc);
        i.br(0).end().end();
        i.local_get(ho);
        let _ = i;
        for _ in 0..3 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(INT)))))
    }

    fn lower_bytes_repeat(&mut self, b: &IrExpr, n: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let ho = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let oom = self.pool.intern("Error: out of memory");
        let too_large = self.pool.intern("Error: repeat result too large");
        let mut i = self.f.instructions();
        i.local_set(hn);
        i.local_get(hn).i64_const(0);
        i.local_get(hn).i64_const(0).i64_gt_s();
        i.local_get(bh).i32_load(len_memarg()).i32_const(0).i32_ne().i32_and();
        i.select().local_set(hn);
        i.local_get(hn).i64_const(1 << 31);
        i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u();
        i.local_get(bh).i32_load(len_memarg()).i32_eqz().i64_extend_i32_u();
        i.i64_add().i64_div_u();
        i.i64_gt_s().if_(BlockType::Empty);
        i.i32_const(too_large as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.local_get(hn).i64_const(0x7FFF_0000);
        i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u();
        i.local_get(bh).i32_load(len_memarg()).i32_eqz().i64_extend_i32_u();
        i.i64_add().i64_div_u();
        i.i64_gt_s().if_(BlockType::Empty);
        i.i32_const(oom as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u();
        i.local_get(hn).i64_mul().i32_wrap_i64();
        i.call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hw);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hn).i64_eqz().br_if(1);
        i.local_get(hw);
        i.local_get(bh).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(bh).i32_load(len_memarg());
        i.memory_copy(0, 0);
        i.local_get(hw).local_get(bh).i32_load(len_memarg()).i32_add().local_set(hw);
        i.local_get(hn).i64_const(1).i64_sub().local_set(hn);
        i.br(0).end().end();
        i.local_get(ho);
        let _ = i;
        self.release_i32();
        self.release_i32();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_lossy(&mut self, b: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let lossy = self.work.helper(Helper::Utf8Lossy);
        self.f.instructions().call(lossy);
        Ok(Some(Lowered::owned(STR)))
    }

    fn lower_bytes_from_string(&mut self, s: &IrExpr) -> ArmResult {
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        self.f.instructions().call(F_BLOCK_COPY);
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_len(&mut self, b: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        self.f.instructions().i32_load(len_memarg()).i64_extend_i32_u();
        Ok(Some(Lowered::scalar(INT)))
    }

    fn lower_bytes_from_list(&mut self, xs: &IrExpr) -> ArmResult {
        match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) if self.types.el(h) == INT => {}
            other => return unsup(&format!("bytes-from-of:{other:?}")),
        }
        let bh = self.hold_i32()?;
        let ch = self.hold_i32()?;
        let ih = self.hold_i32()?;
        let rh = self.hold_i32()?;
        self.f.instructions().local_tee(bh);
        self.f
            .instructions()
            .i32_load(len_memarg())
            .i32_const(8)
            .i32_div_u()
            .local_tee(ch)
            .call(F_ALLOC)
            .local_set(rh)
            .i32_const(0)
            .local_set(ih);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.f.instructions().local_get(ih).local_get(ch).i32_ge_u().br_if(1);
        self.f.instructions().local_get(rh).local_get(ih).i32_add();
        self.f
            .instructions()
            .local_get(bh)
            .local_get(ih)
            .i32_const(8)
            .i32_mul()
            .i32_add()
            .i64_load(slot_memarg(0))
            .i32_wrap_i64()
            .i32_store8(byte_at());
        self.f
            .instructions()
            .local_get(ih)
            .i32_const(1)
            .i32_add()
            .local_set(ih)
            .br(0)
            .end()
            .end();
        self.f.instructions().local_get(rh);
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(Some(Lowered::owned(BYTES)))
    }

    fn lower_bytes_unary(&mut self, func: &str, x: &IrExpr) -> ArmResult {
        match func {
            "to_string" => self.lower_bytes_to_string(x),
            "to_string_lossy" => self.lower_bytes_lossy(x),
            "len" => self.lower_bytes_len(x),
            "from_list" => self.lower_bytes_from_list(x),
            _ => self.lower_bytes_new(x),
        }
    }

    fn lower_bytes_pair(&mut self, func: &str, a: &IrExpr, b: &IrExpr) -> ArmResult {
        match func {
            "__concat" => self.lower_bytes_concat(a, b),
            "chunks" => self.lower_bytes_chunks(a, b),
            "repeat" => self.lower_bytes_repeat(a, b),
            "split" => self.lower_bytes_split(a, b),
            _ => self.lower_bytes_get(a, b),
        }
    }

    fn lower_bytes_triple(&mut self, func: &str, a: &IrExpr, b: &IrExpr, c: &IrExpr) -> ArmResult {
        match func {
            "set" => self.lower_bytes_set_arm(a, b, c),
            _ => self.lower_bytes_slice(a, b, c),
        }
    }

    pub(crate) fn lower_bytes_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
        tail: bool,
    ) -> ArmResult {
        if args.iter().any(|a| self.placed_mem(a).is_some()) {
            return self.lower_placed_call(func, args);
        }
        if copies_block(func) {
            crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::BlockCopy);
        }
        if let Some(read) = func.strip_prefix("__").and_then(|f| f.strip_suffix(READ_OR_SUFFIX)) {
            return self.lower_bytes_read_or(read, args);
        }
        let func = match func.strip_prefix("__") {
            Some(f)
                if f == "chunks"
                    || f.starts_with("set_")
                    || (f.starts_with("read_") && !f.ends_with("_at") && !f.ends_with("_array")) =>
            {
                f
            }
            _ => func,
        };
        if let Some(out) = self.lower_bytes_rw(func, args)? {
            return Ok(out);
        }
        match byte_form_of(func, args) {
            Some(ByteForm::Copy(s)) => return self.lower_bytes_from_string(s),
            Some(ByteForm::Widen(b)) => return self.lower_bytes_to_list(b),
            None => {}
        }
        match (func, args) {
            ("to_string" | "to_string_lossy" | "len"
            | "from_list" | "zeros", [x]) => self.lower_bytes_unary(func, x),
            ("__concat" | "chunks" | "repeat" | "get" | "split", [a, b]) => {
                self.lower_bytes_pair(func, a, b)
            }
            ("set" | "slice", [a, b, c]) => self.lower_bytes_triple(func, a, b, c),
            (crate::emit::front_desugar::BYTES_GET_OR, [b, i, d]) => self.lower_bytes_get_or(b, i, d),
            (crate::emit::front_desugar::BYTES_ROOM, [b, i, w]) => self.lower_bytes_room_test(b, i, w),
            (crate::equal_run::BYTES_SAME8, [a, i, b, j]) => self.lower_bytes_same8(a, i, b, j),
            ("fill", [b, v]) => self.lower_bytes_fill(b, v),
            ("drop_end", [b, n]) => self.lower_bytes_drop_end(b, n),
            ("thaw", [x]) => self.lower_bytes_thaw(x),
            ("freeze", [b]) => self.lower_bytes_freeze(b),
            ("clear", [b]) => self.lower_bytes_clear(b),
            ("push", [b, v]) | ("append_u8", [b, v]) => self.lower_bytes_push(b, v),
            ("append_zeros", [b, n]) => self.lower_bytes_append_zeros(b, n),
            ("pad_start" | "pad_end", [b, target, v]) => {
                let left = func == "pad_start";
                self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
                let bh = self.hold_i32()?;
                self.f.instructions().local_set(bh);
                self.lower_arg(target, Some(INT), ArgMode::Borrow)?;
                let ht = self.hold_i64()?;
                self.f.instructions().local_set(ht);
                self.lower_arg(v, Some(INT), ArgMode::Borrow)?;
                let hv = self.hold_i64()?;
                let ho = self.hold_i32()?;
                let hp = self.hold_i32()?;
                let oom = self.pool.intern("Error: out of memory");
                let mut i = self.f.instructions();
                i.local_set(hv);
                i.local_get(ht);
                i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u();
                i.i64_le_s().if_(BlockType::Result(ValType::I32));
                i.local_get(bh).call(F_BLOCK_COPY);
                i.else_();
                i.local_get(ht).i64_const(0x7FFF_0000).i64_gt_s().if_(BlockType::Empty);
                i.i32_const(oom as i32).call(F_EPRINTLN_BLOCK);
                i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
                i.end();
                i.local_get(ht).i32_wrap_i64().call(F_ALLOC).local_set(ho);
                i.local_get(ht)
                    .i32_wrap_i64()
                    .local_get(bh)
                    .i32_load(len_memarg())
                    .i32_sub()
                    .local_set(hp);
                i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                if !left {
                    i.local_get(bh).i32_load(len_memarg()).i32_add();
                }
                i.local_get(hv).i32_wrap_i64();
                i.local_get(hp);
                i.memory_fill(0);
                i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                if left {
                    i.local_get(hp).i32_add();
                }
                i.local_get(bh).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(bh).i32_load(len_memarg());
                i.memory_copy(0, 0);
                i.local_get(ho);
                i.end();
                let _ = i;
                self.release_i32();
                self.release_i32();
                self.release_i64();
                self.release_i64();
                self.release_i32();
                Ok(Some(Lowered::owned(BYTES)))
            }
            ("copy_from", [dst, src, doff, soff, n]) => {
                let recv = self.bytes_recv("copy-from", dst)?;
                self.emit_read_bytes_recv(&recv, dst)?;
                let dh = self.hold_i32()?;
                self.f.instructions().local_set(dh);
                self.lower_arg(src, Some(BYTES), ArgMode::Borrow)?;
                let sh = self.hold_i32()?;
                self.f.instructions().local_set(sh);
                self.lower_arg(doff, Some(INT), ArgMode::Borrow)?;
                let hdo = self.hold_i64()?;
                self.f.instructions().local_set(hdo);
                self.lower_arg(soff, Some(INT), ArgMode::Borrow)?;
                let hso = self.hold_i64()?;
                self.f.instructions().local_set(hso);
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                let hn = self.hold_i64()?;
                let hl = self.hold_i32()?;
                let fixed = crate::bytes_copy::fixed_len(n);
                let limits = self.fixed_limits([dst, src], fixed);
                let mut i = self.f.instructions();
                i.local_set(hn);
                let to = |i: &mut wasm_encoder::InstructionSink<'_>| {
                    i.local_get(dh).local_get(hdo).i32_wrap_i64().i32_add();
                };
                if let Some(l) = fixed {
                    let from = |i: &mut wasm_encoder::InstructionSink<'_>| {
                        i.local_get(sh).local_get(hso).i32_wrap_i64().i32_add();
                    };
                    crate::bytes_copy::emit_fixed_arm(&mut i, &to, &from, ([hdo, hso], [dh, sh]), limits, l);
                }
                if fixed != Some(1) {
                    i.block(BlockType::Empty);
                    i.local_get(hdo);
                    i.local_get(dh).i32_load(len_memarg()).i64_extend_i32_u();
                    i.i64_ge_u().br_if(0);
                    i.local_get(hso);
                    i.local_get(sh).i32_load(len_memarg()).i64_extend_i32_u();
                    i.i64_ge_u().br_if(0);
                    i.local_get(hn).i64_const(0).i64_lt_s().br_if(0);
                    i.local_get(dh)
                        .i32_load(len_memarg())
                        .local_get(hdo)
                        .i32_wrap_i64()
                        .i32_sub();
                    i.local_get(hn).i32_wrap_i64();
                    i.local_get(hn).i32_wrap_i64();
                    i.local_get(dh)
                        .i32_load(len_memarg())
                        .local_get(hdo)
                        .i32_wrap_i64()
                        .i32_sub();
                    i.i32_gt_u().select();
                    i.local_set(hl);
                    i.local_get(sh)
                        .i32_load(len_memarg())
                        .local_get(hso)
                        .i32_wrap_i64()
                        .i32_sub();
                    i.local_get(hl);
                    i.local_get(hl);
                    i.local_get(sh)
                        .i32_load(len_memarg())
                        .local_get(hso)
                        .i32_wrap_i64()
                        .i32_sub();
                    i.i32_gt_u().select();
                    i.local_set(hl);
                    i.local_get(sh).local_get(hso).i32_wrap_i64().i32_add().local_set(sh);
                    let long = fixed.is_none().then(|| self.work.helper(crate::work::Helper::WindowMove));
                    crate::bytes_copy::emit_copy_under(
                        &mut i,
                        &to,
                        &|i| {
                            i.local_get(sh);
                        },
                        &|i| {
                            i.local_get(hl);
                        },
                        fixed,
                        long,
                    );
                    i.end();
                }
                if fixed.is_some() {
                    i.end();
                }
                i.local_get(dh);
                let _ = i;
                self.emit_bytes_writeback(&recv)?;
                self.release_i32();
                self.release_i64();
                self.release_i64();
                self.release_i64();
                self.release_i32();
                self.release_i32();
                Ok(None)
            }
            (f, _) if crate::bytes_append::is_member(f) => self.lower_bytes_append(f, args),
            ("copy_within", [b, s, e, d]) => self.lower_bytes_copy_within(b, s, e, d),
            (f, [b, ..])
                if (f.starts_with("append_") || f.starts_with("write_"))
                    && !almide_ir::mut_args::stdlib_fn_has_almide_body("bytes", f) =>
            {
                let recv = self.bytes_recv("append", b)?;
                match self.lower_linked_call("bytes", func, args, false)? {
                    Some(Lowered { ty: SliceTy::Scalar(Scalar::Bytes), .. }) => {}
                    other => return unsup(&format!("bytes-append-ret:{other:?}")),
                }
                self.emit_bytes_writeback_fresh(&recv)?;
                Ok(None)
            }
            _ => self.lower_linked_call("bytes", func, args, tail),
        }
    }

    fn lower_bytes_append_zeros(&mut self, b: &IrExpr, n: &IrExpr) -> ArmResult {
        let recv = self.bytes_recv("append-zeros", b)?;
        self.emit_read_bytes_recv(&recv, b)?;
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let grow = self.work.helper(crate::work::Helper::BytesAppendZeros);
        self.f.instructions().call(grow);
        self.emit_bytes_writeback(&recv)?;
        if let crate::bytes_recv::BytesRecv::Var { id, global, .. } = &recv {
            self.witness_mut_rebind(*id, *global);
        }
        Ok(None)
    }

    fn lower_bytes_push(&mut self, b: &IrExpr, v: &IrExpr) -> ArmResult {
        if self.emit_push_field_bytes(b, v)? {
            return Ok(None);
        }
        if let Some((id, path)) = crate::list_mut::record_field_receiver(b) {
            self.field_assign_with(&id, &path, false, |s, fty| {
                if fty != BYTES {
                    return unsup(&format!("bytes-push-of:{fty:?}"));
                }
                s.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
                s.f.instructions().call(F_BLOCK_COPY);
                s.lower_arg(v, Some(INT), ArgMode::Borrow)?;
                s.f.instructions().call(F_BYTES_PUSH);
                Ok(())
            })?;
            return Ok(None);
        }
        let recv = self.bytes_recv("push", b)?;
        self.emit_read_bytes_recv(&recv, b)?;
        self.lower_arg(v, Some(INT), ArgMode::Borrow)?;
        self.f.instructions().call(F_BYTES_PUSH);
        self.emit_bytes_writeback(&recv)?;
        if let crate::bytes_recv::BytesRecv::Var { id, global, .. } = &recv {
            self.witness_mut_rebind(*id, *global);
        }
        Ok(None)
    }
}

fn copies_block(func: &str) -> bool {
    matches!(func, "copy" | "to_bytes")
}
