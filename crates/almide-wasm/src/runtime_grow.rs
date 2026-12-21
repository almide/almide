use wasm_encoder::{BlockType, Function, InstructionSink, MemArg, ValType};

use crate::helper_sig::{HelperSig, Mode};
use crate::runtime_large::LARGE_HEAD;
use crate::*;

const PAYLOAD: i32 = almide_layout::PAYLOAD as i32;
const TOP: i32 = -65536;
const CLASS_CEILING: i32 = 16 << (FREELIST_CLASSES - 1);

fn word(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

fn canary() -> i32 {
    if crate::checked_alloc::armed() { crate::checked_alloc::CANARY } else { 0 }
}

fn total_of(i: &mut InstructionSink<'_>, len: u32, total: u32) {
    i.local_get(len).i32_const(PAYLOAD + canary() + 15).i32_add().i32_const(-16).i32_and().local_set(total);
    i.local_get(total).i32_const(CLASS_CEILING).i32_le_u().if_(BlockType::Empty);
    i.i32_const(1).i32_const(32).local_get(total).i32_const(1).i32_sub().i32_clz().i32_sub().i32_shl().local_set(total);
    i.end();
}

fn room(i: &mut InstructionSink<'_>, (from, total, end): (u32, u32, u32), (pages, had, fresh): (u32, u32, u32)) {
    i.local_get(from).local_get(total).i32_add().local_set(end);
    i.local_get(end).local_get(from).i32_lt_u();
    i.local_get(end).i32_const(TOP).i32_gt_u().i32_or().if_(BlockType::Result(ValType::I32));
    i.i32_const(0);
    i.else_();
    i.local_get(end).i32_const(65535).i32_add().i32_const(16).i32_shr_u().local_set(pages);
    i.local_get(pages).memory_size(0).local_tee(had).i32_le_u().if_(BlockType::Result(ValType::I32));
    i.i32_const(1);
    i.else_();
    i.local_get(pages).local_get(had).i32_sub().memory_grow(0).i32_const(-1).i32_eq().if_(BlockType::Result(ValType::I32));
    i.i32_const(0);
    i.else_();
    i.local_get(had).i32_const(16).i32_shl().local_set(fresh);
    i.i32_const(1);
    i.end().end().end();
}

fn zero_until(i: &mut InstructionSink<'_>, (at, end, fresh): (u32, u32, u32)) {
    i.local_get(end).local_get(fresh).local_get(end).local_get(fresh).i32_lt_u().select().local_set(end);
    i.local_get(end).local_get(at).i32_gt_u().if_(BlockType::Empty);
    i.local_get(at).i32_const(0).local_get(end).local_get(at).i32_sub().memory_fill(0);
    i.end();
}

pub(crate) fn emit_bytes_append_zeros() -> (Function, HelperSig) {
    let (b, n, la, cap, nl, total) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let (end, pages, had, fresh, want) = (6u32, 7u32, 8u32, 9u32, 10u32);
    let (q, last, base, at) = (11u32, 12u32, 13u32, 14u32);
    let grown = (end, pages, had);
    let mut sig = HelperSig::new(&[Mode::C, Mode::B]);
    let fresh_obj = sig.object(None);
    let bo = b as usize;
    let mut f = Function::new([(13, ValType::I32)]);
    let mut i = f.instructions();
    i.i32_const(-1).local_set(fresh);
    i.local_get(b).i32_load(len_memarg()).local_tee(la).local_get(n).i32_wrap_i64().i32_add().local_set(nl);
    i.local_get(b).i32_load(word(almide_layout::CAP.offset)).local_set(cap);
    i.local_get(b).i32_const(PAYLOAD).i32_add().local_get(la).i32_add().local_set(at);

    i.local_get(nl).local_get(cap).i32_gt_u().if_(BlockType::Empty);
    i.local_get(b).i32_const(PAYLOAD + canary()).i32_add().local_get(cap).i32_add().global_get(G_HEAP).i32_eq().if_(BlockType::Empty);
    total_of(&mut i, nl, total);
    room(&mut i, (b, total, grown.0), (grown.1, grown.2, fresh));
    i.if_(BlockType::Empty);
    i.local_get(end).global_set(G_HEAP);
    i.local_get(total).i32_const(PAYLOAD + canary()).i32_sub().local_set(cap);
    i.local_get(b).local_get(cap).i32_store(word(almide_layout::CAP.offset));
    crate::checked_alloc::emit_canary_words(&mut i, b);
    i.end().end().end();

    i.local_get(nl).local_get(cap).i32_le_u().if_(BlockType::Empty);
    sig.branch();
    i.local_get(b).i32_const(PAYLOAD).i32_add().local_get(nl).i32_add().local_set(end);
    zero_until(&mut i, (at, end, fresh));
    i.local_get(b).local_get(nl).i32_store(word(almide_layout::LEN.offset));
    i.local_get(b).return_();
    sig.op(bo, 'm');
    sig.exit();
    i.end();
    sig.arm();
    sig.join();

    i.local_get(cap).local_get(cap).i32_const(3).i32_shr_u().i32_add().local_tee(want);
    i.local_get(nl).local_get(want).local_get(nl).i32_gt_u().select().local_set(want);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    total_of(&mut i, want, total);
    i.global_get(G_HEAP).local_set(base);
    if !crate::canonical_alloc::armed() {
        i.i32_const(0).local_set(last);
        i.i32_const(0).i32_load(word(LARGE_HEAD)).local_set(q);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(q).i32_eqz().br_if(1);
        i.local_get(q).i32_load(word(4)).local_get(total).i32_ge_u().br_if(3);
        i.local_get(q).local_tee(last).i32_load(word(12)).local_set(q);
        i.br(0).end().end();
        i.local_get(last).i32_const(0).i32_ne().if_(BlockType::Empty);
        i.local_get(last).local_get(last).i32_load(word(4)).i32_add().global_get(G_HEAP).i32_eq().if_(BlockType::Empty);
        i.local_get(last).local_set(base);
        i.end().end();
    }
    room(&mut i, (base, total, grown.0), (grown.1, grown.2, fresh));
    i.memory_size(0).i32_const(65536).i32_lt_u().i32_and().br_if(1);
    i.local_get(want).local_get(nl).i32_eq().if_(BlockType::Empty);
    sig.branch();
    i.local_get(b).return_();
    sig.op(bo, 'm');
    sig.exit();
    i.end();
    sig.arm();
    sig.join();
    i.local_get(nl).local_set(want);
    i.br(0).end().end();

    i.local_get(want).call(F_ALLOC).local_set(base);
    sig.op(fresh_obj, 'i');
    i.local_get(base).i32_const(PAYLOAD).i32_add();
    i.local_get(b).i32_const(PAYLOAD).i32_add();
    i.local_get(la);
    i.call(F_COPY);
    i.local_get(base).i32_const(PAYLOAD).i32_add().local_get(la).i32_add().local_set(at);
    i.local_get(base).i32_const(PAYLOAD).i32_add().local_get(nl).i32_add().local_set(end);
    zero_until(&mut i, (at, end, fresh));
    i.local_get(base).local_get(nl).i32_store(word(almide_layout::LEN.offset));
    i.local_get(b).call(F_DEC_FLAT);
    sig.rc(bo, 'd');
    i.local_get(base);
    sig.op(fresh_obj, 'm');
    i.end();
    (f, sig)
}
