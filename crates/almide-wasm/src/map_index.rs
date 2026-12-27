use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::emitter::Emitter;
use crate::work::Helper;
use crate::*;

pub(crate) const INDEX_THRESHOLD: u32 = 16;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum IdxKey {
    Int,
    Str,
    Deep(DeepKey),
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct DeepKey {
    pub(crate) scan: u32,
    pub(crate) cmp: u32,
    pub(crate) hash: u32,
}

pub(crate) fn index_key(k: SliceTy) -> Option<IdxKey> {
    match k {
        INT => Some(IdxKey::Int),
        STR => Some(IdxKey::Str),
        _ => None,
    }
}

impl IdxKey {
    pub(crate) fn needle(self) -> ValType {
        match self {
            IdxKey::Int => ValType::I64,
            IdxKey::Str | IdxKey::Deep(_) => ValType::I32,
        }
    }
    fn scan(self) -> u32 {
        match self {
            IdxKey::Int => F_SCAN_W64,
            IdxKey::Str => F_SCAN_STR,
            IdxKey::Deep(d) => d.scan,
        }
    }
    pub(crate) fn is_handle(self) -> bool {
        matches!(self, IdxKey::Str | IdxKey::Deep(_))
    }
}

pub(crate) fn w(offset: u32) -> MemArg {
    MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

const PAIRS: u32 = almide_layout::PAYLOAD + 8;
pub(crate) const SLOTS: u32 = almide_layout::PAYLOAD + 12;
pub(crate) const DEAD: u32 = almide_layout::PAYLOAD + 8;
const HDR_WORDS: i32 = 8;
pub(crate) const IDX_HDR: i32 = 12;
pub(crate) const TOMB: i32 = -1;
const FIRST_SIDE_CAP: i32 = 64;

fn addr_hash(i: &mut wasm_encoder::InstructionSink<'_>, addr: u32, mask: u32, h: u32) {
    i.local_get(addr)
        .i32_const(2)
        .i32_shr_u()
        .i32_const(0x9E37_79B1_u32 as i32)
        .i32_mul()
        .local_tee(h)
        .i32_const(15)
        .i32_shr_u()
        .local_get(h)
        .i32_xor()
        .local_get(mask)
        .i32_and()
        .local_set(h);
}

pub(crate) fn emit_side_get() -> Function {
    let (block, s, mask, h, p, k) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    i.global_get(G_MAPIDX).local_tee(s).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(s).i32_load(w(almide_layout::PAYLOAD)).local_set(mask);
    addr_hash(&mut i, block, mask, h);
    i.loop_(BlockType::Empty);
    i.local_get(s).local_get(h).i32_const(3).i32_shl().i32_add().local_tee(p);
    i.i32_load(w(PAIRS)).local_tee(k).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(k).local_get(block).i32_eq().if_(BlockType::Empty);
    i.local_get(p).i32_load(w(PAIRS + 4)).return_();
    i.end();
    i.local_get(h).i32_const(1).i32_add().local_get(mask).i32_and().local_set(h);
    i.br(0);
    i.end();
    i.i32_const(0);
    i.end();
    f
}

pub(crate) fn emit_side_raw() -> Function {
    let (s, block, val, mask, h, p, k) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32);
    let mut f = Function::new([(4, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(s).i32_load(w(almide_layout::PAYLOAD)).local_set(mask);
    addr_hash(&mut i, block, mask, h);
    i.loop_(BlockType::Empty);
    i.local_get(s).local_get(h).i32_const(3).i32_shl().i32_add().local_tee(p);
    i.i32_load(w(PAIRS)).local_tee(k).local_get(block).i32_eq().if_(BlockType::Empty);
    i.local_get(p).local_get(val).i32_store(w(PAIRS + 4));
    i.i32_const(0).return_();
    i.end();
    i.local_get(k).i32_eqz().if_(BlockType::Empty);
    i.local_get(p).local_get(block).i32_store(w(PAIRS));
    i.local_get(p).local_get(val).i32_store(w(PAIRS + 4));
    i.local_get(s);
    i.local_get(s).i32_load(w(almide_layout::PAYLOAD + 4)).i32_const(1).i32_add();
    i.i32_store(w(almide_layout::PAYLOAD + 4));
    i.i32_const(1).return_();
    i.end();
    i.local_get(h).i32_const(1).i32_add().local_get(mask).i32_and().local_set(h);
    i.br(0);
    i.end();
    i.i32_const(0);
    i.end();
    f
}

fn remove_side_row(i: &mut wasm_encoder::InstructionSink<'_>, block: u32, [s, mask, k, p, h]: [u32; 5]) {
    let row = |i: &mut wasm_encoder::InstructionSink<'_>| {
        i.local_get(s).local_get(h).i32_const(3).i32_shl().i32_add();
    };
    let step = |i: &mut wasm_encoder::InstructionSink<'_>| {
        i.local_get(h).i32_const(1).i32_add().local_get(mask).i32_and().local_set(h);
    };
    i.global_get(G_MAPIDX).local_tee(s).i32_eqz().if_(BlockType::Empty).i32_const(0).return_().end();
    i.local_get(s).i32_load(w(almide_layout::PAYLOAD)).local_set(mask);
    addr_hash(i, block, mask, h);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    row(i);
    i.local_tee(p).i32_load(w(PAIRS)).local_tee(k).i32_eqz().if_(BlockType::Empty).i32_const(0).return_().end();
    i.local_get(k).local_get(block).i32_eq().br_if(1);
    step(i);
    i.br(0).end().end();
    i.loop_(BlockType::Empty);
    step(i);
    row(i);
    i.i32_load(w(PAIRS)).local_tee(k).if_(BlockType::Empty);
    addr_hash(i, k, mask, block);
    i.local_get(h).local_get(block).i32_sub().local_get(mask).i32_and();
    i.local_get(h).local_get(p).local_get(s).i32_sub().i32_const(3).i32_shr_u().i32_sub().local_get(mask).i32_and();
    i.i32_ge_u().if_(BlockType::Empty);
    i.local_get(p);
    row(i);
    i.i64_load(w(PAIRS)).i64_store(w(PAIRS));
    row(i);
    i.local_set(p);
    i.end();
    i.br(1).end().end();
    i.local_get(p).i64_const(0).i64_store(w(PAIRS));
    i.local_get(s).local_get(s).i32_load(w(almide_layout::PAYLOAD + 4)).i32_const(1).i32_sub().i32_store(w(almide_layout::PAYLOAD + 4));
    i.i32_const(0).return_();
}

pub(crate) fn emit_side_set(raw: u32) -> Function {
    let (block, val, s, cap, n, p, end) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32);
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(val).i32_eqz().if_(BlockType::Empty);
    remove_side_row(&mut i, block, [s, cap, n, p, end]);
    i.end();
    i.global_get(G_MAPIDX).local_tee(s).i32_eqz().if_(BlockType::Empty);
    i.i32_const(HDR_WORDS + FIRST_SIDE_CAP * 8).call(F_ALLOC).local_set(s);
    i.local_get(s).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.i32_const(0).i32_const(HDR_WORDS + FIRST_SIDE_CAP * 8).memory_fill(0);
    i.local_get(s).i32_const(FIRST_SIDE_CAP - 1).i32_store(w(almide_layout::PAYLOAD));
    i.local_get(s).global_set(G_MAPIDX);
    i.end();
    i.local_get(s).local_get(block).local_get(val).call(raw).drop();
    i.local_get(s).i32_load(w(almide_layout::PAYLOAD)).i32_const(1).i32_add().local_set(cap);
    i.local_get(s).i32_load(w(almide_layout::PAYLOAD + 4)).i32_const(1).i32_shl();
    i.local_get(cap).i32_gt_u().if_(BlockType::Empty);
    i.i32_const(HDR_WORDS).local_get(cap).i32_const(4).i32_shl().i32_add().call(F_ALLOC).local_set(n);
    i.local_get(n).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.i32_const(0).i32_const(HDR_WORDS).local_get(cap).i32_const(4).i32_shl().i32_add().memory_fill(0);
    i.local_get(n).local_get(cap).i32_const(1).i32_shl().i32_const(1).i32_sub();
    i.i32_store(w(almide_layout::PAYLOAD));
    i.local_get(s).i32_const(PAIRS as i32).i32_add().local_tee(p);
    i.local_get(cap).i32_const(3).i32_shl().i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).i32_load(w(0)).if_(BlockType::Empty);
    i.local_get(p).i32_load(w(4)).if_(BlockType::Empty);
    i.local_get(n).local_get(p).i32_load(w(0)).local_get(p).i32_load(w(4)).call(raw).drop();
    i.end();
    i.end();
    i.local_get(p).i32_const(8).i32_add().local_set(p);
    i.br(0).end().end();
    i.local_get(n).global_set(G_MAPIDX);
    i.local_get(s).call(F_FREE);
    i.end();
    i.i32_const(0);
    i.end();
    f
}

