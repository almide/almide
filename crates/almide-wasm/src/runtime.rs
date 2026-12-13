use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::*;
pub(crate) use crate::runtime_push::{emit_bytes_push, emit_list_push};

pub(crate) use crate::runtime_alloc::{emit_alloc, emit_cow, emit_dec_flat, emit_free, emit_inc};
pub(crate) use crate::runtime_line::{
    emit_append_copy, emit_append_i64, emit_buf_to_block, emit_line_grow, emit_line_print,
};

pub(crate) fn emit_env_shim(
    target_fn: u32,
    params: &[SliceTy],
    ret: Option<SliceTy>,
    wrap: bool,
    host: bool,
) -> Function {
    let n = params.len() as u32;
    let (rawv, blk) = (n + 1, n + 2);
    let raw_vt = ret.map_or(ValType::I32, SliceTy::val_type);
    let mut f = Function::new([(1, raw_vt), (1, ValType::I32)]);
    let mut i = f.instructions();
    for k in 0..n {
        i.local_get(k + 1);
    }
    if !wrap {
        if host {
            i.call(target_fn);
        } else {
            i.return_call(target_fn);
        }
        i.end();
        return f;
    }
    i.call(target_fn);
    i.local_set(rawv);
    i.i32_const(16)
        .call(F_ALLOC)
        .local_tee(blk)
        .i32_const(0)
        .i32_store(slot_memarg(almide_layout::SUM_TAG));
    i.local_get(blk).local_get(rawv);
    let m = slot_memarg(almide_layout::SUM_FIELD);
    match raw_vt {
        ValType::I64 => i.i64_store(m),
        ValType::F64 => i.f64_store(m),
        _ => i.i32_store(m),
    };
    i.local_get(blk).end();
    f
}

pub(crate) fn emit_block_print(import: u32) -> Function {
    let mut f = Function::new([]);
    f.instructions()
        .local_get(0)
        .i32_const(almide_layout::PAYLOAD as i32)
        .i32_add()
        .local_get(0)
        .i32_load(len_memarg())
        .call(import)
        .end();
    f
}

pub(crate) fn emit_scan_w64() -> Function {
    let (blk, stride, off, needle, p, end) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let slot = MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(blk).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_tee(p);
    i.local_get(blk).i32_load(len_memarg()).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).local_get(off).i32_add().i64_load(slot);
    i.local_get(needle).i64_eq().if_(BlockType::Empty);
    i.local_get(p).return_();
    i.end();
    i.local_get(p).local_get(stride).i32_add().local_set(p);
    i.br(0).end().end();
    i.i32_const(almide_layout::NULL_ADDR as i32);
    i.end();
    f
}

pub(crate) fn emit_scan_f64(key: bool) -> Function {
    let (blk, stride, off, needle, p, end, cur) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32);
    let slot = MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = if key {
        Function::new([(2, ValType::I32), (1, ValType::F64)])
    } else {
        Function::new([(2, ValType::I32)])
    };
    let mut i = f.instructions();
    i.local_get(blk).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_tee(p);
    i.local_get(blk).i32_load(len_memarg()).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).local_get(off).i32_add().f64_load(slot);
    if key {
        i.local_tee(cur).local_get(needle).f64_eq();
        i.local_get(cur).local_get(cur).f64_ne();
        i.local_get(needle).local_get(needle).f64_ne();
        i.i32_and().i32_or().if_(BlockType::Empty);
    } else {
        i.local_get(needle).f64_eq().if_(BlockType::Empty);
    }
    i.local_get(p).return_();
    i.end();
    i.local_get(p).local_get(stride).i32_add().local_set(p);
    i.br(0).end().end();
    i.i32_const(almide_layout::NULL_ADDR as i32);
    i.end();
    f
}

