use wasm_encoder::{BlockType, Function, InstructionSink, MemArg, MemArgTarget, ValType};

const INLINE_MAX: i32 = 16;

const VECTOR: u64 = 16;
const VECTOR_MAX: u64 = 8 * VECTOR;

const PAYLOAD: u64 = almide_layout::PAYLOAD as u64;
const _: () = assert!(PAYLOAD >= 8);

fn at(offset: u64) -> MemArg {
    MemArg { offset, align: 0, target: MemArgTarget::Memory(0), ordering: None }
}

type Push<'a> = &'a dyn Fn(&mut InstructionSink<'_>);

pub(crate) fn emit_exact_copy(i: &mut InstructionSink<'_>, dst: Push<'_>, src: Push<'_>, len: Push<'_>, long: u32) {
    len(i);
    i.i32_const(INLINE_MAX).i32_le_u().if_(BlockType::Empty);
    emit_short_copy(i, dst, src, len, INLINE_MAX as u64 + 1);
    i.else_();
    let window = |i: &mut InstructionSink<'_>| {
        dst(i);
        i.i32_const(PAYLOAD as i32).i32_add();
        src(i);
        i.i32_const(PAYLOAD as i32).i32_add();
        len(i);
    };
    len(i);
    i.i32_const(VECTOR_MAX as i32).i32_le_u().if_(BlockType::Empty);
    window(i);
    i.call(long);
    i.else_();
    window(i);
    i.memory_copy(0, 0);
    i.end();
    i.end();
}

pub(crate) fn emit_short_copy(i: &mut InstructionSink<'_>, dst: Push<'_>, src: Push<'_>, len: Push<'_>, below: u64) {
    let two_moves = |i: &mut InstructionSink<'_>, w: u64| {
        let (head, tail) = (at(PAYLOAD), at(PAYLOAD - w));
        dst(i);
        src(i);
        if w == 8 {
            i.i64_load(head);
        } else {
            i.i32_load(head);
        }
        dst(i);
        len(i);
        i.i32_add();
        src(i);
        len(i);
        i.i32_add();
        if w == 8 {
            i.i64_load(tail).i64_store(tail).i64_store(head);
        } else {
            i.i32_load(tail).i32_store(tail).i32_store(head);
        }
    };
    if below > 8 {
        len(i);
        i.i32_const(8).i32_ge_u().if_(BlockType::Empty);
        two_moves(i, 8);
        i.else_();
    }
    if below > 4 {
        len(i);
        i.i32_const(4).i32_ge_u().if_(BlockType::Empty);
        two_moves(i, 4);
        i.else_();
    }
    if below > 1 {
        len(i);
        i.if_(BlockType::Empty);
        let (first, last) = (at(PAYLOAD), at(PAYLOAD - 1));
        dst(i);
        src(i);
        i.i32_load8_u(first);
        dst(i);
        len(i);
        i.i32_const(1).i32_shr_u().i32_add();
        src(i);
        len(i);
        i.i32_const(1).i32_shr_u().i32_add().i32_load8_u(first);
        dst(i);
        len(i);
        i.i32_add();
        src(i);
        len(i);
        i.i32_add().i32_load8_u(last);
        i.i32_store8(last).i32_store8(first).i32_store8(first);
        i.end();
    }
    if below > 4 {
        i.end();
    }
    if below > 8 {
        i.end();
    }
}

pub(crate) const FIXED_MAX: i64 = 16;

pub(crate) fn fixed_len(n: &almide_ir::IrExpr) -> Option<i64> {
    match &n.kind {
        almide_ir::IrExprKind::LitInt { value } if (1..=FIXED_MAX).contains(value) => Some(*value),
        _ => None,
    }
}

pub(crate) fn fixed_span(start: &almide_ir::IrExpr, end: &almide_ir::IrExpr) -> Option<i64> {
    use almide_ir::{BinOp, IrExprKind};
    let IrExprKind::Var { id } = &start.kind else { return None };
    let IrExprKind::BinOp { op: BinOp::AddInt, left, right } = &end.kind else { return None };
    let same = |e: &almide_ir::IrExpr| matches!(&e.kind, IrExprKind::Var { id: other } if other == id);
    if same(left) {
        fixed_len(right)
    } else if same(right) {
        fixed_len(left)
    } else {
        None
    }
}

pub(crate) fn fixed_windows(func: &str, args: &[almide_ir::IrExpr]) -> Option<(i64, &'static [usize])> {
    match (func, args) {
        ("copy_from", [_, _, _, _, n]) => Some((fixed_len(n)?, &[0, 1])),
        ("copy_within", [_, start, end, _]) => Some((fixed_span(start, end)?, &[0])),
        _ => None,
    }
}