pub(crate) fn emit_hash_int() -> Function {
    let mut f = Function::new([]);
    f.instructions()
        .local_get(0)
        .i64_const(0x9E37_79B9_7F4A_7C15_u64 as i64)
        .i64_mul()
        .i64_const(32)
        .i64_shr_u()
        .i32_wrap_i64()
        .end();
    f
}

pub(crate) const HASH_STR_MUL: u64 = 0x9E37_79B1;

pub(crate) fn emit_hash_str() -> Function {
    let (s, len, p, h) = (0u32, 1u32, 2u32, 3u32);
    let at = |offset: u32| MemArg { offset: u64::from(offset), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32), (1, ValType::I64)]);
    let mut i = f.instructions();
    i.local_get(s).i32_load(len_memarg()).local_tee(len).i64_extend_i32_u().local_set(h);
    i.local_get(s).i32_const(almide_layout::PAYLOAD as i32 - 8).i32_add().local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(len).i32_const(8).i32_le_u().br_if(1);
    i.local_get(h).local_get(p).i64_load(at(8)).i64_xor().i64_const(HASH_STR_MUL as i64).i64_mul().local_set(h);
    i.local_get(p).i32_const(8).i32_add().local_set(p);
    i.local_get(len).i32_const(8).i32_sub().local_set(len);
    i.br(0).end().end();
    i.local_get(len).if_(BlockType::Empty);
    i.local_get(h);
    i.local_get(p).local_get(len).i32_add().i64_load(at(0));
    i.local_get(len).i32_const(-8).i32_mul().i64_extend_i32_u().i64_shr_u();
    i.i64_xor().i64_const(HASH_STR_MUL as i64).i64_mul().local_set(h);
    i.end();
    i.local_get(h).i64_const(32).i64_shr_u().local_get(h).i64_xor();
    i.i64_const(HASH_STR_MUL as i64).i64_mul().i64_const(32).i64_shr_u().i32_wrap_i64();
    i.end();
    f
}

