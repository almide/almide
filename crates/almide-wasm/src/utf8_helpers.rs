use wasm_encoder::{BlockType, Function, MemArg, ValType};
use crate::*;

pub(crate) fn emit_bytes_to_string_helper(inv_pre: u32, inv_mid: u32, inc_pre: u32) -> Function {
    let (b, n, k, b0, extra, lo, hi, vlen, j, c, r) =
        (0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 8u32, 9u32, 10u32);
    let pay = almide_layout::PAYLOAD as i32;
    let byte = MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let m_tag = slot_memarg(almide_layout::SUM_TAG);
    let m_pay = slot_memarg(almide_layout::SUM_FIELD);
    let mut f = Function::new([(10, ValType::I32)]);
    let anchor = crate::witness::anchor::begin_fn();
    let mut i = f.instructions();
    let emit_err_invalid = |i: &mut wasm_encoder::InstructionSink| {
        i.local_get(vlen).i64_extend_i32_u().call(F_INT_TO_STRING).local_set(lo);
        i.i32_const(inv_pre as i32).local_get(lo).call(F_CONCAT).local_set(hi);
        i.local_get(lo).call(F_DEC_FLAT);
        i.local_get(hi).i32_const(inv_mid as i32).call(F_CONCAT).local_set(b0);
        i.local_get(hi).call(F_DEC_FLAT);
        i.local_get(k).i64_extend_i32_u().call(F_INT_TO_STRING).local_set(j);
        i.local_get(b0).local_get(j).call(F_CONCAT).local_set(c);
        i.local_get(b0).call(F_DEC_FLAT);
        i.local_get(j).call(F_DEC_FLAT);
        i.i32_const(16).call(F_ALLOC).local_tee(r);
        i.i32_const(1).i32_store(m_tag);
        i.local_get(r).local_get(c).i32_store(m_pay);
        i.local_get(r).return_();
    };
    i.local_get(b).i32_load(len_memarg()).local_set(n);
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(n).i32_ge_u().br_if(1);
    let site = crate::witness::bounds::helper_loop_exit(&f);
    f.instructions().local_get(b).i32_const(pay).i32_add().local_get(k).i32_add().i32_load8_u(byte);
    crate::witness::bounds::helper_read(site, &f);
    let mut i = f.instructions();
    i.local_set(b0);
    i.local_get(b0).i32_const(0x80).i32_lt_u().if_(BlockType::Empty);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.else_();
    i.i32_const(0).local_set(extra);
    i.i32_const(0x80).local_set(lo);
    i.i32_const(0xBF).local_set(hi);
    i.local_get(b0).i32_const(0xC2).i32_ge_u();
    i.local_get(b0).i32_const(0xDF).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(1).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xE0).i32_eq().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.i32_const(0xA0).local_set(lo);
    i.end();
    i.local_get(b0).i32_const(0xE1).i32_ge_u();
    i.local_get(b0).i32_const(0xEC).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xED).i32_eq().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.i32_const(0x9F).local_set(hi);
    i.end();
    i.local_get(b0).i32_const(0xEE).i32_ge_u();
    i.local_get(b0).i32_const(0xEF).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xF0).i32_eq().if_(BlockType::Empty);
    i.i32_const(3).local_set(extra);
    i.i32_const(0x90).local_set(lo);
    i.end();
    i.local_get(b0).i32_const(0xF1).i32_ge_u();
    i.local_get(b0).i32_const(0xF3).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(3).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xF4).i32_eq().if_(BlockType::Empty);
    i.i32_const(3).local_set(extra);
    i.i32_const(0x8F).local_set(hi);
    i.end();
    i.i32_const(1).local_set(vlen);
    i.local_get(extra).i32_eqz().if_(BlockType::Empty);
    emit_err_invalid(&mut i);
    i.end();
    i.i32_const(1).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(extra).i32_gt_u().br_if(1);
    i.local_get(k).local_get(j).i32_add().local_get(n).i32_ge_u().if_(BlockType::Empty);
    i.local_get(k).i64_extend_i32_u().call(F_INT_TO_STRING).local_set(lo);
    i.i32_const(inc_pre as i32).local_get(lo).call(F_CONCAT).local_set(c);
    i.local_get(lo).call(F_DEC_FLAT);
    i.i32_const(16).call(F_ALLOC).local_tee(r);
    i.i32_const(1).i32_store(m_tag);
    i.local_get(r).local_get(c).i32_store(m_pay);
    i.local_get(r).return_();
    i.end();
    i.local_get(b).i32_const(pay).i32_add().local_get(k).i32_add().local_get(j).i32_add();
    i.i32_load8_u(byte);
    i.local_set(c);
    i.local_get(c);
    i.local_get(lo).i32_const(0x80).local_get(j).i32_const(1).i32_eq().select();
    i.i32_lt_u();
    i.local_get(c);
    i.local_get(hi).i32_const(0xBF).local_get(j).i32_const(1).i32_eq().select();
    i.i32_gt_u();
    i.i32_or().if_(BlockType::Empty);
    emit_err_invalid(&mut i);
    i.end();
    i.local_get(vlen).i32_const(1).i32_add().local_set(vlen);
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.local_get(k).local_get(extra).i32_add().i32_const(1).i32_add().local_set(k);
    i.end();
    i.br(0).end().end();
    i.i32_const(16).call(F_ALLOC).local_tee(r);
    i.i32_const(0).i32_store(m_tag);
    i.local_get(b).call(F_INC);
    i.local_get(r).local_get(b).i32_store(m_pay);
    i.local_get(r);
    i.end();
    crate::witness::anchor::seal(anchor, &f);
    f
}

