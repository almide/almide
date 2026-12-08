//! #5014: the exact short copy `bytes.copy_from` and `bytes.copy_within`
//! emit where they used to emit a bare `memory.copy`.
//!
//! `memory.copy` with a length the engine cannot see is a call into the
//! engine's runtime, and it costs the same for 4 bytes as for 64 (about 5 ns
//! a copy under V8). A decoder that moves a few bytes per step spent most of
//! its time there: an LZ-style decode loop ran at 0.8 of the same loop in
//! safe Rust, whose slice copies hit the same call. With the shape below in
//! place of the call the loop runs at 1.7 times the Rust one, from the same
//! source.
//!
//! THE SHAPE, for `n` bytes from `src` to `dst`:
//!
//! - `8 <= n <= 16`: two 8-byte moves, one at the start and one ENDING at
//!   `n` (they overlap when `n < 16`);
//! - `4 <= n < 8`: the same with two 4-byte moves;
//! - `1 <= n < 4`: three 1-byte moves — first, middle (`n / 2`) and last;
//! - `n == 0`: nothing;
//! - `17 <= n <= 128`: a call to the module's ONE window move
//!   (`emit_window_move`, #5022), which moves 16-byte vectors the same way —
//!   `k` vectors from the start and `k` ENDING at `n`, for `k` = 1, 2, 4;
//! - `n > 128`: `memory.copy`, as before, so a long copy costs what it did.
//!
//! The vector tiers are one routine and not written out at each site, where
//! they would add 250 to 370 bytes each. The 16-byte tiers stay at the site:
//! that is where the copy is shortest and a call dearest (behind a call the
//! short-match decoder above loses 15 %). So does the `memory.copy` of a
//! long copy: reached through the routine it cost 3 ns a copy more under
//! wasmtime on x86 (129 bytes: 8.0 ns at the site, 11.2 ns behind the call).
//!
//! EXACT. Every tier reads only `[src, src + n)` and writes only `[dst, dst +
//! n)`: the two moves of a tier start at `+0` and at `+n - w`, and `n >= w`
//! there. So the callers' window tests cover these loads and stores exactly
//! as they covered the `memory.copy` they replace, and no byte outside the
//! destination window changes.
//!
//! OVERLAP. Each tier pushes every value it loads before it stores any (the
//! operand stack holds `addr, value` pairs and the stores pop them back), so
//! a tier is a move in the `memmove` sense for any overlap of the two
//! windows — what `memory.copy` is, and what `copy_within` promises.
//!
//! NO LOCAL. The addresses and the count are re-pushed through the three
//! closures wherever a tier needs them, so the shape takes nothing from the
//! hold pools: a site that compiled before still compiles.

use wasm_encoder::{BlockType, Function, InstructionSink, MemArg, MemArgTarget, ValType};

/// The longest copy done inline; a longer one goes to the window move.
const INLINE_MAX: i32 = 16;

/// A vector's width, and the longest copy the window move does in vectors
/// (four from each end); a longer one goes to `memory.copy`.
const VECTOR: u64 = 16;
const VECTOR_MAX: u64 = 8 * VECTOR;

const PAYLOAD: u64 = almide_layout::PAYLOAD as u64;
// A tier's tail move is addressed `block + off + n` with a memarg offset of
// `PAYLOAD - w`, which must not go below zero.
const _: () = assert!(PAYLOAD >= 8);

fn at(offset: u64) -> MemArg {
    MemArg { offset, align: 0, target: MemArgTarget::Memory(0), ordering: None }
}

type Push<'a> = &'a dyn Fn(&mut InstructionSink<'_>);

/// Move `len` bytes from `src` to `dst`. `dst` and `src` each push the i32
/// address `block + offset` — the block pointer plus the byte offset of the
/// window, the payload header NOT added (the memargs carry it). `len` pushes
/// the i32 byte count. All three are pure and may be pushed any number of
/// times. The caller has already established that both windows lie inside
/// their payloads. `long` is the module's window move (`Helper::WindowMove`).
pub(crate) fn emit_exact_copy(i: &mut InstructionSink<'_>, dst: Push<'_>, src: Push<'_>, len: Push<'_>, long: u32) {
    len(i);
    i.i32_const(INLINE_MAX).i32_le_u().if_(BlockType::Empty);
    emit_short_copy(i, dst, src, len, INLINE_MAX as u64 + 1);
    i.else_();
    // The two payload addresses and the count, for either long arm.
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
    // Two `w`-byte moves: `[+0, +w)` and `[+n - w, +n)`. Both loads first.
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
        // 1..=3 bytes: first, middle, last. `n == 0` skips.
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

/// `$move(dst, src, n)`: move `n` bytes between two payload addresses, for
/// the `17 <= n <= 128` that `emit_exact_copy` hands it — never fewer, since
/// a tier reaches back 16 bytes from `n`, and never more, since the last
/// tier's eight vectors cover 128.
///
/// For `n` in `17..=32`, `33..=64` and `65..=128` it takes `k` = 1, 2 and 4
/// vectors from the start and `k` ending at `n`. The two groups meet or
/// overlap because `n <= 32 k`, and both lie inside the window because
/// `n >= 16 k`, so it reads `[src, src + n)` and writes `[dst, dst + n)` and
/// nothing else. Every vector is loaded before the first is stored, so the
/// move is whole for any overlap of the two windows, and there is no loop
/// to leave by a mispredicted branch.
///
/// NO VECTOR LOCAL. Each load is pushed under its own destination address,
/// from the top address down, and the stores pop the pairs back upward. A
/// vector therefore exists only on the operand stack between its load and
/// its store, which is all the in-house VM admits of one (almide-wasm-vm,
/// REQ-VM-2).
pub(crate) fn emit_window_move() -> Function {
    let (dst, src, n, dst_tail, src_tail) = (0u32, 1u32, 2u32, 3u32, 4u32);
    let mut f = Function::new([(2, ValType::I32)]);
    {
        let mut i = f.instructions();
        // (vectors from each end, the longest copy they cover); the last tier
        // takes whatever the two before it did not.
        let tiers = [(1u64, 2 * VECTOR), (2, 4 * VECTOR), (4, VECTOR_MAX)];
        for (k, longest) in tiers {
            let last = longest == VECTOR_MAX;
            if !last {
                i.local_get(n).i32_const(longest as i32).i32_le_u().if_(BlockType::Empty);
            }
            // where the `k` vectors that END at `n` begin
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
