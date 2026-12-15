use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::*;

pub(crate) fn emit_alloc(oom_msg: u32, counters: Option<u32>, canonical: bool, oom_probe: bool) -> Function {
    let (len, base, next, want, head) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let needed = 5u32;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(9, ValType::I32)]);
    let mut i = f.instructions();
    if let Some(c) = counters {
        bump_counter(&mut i, c + crate::alloc_count::COUNT);
        i.global_get(c + crate::alloc_count::BYTES)
            .local_get(len)
            .i64_extend_i32_u()
            .i64_add()
            .global_set(c + crate::alloc_count::BYTES);
    }
    crate::checked_alloc::emit_canary_reserve(&mut i, len);
    i.local_get(len)
        .i32_const(almide_layout::PAYLOAD as i32 + 3)
        .i32_add()
        .i32_const(-4)
        .i32_and()
        .local_set(want);
    i.local_get(want).local_get(len).i32_lt_u().if_(BlockType::Empty);
    emit_oom_die(&mut i, oom_msg, oom_probe);
    i.end();
    i.local_get(want).i32_const(16).i32_lt_u().if_(BlockType::Empty);
    i.i32_const(16).local_set(want);
    i.end();
    i.i32_const(28).local_get(want).i32_const(1).i32_sub().i32_clz().i32_sub().local_set(next);
    i.local_get(next).i32_const(FREELIST_CLASSES as i32).i32_lt_u().if_(BlockType::Empty);
    i.local_get(next)
        .i32_const(2)
        .i32_shl()
        .i32_const(FREELIST_BASE as i32)
        .i32_add()
        .local_set(next);
    crate::canonical_alloc::emit_class_head(&mut i, canonical, next, (head, 5, 6)).local_tee(head).if_(BlockType::Empty);
    if let Some(c) = counters {
        bump_counter(&mut i, c + crate::alloc_count::REUSED);
    }
    i.local_get(next);
    i.local_get(head).i32_load(word(almide_layout::PAYLOAD)).i32_store(word(0));
    i.local_get(head).i32_const(1).i32_store(word(almide_layout::RC.offset));
    i.local_get(head).local_get(len).i32_store(word(almide_layout::LEN.offset));
    i.local_get(head);
    i.i32_const(16)
        .local_get(next)
        .i32_const(FREELIST_BASE as i32)
        .i32_sub()
        .i32_const(2)
        .i32_shr_u()
        .i32_shl()
        .i32_const(almide_layout::PAYLOAD as i32)
        .i32_sub()
        .i32_store(word(almide_layout::CAP.offset));
    crate::checked_alloc::emit_canary_set(&mut i, head, len);
    i.local_get(head).return_();
    i.end();
    i.i32_const(28).local_get(want).i32_const(1).i32_sub().i32_clz().i32_sub().local_set(next);
    i.i32_const(16).local_get(next).i32_shl().local_set(want);
    if crate::checked_alloc::armed() {
        i.i32_const(0).local_set(5).i32_const(0).local_set(6);
    }
    crate::runtime_large::emit_ltake(&mut i, (want, len), (5, 6, 7, 8, 9), canonical, |i| {
        if let Some(c) = counters {
            bump_counter(i, c + crate::alloc_count::REUSED);
        }
    });
    i.else_();
    crate::runtime_large::emit_ltake(&mut i, (want, len), (5, 6, 7, 8, 9), canonical, |i| {
        if let Some(c) = counters {
            bump_counter(i, c + crate::alloc_count::REUSED);
        }
    });
    i.end();
    i.global_get(G_HEAP).local_set(base);
    i.local_get(base)
        .i32_const(almide_layout::PAYLOAD as i32)
        .i32_add()
        .local_get(len)
        .i32_add()
        .i32_const(3)
        .i32_add()
        .i32_const(-4)
        .i32_and()
        .local_set(next);
    i.local_get(want).i32_const(16 << (FREELIST_CLASSES - 1)).i32_le_u().if_(BlockType::Empty);
    i.local_get(base).local_get(want).i32_add().local_set(next);
    i.end();
    i.local_get(next).local_get(base).i32_lt_u().if_(BlockType::Empty);
    emit_oom_die(&mut i, oom_msg, oom_probe);
    i.end();
    i.local_get(next).memory_size(0).i32_const(16).i32_shl().i32_gt_u().if_(BlockType::Empty);
    i.local_get(next)
        .memory_size(0)
        .i32_const(16)
        .i32_shl()
        .i32_sub()
        .i32_const(65535)
        .i32_add()
        .i32_const(16)
        .i32_shr_u()
        .local_set(needed);
    i.local_get(needed).memory_size(0).i32_const(3).i32_shr_u().i32_add();
    i.memory_grow(0).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.local_get(needed)
        .memory_grow(0)
        .i32_const(0)
        .i32_lt_s()
        .if_(BlockType::Empty)
        .i32_const(oom_msg as i32)
        .call(F_EPRINTLN_BLOCK)
        .i32_const(1)
        .call(F_EXIT_IMPORT)
        .unreachable()
        .end();
    i.end();
    i.end();
    i.local_get(base).i32_const(1).i32_store(word(almide_layout::RC.offset));
    i.local_get(base).local_get(len).i32_store(word(almide_layout::LEN.offset));
    i.local_get(base)
        .local_get(want)
        .i32_const(almide_layout::PAYLOAD as i32)
        .i32_sub()
        .i32_store(word(almide_layout::CAP.offset));
    i.local_get(next).global_set(G_HEAP);
    crate::checked_alloc::emit_canary_set(&mut i, base, len);
    i.local_get(base);
    i.end();
    f
}