pub(crate) fn emit_utf8_lossy_helper() -> Function {
    let (b, n, out, k, w, b0, extra, lo, hi, vlen, ok, j, c) =
        (0u32, 1u32, 2u32, 3u32, 4u32, 5u32, 6u32, 7u32, 8u32, 9u32, 10u32, 11u32, 12u32);
    let pay = almide_layout::PAYLOAD as i32;
    let mut f = Function::new([(12, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(b).i32_load(len_memarg()).local_set(n);
    i.local_get(n).i32_const(3).i32_mul().call(F_ALLOC).local_set(out);
    i.local_get(out).i32_const(pay).i32_add().local_set(w);
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(n).i32_ge_u().br_if(1);
    i.local_get(b).i32_const(pay).i32_add().local_get(k).i32_add();
    i.i32_load8_u(MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_set(b0);
    i.local_get(b0).i32_const(0x80).i32_lt_u().if_(BlockType::Empty);
    i.local_get(w).local_get(b0).i32_store8(MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_get(w).i32_const(1).i32_add().local_set(w);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.else_();
    i.i32_const(0).local_set(extra);
    i.i32_const(0x80).local_set(lo);
    i.i32_const(0xBF).local_set(hi);
    i.local_get(b0).i32_const(0xC2).i32_ge_u();
    i.local_get(b0).i32_const(0xDF).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(1).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xE0).i32_eq().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.i32_const(0xA0).local_set(lo);
    i.end();
    i.local_get(b0).i32_const(0xE1).i32_ge_u();
    i.local_get(b0).i32_const(0xEC).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xED).i32_eq().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.i32_const(0x9F).local_set(hi);
    i.end();
    i.local_get(b0).i32_const(0xEE).i32_ge_u();
    i.local_get(b0).i32_const(0xEF).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(2).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xF0).i32_eq().if_(BlockType::Empty);
    i.i32_const(3).local_set(extra);
    i.i32_const(0x90).local_set(lo);
    i.end();
    i.local_get(b0).i32_const(0xF1).i32_ge_u();
    i.local_get(b0).i32_const(0xF3).i32_le_u();
    i.i32_and().if_(BlockType::Empty);
    i.i32_const(3).local_set(extra);
    i.end();
    i.local_get(b0).i32_const(0xF4).i32_eq().if_(BlockType::Empty);
    i.i32_const(3).local_set(extra);
    i.i32_const(0x8F).local_set(hi);
    i.end();
    i.local_get(extra).i32_eqz().if_(BlockType::Empty);
    i.local_get(w).i32_const(0xEF).i32_store8(MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_get(w).i32_const(0xBF).i32_store8(MemArg { offset: 1, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_get(w).i32_const(0xBD).i32_store8(MemArg { offset: 2, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_get(w).i32_const(3).i32_add().local_set(w);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.else_();
    i.i32_const(1).local_set(vlen);
    i.i32_const(1).local_set(ok);
    i.i32_const(1).local_set(j);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(j).local_get(extra).i32_gt_u().br_if(1);
    i.local_get(k).local_get(j).i32_add().local_get(n).i32_ge_u().if_(BlockType::Empty);
    i.i32_const(0).local_set(ok);
    i.br(2);
    i.end();
    i.local_get(b).i32_const(pay).i32_add().local_get(k).i32_add().local_get(j).i32_add();
    i.i32_load8_u(MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_set(c);
    i.local_get(c);
    i.local_get(lo).i32_const(0x80).local_get(j).i32_const(1).i32_eq().select();
    i.i32_lt_u();
    i.local_get(c);
    i.local_get(hi).i32_const(0xBF).local_get(j).i32_const(1).i32_eq().select();
    i.i32_gt_u();
    i.i32_or().if_(BlockType::Empty);
    i.i32_const(0).local_set(ok);
    i.br(2);
    i.end();
    i.local_get(vlen).i32_const(1).i32_add().local_set(vlen);
    i.local_get(j).i32_const(1).i32_add().local_set(j);
    i.br(0).end().end();
    i.local_get(ok).if_(BlockType::Empty);
    i.local_get(w);
    i.local_get(b).i32_const(pay).i32_add().local_get(k).i32_add();
    i.local_get(extra).i32_const(1).i32_add();
    i.memory_copy(0, 0);
    i.local_get(w).local_get(extra).i32_add().i32_const(1).i32_add().local_set(w);
    i.local_get(k).local_get(extra).i32_add().i32_const(1).i32_add().local_set(k);
    i.else_();
    i.local_get(w).i32_const(0xEF).i32_store8(MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_get(w).i32_const(0xBF).i32_store8(MemArg { offset: 1, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_get(w).i32_const(0xBD).i32_store8(MemArg { offset: 2, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
    i.local_get(w).i32_const(3).i32_add().local_set(w);
    i.local_get(k).local_get(vlen).i32_add().local_set(k);
    i.end();
    i.end();
    i.end();
    i.br(0).end().end();
    i.local_get(out);
    i.local_get(w).local_get(out).i32_const(pay).i32_add().i32_sub();
    i.i32_store(len_memarg());
    i.local_get(out);
    i.end();
    f
}

pub(crate) fn emit_err_text_helper() -> Function {
    let (s, n, out, k, w, b) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let (cp, m, sh) = (6u32, 7u32, 8u32);
    let pay = almide_layout::PAYLOAD as i32;
    let byte = MemArg { offset: 0, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(8, ValType::I32)]);
    let anchor = crate::witness::anchor::begin_fn();
    let mut i = f.instructions();
    let put = |i: &mut wasm_encoder::InstructionSink<'_>, c: u8| {
        i.local_get(w).i32_const(c as i32).i32_store8(byte);
        i.local_get(w).i32_const(1).i32_add().local_set(w);
    };
    let hex = |i: &mut wasm_encoder::InstructionSink<'_>, shift: i32| {
        i.local_get(w);
        i.local_get(b).i32_const(shift).i32_shr_u().i32_const(15).i32_and();
        i.local_get(b).i32_const(shift).i32_shr_u().i32_const(15).i32_and().i32_const(10).i32_lt_u();
        i.if_(BlockType::Result(ValType::I32)).i32_const('0' as i32).else_().i32_const('a' as i32 - 10).end();
        i.i32_add().i32_store8(byte);
        i.local_get(w).i32_const(1).i32_add().local_set(w);
    };
    i.local_get(s).i32_load(len_memarg()).local_set(n);
    i.local_get(n).i32_const(6).i32_mul().call(F_ALLOC).local_set(out);
    i.local_get(out).i32_const(pay).i32_add().local_set(w);
    i.i32_const(0).local_set(k);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(k).local_get(n).i32_ge_u().br_if(1);
    let site = crate::witness::bounds::helper_loop_exit(&f);
    f.instructions().local_get(s).i32_const(pay).i32_add().local_get(k).i32_add().i32_load8_u(byte);
    crate::witness::bounds::helper_read(site, &f);
    let mut i = f.instructions();
    i.local_set(b);
    i.block(BlockType::Empty);
    for (c, esc) in [(b'\t', b't'), (b'\r', b'r'), (b'\n', b'n'), (0u8, b'0')] {
        i.local_get(b).i32_const(c as i32).i32_eq().if_(BlockType::Empty);
        put(&mut i, b'\\');
        put(&mut i, esc);
        i.local_get(k).i32_const(1).i32_add().local_set(k);
        i.br(2);
        i.end();
    }
    i.local_get(b).i32_const(0x20).i32_lt_u();
    i.local_get(b).i32_const(0x7f).i32_eq();
    i.i32_or().if_(BlockType::Empty);
    for c in *b"\\u{" {
        put(&mut i, c);
    }
    i.local_get(b).i32_const(16).i32_ge_u().if_(BlockType::Empty);
    hex(&mut i, 4);
    i.end();
    hex(&mut i, 0);
    put(&mut i, b'}');
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.br(2);
    i.end();
    let addr = |i: &mut wasm_encoder::InstructionSink<'_>| {
        i.local_get(s).i32_const(pay).i32_add().local_get(k).i32_add();
    };
    emit_errtext_multibyte(&mut i, &addr, (k, n, b, w), (cp, m, sh), 1);
    i.local_get(w).local_get(b).i32_store8(byte);
    i.local_get(w).i32_const(1).i32_add().local_set(w);
    i.local_get(k).i32_const(1).i32_add().local_set(k);
    i.end();
    i.br(0).end().end();
    i.local_get(out);
    i.local_get(w).local_get(out).i32_const(pay).i32_add().i32_sub();
    i.i32_store(len_memarg());
    i.local_get(out);
    i.end();
    crate::witness::anchor::seal(anchor, &f);
    f
}

/// The multi-byte half of a C-418 escape loop (#4126, #4265), shared by every
/// escaper this compiler emits in wasm: at a UTF-8 lead byte `b` (>= 0xC0)
/// whose whole sequence lies inside the text (`k + len <= n`), decode the code
/// point into `cp`; if almide-base's `ALMIDE_RT_ERRTEXT_ESCAPED` holds it,
/// write `\u{<lowercase hex, no leading zeros>}` at `w` (advancing `w`),
/// move `k` past the sequence and branch to the loop (`loop_depth` is the
/// loop's depth from where this code is placed). Anything else falls
/// through. `addr` pushes the address of byte `k`. The ranges are the table
/// itself, read at emit time: no leg keeps a copy of its own.
pub fn emit_errtext_multibyte(
    i: &mut wasm_encoder::InstructionSink<'_>,
    addr: &dyn Fn(&mut wasm_encoder::InstructionSink<'_>),
    (k, n, b, w): (u32, u32, u32, u32),
    (cp, m, sh): (u32, u32, u32),
    loop_depth: u32,
) {
    let at = |j: u64| MemArg { offset: j, align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let put = |i: &mut wasm_encoder::InstructionSink<'_>, c: u8| {
        i.local_get(w).i32_const(c as i32).i32_store8(at(0));
        i.local_get(w).i32_const(1).i32_add().local_set(w);
    };
    i.local_get(b).i32_const(0xc0).i32_ge_u().if_(BlockType::Empty);
    i.i32_const(2).i32_const(3).local_get(b).i32_const(0xe0).i32_lt_u().select();
    i.i32_const(4).local_get(b).i32_const(0xf0).i32_lt_u().select().local_set(m);
    i.local_get(k).local_get(m).i32_add().local_get(n).i32_le_u().if_(BlockType::Empty);
    i.local_get(b).i32_const(0x7f).local_get(m).i32_shr_u().i32_and().local_set(cp);
    for j in 1..4u64 {
        i.local_get(m).i32_const(j as i32).i32_gt_u().if_(BlockType::Empty);
        i.local_get(cp).i32_const(6).i32_shl();
        addr(i);
        i.i32_load8_u(at(j)).i32_const(0x3f).i32_and().i32_or().local_set(cp);
        i.end();
    }
    i.i32_const(0);
    for &(lo, hi) in almide_base::err_text::ALMIDE_RT_ERRTEXT_ESCAPED {
        if hi < 0x80 {
            continue;
        }
        let lo = lo.max(0x80);
        i.local_get(cp).i32_const(lo as i32).i32_sub().i32_const((hi - lo) as i32).i32_le_u().i32_or();
    }
    i.if_(BlockType::Empty);
    for c in *b"\\u{" {
        put(i, c);
    }
    i.i32_const(20).local_set(sh);
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(cp).local_get(sh).i32_shr_u().br_if(1);
    i.local_get(sh).i32_eqz().br_if(1);
    i.local_get(sh).i32_const(4).i32_sub().local_set(sh);
    i.br(0);
    i.end().end();
    i.block(BlockType::Empty).loop_(BlockType::Empty);
    i.local_get(w);
    i.local_get(cp).local_get(sh).i32_shr_u().i32_const(15).i32_and();
    i.local_get(cp).local_get(sh).i32_shr_u().i32_const(15).i32_and().i32_const(10).i32_lt_u();
    i.if_(BlockType::Result(ValType::I32)).i32_const('0' as i32).else_().i32_const('a' as i32 - 10).end();
    i.i32_add().i32_store8(at(0));
    i.local_get(w).i32_const(1).i32_add().local_set(w);
    i.local_get(sh).i32_eqz().br_if(1);
    i.local_get(sh).i32_const(4).i32_sub().local_set(sh);
    i.br(0);
    i.end().end();
    put(i, b'}');
    i.local_get(k).local_get(m).i32_add().local_set(k);
    i.br(loop_depth + 3);
    i.end();
    i.end();
    i.end();
}