pub(crate) fn emit_scan_w32() -> Function {
    let (blk, stride, off, needle, p, end) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let slot = MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(blk).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_tee(p);
    i.local_get(blk).i32_load(len_memarg()).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).local_get(off).i32_add().i32_load(slot);
    i.local_get(needle).i32_eq().if_(BlockType::Empty);
    i.local_get(p).return_();
    i.end();
    i.local_get(p).local_get(stride).i32_add().local_set(p);
    i.br(0).end().end();
    i.i32_const(almide_layout::NULL_ADDR as i32);
    i.end();
    f
}

pub(crate) fn emit_scan_str() -> Function {
    let (blk, stride, off, needle, p, end) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let slot = MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(blk).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_tee(p);
    i.local_get(blk).i32_load(len_memarg()).i32_add().local_set(end);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(end).i32_ge_u().br_if(1);
    i.local_get(p).local_get(off).i32_add().i32_load(slot);
    i.local_get(needle).call(F_STR_EQ).if_(BlockType::Empty);
    i.local_get(p).return_();
    i.end();
    i.local_get(p).local_get(stride).i32_add().local_set(p);
    i.br(0).end().end();
    i.i32_const(almide_layout::NULL_ADDR as i32);
    i.end();
    f
}

pub(crate) fn emit_f16_to_f64() -> Function {
    let (bits, sgn, e, m) = (0u32, 1u32, 2u32, 3u32);
    let mut f = Function::new([(3, ValType::I64)]);
    let mut i = f.instructions();
    i.local_get(bits).i64_extend_i32_u().i64_const(15).i64_shr_u().i64_const(1).i64_and().local_set(sgn);
    i.local_get(bits).i64_extend_i32_u().i64_const(10).i64_shr_u().i64_const(0x1F).i64_and().local_set(e);
    i.local_get(bits).i64_extend_i32_u().i64_const(0x3FF).i64_and().local_set(m);
    i.local_get(e).i64_eqz().if_(BlockType::Empty);
    i.local_get(m).f64_convert_i64_u();
    i.f64_const(f64::powi(2.0, -24).into());
    i.f64_mul();
    i.f64_const(1.0f64.into());
    i.f64_const((-1.0f64).into());
    i.local_get(sgn).i64_eqz();
    i.select();
    i.f64_mul();
    i.return_();
    i.end();
    i.local_get(e).i64_const(31).i64_eq().if_(BlockType::Empty);
    i.local_get(sgn).i64_const(63).i64_shl();
    i.i64_const(0x7FF).i64_const(52).i64_shl().i64_or();
    i.local_get(m).i64_const(42).i64_shl().i64_or();
    i.f64_reinterpret_i64().return_();
    i.end();
    i.local_get(sgn).i64_const(63).i64_shl();
    i.local_get(e).i64_const(1008).i64_add().i64_const(52).i64_shl().i64_or();
    i.local_get(m).i64_const(42).i64_shl().i64_or();
    i.f64_reinterpret_i64();
    i.end();
    f
}

pub(crate) fn emit_cp_off() -> Function {
    let (bbase, idx, p, blen, n) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let byte = MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32), (1, ValType::I64)]);
    let anchor = crate::witness::anchor::begin_fn();
    let mut i = f.instructions();
    i.local_get(bbase).i32_load(len_memarg()).local_set(blen);
    i.i32_const(0).local_set(p);
    i.i64_const(0).local_set(n);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(blen).i32_ge_u().br_if(1);
    i.local_get(n).local_get(idx).i64_ge_s().br_if(1);
    i.local_get(p).i32_const(1).i32_add().local_set(p);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(p).local_get(blen).i32_ge_u().br_if(1);
    let site = crate::witness::bounds::helper_loop_exit(&f);
    f.instructions().local_get(bbase).local_get(p).i32_add().i32_load8_u(byte);
    crate::witness::bounds::helper_read(site, &f);
    let mut i = f.instructions();
    i.i32_const(0xC0).i32_and().i32_const(0x80).i32_ne().br_if(1);
    i.local_get(p).i32_const(1).i32_add().local_set(p);
    i.br(0).end().end();
    i.local_get(n).i64_const(1).i64_add().local_set(n);
    i.br(0).end().end();
    i.local_get(p);
    i.end();
    crate::witness::anchor::seal(anchor, &f);
    f
}