pub(crate) fn load_key(i: &mut wasm_encoder::InstructionSink<'_>, key: IdxKey) {
    match key {
        IdxKey::Int => i.i64_load(w(0)),
        IdxKey::Str | IdxKey::Deep(_) => i.i32_load(w(0)),
    };
}

pub(crate) fn probe_empty_counted(
    i: &mut wasm_encoder::InstructionSink<'_>,
    index: u32,
    mask: u32,
    h: u32,
    q: u32,
    steps: Option<u32>,
) {
    if let Some(n) = steps {
        i.i32_const(0).local_set(n);
    }
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(index).local_get(h).i32_const(2).i32_shl().i32_add().local_tee(q);
    i.i32_load(w(SLOTS)).i32_eqz().br_if(1);
    if let Some(n) = steps {
        i.local_get(n).i32_const(1).i32_add().local_set(n);
    }
    i.local_get(h).i32_const(1).i32_add().local_get(mask).i32_and().local_set(h);
    i.br(0).end().end();
}

pub(crate) fn if_flooded(i: &mut wasm_encoder::InstructionSink<'_>, steps: u32, then: impl FnOnce(&mut wasm_encoder::InstructionSink<'_>)) {
    i.local_get(steps).i32_const(crate::map_ordered::FLOOD_PROBES).i32_gt_u().if_(BlockType::Empty);
    then(i);
    i.end();
}

