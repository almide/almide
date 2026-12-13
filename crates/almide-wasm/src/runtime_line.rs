use wasm_encoder::{BlockType, Function, ValType};

use crate::*;

pub(crate) fn emit_append_copy() -> Function {
    let (cur, src, len) = (0u32, 1u32, 2u32);
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(cur).local_get(len).i32_add().global_get(G_LINE_ROOM).i32_gt_u().if_(BlockType::Empty);
    i.local_get(cur).local_get(len).call(F_LINE_GROW);
    i.end();
    i.local_get(cur).global_get(G_LINE_DELTA).i32_add();
    i.local_get(src);
    i.local_get(len);
    i.call(F_COPY);
    i.local_get(cur).local_get(len).i32_add();
    i.end();
    f
}

pub(crate) fn emit_line_grow() -> Function {
    let (cur, len, live, cap, blk) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let payload = almide_layout::PAYLOAD as i32;
    let mut f = Function::new([(3, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(cur).global_get(G_LINE_START).i32_sub().local_set(live);
    i.global_get(G_LINE_ROOM).global_get(G_LINE_START).i32_sub().i32_const(1).i32_shl().local_set(cap);
    i.local_get(cap).local_get(live).local_get(len).i32_add().i32_lt_u().if_(BlockType::Empty);
    i.local_get(live).local_get(len).i32_add().local_set(cap);
    i.end();
    i.local_get(cap).call(F_ALLOC).local_set(blk);
    i.local_get(blk).i32_const(payload).i32_add();
    i.global_get(G_LINE_START).global_get(G_LINE_DELTA).i32_add();
    i.local_get(live);
    i.call(F_COPY);
    i.global_get(G_LINE_DELTA).if_(BlockType::Empty);
    i.global_get(G_LINE_START)
        .global_get(G_LINE_DELTA)
        .i32_add()
        .i32_const(payload)
        .i32_sub()
        .call(F_FREE);
    i.end();
    i.local_get(blk).i32_const(payload).i32_add().global_get(G_LINE_START).i32_sub().global_set(G_LINE_DELTA);
    i.global_get(G_LINE_START).local_get(cap).i32_add().global_set(G_LINE_ROOM);
    i.end();
    f
}

pub(crate) fn emit_append_i64() -> Function {
    let (cur, v, len) = (0u32, 1u32, 2u32);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).call(F_ITOA).local_set(len);
    i.local_get(cur);
    i.i32_const(ITOA_END as i32).local_get(len).i32_sub();
    i.local_get(len);
    i.call(F_APPEND_COPY);
    i.end();
    f
}

pub(crate) fn emit_buf_to_block() -> Function {
    let (start, cur, len, bbase) = (0u32, 1u32, 2u32, 3u32);
    let payload = almide_layout::PAYLOAD as i32;
    let mut f = Function::new([(2, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(cur).local_get(start).i32_sub().local_set(len);
    i.local_get(len).call(F_ALLOC).local_set(bbase);
    i.local_get(bbase).i32_const(payload).i32_add();
    i.local_get(start).global_get(G_LINE_DELTA).i32_add();
    i.local_get(len);
    i.call(F_COPY);
    i.local_get(bbase);
    i.end();
    f
}

pub(crate) fn emit_line_print(import: u32) -> Function {
    let (start, cur) = (0u32, 1u32);
    let mut f = Function::new([]);
    f.instructions()
        .local_get(start)
        .global_get(G_LINE_DELTA)
        .i32_add()
        .local_get(cur)
        .local_get(start)
        .i32_sub()
        .call(import)
        .end();
    f
}

fn emit_append_raw() -> Function {
    let (cur, src, len) = (0u32, 1u32, 2u32);
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(cur).global_get(G_LINE_DELTA).i32_add();
    i.local_get(src).local_get(len).call(F_COPY);
    i.local_get(cur).local_get(len).i32_add();
    i.end();
    f
}

fn emit_append_i64_raw(raw: u32) -> Function {
    let (cur, v, len) = (0u32, 1u32, 2u32);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).call(F_ITOA).local_set(len);
    i.local_get(cur);
    i.i32_const(ITOA_END as i32).local_get(len).i32_sub();
    i.local_get(len);
    i.call(raw);
    i.end();
    f
}

fn emit_append_bool_raw(raw: u32, true_base: u32, false_base: u32) -> Function {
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
        .call(raw)
        .end();
    f
}

fn emit_print_i64(import: u32) -> Function {
    let (v, len) = (0u32, 1u32);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.local_get(v).call(F_ITOA).local_set(len);
    i.i32_const(ITOA_END as i32).local_get(len).i32_sub();
    i.local_get(len);
    i.call(import);
    i.end();
    f
}

pub(crate) fn helper_is_void(h: &Helper) -> bool {
    matches!(h, Helper::PrintI64 { .. })
}

pub(crate) fn helper_params(h: &Helper) -> Option<Vec<ValType>> {
    match h {
        Helper::AppendRaw => Some(vec![ValType::I32, ValType::I32, ValType::I32]),
        Helper::AppendI64Raw => Some(vec![ValType::I32, ValType::I64]),
        Helper::AppendBoolRaw { .. } => Some(vec![ValType::I32, ValType::I32]),
        Helper::PrintI64 { .. } => Some(vec![ValType::I64]),
        _ => None,
    }
}

pub(crate) fn helper_body(h: &Helper, work: &FnWork) -> Option<Function> {
    let raw = || work.helper(Helper::AppendRaw);
    Some(match h {
        Helper::AppendRaw => emit_append_raw(),
        Helper::AppendI64Raw => emit_append_i64_raw(raw()),
        Helper::AppendBoolRaw { true_base, false_base } => {
            emit_append_bool_raw(raw(), *true_base, *false_base)
        }
        Helper::PrintI64 { import } => emit_print_i64(*import),
        _ => return None,
    })
}
