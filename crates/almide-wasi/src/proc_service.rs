use wasm_encoder::{BlockType, Function, ValType};

/// The process ops: `almide:process/spawn`'s `enum op`, case index = op − 80.
pub const PROC_OPS: std::ops::RangeInclusive<i32> = almide_wasm::host_ops::PROC;
/// The `process.start` child's ops (#4308): the cases after `run-with`, case
/// index = op − [`CHILD_CASE_BIAS`]. 91..=139 serve other families.
pub const PROC_CHILD_OPS: std::ops::RangeInclusive<i32> = almide_wasm::host_ops::PROC_CHILD;
/// `op − CHILD_CASE_BIAS` is a child op's WIT case index (11..=16).
pub const CHILD_CASE_BIAS: i32 = *PROC_CHILD_OPS.start() - (*PROC_OPS.end() - *PROC_OPS.start() + 1);

/// The WIT case past the child ops: the deadline the next operation ends at.
pub const LIMIT_CASE: i32 = *PROC_CHILD_OPS.end() - CHILD_CASE_BIAS + 1;

/// Is `op` one of `almide:process/spawn`'s operations?
pub fn is_proc_op(op: i32) -> bool {
    PROC_OPS.contains(&op) || PROC_CHILD_OPS.contains(&op)
}

/// The WIT case index of process op `op`.
pub fn proc_case(op: i32) -> i32 {
    if PROC_CHILD_OPS.contains(&op) { op - CHILD_CASE_BIAS } else { op - *PROC_OPS.start() }
}

/// The process op of WIT case `case` (the inverse of [`proc_case`]).
pub fn proc_op_of_case(case: i32) -> i32 {
    let base = *PROC_OPS.end() - *PROC_OPS.start() + 1;
    if case >= base { case + CHILD_CASE_BIAS } else { case + *PROC_OPS.start() }
}

/// Where the import writes its `result<string, string>` (discriminant at +0,
/// ptr at +4, len at +8): the park's free bytes between the newline byte and
/// the first message.
pub const PROC_RET: u64 = 32;
const _: () = assert!(PROC_RET >= crate::NL + 8 && PROC_RET + 12 <= crate::MSG);

/// Does the op set reach the subprocess service?
pub fn wants_proc(host_ops: &[i32]) -> bool {
    host_ops.iter().copied().any(is_proc_op)
}

/// The forwarder: `(op, a_ptr, a_len, b_ptr, b_len) -> i64`, the `fs_call`
/// answer packing (status in the high half, length in the low).
pub fn shim_proc(park: u64, g_plen: u32, g_ppos: u32, i_call: u32) -> Function {
    let mut f = Function::new([]);
    let mut i = f.instructions();
    i.local_get(0).i32_const(CHILD_CASE_BIAS).i32_sub();
    i.local_get(0).i32_const(*PROC_OPS.start()).i32_sub();
    i.local_get(0).i32_const(*PROC_CHILD_OPS.start()).i32_ge_s();
    i.select();
    for p in 1..5u32 {
        i.local_get(p);
    }
    i.i32_const((park + PROC_RET) as i32).call(i_call);
    i.i32_const(park as i32).i32_load(crate::mem(PROC_RET + 4)).global_set(g_ppos);
    i.i32_const(park as i32).i32_load(crate::mem(PROC_RET + 8)).global_set(g_plen);
    i.i32_const(park as i32).i32_load8_u(crate::mem8(PROC_RET)).i64_extend_i32_u().i64_const(32).i64_shl();
    i.global_get(g_plen).i64_extend_i32_u().i64_or();
    i.end();
    f
}

/// `cabi_realloc(old, old_size, align, new_size) -> ptr` over `heap`.
pub fn shim_cabi_realloc(heap: u32) -> Function {
    let (end, new_size, ptr) = (1u32, 3u32, 4u32);
    let mut f = Function::new([(1, ValType::I32)]);
    let mut i = f.instructions();
    i.global_get(heap).i32_const(7).i32_add().i32_const(-8).i32_and().local_tee(ptr);
    i.local_get(new_size).i32_add().local_set(end);
    i.local_get(end).memory_size(0).i32_const(16).i32_shl().i32_gt_u();
    i.if_(BlockType::Empty);
    i.local_get(end).memory_size(0).i32_const(16).i32_shl().i32_sub();
    i.i32_const(0xFFFF).i32_add().i32_const(16).i32_shr_u();
    i.memory_grow(0).i32_const(0).i32_lt_s();
    i.if_(BlockType::Empty);
    i.unreachable();
    i.end();
    i.end();
    i.local_get(end).global_set(heap);
    i.local_get(ptr);
    i.end();
    f
}