pub(crate) fn emit_build(key: IdxKey, hash: u32, ord_build: u32) -> Function {
    let (block, esz, koff) = (0u32, 1u32, 2u32);
    let (len, cap, idx, p, end, ord, h, q, mask, steps) = (3u32, 4u32, 5u32, 6u32, 7u32, 8u32, 9u32, 10u32, 11u32, 12u32);
    let mut f = Function::new([(10, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).i32_load(len_memarg()).local_set(len);
    i.i32_const(32).local_set(cap);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cap).local_get(len).local_get(esz).i32_div_u().i32_const(1).i32_shl().i32_ge_u().br_if(1);
    i.local_get(cap).i32_const(1).i32_shl().local_set(cap);
    i.br(0).end().end();
    i.i32_const(IDX_HDR).local_get(cap).i32_const(2).i32_shl().i32_add().call(F_ALLOC).local_set(idx);
    i.local_get(idx).i32_const(SLOTS as i32).i32_add().i32_const(0).local_get(cap).i32_const(2).i32_shl().memory_fill(0);
    i.local_get(idx).i32_const(0).i32_store(w(DEAD));
    i.local_get(idx).local_get(len).i32_store(w(almide_layout::PAYLOAD));
    i.local_get(cap).i32_const(1).i32_sub().local_set(mask);
    i.local_get(idx).local_get(mask).i32_store(w(almide_layout::PAYLOAD + 4));
    i.local_get(block).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_tee(p);
    i.local_get(len).i32_add().local_set(end);
    i.i32_const(0).local_set(ord);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).local_get(koff).i32_add();
    load_key(&mut i, key);
    i.call(hash).local_get(mask).i32_and().local_set(h);
    probe_empty_counted(&mut i, idx, mask, h, q, Some(steps));
    if_flooded(&mut i, steps, |i| {
        i.local_get(idx).call(F_FREE);
        i.local_get(block).local_get(esz).local_get(koff).call(ord_build).return_();
    });
    i.local_get(q).local_get(ord).i32_const(1).i32_add().i32_store(w(SLOTS));
    i.local_get(ord).i32_const(1).i32_add().local_set(ord);
    i.local_get(p).local_get(esz).i32_add().local_set(p);
    i.br(0).end().end();
    i.local_get(idx);
    i.end();
    f
}

pub(crate) fn emit_forget(side_get: u32, side_set: u32) -> Function {
    let (block, val, v) = (0u32, 1u32, 2u32);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).call(side_get).local_tee(v).i32_const(1).i32_gt_u().if_(BlockType::Empty);
    i.local_get(v).call(F_FREE);
    i.end();
    i.local_get(block).local_get(val).call(side_set);
    i.end();
    f
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct IdxFns {
    pub(crate) side_get: u32,
    pub(crate) side_set: u32,
    pub(crate) hash: u32,
    pub(crate) ord: crate::map_ordered::OrdFns,
}