pub(crate) fn emit_str_slice() -> Function {
    let (bbase, sidx, eidx, so, eo, r) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let payload = almide_layout::PAYLOAD as i32;
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(bbase);
    i.local_get(sidx).i64_const(0).i64_lt_s().if_(BlockType::Result(ValType::I64));
    i.i64_const(0);
    i.else_().local_get(sidx).end();
    i.call(F_CP_OFF).local_set(so);
    i.local_get(bbase);
    i.local_get(eidx).i64_const(0).i64_lt_s().if_(BlockType::Result(ValType::I64));
    i.i64_const(0);
    i.else_().local_get(eidx).end();
    i.call(F_CP_OFF).local_set(eo);
    i.local_get(so).local_get(eo).i32_ge_u().if_(BlockType::Empty);
    i.i32_const(0).call(F_ALLOC).return_();
    i.end();
    i.local_get(eo).local_get(so).i32_sub().call(F_ALLOC).local_set(r);
    i.local_get(r).i32_const(payload).i32_add();
    i.local_get(bbase).i32_const(payload).i32_add().local_get(so).i32_add();
    i.local_get(eo).local_get(so).i32_sub();
    i.call(F_COPY);
    i.local_get(r);
    i.end();
    f
}

pub(crate) fn emit_str_repeat(repeat_msg: u32) -> Function {
    let (bbase, n, len, total, r, k) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let payload = almide_layout::PAYLOAD as i32;
    let mut f =
        Function::new([(1, ValType::I32), (1, ValType::I64), (1, ValType::I32), (1, ValType::I64)]);
    let mut i = f.instructions();
    i.local_get(bbase).i32_load(len_memarg()).local_set(len);
    i.local_get(n).i64_const(0).i64_le_s();
    i.local_get(len).i32_eqz().i32_or().if_(BlockType::Empty);
    i.i32_const(0).call(F_ALLOC).return_();
    i.end();
    i.local_get(len).i32_const(0).i32_gt_u().if_(BlockType::Empty);
    i.local_get(n).i64_const(1 << 31).local_get(len).i64_extend_i32_u().i64_div_u().i64_gt_s();
    i.if_(BlockType::Empty);
    i.i32_const(repeat_msg as i32).call(F_EPRINTLN_BLOCK);
    i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
    i.end();
    i.end();
    i.local_get(len).i64_extend_i32_u().local_get(n).i64_mul().local_set(total);
    i.local_get(total).i32_wrap_i64().call(F_ALLOC).local_set(r);
    i.i64_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(n).i64_ge_s().br_if(1);
    i.local_get(r).i32_const(payload).i32_add();
    i.local_get(k).i32_wrap_i64().local_get(len).i32_mul().i32_add();
    i.local_get(bbase).i32_const(payload).i32_add();
    i.local_get(len);
    i.call(F_COPY);
    i.local_get(k).i64_const(1).i64_add().local_set(k);
    i.br(0).end().end();
    i.local_get(r);
    i.end();
    f
}


