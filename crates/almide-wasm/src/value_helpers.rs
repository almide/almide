use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::value::{value_tags, VT_ARRAY, VT_FLOAT, VT_INT, VT_OBJECT, VT_STR};
use crate::*;

pub(crate) fn raw8() -> MemArg {
    MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }
}

pub(crate) fn emit_value_eq_helper(self_idx: u32, key_off: u32, val_off: u32) -> Function {
    let (a, b, ta, pa, pb, la, k) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32);
    let mut f = Function::new([(5, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(a).i32_load(slot_memarg(almide_layout::SUM_TAG)).local_set(ta);
    i.local_get(ta);
    i.local_get(b).i32_load(slot_memarg(almide_layout::SUM_TAG));
    i.i32_ne().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(ta).i32_eqz().if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.local_get(ta).i32_const(VT_INT).i32_le_u().if_(BlockType::Empty);
    i.local_get(a).i64_load(slot_memarg(almide_layout::SUM_FIELD));
    i.local_get(b).i64_load(slot_memarg(almide_layout::SUM_FIELD));
    i.i64_eq().return_();
    i.end();
    i.local_get(ta).i32_const(VT_FLOAT).i32_eq().if_(BlockType::Empty);
    i.local_get(a).f64_load(slot_memarg(almide_layout::SUM_FIELD));
    i.local_get(b).f64_load(slot_memarg(almide_layout::SUM_FIELD));
    i.f64_eq().return_();
    i.end();
    i.local_get(a).i32_load(slot_memarg(almide_layout::SUM_FIELD)).local_set(pa);
    i.local_get(b).i32_load(slot_memarg(almide_layout::SUM_FIELD)).local_set(pb);
    i.local_get(ta).i32_const(VT_STR).i32_eq().if_(BlockType::Empty);
    i.local_get(pa).local_get(pb).call(F_STR_EQ).return_();
    i.end();
    i.local_get(pa).i32_load(len_memarg()).local_set(la);
    i.local_get(la);
    i.local_get(pb).i32_load(len_memarg());
    i.i32_ne().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(la).i32_ge_u().br_if(1);
    i.local_get(ta).i32_const(VT_ARRAY).i32_eq().if_(BlockType::Empty);
    i.local_get(pa).local_get(k).i32_add().i32_load(slot_memarg(0));
    i.local_get(pb).local_get(k).i32_add().i32_load(slot_memarg(0));
    i.call(self_idx).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.else_();
    i.local_get(pa)
        .local_get(k)
        .i32_add()
        .i32_load(slot_memarg(0))
        .i32_load(slot_memarg(key_off));
    i.local_get(pb)
        .local_get(k)
        .i32_add()
        .i32_load(slot_memarg(0))
        .i32_load(slot_memarg(key_off));
    i.call(F_STR_EQ).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(pa)
        .local_get(k)
        .i32_add()
        .i32_load(slot_memarg(0))
        .i32_load(slot_memarg(val_off));
    i.local_get(pb)
        .local_get(k)
        .i32_add()
        .i32_load(slot_memarg(0))
        .i32_load(slot_memarg(val_off));
    i.call(self_idx).i32_eqz().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.end();
    i.local_get(k).i32_const(4).i32_add().local_set(k);
    i.br(0).end().end();
    i.i32_const(1).end();
    f
}

pub(crate) fn emit_value_field_helper(find: u32, key_off: u32, val_off: u32) -> Function {
    let (v, key, p, end, pair) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let m_tag = slot_memarg(almide_layout::SUM_TAG);
    let m_pay = slot_memarg(almide_layout::SUM_FIELD);
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).i32_load(m_tag).i32_const(value_tags::VT_OBJECT).i32_ne();
    i.if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(v).i32_load(m_pay).local_set(pair);
    i.local_get(v).global_get(G_LINE_END).i32_ge_u();
    i.local_get(pair).i32_load(len_memarg()).i32_const(crate::value_set_path::SCAN_BYTES).i32_ge_u();
    i.i32_and().if_(BlockType::Empty);
    i.local_get(v).local_get(key).call(find).local_tee(p).i32_const(0).i32_lt_s().if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.local_get(v).i32_load(m_pay).local_get(p).i32_add().i32_load(slot_memarg(0));
    i.i32_load(slot_memarg(val_off)).return_();
    i.end();
    i.local_get(pair).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(p);
    i.local_get(p).local_get(pair).i32_load(len_memarg()).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).i32_load(raw8()).local_set(pair);
    i.local_get(pair).i32_load(slot_memarg(key_off)).local_get(key).call(F_STR_EQ);
    i.if_(BlockType::Empty);
    i.local_get(pair).i32_load(slot_memarg(val_off)).return_();
    i.end();
    i.local_get(p).i32_const(4).i32_add().local_set(p);
    i.br(0);
    i.end();
    i.end();
    i.i32_const(1);
    i.end();
    f
}

