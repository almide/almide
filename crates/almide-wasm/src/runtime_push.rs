use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::helper_sig::{HelperSig, Mode};
use crate::*;

pub(crate) fn emit_list_push(s: Scalar) -> (Function, HelperSig) {
    let (list, v, la, cap, base, k) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
    let stride = s.slot_size();
    let mut sig = HelperSig::new(&[Mode::C, if stride == 4 { Mode::C } else { Mode::B }]);
    let fresh = sig.object(None);
    let (lo, vo) = (list as usize, v as usize);
    let payload = almide_layout::PAYLOAD as i32;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(if stride == 4 { 4 } else { 3 }, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(list).i32_load(len_memarg()).local_set(la);
    i.local_get(list).i32_load(word(almide_layout::CAP.offset)).local_set(cap);
    i.local_get(cap).local_get(la).i32_sub().i32_const(stride as i32).i32_ge_u().if_(BlockType::Empty);
    sig.branch();
    i.local_get(list).local_get(la).i32_add();
    i.local_get(v);
    match s {
        Scalar::Int => i.i64_store(slot_memarg(0)),
        _ => i.i32_store(slot_memarg(0)),
    };
    if stride == 4 {
        sig.op(vo, 'm');
    }
    i.local_get(list).local_get(la).i32_const(stride as i32).i32_add().i32_store(word(almide_layout::LEN.offset));
    i.local_get(list).return_();
    sig.op(lo, 'm');
    sig.exit();
    i.end();
    sig.arm();
    sig.join();
    crate::runtime_alloc::emit_double_cap_sat(&mut i, cap);
    i.local_get(cap).i32_const((4 * stride) as i32).i32_lt_u().if_(BlockType::Empty);
    i.i32_const((4 * stride) as i32).local_set(cap);
    i.end();
    i.local_get(cap).call(F_ALLOC).local_set(base);
    sig.op(fresh, 'i');
    i.local_get(base).i32_const(payload).i32_add();
    i.local_get(list).i32_const(payload).i32_add();
    i.local_get(la);
    i.call(F_COPY);
    i.local_get(base).local_get(la).i32_add();
    i.local_get(v);
    match s {
        Scalar::Int => i.i64_store(slot_memarg(0)),
        _ => i.i32_store(slot_memarg(0)),
    };
    if stride == 4 {
        sig.op(vo, 'm');
    }
    i.local_get(base).local_get(la).i32_const(stride as i32).i32_add().i32_store(word(almide_layout::LEN.offset));
    if stride == 4 {
        let elem = sig.object(None);
        sig.loop_open();
        i.local_get(list).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_ne().if_(BlockType::Empty);
        i.i32_const(0).local_set(k);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(k).local_get(la).i32_ge_u().br_if(1);
        i.local_get(base).local_get(k).i32_add().i32_load(slot_memarg(0)).call(F_INC);
        sig.rc(elem, 'a');
        sig.op(elem, 'm');
        i.local_get(k).i32_const(4).i32_add().local_set(k);
        i.br(0);
        i.end().end();
        i.end();
        sig.loop_close();
    }
    i.local_get(list).call(F_DEC_FLAT);
    sig.rc(lo, 'd');
    i.local_get(base);
    sig.op(fresh, 'm');
    i.end();
    (f, sig)
}

pub(crate) fn emit_bytes_push() -> (Function, HelperSig) {
    let (b, v, la, cap, base) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let mut sig = HelperSig::new(&[Mode::C, Mode::B]);
    let fresh = sig.object(None);
    let payload = almide_layout::PAYLOAD as i32;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let byte = MemArg { offset: u64::from(almide_layout::PAYLOAD), align: 0, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(b).i32_load(len_memarg()).local_set(la);
    i.local_get(b).i32_load(word(almide_layout::CAP.offset)).local_set(cap);
    i.local_get(cap).local_get(la).i32_sub().i32_const(1).i32_ge_u().if_(BlockType::Empty);
    sig.branch();
    i.local_get(b).local_get(la).i32_add();
    i.local_get(v);
    i.i64_store8(byte);
    i.local_get(b).local_get(la).i32_const(1).i32_add().i32_store(word(almide_layout::LEN.offset));
    i.local_get(b).return_();
    sig.op(b as usize, 'm');
    sig.exit();
    i.end();
    sig.arm();
    sig.join();
    crate::runtime_alloc::emit_double_cap_sat(&mut i, cap);
    i.local_get(cap).i32_const(16).i32_lt_u().if_(BlockType::Empty);
    i.i32_const(16).local_set(cap);
    i.end();
    i.local_get(cap).call(F_ALLOC).local_set(base);
    sig.op(fresh, 'i');
    i.local_get(base).i32_const(payload).i32_add();
    i.local_get(b).i32_const(payload).i32_add();
    i.local_get(la);
    i.call(F_COPY);
    i.local_get(base).local_get(la).i32_add();
    i.local_get(v);
    i.i64_store8(byte);
    i.local_get(base).local_get(la).i32_const(1).i32_add().i32_store(word(almide_layout::LEN.offset));
    i.local_get(b).call(F_DEC_FLAT);
    sig.rc(b as usize, 'd');
    i.local_get(base);
    sig.op(fresh, 'm');
    i.end();
    (f, sig)
}
