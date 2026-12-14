use wasm_encoder::{BlockType, InstructionSink, MemArg};

use crate::*;

pub(crate) const LARGE_HEAD: u32 = 12;
const SPLIT: i32 = 65536;

fn word(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

fn walk(i: &mut InstructionSink<'_>, (pp, p, q): (u32, u32, u32), cond: impl Fn(&mut InstructionSink<'_>)) {
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    cond(i);
    i.i32_eqz().br_if(1);
    i.local_get(p).local_set(pp);
    i.local_get(q).local_set(p);
    i.local_get(q).i32_load(word(12)).local_set(q);
    i.br(0).end().end();
}

pub(crate) fn emit_lfree(i: &mut InstructionSink<'_>, (b, t): (u32, u32), (pp, p, q): (u32, u32, u32)) {
    i.i32_const(0).i32_load(word(LARGE_HEAD)).local_set(q);
    walk(i, (pp, p, q), |i| {
        i.local_get(q).i32_const(0).i32_ne();
        i.local_get(q).local_get(b).i32_lt_u();
        i.i32_and();
    });
    i.local_get(b).local_get(t).i32_add().local_get(q).i32_eq().if_(BlockType::Empty);
    i.local_get(t).local_get(q).i32_load(word(4)).i32_add().local_set(t);
    i.local_get(q).i32_load(word(12)).local_set(q);
    i.end();
    i.local_get(p).local_get(p).i32_load(word(4)).i32_add().local_get(b).i32_eq().if_(BlockType::Empty);
    i.local_get(t).local_get(p).i32_load(word(4)).i32_add().local_set(t);
    i.local_get(p).local_set(b);
    i.local_get(pp).local_set(p);
    i.end();
    i.local_get(b).i32_const(0).i32_store(word(0));
    i.local_get(b).local_get(t).i32_store(word(4));
    i.local_get(b).local_get(q).i32_store(word(12));
    i.local_get(p).local_get(b).i32_store(word(12));
}

pub(crate) fn emit_ltake(
    i: &mut InstructionSink<'_>,
    (want, len): (u32, u32),
    (pp, p, q, z, r): (u32, u32, u32, u32, u32),
    canonical: bool,
    reused: impl Fn(&mut InstructionSink<'_>),
) {
    if canonical {
        return;
    }
    i.i32_const(0).i32_load(word(LARGE_HEAD)).local_set(q);
    walk(i, (pp, p, q), |i| {
        i.local_get(q).i32_const(0).i32_ne();
        i.local_get(q).i32_load(word(4)).local_get(want).i32_lt_u();
        i.i32_and();
    });
    i.local_get(q).i32_const(0).i32_ne().if_(BlockType::Empty);
    {
        i.local_get(q).i32_load(word(4)).local_set(z);
        i.local_get(z).local_get(want).i32_sub().i32_const(SPLIT).i32_ge_u().if_(BlockType::Empty);
        i.local_get(q).local_get(want).i32_add().local_set(r);
        i.local_get(r).i32_const(0).i32_store(word(0));
        i.local_get(r).local_get(z).local_get(want).i32_sub().i32_store(word(4));
        i.local_get(r).local_get(q).i32_load(word(12)).i32_store(word(12));
        i.local_get(p).local_get(r).i32_store(word(12));
        i.local_get(want).local_set(z);
        i.else_();
        i.local_get(p).local_get(q).i32_load(word(12)).i32_store(word(12));
        i.end();
        reused(i);
        i.local_get(q).i32_const(1).i32_store(word(almide_layout::RC.offset));
        i.local_get(q).local_get(len).i32_store(word(almide_layout::LEN.offset));
        i.local_get(q)
            .local_get(z)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_sub()
            .i32_store(word(almide_layout::CAP.offset));
        crate::checked_alloc::emit_canary_set(i, q, len);
        i.local_get(q).return_();
    }
    i.end();
    i.local_get(p).local_get(p).i32_load(word(4)).i32_add().global_get(G_HEAP).i32_eq().if_(BlockType::Empty);
    i.local_get(pp).i32_const(0).i32_store(word(12));
    i.global_get(G_HEAP).global_get(G_HEAP_HIGH).i32_gt_u().if_(BlockType::Empty);
    i.global_get(G_HEAP).global_set(G_HEAP_HIGH);
    i.end();
    i.local_get(p).global_set(G_HEAP);
    i.end();
}