fn emit_oom_die(i: &mut wasm_encoder::InstructionSink<'_>, oom_msg: u32, oom_probe: bool) {
    if oom_probe {
        i.i32_const(-1).memory_grow(0).drop();
    }
    i.i32_const(oom_msg as i32).call(F_EPRINTLN_BLOCK);
    i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
}

pub(crate) fn emit_double_cap_sat(i: &mut wasm_encoder::InstructionSink<'_>, cap: u32) {
    i.i32_const(-1);
    i.local_get(cap).i32_const(1).i32_shl();
    i.local_get(cap).i32_const(0).i32_lt_s();
    i.select().local_set(cap);
}

pub(crate) fn emit_add_len_sat(i: &mut wasm_encoder::InstructionSink<'_>, a: u32, b: u32, dst: u32) {
    i.local_get(a).local_get(b).i32_add().local_set(dst);
    i.i32_const(-1);
    i.local_get(dst);
    i.local_get(dst).local_get(a).i32_lt_u();
    i.select().local_set(dst);
}

pub(crate) fn emit_free(counters: Option<u32>, canonical: bool) -> Function {
    let (block, total, class) = (0u32, 1u32, 2u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    if let Some(c) = counters {
        bump_counter(&mut i, c + crate::alloc_count::FREES);
    }
    crate::checked_alloc::emit_canary_check(&mut i, block);
    i.local_get(block)
        .i32_load(word(almide_layout::CAP.offset))
        .i32_const(almide_layout::PAYLOAD as i32 + 3)
        .i32_add()
        .i32_const(-4)
        .i32_and()
        .local_set(total);
    i.local_get(total).i32_const(16).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.i32_const(28).local_get(total).i32_const(1).i32_sub().i32_clz().i32_sub().local_set(class);
    i.local_get(class).i32_const(FREELIST_CLASSES as i32).i32_ge_u().if_(BlockType::Empty);
    crate::canonical_alloc::emit_large_release(&mut i, canonical, (block, total), (3, 4, 5));
    i.return_();
    i.end();
    i.local_get(class)
        .i32_const(2)
        .i32_shl()
        .i32_const(FREELIST_BASE as i32)
        .i32_add()
        .local_set(class);
    i.local_get(block);
    i.local_get(class).i32_load(word(0));
    i.i32_store(word(almide_layout::PAYLOAD));
    i.local_get(class).local_get(block).i32_store(word(0));
    crate::checked_alloc::emit_poison(&mut i, block, total);
    i.end();
    f
}

fn bump_counter(i: &mut wasm_encoder::InstructionSink<'_>, global: u32) {
    i.global_get(global).i64_const(1).i64_add().global_set(global);
}

pub(crate) fn emit_inc() -> Function {
    let block = 0u32;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block);
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_add();
    i.i32_store(word(almide_layout::RC.offset));
    i.end();
    f
}

pub(crate) fn emit_dec_flat() -> Function {
    let (block, rc) = (0u32, 1u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_sub().local_set(rc);
    i.local_get(rc).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).local_get(rc).i32_store(word(almide_layout::RC.offset));
    i.local_get(rc).i32_eqz().if_(BlockType::Empty);
    i.local_get(block).call(F_FREE);
    i.end();
    i.end();
    f
}