pub(crate) fn emit_value_keys_helper() -> Function {
    let (v, p, end, dst, cur) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let m_pay = slot_memarg(almide_layout::SUM_FIELD);
    let mut f = Function::new([(4, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v)
        .i32_load(slot_memarg(almide_layout::SUM_TAG))
        .i32_const(VT_OBJECT)
        .i32_ne()
        .if_(BlockType::Empty);
    i.i32_const(0).call(F_ALLOC).return_();
    i.end();
    i.local_get(v).i32_load(m_pay).local_set(v);
    i.local_get(v).i32_load(len_memarg()).call(F_ALLOC).local_set(dst);
    i.local_get(v).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(p);
    i.local_get(p).local_get(v).i32_load(len_memarg()).i32_add().local_set(end);
    i.local_get(dst).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(cur);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(cur);
    i.local_get(p).i32_load(raw8()).i32_load(slot_memarg(0));
    i.i32_store(raw8());
    i.local_get(p).i32_const(4).i32_add().local_set(p);
    i.local_get(cur).i32_const(4).i32_add().local_set(cur);
    i.br(0);
    i.end();
    i.end();
    i.local_get(dst);
    i.end();
    f
}

pub(crate) fn emit_string_split_helper() -> Function {
    let (sb, sep) = (0u32, 1u32);
    let (slen, seplen, p, j, cnt, dst, slot, start, piece) =
        (2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 8u32, 9u32, 10u32);
    let (tbl, k, c, res) = (11u32, 12u32, 13u32, 14u32);
    let pay = almide_layout::PAYLOAD as i32;
    let mut f = Function::new([(13, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(sb).i32_load(len_memarg()).local_set(slen);
    i.local_get(sep).i32_load(len_memarg()).local_set(seplen);
    i.local_get(seplen).i32_eqz().if_(BlockType::Empty);
    i.local_get(sb).call(F_STR_LEN_CHARS).i32_wrap_i64().i32_const(2).i32_add().local_set(cnt);
    i.local_get(cnt).i32_const(4).i32_mul().call(F_ALLOC).local_set(dst);
    i.local_get(dst).i32_const(pay).i32_add().local_set(slot);
    i.i32_const(0).call(F_ALLOC).local_set(piece);
    i.local_get(slot).local_get(piece).i32_store(raw8());
    i.local_get(slot).i32_const(4).i32_add().local_set(slot);
    i.i32_const(0).local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(slen).i32_ge_u().br_if(1);
    i.local_get(sb).i32_const(pay).i32_add().local_get(p).i32_add().i32_load8_u(raw8()).local_set(j);
    i.local_get(j).i32_const(0x80).i32_lt_u().if_(BlockType::Result(ValType::I32));
    i.i32_const(1);
    i.else_();
    i.local_get(j).i32_const(0xE0).i32_lt_u().if_(BlockType::Result(ValType::I32));
    i.i32_const(2);
    i.else_();
    i.local_get(j).i32_const(0xF0).i32_lt_u().if_(BlockType::Result(ValType::I32));
    i.i32_const(3);
    i.else_();
    i.i32_const(4);
    i.end();
    i.end();
    i.end();
    i.local_set(j);
    i.local_get(j).call(F_ALLOC).local_set(piece);
    i.local_get(piece).i32_const(pay).i32_add();
    i.local_get(sb).i32_const(pay).i32_add().local_get(p).i32_add();
    i.local_get(j);
    i.memory_copy(0, 0);
    i.local_get(slot).local_get(piece).i32_store(raw8());
    i.local_get(slot).i32_const(4).i32_add().local_set(slot);
    i.local_get(p).local_get(j).i32_add().local_set(p);
    i.br(0);
    i.end();
    i.end();
    i.i32_const(0).call(F_ALLOC).local_set(piece);
    i.local_get(slot).local_get(piece).i32_store(raw8());
    i.local_get(dst).return_();
    i.end();
    let kmp = crate::kmp::Kmp { hay: sb, n: slen, pat: sep, m: seplen, tbl, k, c, q: j };
    kmp.emit_table(&mut i);
    i.i32_const(1).local_set(cnt);
    i.i32_const(0).local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_set(j);
    kmp.emit_find(&mut i, res);
    i.local_get(res).i32_const(0).i32_lt_s().br_if(1);
    i.local_get(cnt).i32_const(1).i32_add().local_set(cnt);
    i.local_get(res).local_get(seplen).i32_add().local_set(p);
    i.br(0);
    i.end();
    i.end();
    i.local_get(cnt).i32_const(4).i32_mul().call(F_ALLOC).local_set(dst);
    i.local_get(dst).i32_const(pay).i32_add().local_set(slot);
    i.i32_const(0).local_set(start);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(start).local_set(j);
    kmp.emit_find(&mut i, res);
    i.local_get(res).i32_const(0).i32_lt_s().br_if(1);
    i.local_get(res).local_get(start).i32_sub().call(F_ALLOC).local_set(piece);
    i.local_get(piece).i32_const(pay).i32_add();
    i.local_get(sb).i32_const(pay).i32_add().local_get(start).i32_add();
    i.local_get(res).local_get(start).i32_sub();
    i.memory_copy(0, 0);
    i.local_get(slot).local_get(piece).i32_store(raw8());
    i.local_get(slot).i32_const(4).i32_add().local_set(slot);
    i.local_get(res).local_get(seplen).i32_add().local_set(start);
    i.br(0);
    i.end();
    i.end();
    kmp.emit_free(&mut i);
    i.local_get(slen).local_get(start).i32_sub().call(F_ALLOC).local_set(piece);
    i.local_get(piece).i32_const(pay).i32_add();
    i.local_get(sb).i32_const(pay).i32_add().local_get(start).i32_add();
    i.local_get(slen).local_get(start).i32_sub();
    i.memory_copy(0, 0);
    i.local_get(slot).local_get(piece).i32_store(raw8());
    i.local_get(dst);
    i.end();
    f
}

pub(crate) fn emit_string_split_byte_helper() -> Function {
    let (sb, sep) = (0u32, 1u32);
    let (slen, p, cnt, dst, slot, start, piece) = (2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 8u32);
    let pay = almide_layout::PAYLOAD as i32;
    let at = MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(7, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(sb).i32_load(len_memarg()).local_set(slen);
    i.i32_const(1).local_set(cnt);
    i.i32_const(0).local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(slen).i32_ge_u().br_if(1);
    i.local_get(cnt);
    i.local_get(sb).local_get(p).i32_add().i32_load8_u(at).local_get(sep).i32_eq();
    i.i32_add().local_set(cnt);
    i.local_get(p).i32_const(1).i32_add().local_set(p);
    i.br(0).end().end();
    i.local_get(cnt).i32_const(4).i32_mul().call(F_ALLOC).local_set(dst);
    i.local_get(dst).i32_const(pay).i32_add().local_set(slot);
    i.i32_const(0).local_set(start);
    i.i32_const(0).local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(slen).i32_lt_u();
    i.if_(BlockType::Empty);
    i.local_get(sb).local_get(p).i32_add().i32_load8_u(at).local_get(sep).i32_ne();
    i.if_(BlockType::Empty);
    i.local_get(p).i32_const(1).i32_add().local_set(p);
    i.br(2);
    i.end();
    i.end();
    i.local_get(p).local_get(start).i32_sub().call(F_ALLOC).local_set(piece);
    i.local_get(piece).i32_const(pay).i32_add();
    i.local_get(sb).i32_const(pay).i32_add().local_get(start).i32_add();
    i.local_get(p).local_get(start).i32_sub();
    i.call(F_COPY);
    i.local_get(slot).local_get(piece).i32_store(raw8());
    i.local_get(slot).i32_const(4).i32_add().local_set(slot);
    i.local_get(p).i32_const(1).i32_add().local_tee(p).local_set(start);
    i.local_get(p).local_get(slen).i32_le_u().br_if(0);
    i.end().end();
    i.local_get(dst);
    i.end();
    f
}