pub(crate) fn emit_find(key: IdxKey, fns: IdxFns, build: u32) -> Function {
    let (block, esz, koff, needle) = (0u32, 1u32, 2u32, 3u32);
    let (len, v, mask, h, s, e) = (4u32, 5u32, 6u32, 7u32, 8u32, 9u32);
    let mut f = Function::new([(6, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).i32_load(len_memarg()).local_tee(len);
    i.local_get(esz).i32_const(INDEX_THRESHOLD as i32).i32_mul().i32_lt_u().if_(BlockType::Empty);
    i.local_get(block).local_get(esz).local_get(koff).local_get(needle).call(key.scan()).return_();
    i.end();
    i.local_get(block).call(fns.side_get).local_tee(v).i32_eqz().if_(BlockType::Empty);
    i.local_get(block).i32_const(1).call(fns.side_set).drop();
    i.local_get(block).local_get(esz).local_get(koff).local_get(needle).call(key.scan()).return_();
    i.end();
    i.local_get(v).i32_const(1).i32_eq();
    i.local_get(v).i32_load(w(almide_layout::PAYLOAD)).local_get(len).i32_ne();
    i.i32_or().if_(BlockType::Empty);
    i.local_get(v).i32_const(1).i32_ne().if_(BlockType::Empty);
    i.local_get(v).call(F_FREE);
    i.end();
    i.local_get(block).local_get(esz).local_get(koff).call(build).local_set(v);
    i.local_get(block).local_get(v).call(fns.side_set).drop();
    i.end();
    i.local_get(v).i32_load(w(almide_layout::PAYLOAD + 4)).local_tee(mask);
    i.i32_const(crate::map_ordered::ORDERED).i32_eq().if_(BlockType::Empty);
    i.local_get(v).local_get(block).local_get(esz).local_get(koff).local_get(needle).call(fns.ord.find).return_();
    i.end();
    i.local_get(needle).call(fns.hash).local_get(mask).i32_and().local_set(h);
    i.loop_(BlockType::Empty);
    i.local_get(v).local_get(h).i32_const(2).i32_shl().i32_add().i32_load(w(SLOTS)).local_tee(s);
    i.i32_eqz().if_(BlockType::Empty);
    i.i32_const(almide_layout::NULL_ADDR as i32).return_();
    i.end();
    i.local_get(s).i32_const(TOMB).i32_ne().if_(BlockType::Empty);
    i.local_get(block).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.local_get(s).i32_const(1).i32_sub().local_get(esz).i32_mul().i32_add().local_tee(e);
    i.local_get(koff).i32_add();
    load_key(&mut i, key);
    i.local_get(needle);
    match key {
        IdxKey::Int => i.i64_eq(),
        IdxKey::Str => i.call(F_STR_EQ),
        IdxKey::Deep(d) => i.call(d.cmp).i32_eqz(),
    };
    i.if_(BlockType::Empty);
    i.local_get(e).return_();
    i.end();
    i.end();
    i.local_get(h).i32_const(1).i32_add().local_get(mask).i32_and().local_set(h);
    i.br(0);
    i.end();
    i.i32_const(almide_layout::NULL_ADDR as i32);
    i.end();
    f
}

pub(crate) fn emit_append(key: IdxKey, fns: IdxFns, grow: u32) -> Function {
    let (old, new, esz, koff) = (0u32, 1u32, 2u32, 3u32);
    let (v, len, mask, h, q, v0, steps) = (4u32, 5u32, 6u32, 7u32, 8u32, 9u32, 10u32);
    let mut f = Function::new([(7, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(old).call(fns.side_get).local_tee(v).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(new).local_get(old).i32_ne().if_(BlockType::Empty);
    i.local_get(old).i32_const(0).call(fns.side_set).drop();
    i.end();
    i.local_get(v).i32_const(1).i32_eq().if_(BlockType::Empty);
    i.local_get(new).local_get(old).i32_ne().if_(BlockType::Empty);
    i.local_get(new).i32_const(1).call(fns.side_set).drop();
    i.end();
    i.i32_const(0).return_();
    i.end();
    i.local_get(v).local_set(v0);
    i.local_get(new).i32_load(len_memarg()).local_set(len);
    i.local_get(v).i32_load(w(almide_layout::PAYLOAD + 4)).local_set(mask);
    i.local_get(mask).i32_const(crate::map_ordered::ORDERED).i32_ne().if_(BlockType::Empty);
    i.local_get(v).i32_load(w(almide_layout::PAYLOAD)).local_get(len).local_get(esz).i32_sub().i32_ne();
    i.local_get(len).local_get(esz).i32_div_u().i32_const(1).i32_shl().local_get(mask).i32_const(1).i32_add().i32_gt_u();
    i.i32_or().if_(BlockType::Empty);
    i.local_get(v).i32_load(w(DEAD)).i32_eqz().if_(BlockType::Empty);
    i.local_get(v).call(F_FREE);
    i.local_get(new).i32_const(1).call(fns.side_set).drop();
    i.i32_const(0).return_();
    i.end();
    i.local_get(new).local_get(v).local_get(esz).local_get(koff).call(grow).local_tee(v);
    i.i32_load(w(almide_layout::PAYLOAD + 4)).local_set(mask);
    i.end();
    i.end();
    i.local_get(mask).i32_const(crate::map_ordered::ORDERED).i32_eq().if_(BlockType::Empty);
    i.local_get(v).local_get(new).local_get(esz).local_get(koff);
    i.local_get(len).local_get(esz).i32_div_u().call(fns.ord.add).local_set(v);
    i.else_();
    i.local_get(new).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.local_get(len).i32_add().local_get(esz).i32_sub().local_get(koff).i32_add();
    load_key(&mut i, key);
    i.call(fns.hash).local_get(mask).i32_and().local_set(h);
    probe_empty_counted(&mut i, v, mask, h, q, Some(steps));
    i.local_get(q).local_get(len).local_get(esz).i32_div_u().i32_store(w(SLOTS));
    i.end();
    i.local_get(v).local_get(len).i32_store(w(almide_layout::PAYLOAD));
    i.local_get(mask).i32_const(crate::map_ordered::ORDERED).i32_ne().if_(BlockType::Empty);
    if_flooded(&mut i, steps, |i| {
        i.local_get(new).local_get(v).local_get(esz).local_get(koff).call(fns.ord.from_index).local_set(v);
    });
    i.end();
    i.local_get(new).local_get(old).i32_ne().local_get(v).local_get(v0).i32_ne().i32_or().if_(BlockType::Empty);
    i.local_get(new).local_get(v).call(fns.side_set).drop();
    i.end();
    i.i32_const(0);
    i.end();
    f
}

pub(crate) fn helper_params(h: &Helper) -> Option<Vec<ValType>> {
    Some(match h {
        Helper::MapIdxSideGet => vec![ValType::I32],
        Helper::MapIdxSideRaw => vec![ValType::I32, ValType::I32, ValType::I32],
        Helper::MapIdxSideSet { .. } | Helper::MapIdxForget { .. } => vec![ValType::I32, ValType::I32],
        Helper::MapIdxHash { key } => vec![key.needle()],
        Helper::MapIdxBuild { .. } => vec![ValType::I32, ValType::I32, ValType::I32],
        Helper::MapIdxFind { key, .. } => vec![ValType::I32, ValType::I32, ValType::I32, key.needle()],
        Helper::MapIdxAppend { .. } | Helper::MapIdxGrow { .. } | Helper::MapIdxSettle { .. } => {
            vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32]
        }
        Helper::MapIdxKill { .. } => vec![ValType::I32, ValType::I32, ValType::I32, ValType::I32],
        Helper::MapIdxDead { .. } => vec![ValType::I32],
        _ => return None,
    })
}

pub(crate) fn helper_body(h: &Helper) -> Option<Function> {
    Some(match h {
        Helper::MapIdxSideGet => emit_side_get(),
        Helper::MapIdxSideRaw => emit_side_raw(),
        Helper::MapIdxSideSet { raw } => emit_side_set(*raw),
        Helper::MapIdxForget { side_get, side_set } => emit_forget(*side_get, *side_set),
        Helper::MapIdxHash { key } => match key {
            IdxKey::Int => emit_hash_int(),
            IdxKey::Str => emit_hash_str(),
            IdxKey::Deep(_) => unreachable!("a deep key never registers MapIdxHash"),
        },
        Helper::MapIdxBuild { key, hash, ord_build } => emit_build(*key, *hash, *ord_build),
        Helper::MapIdxFind { key, fns, build } => emit_find(*key, *fns, *build),
        Helper::MapIdxAppend { key, fns, grow } => emit_append(*key, *fns, *grow),
        Helper::MapIdxGrow { key, hash, from_index } => crate::map_holes::emit_grow(*key, *hash, *from_index),
        Helper::MapIdxKill { key, fns, build } => crate::map_holes::emit_kill(*key, *fns, *build),
        Helper::MapIdxSettle { key, fns } => crate::map_holes::emit_settle(*key, *fns),
        Helper::MapIdxDead { side_get } => crate::map_holes::emit_dead(*side_get),
        _ => return None,
    })
}

impl Emitter<'_> {
    fn idx_fns(&mut self, key: IdxKey) -> IdxFns {
        let raw = self.work.helper(Helper::MapIdxSideRaw);
        IdxFns {
            side_get: self.work.helper(Helper::MapIdxSideGet),
            side_set: self.work.helper(Helper::MapIdxSideSet { raw }),
            hash: match key {
                IdxKey::Deep(d) => d.hash,
                _ => self.work.helper(Helper::MapIdxHash { key }),
            },
            ord: crate::map_ordered::ord_fns(self.work, key),
        }
    }

    pub(crate) fn idx_key(&mut self, k: SliceTy) -> Option<IdxKey> {
        if let Some(key) = index_key(k) {
            return Some(key);
        }
        if !self.deep_key_ok(k) {
            return None;
        }
        use crate::work::NamedOp;
        let ety = self.types.intern(k);
        let ti = ety.index() as u32;
        let failed = [NamedOp::CmpTy, NamedOp::HashTy]
            .iter()
            .any(|op| matches!(self.work.named_bodies.borrow().get(&(*op, ti)), Some(crate::work::DisplayBuild::Failed)))
            || matches!(self.work.scan_bodies.borrow().get(&ety), Some(crate::work::DisplayBuild::Failed));
        if failed {
            return None;
        }
        Some(IdxKey::Deep(DeepKey {
            scan: self.work.helper(Helper::ScanDeep { key: ety }),
            cmp: self.work.helper(Helper::NamedOp { op: NamedOp::CmpTy, ti }),
            hash: self.work.helper(Helper::NamedOp { op: NamedOp::HashTy, ti }),
        }))
    }

    pub(crate) fn keyed_find(&mut self, k: SliceTy) -> Result<u32, EmitError> {
        let Some(key) = self.idx_key(k) else {
            return self.scan_helper(k);
        };
        let fns = self.idx_fns(key);
        let build = self.work.helper(Helper::MapIdxBuild { key, hash: fns.hash, ord_build: fns.ord.build_all });
        Ok(self.work.helper(Helper::MapIdxFind { key, fns, build }))
    }

    pub(crate) fn keyed_append(&mut self, k: SliceTy) -> Option<u32> {
        let key = self.idx_key(k)?;
        let fns = self.idx_fns(key);
        let grow = self.work.helper(Helper::MapIdxGrow { key, hash: fns.hash, from_index: fns.ord.from_index });
        Some(self.work.helper(Helper::MapIdxAppend { key, fns, grow }))
    }

    pub(crate) fn keyed_kill(&mut self, k: SliceTy) -> Option<(u32, u32)> {
        let key = self.idx_key(k)?;
        let fns = self.idx_fns(key);
        let build = self.work.helper(Helper::MapIdxBuild { key, hash: fns.hash, ord_build: fns.ord.build_all });
        let kill = self.work.helper(Helper::MapIdxKill { key, fns, build });
        Some((kill, self.work.helper(Helper::MapIdxSettle { key, fns })))
    }

    pub(crate) fn keyed_settle(&mut self, k: SliceTy) -> Option<u32> {
        let key = self.idx_key(k)?;
        let fns = self.idx_fns(key);
        Some(self.work.helper(Helper::MapIdxSettle { key, fns }))
    }

    pub(crate) fn map_dead_fn(&mut self) -> u32 {
        let side_get = self.work.helper(Helper::MapIdxSideGet);
        self.work.helper(Helper::MapIdxDead { side_get })
    }

    pub(crate) fn keyed_remove(&mut self, k: SliceTy) -> Option<u32> {
        let key = self.idx_key(k)?;
        let IdxFns { side_get, side_set, .. } = self.idx_fns(key);
        Some(self.work.helper(Helper::MapIdxForget { side_get, side_set }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_lane_matrix() {
        assert_eq!(index_key(INT), Some(IdxKey::Int));
        assert_eq!(index_key(STR), Some(IdxKey::Str));
        assert_eq!(index_key(BOOL), None, "Bool never reaches the threshold");
        assert_eq!(index_key(FLOAT), None, "Float keys stay linear (native too)");
        assert_eq!(index_key(SliceTy::Tuple(0)), None, "a deep key's lane is its type's, not its class's");
        assert_eq!(index_key(SliceTy::Named(0)), None, "a deep key's lane is its type's, not its class's");
    }
}