pub(crate) fn emit_drop_list(elem_dec: u32) -> Function {
    let (block, rc, p, end) = (0u32, 1u32, 2u32, 3u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_sub().local_set(rc);
    i.local_get(rc).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).local_get(rc).i32_store(word(almide_layout::RC.offset));
    i.local_get(rc).i32_eqz().if_(BlockType::Empty);
    i.local_get(block).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(p);
    i.local_get(p).local_get(block).i32_load(word(almide_layout::LEN.offset)).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).i32_load(word(0)).call(elem_dec);
    i.local_get(p).i32_const(4).i32_add().local_set(p);
    i.br(0).end().end();
    i.local_get(block).call(F_FREE);
    i.end();
    i.end();
    f
}

pub(crate) fn emit_drop_shape(slots: &[(u32, u32)], tagged: Option<(u32, Vec<(u32, Vec<(u32, u32)>)>)>) -> Function {
    let (block, rc) = (0u32, 1u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_sub().local_set(rc);
    i.local_get(rc).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).local_get(rc).i32_store(word(almide_layout::RC.offset));
    i.local_get(rc).i32_eqz().if_(BlockType::Empty);
    for &(off, dec) in slots {
        i.local_get(block).i32_load(word(almide_layout::PAYLOAD + off)).call(dec);
    }
    if let Some((tag_off, cases)) = tagged {
        for (tag, cslots) in cases {
            i.local_get(block).i32_load(word(almide_layout::PAYLOAD + tag_off)).i32_const(tag as i32).i32_eq();
            i.if_(BlockType::Empty);
            for (off, dec) in cslots {
                i.local_get(block).i32_load(word(almide_layout::PAYLOAD + off)).call(dec);
            }
            i.end();
        }
    }
    i.local_get(block).call(F_FREE);
    i.end();
    i.end();
    f
}

pub(crate) fn emit_drop_http_call() -> Function {
    let (block, rc) = (0u32, 1u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let dword = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_sub().local_set(rc);
    i.local_get(rc).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).local_get(rc).i32_store(word(almide_layout::RC.offset));
    i.local_get(rc).i32_eqz().if_(BlockType::Empty);
    i.i32_const(crate::fs_meta::OP_HTTP_CALL_DROP);
    i.i32_const(0);
    i.local_get(block).i64_load(dword(almide_layout::PAYLOAD)).i32_wrap_i64();
    i.i32_const(0).i32_const(0);
    i.call(F_FS_CALL).drop();
    i.local_get(block).call(F_FREE);
    i.end();
    i.end();
    f
}

pub(crate) fn emit_drop_map_spine(side_clear: u32) -> Function {
    let (block, rc) = (0u32, 1u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_sub().local_set(rc);
    i.local_get(rc).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).local_get(rc).i32_store(word(almide_layout::RC.offset));
    i.local_get(rc).i32_eqz().if_(BlockType::Empty);
    i.global_get(G_MAPIDX).if_(BlockType::Empty);
    i.local_get(block).i32_const(0).call(side_clear).drop();
    i.end();
    i.local_get(block).call(F_FREE);
    i.end();
    i.end();
    f
}

pub(crate) fn emit_drop_entries(stride: u32, slots: [Option<(u32, u32)>; 2], side_clear: u32) -> Function {
    let (block, rc, p, end) = (0u32, 1u32, 2u32, 3u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_sub().local_set(rc);
    i.local_get(rc).i32_const(-1).i32_eq().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).local_get(rc).i32_store(word(almide_layout::RC.offset));
    i.local_get(rc).i32_eqz().if_(BlockType::Empty);
    i.local_get(block).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(p);
    i.local_get(p).local_get(block).i32_load(word(almide_layout::LEN.offset)).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    for (off, dec) in slots.into_iter().flatten() {
        i.local_get(p).i32_load(word(off)).call(dec);
    }
    i.local_get(p).i32_const(stride as i32).i32_add().local_set(p);
    i.br(0).end().end();
    i.global_get(G_MAPIDX).if_(BlockType::Empty);
    i.local_get(block).i32_const(0).call(side_clear).drop();
    i.end();
    i.local_get(block).call(F_FREE);
    i.end();
    i.end();
    f
}

pub(crate) fn emit_inc_entries(stride: u32, slots: [Option<u32>; 2]) -> Function {
    let (block, nbytes, p, end) = (0u32, 1u32, 2u32, 3u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(p);
    i.local_get(p).local_get(nbytes).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    for off in slots.into_iter().flatten() {
        i.local_get(p).i32_load(word(off)).call(F_INC);
    }
    i.local_get(p).i32_const(stride as i32).i32_add().local_set(p);
    i.br(0).end().end();
    i.end();
    f
}

pub(crate) fn emit_copy_entries(inc_entries: u32) -> Function {
    let block = 0u32;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).call(F_BLOCK_COPY).local_tee(1);
    i.local_get(1).i32_load(word(almide_layout::LEN.offset)).call(inc_entries);
    i.local_get(1);
    i.end();
    f
}

