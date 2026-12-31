use almide_ir::IrExpr;
use wasm_encoder::{BlockType, MemArg, ValType};

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn str_byte() -> MemArg {
    MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

impl Emitter<'_> {
    pub(crate) fn lower_string_pad(
        &mut self,
        s: &IrExpr,
        w: &IrExpr,
        pad: &IrExpr,
        at_start: bool,
    ) -> ArmResult {
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        let hs = self.hold_i32()?;
        self.f.instructions().local_set(hs);
        self.lower_arg(w, Some(INT), ArgMode::Borrow)?;
        let hw = self.hold_i64()?;
        self.f.instructions().local_set(hw);
        self.lower_arg(pad, Some(STR), ArgMode::Borrow)?;
        let hp = self.hold_i32()?;
        let hl = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let hsc = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hb = self.hold_i32()?;
        let oom = self.pool.intern("Error: out of memory");
        let mut i = self.f.instructions();
        i.local_set(hp);
        i.local_get(hs).i32_load(len_memarg()).local_set(hl);
        i.i32_const(0).local_set(hsc);
        i.i32_const(0).local_set(hk);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hk).local_get(hl).i32_ge_u().br_if(1);
        let site = self.str_loop_exit();
        self.f.instructions().local_get(hsc);
        self.str_byte_at(site, hs, Some(hk));
        i = self.f.instructions();
        i.i32_const(6).i32_shr_u().i32_const(2).i32_ne().i32_add();
        i.local_set(hsc);
        i.local_get(hk).i32_const(1).i32_add().local_set(hk);
        i.br(0).end().end();
        i.local_get(hw).local_get(hsc).i64_extend_i32_u().i64_le_s();
        i.if_(BlockType::Result(ValType::I32));
        i.local_get(hl).call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hs).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hl);
        i.memory_copy(0, 0);
        i.local_get(hb);
        i.else_();
        i.local_get(hw).i64_const(i32::MAX as i64).i64_gt_s();
        i.if_(BlockType::Empty);
        i.i32_const(oom as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.local_get(hw).i32_wrap_i64().local_get(hsc).i32_sub().local_set(hn);
        i.local_get(hp).i32_load(len_memarg()).i32_eqz();
        i.if_(BlockType::Result(ValType::I32));
        let site = self.str_test();
        i = self.f.instructions();
        i.i32_const(1);
        i.else_();
        self.str_byte_at(site, hp, None);
        i = self.f.instructions();
        i.local_set(hk);
        i.i32_const(1);
        i.local_get(hk).i32_const(0xC0).i32_ge_u().i32_add();
        i.local_get(hk).i32_const(0xE0).i32_ge_u().i32_add();
        i.local_get(hk).i32_const(0xF0).i32_ge_u().i32_add();
        i.end();
        i.local_set(hk);
        i.local_get(hn).i64_extend_i32_s();
        i.local_get(hk).i64_extend_i32_s();
        i.i64_mul();
        i.local_get(hl).i64_extend_i32_s();
        i.i64_add();
        i.i64_const(i32::MAX as i64).i64_gt_s();
        i.if_(BlockType::Empty);
        i.i32_const(oom as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.local_get(hn).local_get(hk).i32_mul().local_get(hl).i32_add();
        i.call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        if !at_start {
            i.local_tee(hsc);
            i.local_get(hs).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hl);
            i.memory_copy(0, 0);
            i.local_get(hsc).local_get(hl).i32_add();
        }
        i.local_set(hsc);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hn).i32_const(0).i32_le_s().br_if(1);
        i.local_get(hp).i32_load(len_memarg()).i32_eqz();
        i.if_(BlockType::Empty);
        i.local_get(hsc).i32_const(32).i32_store8(MemArg {
            offset: 0,
            align: 0,
            target: wasm_encoder::MemArgTarget::Memory(0), ordering: None,
        });
        i.else_();
        i.local_get(hsc);
        i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hk);
        i.memory_copy(0, 0);
        i.end();
        i.local_get(hsc).local_get(hk).i32_add().local_set(hsc);
        i.local_get(hn).i32_const(1).i32_sub().local_set(hn);
        i.br(0).end().end();
        if at_start {
            i.local_get(hsc);
            i.local_get(hs).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hl);
            i.memory_copy(0, 0);
        }
        i.local_get(hb);
        i.end();
        let _ = i;
        for _ in 0..6 {
            self.release_i32();
        }
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(STR)))
    }

    pub(crate) fn lower_string_lines(&mut self, s: &IrExpr) -> ArmResult {
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        let hs = self.hold_i32()?;
        let hl = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let hst = self.hold_i32()?;
        let he = self.hold_i32()?;
        let hb = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hs);
        i.local_get(hs).i32_load(len_memarg()).local_set(hl);
        i.i32_const(0).call(F_ALLOC).local_set(hacc);
        i.i32_const(0).local_set(hk);
        i.i32_const(0).local_set(hst);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hk).local_get(hl).i32_ge_u().br_if(1);
        let site = self.str_loop_exit();
        let site_cr = self.str_loop_exit();
        self.str_byte_at(site, hs, Some(hk));
        i = self.f.instructions();
        i.i32_const(10).i32_eq().if_(BlockType::Empty);
        i.local_get(hk).local_set(he);
        i.local_get(he).local_get(hst).i32_gt_u();
        i.if_(BlockType::Empty);
        i.local_get(hs)
            .local_get(he)
            .i32_add()
            .i32_const(1)
            .i32_sub()
            .i32_load8_u(str_byte());
        self.str_read(site_cr);
        i = self.f.instructions();
        i.i32_const(13).i32_eq().if_(BlockType::Empty);
        i.local_get(he).i32_const(1).i32_sub().local_set(he);
        i.end();
        i.end();
        i.local_get(he).local_get(hst).i32_sub().call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hs)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hst)
            .i32_add();
        i.local_get(he).local_get(hst).i32_sub();
        i.memory_copy(0, 0);
        i.local_get(hacc).local_get(hb).call(F_LIST_PUSH_4).local_set(hacc);
        i.local_get(hk).i32_const(1).i32_add().local_set(hst);
        i.end();
        i.local_get(hk).i32_const(1).i32_add().local_set(hk);
        i.br(0).end().end();
        i.local_get(hst).local_get(hl).i32_lt_u().if_(BlockType::Empty);
        i.local_get(hl).local_get(hst).i32_sub().call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hs)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hst)
            .i32_add();
        i.local_get(hl).local_get(hst).i32_sub();
        i.memory_copy(0, 0);
        i.local_get(hacc).local_get(hb).call(F_LIST_PUSH_4).local_set(hacc);
        i.end();
        i.local_get(hacc);
        let _ = i;
        for _ in 0..7 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(STR)))))
    }

    pub(crate) fn lower_string_chars(&mut self, s: &IrExpr) -> ArmResult {
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        let hs = self.hold_i32()?;
        let hl = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hb = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hs);
        i.local_get(hs).i32_load(len_memarg()).local_set(hl);
        i.i32_const(0).call(F_ALLOC).local_set(hacc);
        self.fw_empty_site();
        i = self.f.instructions();
        i.i32_const(0).local_set(hk);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hk).local_get(hl).i32_ge_u().br_if(1);
        let site = self.str_loop_exit();
        self.str_byte_at(site, hs, Some(hk));
        i = self.f.instructions();
        i.local_set(hw);
        i.i32_const(1);
        i.local_get(hw).i32_const(0xC0).i32_ge_u().i32_add();
        i.local_get(hw).i32_const(0xE0).i32_ge_u().i32_add();
        i.local_get(hw).i32_const(0xF0).i32_ge_u().i32_add();
        i.local_set(hw);
        i.local_get(hw).call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hs)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hk)
            .i32_add();
        i.local_get(hw);
        i.memory_copy(0, 0);
        i.local_get(hacc).local_get(hb).call(F_LIST_PUSH_4).local_set(hacc);
        i.local_get(hk).local_get(hw).i32_add().local_set(hk);
        i.br(0).end().end();
        i.local_get(hacc);
        let _ = i;
        for _ in 0..6 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(STR)))))
    }

    pub(crate) fn lower_string_capitalize(
        &mut self,
        s: &IrExpr,
    ) -> ArmResult {
        let Some(fi) = self.resolve_qualified("string.to_upper") else {
            return unsup("capitalize:to-upper-unlinked");
        };
        let info = &self.table.infos[fi];
        if info.refuse.is_some() || info.ret != Some(STR) {
            return unsup("capitalize:to-upper-impl");
        }
        let upper_idx = info.wasm_index;
        self.calls.insert(fi);
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        let hs = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hb = self.hold_i32()?;
        let hu = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hs);
        i.local_get(hs).i32_load(len_memarg()).i32_eqz();
        i.if_(BlockType::Result(ValType::I32));
        let site = self.str_test();
        i = self.f.instructions();
        i.i32_const(0).call(F_ALLOC);
        i.else_();
        self.str_byte_at(site, hs, None);
        i = self.f.instructions();
        i.local_set(hw);
        i.i32_const(1);
        i.local_get(hw).i32_const(0xC0).i32_ge_u().i32_add();
        i.local_get(hw).i32_const(0xE0).i32_ge_u().i32_add();
        i.local_get(hw).i32_const(0xF0).i32_ge_u().i32_add();
        i.local_set(hw);
        i.local_get(hw).call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hs).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hw);
        i.memory_copy(0, 0);
        i.local_get(hb).call(upper_idx).local_set(hu);
        i.local_get(hu);
        i.local_get(hs).i32_load(len_memarg()).local_get(hw).i32_sub();
        i.call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hs)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hw)
            .i32_add();
        i.local_get(hs).i32_load(len_memarg()).local_get(hw).i32_sub();
        i.memory_copy(0, 0);
        i.local_get(hb).call(F_CONCAT);
        i.local_get(hu).call(F_DEC_FLAT);
        i.local_get(hb).call(F_DEC_FLAT);
        let _ = i;
        self.arm_temp_released();
        self.arm_temp_released();
        let mut i = self.f.instructions();
        i.end();
        let _ = i;
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(STR)))
    }

    pub(crate) fn lower_string_codepoint(
        &mut self,
        s: &IrExpr,
    ) -> ArmResult {
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        let hs = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hcp = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hs);
        i.local_get(hs).i32_load(len_memarg()).i32_eqz();
        i.if_(BlockType::Result(ValType::I32));
        let site = self.str_test();
        i = self.f.instructions();
        i.i32_const(0);
        i.else_();
        self.str_byte_at(site, hs, None);
        i = self.f.instructions();
        i.local_set(hcp);
        i.i32_const(1);
        i.local_get(hcp).i32_const(0xC0).i32_ge_u().i32_add();
        i.local_get(hcp).i32_const(0xE0).i32_ge_u().i32_add();
        i.local_get(hcp).i32_const(0xF0).i32_ge_u().i32_add();
        i.local_set(hw);
        i.local_get(hs).i32_load(len_memarg()).local_get(hw).i32_ne();
        i.if_(BlockType::Result(ValType::I32));
        i.i32_const(0);
        i.else_();
        i.local_get(hcp);
        i.i32_const(0xFF);
        i.local_get(hw).i32_const(1).i32_add();
        i.local_get(hw).i32_const(1).i32_gt_u().i32_mul();
        i.i32_shr_u();
        i.i32_and().local_set(hcp);
        i.i32_const(1).local_set(hk);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hk).local_get(hw).i32_ge_u().br_if(1);
        let site = self.str_loop_exit();
        self.f.instructions().local_get(hcp).i32_const(6).i32_shl();
        self.str_byte_at(site, hs, Some(hk));
        i = self.f.instructions();
        i.i32_const(0x3F).i32_and().i32_or().local_set(hcp);
        i.local_get(hk).i32_const(1).i32_add().local_set(hk);
        i.br(0).end().end();
        i.i32_const(8).call(F_ALLOC).local_tee(hk);
        let built = self.fw_opt_site(INT);
        self.f.instructions().local_get(hcp).i64_extend_i32_u();
        self.store_built_opt(built, INT);
        i = self.f.instructions();
        i.local_get(hk);
        i.end();
        i.end();
        let _ = i;
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(INT)))))
    }

    pub(crate) fn lower_string_first_last(
        &mut self,
        last: bool,
        s: &IrExpr,
    ) -> ArmResult {
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        let hs = self.hold_i32()?;
        let hp = self.hold_i32()?;
        let hl = self.hold_i32()?;
        let hb = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hs);
        i.local_get(hs).i32_load(len_memarg()).i32_eqz();
        i.if_(BlockType::Result(ValType::I32));
        let site = if last { None } else { self.str_test() };
        i = self.f.instructions();
        i.i32_const(almide_layout::NULL_ADDR as i32);
        i.else_();
        if last {
            i.local_get(hs).i32_load(len_memarg()).i32_const(1).i32_sub().local_set(hp);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hp).i32_eqz().br_if(1);
            let walk = self.str_loop_exit();
            self.str_byte_at(walk, hs, Some(hp));
            i = self.f.instructions();
            i.i32_const(0xC0).i32_and().i32_const(0x80).i32_ne().br_if(1);
            i.local_get(hp).i32_const(1).i32_sub().local_set(hp);
            i.br(0).end().end();
            i.local_get(hs).i32_load(len_memarg()).local_get(hp).i32_sub().local_set(hl);
        } else {
            i.i32_const(0).local_set(hp);
            self.str_byte_at(site, hs, None);
            i = self.f.instructions();
            i.local_set(hl);
            i.i32_const(1);
            i.local_get(hl).i32_const(0xC0).i32_ge_u().i32_add();
            i.local_get(hl).i32_const(0xE0).i32_ge_u().i32_add();
            i.local_get(hl).i32_const(0xF0).i32_ge_u().i32_add();
            i.local_set(hl);
        }
        i.local_get(hl).call(F_ALLOC).local_set(hb);
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hs).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_get(hp).i32_add();
        i.local_get(hl);
        i.memory_copy(0, 0);
        i.i32_const(4).call(F_ALLOC).local_tee(hp).local_get(hb);
        i.i32_store(slot_memarg(almide_layout::OPTION_FIELD));
        i.local_get(hp);
        i.end();
        let _ = i;
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(STR)))))
    }

    pub(crate) fn lower_string_reverse(&mut self, s: &IrExpr) -> ArmResult {
        self.lower_arg(s, Some(STR), ArgMode::Borrow)?;
        let hs = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let hl = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hs);
        i.local_get(hs).i32_load(len_memarg()).local_set(hn);
        i.local_get(hn).call(F_ALLOC).local_set(ho);
        i.i32_const(0).local_set(hc);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hc).local_get(hn).i32_ge_u().br_if(1);
        let site = self.str_loop_exit();
        self.str_byte_at(site, hs, Some(hc));
        i = self.f.instructions();
        i.local_set(hl);
        i.i32_const(1);
        i.local_get(hl).i32_const(0xC0).i32_ge_u().i32_add();
        i.local_get(hl).i32_const(0xE0).i32_ge_u().i32_add();
        i.local_get(hl).i32_const(0xF0).i32_ge_u().i32_add();
        i.local_set(hl);
        i.local_get(ho)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hn)
            .i32_add()
            .local_get(hc)
            .i32_sub()
            .local_get(hl)
            .i32_sub();
        i.local_get(hs).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_get(hc).i32_add();
        i.local_get(hl);
        i.memory_copy(0, 0);
        i.local_get(hc).local_get(hl).i32_add().local_set(hc);
        i.br(0).end().end();
        i.local_get(ho);
        let _ = i;
        for _ in 0..5 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(STR)))
    }
}