pub(crate) fn emit_str_len_chars() -> Function {
    let (bbase, idx, blen, n) = (0u32, 1u32, 2u32, 3u32);
    let byte = MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32), (1, ValType::I64)]);
    let anchor = crate::witness::anchor::begin_fn();
    let mut i = f.instructions();
    i.local_get(bbase).i32_load(len_memarg()).local_set(blen);
    i.i32_const(0).local_set(idx);
    i.i64_const(0).local_set(n);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(idx).local_get(blen).i32_ge_u().br_if(1);
    let site = crate::witness::bounds::helper_loop_exit(&f);
    f.instructions().local_get(bbase).local_get(idx).i32_add().i32_load8_u(byte);
    crate::witness::bounds::helper_read(site, &f);
    let mut i = f.instructions();
    i.i32_const(0xC0).i32_and().i32_const(0x80).i32_ne().if_(BlockType::Empty);
    i.local_get(n).i64_const(1).i64_add().local_set(n);
    i.end();
    i.local_get(idx).i32_const(1).i32_add().local_set(idx);
    i.br(0).end().end();
    i.local_get(n);
    i.end();
    crate::witness::anchor::seal(anchor, &f);
    f
}

pub(crate) fn emit_itoa() -> Function {
    let (v, p, u, neg) = (0u32, 1u32, 2u32, 3u32);
    let mut f = Function::new([(1, ValType::I32), (1, ValType::I64), (1, ValType::I32)]);
    let byte = MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut i = f.instructions();
    i.i32_const(ITOA_END as i32).local_set(p);
    i.local_get(v).i64_const(0).i64_lt_s().local_set(neg);
    i.local_get(neg).if_(BlockType::Empty);
    i.local_get(v).local_set(u);
    i.else_();
    i.i64_const(0).local_get(v).i64_sub().local_set(u);
    i.end();
    i.loop_(BlockType::Empty);
    i.local_get(p).i32_const(1).i32_sub().local_set(p);
    i.local_get(p);
    i.i64_const(i64::from(b'0'));
    i.i64_const(0).local_get(u).i64_const(10).i64_rem_s().i64_sub();
    i.i64_add().i32_wrap_i64().i32_store8(byte);
    i.local_get(u).i64_const(10).i64_div_s().local_set(u);
    i.local_get(u).i64_const(0).i64_ne().br_if(0);
    i.end();
    i.local_get(neg).if_(BlockType::Empty);
    i.local_get(p).i32_const(1).i32_sub().local_set(p);
    i.local_get(p).i32_const(i32::from(b'-')).i32_store8(byte);
    i.end();
    i.i32_const(ITOA_END as i32).local_get(p).i32_sub();
    i.end();
    f
}

pub(crate) fn emit_int_to_string() -> Function {
    let (v, len, base) = (0u32, 1u32, 2u32);
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).call(F_ITOA).local_set(len);
    i.local_get(len).call(F_ALLOC).local_set(base);
    i.local_get(base).i32_const(almide_layout::PAYLOAD as i32).i32_add();
    i.i32_const(ITOA_END as i32).local_get(len).i32_sub();
    i.local_get(len);
    i.call(F_COPY);
    i.local_get(base);
    i.end();
    f
}