pub(crate) fn emit_fixed_arm(
    i: &mut InstructionSink<'_>,
    dst: Push<'_>,
    src: Push<'_>,
    rooms: ([u32; 2], [u32; 2]),
    limits: Option<[u32; 2]>,
    n: i64,
) {
    let (offsets, blocks) = rooms;
    let Some(limits) = limits else {
        i.local_get(offsets[0]).local_get(offsets[1]).i64_or().i64_const(0).i64_ge_s();
        for (offset, block) in offsets.into_iter().zip(blocks) {
            i.local_get(offset);
            i.local_get(block).i32_load(crate::len_memarg()).i64_extend_i32_u().i64_const(n).i64_sub();
            i.i64_le_s().i32_and();
        }
        i.if_(BlockType::Empty);
        emit_fixed_move(i, dst, src, n as u64);
        if n > 1 {
            i.else_();
        }
        return;
    };
    i.block(BlockType::Empty);
    if n > 1 {
        i.block(BlockType::Empty);
    }
    for (offset, limit) in offsets.into_iter().zip(limits) {
        i.local_get(offset).local_get(limit).i64_lt_u().i32_eqz().br_if(0);
    }
    emit_fixed_move(i, dst, src, n as u64);
    if n > 1 {
        i.br(1).end();
    }
}

pub(crate) fn emit_copy_under(
    i: &mut InstructionSink<'_>,
    dst: Push<'_>,
    src: Push<'_>,
    len: Push<'_>,
    fixed: Option<i64>,
    long: Option<u32>,
) {
    match (fixed, long) {
        (Some(n), _) => emit_short_copy(i, dst, src, len, n as u64),
        (None, Some(long)) => emit_exact_copy(i, dst, src, len, long),
        (None, None) => unreachable!("a copy of unknown length names the window move"),
    }
}

pub(crate) fn emit_fixed_move(i: &mut InstructionSink<'_>, dst: Push<'_>, src: Push<'_>, n: u64) {
    let pair = |i: &mut InstructionSink<'_>, w: u64| {
        let (head, tail) = (at(PAYLOAD), at(PAYLOAD + n - w));
        dst(i);
        src(i);
        if w == 8 {
            i.i64_load(head);
        } else {
            i.i32_load(head);
        }
        dst(i);
        src(i);
        if w == 8 {
            i.i64_load(tail).i64_store(tail).i64_store(head);
        } else {
            i.i32_load(tail).i32_store(tail).i32_store(head);
        }
    };
    match n {
        16 => {
            dst(i);
            src(i);
            i.v128_load(at(PAYLOAD)).v128_store(at(PAYLOAD));
        }
        8 => {
            dst(i);
            src(i);
            i.i64_load(at(PAYLOAD)).i64_store(at(PAYLOAD));
        }
        9..=15 => pair(i, 8),
        4 => {
            dst(i);
            src(i);
            i.i32_load(at(PAYLOAD)).i32_store(at(PAYLOAD));
        }
        5..=7 => pair(i, 4),
        _ => {
            let (first, mid, last) = (at(PAYLOAD), at(PAYLOAD + n / 2), at(PAYLOAD + n - 1));
            dst(i);
            src(i);
            i.i32_load8_u(first);
            dst(i);
            src(i);
            i.i32_load8_u(mid);
            dst(i);
            src(i);
            i.i32_load8_u(last);
            i.i32_store8(last).i32_store8(mid).i32_store8(first);
        }
    }
}

pub(crate) fn emit_window_move() -> Function {
    let (dst, src, n, dst_tail, src_tail) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let mut f = Function::new([(2, ValType::I32)]);
    {
        let mut i = f.instructions();
        let tiers = [(1u64, 2 * VECTOR), (2, 4 * VECTOR), (4, VECTOR_MAX)];
        for (k, longest) in tiers {
            let last = longest == VECTOR_MAX;
            if !last {
                i.local_get(n).i32_const(longest as i32).i32_le_u().if_(BlockType::Empty);
            }
            for (tail, start) in [(dst_tail, dst), (src_tail, src)] {
                i.local_get(start).local_get(n).i32_add().i32_const((VECTOR * k) as i32).i32_sub().local_set(tail);
            }
            for (to, from) in [(dst_tail, src_tail), (dst, src)] {
                for v in (0..k).rev() {
                    i.local_get(to).local_get(from).v128_load(at(VECTOR * v));
                }
            }
            for _group in 0..2 {
                for v in 0..k {
                    i.v128_store(at(VECTOR * v));
                }
            }
            if !last {
                i.else_();
            }
        }
        for _ in 1..tiers.len() {
            i.end();
        }
        i.end();
    }
    f
}
