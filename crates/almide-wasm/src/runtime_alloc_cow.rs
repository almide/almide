use wasm_encoder::{BlockType, Function, MemArg, ValType};

use crate::*;

pub(crate) fn emit_map_reserve() -> Function {
    let (block, esz, la, cap, base) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let payload = almide_layout::PAYLOAD as i32;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).i32_load(len_memarg()).local_set(la);
    i.local_get(block).i32_load(word(almide_layout::CAP.offset)).local_set(cap);
    i.local_get(cap).local_get(la).i32_sub().local_get(esz).i32_ge_u().if_(BlockType::Empty);
    i.local_get(block).return_();
    i.end();
    crate::runtime_alloc::emit_double_cap_sat(&mut i, cap);
    i.local_get(cap).local_get(esz).i32_const(2).i32_shl().i32_lt_u().if_(BlockType::Empty);
    i.local_get(esz).i32_const(2).i32_shl().local_set(cap);
    i.end();
    i.local_get(cap).call(F_ALLOC).local_set(base);
    i.local_get(base).i32_const(payload).i32_add();
    i.local_get(block).i32_const(payload).i32_add();
    i.local_get(la);
    i.call(F_COPY);
    i.local_get(base).local_get(la).i32_store(word(almide_layout::LEN.offset));
    i.local_get(block).global_get(G_LINE_END).i32_ge_u();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_gt_u();
    i.i32_and().if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.local_get(block).call(F_DEC_FLAT);
    i.local_get(base);
    i.end();
    f
}

pub(crate) fn emit_cow() -> (Function, crate::helper_sig::HelperSig) {
    use crate::helper_sig::{HelperSig, Mode};
    let (block, copy) = (0u32, 1u32);
    let mut sig = HelperSig::new(&[Mode::C]);
    let fresh = sig.object(None);
    let b = block as usize;
    let word = |offset: u32| MemArg { offset: u64::from(offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(block).global_get(G_LINE_END).i32_lt_u().if_(BlockType::Empty);
    sig.branch();
    i.local_get(block).return_();
    sig.op(b, 'm');
    sig.exit();
    i.end();
    sig.arm();
    sig.join();
    i.local_get(block).i32_load(word(almide_layout::RC.offset)).i32_const(1).i32_le_u().if_(BlockType::Empty);
    sig.branch();
    i.local_get(block).return_();
    sig.op(b, 'm');
    sig.exit();
    i.end();
    sig.arm();
    sig.join();
    i.local_get(block).call(F_BLOCK_COPY).local_set(copy);
    sig.op(fresh, 'i');
    i.local_get(block).call(F_DEC_FLAT);
    sig.rc(b, 'd');
    i.local_get(copy);
    sig.op(fresh, 'm');
    i.end();
    (f, sig)
}