pub(crate) fn emit_concat() -> Function {
    let (a, b, la, lb, base) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let (dst, src, endp) = (5u32, 6u32, 7u32);
    let payload = almide_layout::PAYLOAD as i32;
    let byte = MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(6, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(a).i32_load(len_memarg()).local_set(la);
    i.local_get(b).i32_load(len_memarg()).local_set(lb);
    crate::runtime_alloc::emit_add_len_sat(&mut i, la, lb, endp);
    i.local_get(endp).call(F_ALLOC).local_set(base);
    for (which, off_by_la) in [(a, false), (b, true)] {
        let ln = if which == a { la } else { lb };
        i.local_get(base).i32_const(payload).i32_add();
        if off_by_la {
            i.local_get(la).i32_add();
        }
        i.local_set(dst);
        i.local_get(which).i32_const(payload).i32_add().local_set(src);
        i.local_get(ln).i32_const(16).i32_lt_u().if_(BlockType::Empty);
        i.local_get(src).local_get(ln).i32_add().local_set(endp);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(src).local_get(endp).i32_ge_u().br_if(1);
        i.local_get(dst).local_get(src).i32_load8_u(byte).i32_store8(byte);
        i.local_get(dst).i32_const(1).i32_add().local_set(dst);
        i.local_get(src).i32_const(1).i32_add().local_set(src);
        i.br(0).end().end();
        i.else_();
        i.local_get(dst);
        i.local_get(src);
        i.local_get(ln);
        i.memory_copy(0, 0);
        i.end();
    }
    i.local_get(base);
    i.end();
    f
}

pub(crate) fn emit_append_bool(true_base: u32, false_base: u32) -> Function {
    let payload = |base: u32| (base + almide_layout::PAYLOAD) as i32;
    let mut f = Function::new([]);
    f.instructions()
        .local_get(0)
        .i32_const(payload(true_base))
        .i32_const(payload(false_base))
        .local_get(1)
        .select()
        .i32_const("true".len() as i32)
        .i32_const("false".len() as i32)
        .local_get(1)
        .select()
        .call(F_APPEND_COPY)
        .end();
    f
}

pub(crate) fn emit_str_eq() -> Function {
    let (a, b, la, idx) = (0u32, 1u32, 2u32, 3u32);
    let byte = MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(a).local_get(b).i32_eq().if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.local_get(a).i32_load(len_memarg()).local_set(la);
    i.local_get(la).local_get(b).i32_load(len_memarg()).i32_ne().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.i32_const(0).local_set(idx);
    let word = MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(idx).i32_const(8).i32_add().local_get(la).i32_gt_u().br_if(1);
    i.local_get(a).local_get(idx).i32_add().i64_load(word);
    i.local_get(b).local_get(idx).i32_add().i64_load(word);
    i.i64_ne().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(idx).i32_const(8).i32_add().local_set(idx);
    i.br(0);
    i.end().end();
    i.loop_(BlockType::Empty);
    i.local_get(idx).local_get(la).i32_ge_u().if_(BlockType::Empty);
    i.i32_const(1).return_();
    i.end();
    i.local_get(a).local_get(idx).i32_add().i32_load8_u(byte);
    i.local_get(b).local_get(idx).i32_add().i32_load8_u(byte);
    i.i32_ne().if_(BlockType::Empty);
    i.i32_const(0).return_();
    i.end();
    i.local_get(idx).i32_const(1).i32_add().local_set(idx);
    i.br(0);
    i.end();
    i.unreachable();
    i.end();
    f
}

pub(crate) fn emit_list_get(s: Scalar) -> Function {
    let (list, idx, base) = (0u32, 1u32, 2u32);
    let stride = s.slot_size();
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(idx).i64_const(0).i64_lt_s();
    i.local_get(idx);
    i.local_get(list).i32_load(len_memarg()).i32_const(stride as i32).i32_div_u();
    i.i64_extend_i32_u().i64_ge_s();
    i.i32_or().if_(BlockType::Empty);
    i.i32_const(almide_layout::NULL_ADDR as i32).return_();
    i.end();
    i.i32_const(stride as i32).call(F_ALLOC).local_set(base);
    i.local_get(base);
    i.local_get(list).i64_extend_i32_u().local_get(idx).i64_const(i64::from(stride)).i64_mul().i64_add().i32_wrap_i64();
    match s {
        Scalar::Int => i.i64_load(slot_memarg(almide_layout::OPTION_FIELD)),
        _ => i.i32_load(slot_memarg(almide_layout::OPTION_FIELD)),
    };
    match s {
        Scalar::Int => i.i64_store(slot_memarg(almide_layout::OPTION_FIELD)),
        _ => i.i32_store(slot_memarg(almide_layout::OPTION_FIELD)),
    };
    i.local_get(base);
    i.end();
    f
}

pub(crate) fn emit_block_copy() -> Function {
    let (src, len, base) = (0u32, 1u32, 2u32);
    let payload = almide_layout::PAYLOAD as i32;
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(src).i32_load(len_memarg()).local_set(len);
    i.local_get(len).call(F_ALLOC).local_set(base);
    i.local_get(base).i32_const(payload).i32_add();
    i.local_get(src).i32_const(payload).i32_add();
    i.local_get(len);
    i.call(F_COPY);
    i.local_get(base);
    i.end();
    f
}

pub(crate) fn emit_list_join() -> Function {
    let (list, sep, n, idx, total) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let (base, cur, ph, pl, sl) = (5u32, 6u32, 7u32, 8u32, 9u32);
    let payload = almide_layout::PAYLOAD as i32;
    let mut f = Function::new([(8, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(list).i32_load(len_memarg()).i32_const(4).i32_div_u().local_set(n);
    i.local_get(sep).i32_load(len_memarg()).local_set(sl);
    i.i32_const(0).local_set(total);
    i.i32_const(0).local_set(idx);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(idx).local_get(n).i32_ge_u().br_if(1);
    i.local_get(total);
    i.local_get(list).local_get(idx).i32_const(4).i32_mul().i32_add().i32_load(slot_memarg(0));
    i.i32_load(len_memarg()).i32_add().local_set(total);
    i.local_get(idx).i32_const(1).i32_add().local_set(idx);
    i.br(0).end().end();
    i.local_get(n).i32_const(0).i32_ne().if_(BlockType::Empty);
    i.local_get(total).local_get(n).i32_const(1).i32_sub().local_get(sl).i32_mul().i32_add().local_set(total);
    i.end();
    i.local_get(total).call(F_ALLOC).local_set(base);
    i.local_get(base).i32_const(payload).i32_add().local_set(cur);
    i.i32_const(0).local_set(idx);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(idx).local_get(n).i32_ge_u().br_if(1);
    i.local_get(idx).i32_const(0).i32_ne().if_(BlockType::Empty);
    i.local_get(cur).local_get(sep).i32_const(payload).i32_add().local_get(sl).call(F_COPY);
    i.local_get(cur).local_get(sl).i32_add().local_set(cur);
    i.end();
    i.local_get(list).local_get(idx).i32_const(4).i32_mul().i32_add().i32_load(slot_memarg(0)).local_set(ph);
    i.local_get(ph).i32_load(len_memarg()).local_set(pl);
    i.local_get(cur).local_get(ph).i32_const(payload).i32_add().local_get(pl).call(F_COPY);
    i.local_get(cur).local_get(pl).i32_add().local_set(cur);
    i.local_get(idx).i32_const(1).i32_add().local_set(idx);
    i.br(0).end().end();
    i.local_get(base);
    i.end();
    f
}

pub(crate) fn emit_copy() -> Function {
    let (dst, src, len, endp) = (0u32, 1u32, 2u32, 3u32);
    let byte = MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(len).i32_const(16).i32_lt_u().if_(BlockType::Empty);
    i.local_get(src).local_get(len).i32_add().local_set(endp);
    let word = MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    for (w, wide) in [(8, true), (4, false)] {
        i.local_get(endp).local_get(src).i32_sub().i32_const(w).i32_ge_u().if_(BlockType::Empty);
        i.local_get(dst).local_get(src);
        if wide {
            i.i64_load(word).i64_store(word);
        } else {
            i.i32_load(word).i32_store(word);
        }
        i.local_get(dst).i32_const(w).i32_add().local_set(dst);
        i.local_get(src).i32_const(w).i32_add().local_set(src);
        i.end();
    }
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(src).local_get(endp).i32_ge_u().br_if(1);
    i.local_get(dst).local_get(src).i32_load8_u(byte).i32_store8(byte);
    i.local_get(dst).i32_const(1).i32_add().local_set(dst);
    i.local_get(src).i32_const(1).i32_add().local_set(src);
    i.br(0).end().end();
    i.else_();
    i.local_get(dst).local_get(src).local_get(len).memory_copy(0, 0);
    i.end();
    i.end();
    f
}