pub(crate) fn emit_inc_shape(slots: &[(u32, u32)], tagged: Option<(u32, Vec<(u32, Vec<(u32, u32)>)>)>) -> Function {
    let block = 0u32;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([]);
    let mut i = f.instructions();
    for &(off, _) in slots {
        i.local_get(block).i32_load(word(almide_layout::PAYLOAD + off)).call(F_INC);
    }
    if let Some((tag_off, cases)) = tagged {
        for (tag, cslots) in cases {
            i.local_get(block).i32_load(word(almide_layout::PAYLOAD + tag_off)).i32_const(tag as i32).i32_eq();
            i.if_(BlockType::Empty);
            for (off, _) in cslots {
                i.local_get(block).i32_load(word(almide_layout::PAYLOAD + off)).call(F_INC);
            }
            i.end();
        }
    }
    i.end();
    f
}

pub(crate) fn emit_inc_elems() -> Function {
    let (block, p, end) = (0u32, 1u32, 2u32);
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(p);
    i.local_get(p).local_get(block).i32_load(word(almide_layout::LEN.offset)).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).i32_load(word(0)).call(F_INC);
    i.local_get(p).i32_const(4).i32_add().local_set(p);
    i.br(0).end().end();
    i.end();
    f
}

pub(crate) fn emit_copy_elems(inc_elems: u32) -> Function {
    let block = 0u32;
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).call(F_BLOCK_COPY).local_tee(1).call(inc_elems);
    i.local_get(1);
    i.end();
    f
}

pub(crate) fn emit_cow_elems(inc_elems: u32) -> (Function, crate::helper_sig::HelperSig) {
    use crate::helper_sig::{HelperSig, Mode};
    let block = 0u32;
    let mut sig = HelperSig::new(&[Mode::C]);
    let out = sig.object(None);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    sig.op(block as usize, 'm');
    sig.op(out, 'i');
    i.local_get(block).call(F_COW).local_tee(1).local_get(block).i32_ne().if_(BlockType::Empty);
    i.local_get(1).call(inc_elems);
    i.end();
    i.local_get(1);
    sig.op(out, 'm');
    i.end();
    (f, sig)
}

pub(crate) fn emit_drop_fn(ti: u32) -> Function {
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(0).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    i.return_();
    i.end();
    i.local_get(0);
    i.local_get(0).i32_load(word(almide_layout::PAYLOAD + crate::ENV_DROP_OFF));
    i.call_indirect(0, ti);
    i.end();
    f
}

#[path = "runtime_alloc_helpers.rs"]
mod helpers;
pub(crate) use helpers::{drop_layout_of, drop_shape_items, helper_body, helper_params, helper_result};

#[path = "runtime_alloc_cow.rs"]
mod cow;
pub(crate) use cow::{emit_cow, emit_map_reserve};

#[cfg(test)]
#[path = "runtime_alloc_cap_test.rs"]
mod cap_test;

#[cfg(test)]
mod tests {
    use wasm_encoder::{CodeSection, Function};

    fn body_bytes(f: &Function) -> Vec<u8> {
        let mut cs = CodeSection::new();
        cs.function(f);
        let mut out = Vec::new();
        use wasm_encoder::Encode as _;
        cs.encode(&mut out);
        out
    }

    #[test]
    fn runtime_trees_match_the_proof_transcription() {
        use std::collections::hash_map::DefaultHasher;
        use std::hash::{Hash, Hasher};
        let mut h = DefaultHasher::new();
        body_bytes(&super::emit_inc()).hash(&mut h);
        body_bytes(&super::emit_dec_flat()).hash(&mut h);
        body_bytes(&super::emit_free(None, false)).hash(&mut h);
        body_bytes(&super::emit_alloc(0, None, false, false)).hash(&mut h);
        let got = h.finish();
        assert_eq!(
            got, 0x7f0427122a1e931b,
            "runtime tree bytes drifted from the proofs/StructuralRuntime.v transcription (got {got:#x})"
        );
    }
}

#[cfg(test)]
mod byte_dump {
    #[test]
    #[ignore]
    fn dump_runtime_bytes() {
        use wasm_encoder::{CodeSection, Encode as _};
        for (name, f) in [
            ("inc", super::emit_inc()),
            ("dec_flat", super::emit_dec_flat()),
            ("free", super::emit_free(None, false)),
            ("alloc", super::emit_alloc(0, None, false, false)),
        ] {
            let mut cs = CodeSection::new();
            cs.function(&f);
            let mut out = Vec::new();
            cs.encode(&mut out);
            println!("{name}: {:?}", out);
        }
    }
}
