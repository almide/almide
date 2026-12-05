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
//! - `n > 16`: `memory.copy`, as before, so a long copy costs what it did.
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

use wasm_encoder::{BlockType, InstructionSink, MemArg, MemArgTarget};

/// The longest copy done inline; a longer one goes to `memory.copy`.
const INLINE_MAX: i32 = 16;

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
/// their payloads.
pub(crate) fn emit_exact_copy(i: &mut InstructionSink<'_>, dst: Push<'_>, src: Push<'_>, len: Push<'_>) {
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
    len(i);
    i.i32_const(INLINE_MAX).i32_le_u().if_(BlockType::Empty);
    {
        len(i);
        i.i32_const(8).i32_ge_u().if_(BlockType::Empty);
        two_moves(i, 8);
        i.else_();
        {
            len(i);
            i.i32_const(4).i32_ge_u().if_(BlockType::Empty);
            two_moves(i, 4);
            i.else_();
            {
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
            i.end();
        }
        i.end();
    }
    i.else_();
    dst(i);
    i.i32_const(PAYLOAD as i32).i32_add();
    src(i);
    i.i32_const(PAYLOAD as i32).i32_add();
    len(i);
    i.memory_copy(0, 0);
    i.end();
}
