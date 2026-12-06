//! The in-place `bytes` mutator arms (#3641): `fill`, `clear` and
//! `copy_within` change a unique receiver in place, through the receiver
//! protocol `push` and `copy_from` already use (bytes_recv.rs: classify,
//! read through the COW gate, mutate, write back). Split from bytes_recv.rs
//! so the arm chain (`-> ArmResult`, scripts/check-arm-args.sh) stays apart
//! from the receiver helper it calls.

use almide_ir::IrExpr;

use crate::bytes::BYTES;
use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    /// The in-place mutator protocol (#3641) — `push`'s and `copy_from`'s,
    /// shared: classify the receiver, read it through the COW gate (a var's
    /// shared block copies once and the var is repointed at the copy, so an
    /// alias keeps its bytes; a unique one passes through untouched), let
    /// `body` mutate the block held in the local it is handed, then write
    /// it back. A unique receiver therefore costs what the mutation touches
    /// — O(range) — where the functional lowering allocated and copied the
    /// whole buffer on every call, even for an empty range.
    fn bytes_in_place(
        &mut self,
        what: &str,
        b: &IrExpr,
        body: impl FnOnce(&mut Self, u32) -> Result<(), EmitError>,
    ) -> ArmResult {
        let recv = self.bytes_recv(what, b)?;
        self.emit_read_bytes_recv(&recv, b)?;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        body(self, hb)?;
        self.f.instructions().local_get(hb);
        self.emit_bytes_writeback(&recv)?;
        self.release_i32();
        Ok(None)
    }

    /// fill: every byte becomes `val as u8` (native `b.fill`).
    pub(crate) fn lower_bytes_fill(&mut self, b: &IrExpr, v: &IrExpr) -> ArmResult {
        self.bytes_in_place("fill", b, |e, hb| {
            e.lower_arg(v, Some(INT), ArgMode::Borrow)?;
            let hv = e.hold_i64()?;
            let mut i = e.f.instructions();
            i.local_set(hv);
            i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hv).i32_wrap_i64();
            i.local_get(hb).i32_load(len_memarg());
            i.memory_fill(0);
            e.release_i64();
            Ok(())
        })
    }

    /// clear (native `Vec::clear`, #1423 stage 4): length 0, capacity kept,
    /// so a refill reuses the block. A record field receiver is rebound to
    /// an empty buffer (`lower_field_clear`).
    pub(crate) fn lower_bytes_clear(&mut self, b: &IrExpr) -> ArmResult {
        if self.lower_field_clear(b)? {
            return Ok(None);
        }
        self.bytes_in_place("clear", b, |e, hb| {
            e.f.instructions().local_get(hb).i32_const(0).i32_store(len_memarg());
            Ok(())
        })
    }

    /// copy_within: memmove inside the buffer, NO-OP when the range is
    /// empty or the destination does not fit (C-213). The fit test is
    /// SUBTRACTIVE and signed — `d >= 0 && d <= len - (e - s)` — like
    /// `bytes_room`. The first cut copied native's `d + (e - s) <= len`
    /// "verbatim", and that sum wraps in i64 exactly as native's release
    /// usize arithmetic did: `-1 + 2 = 1 <= 6` passed, and where native's
    /// `Vec::copy_within` still had a slice bounds check behind the guard,
    /// this leg ran `memory.copy(payload - 1, ..)` and stored into the
    /// block header (#2474 — `[2, 2, 3, 4, 5, 6]` for `copy_within(b, 0, 2,
    /// -1)`, and `dst = -len` rewrote the length field). With `e <= len`
    /// (the clamp below) and `s < e`, `e - s` is in `[1, len]` and
    /// `len - (e - s)` in `[0, len)`, so a `d` that passes puts
    /// `[d, d + (e - s))` inside the payload — no offset can reach the move
    /// otherwise. The move is overlap-safe at every length (the inline tiers
    /// of bytes_copy.rs for 16 bytes or fewer, #5014; its window move past
    /// that, #5022), so it is done in place.
    pub(crate) fn lower_bytes_copy_within(&mut self, b: &IrExpr, s: &IrExpr, e: &IrExpr, d: &IrExpr) -> ArmResult {
        self.bytes_in_place("copy-within", b, |em, hb| {
            let mut held = [0u32; 3];
            for (slot, arg) in held.iter_mut().zip([s, e, d]) {
                em.lower_arg(arg, Some(INT), ArgMode::Borrow)?;
                *slot = em.hold_i64()?;
                em.f.instructions().local_set(*slot);
            }
            let [hs, he, hd] = held;
            // A window's start as `block + offset`; bytes_copy.rs adds the
            // payload header through its memargs.
            let window = |i: &mut wasm_encoder::InstructionSink<'_>, off: u32| {
                i.local_get(hb).local_get(off).i32_wrap_i64().i32_add();
            };
            let len = |i: &mut wasm_encoder::InstructionSink<'_>| {
                i.local_get(hb).i32_load(len_memarg()).i64_extend_i32_u();
            };
            let fixed = crate::bytes_copy::fixed_span(s, e);
            let mut i = em.f.instructions();
            if let Some(l) = fixed {
                i.local_get(hs).local_get(hd).i64_or().i64_const(0).i64_ge_s();
                i.local_get(hs);
                len(&mut i);
                i.i64_const(l).i64_sub().i64_le_s().i32_and();
                i.local_get(hd);
                len(&mut i);
                i.i64_const(l).i64_sub().i64_le_s().i32_and();
                i.if_(wasm_encoder::BlockType::Empty);
                crate::bytes_copy::emit_fixed_move(&mut i, &|i| window(i, hd), &|i| window(i, hs), l as u64);
                if l > 1 {
                    i.else_();
                }
            }
            if fixed != Some(1) {
                // e = min_u(e, len)
                i.local_get(he);
                len(&mut i);
                i.local_get(he);
                len(&mut i);
                i.i64_lt_u().select().local_set(he);
                // s < e (unsigned: a negative s is enormous and fails)
                //   && d >= 0 && d <= len - (e - s)
                i.local_get(hs).local_get(he).i64_lt_u();
                i.local_get(hd).i64_const(0).i64_ge_s().i32_and();
                i.local_get(hd);
                len(&mut i);
                i.local_get(he).local_get(hs).i64_sub().i64_sub();
                i.i64_le_s();
                i.i32_and().if_(wasm_encoder::BlockType::Empty);
                // #5014: `e` is not read again, so its hold becomes the length.
                // The move is overlap-safe at every length (bytes_copy.rs).
                i.local_get(he).local_get(hs).i64_sub().local_set(he);
                let count = |i: &mut wasm_encoder::InstructionSink<'_>| {
                    i.local_get(he).i32_wrap_i64();
                };
                match fixed {
                    Some(l) => {
                        crate::bytes_copy::emit_short_copy(&mut i, &|i| window(i, hd), &|i| window(i, hs), &count, l as u64)
                    }
                    None => {
                        let long = em.work.helper(crate::work::Helper::WindowMove);
                        crate::bytes_copy::emit_exact_copy(&mut i, &|i| window(i, hd), &|i| window(i, hs), &count, long)
                    }
                }
                i.end();
            }
            if fixed.is_some() {
                i.end();
            }
            for _ in held {
                em.release_i64();
            }
            Ok(())
        })
    }

    pub(crate) fn lower_bytes_copy_from(
        &mut self,
        dst: &IrExpr,
        src: &IrExpr,
        doff: &IrExpr,
        soff: &IrExpr,
        n: &IrExpr,
    ) -> ArmResult {
        let recv = self.bytes_recv("copy-from", dst)?;
        // The receiver is unique here (a var through the COW gate, a
        // temporary materialized unless fresh), so the window lands
        // in place: the old extra copy orphaned the receiver's own
        // block on every call (#2968 — 20k blocks over a loop).
        self.emit_read_bytes_recv(&recv, dst)?;
        let dh = self.hold_i32()?;
        self.f.instructions().local_set(dh);
        self.lower_arg(src, Some(BYTES), ArgMode::Borrow)?;
        let sh = self.hold_i32()?;
        self.f.instructions().local_set(sh);
        self.lower_arg(doff, Some(INT), ArgMode::Borrow)?;
        let hdo = self.hold_i64()?;
        self.f.instructions().local_set(hdo);
        self.lower_arg(soff, Some(INT), ArgMode::Borrow)?;
        let hso = self.hold_i64()?;
        self.f.instructions().local_set(hso);
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let hl = self.hold_i32()?;
        let fixed = crate::bytes_copy::fixed_len(n);
        let mut i = self.f.instructions();
        i.local_set(hn);
        if let Some(l) = fixed {
            i.local_get(hdo).local_get(hso).i64_or().i64_const(0).i64_ge_s();
            i.local_get(hdo);
            i.local_get(dh).i32_load(len_memarg()).i64_extend_i32_u().i64_const(l).i64_sub();
            i.i64_le_s().i32_and();
            i.local_get(hso);
            i.local_get(sh).i32_load(len_memarg()).i64_extend_i32_u().i64_const(l).i64_sub();
            i.i64_le_s().i32_and();
            i.if_(wasm_encoder::BlockType::Empty);
            crate::bytes_copy::emit_fixed_move(
                &mut i,
                &|i| {
                    i.local_get(dh).local_get(hdo).i32_wrap_i64().i32_add();
                },
                &|i| {
                    i.local_get(sh).local_get(hso).i32_wrap_i64().i32_add();
                },
                l as u64,
            );
            if l > 1 {
                i.else_();
            }
        }
        if fixed != Some(1) {
            // in-range offsets? (usize-wrap: negative = huge = miss)
            i.local_get(hdo).i64_const(0).i64_ge_s();
            i.local_get(hdo);
            i.local_get(dh).i32_load(len_memarg()).i64_extend_i32_u();
            i.i64_lt_s().i32_and();
            i.local_get(hso).i64_const(0).i64_ge_s().i32_and();
            i.local_get(hso);
            i.local_get(sh).i32_load(len_memarg()).i64_extend_i32_u();
            i.i64_lt_s().i32_and();
            i.local_get(hn).i64_const(0).i64_ge_s().i32_and();
            i.if_(wasm_encoder::BlockType::Empty);
            // len = min(n, dst_rem, src_rem) — select(v1,v2,cond) =
            // cond ? v1 : v2, so the REMAINDER is v1 under n > rem.
            i.local_get(dh)
                .i32_load(len_memarg())
                .local_get(hdo)
                .i32_wrap_i64()
                .i32_sub();
            i.local_get(hn).i32_wrap_i64();
            i.local_get(hn).i32_wrap_i64();
            i.local_get(dh)
                .i32_load(len_memarg())
                .local_get(hdo)
                .i32_wrap_i64()
                .i32_sub();
            i.i32_gt_u().select();
            i.local_set(hl);
            i.local_get(sh)
                .i32_load(len_memarg())
                .local_get(hso)
                .i32_wrap_i64()
                .i32_sub();
            i.local_get(hl);
            i.local_get(hl);
            i.local_get(sh)
                .i32_load(len_memarg())
                .local_get(hso)
                .i32_wrap_i64()
                .i32_sub();
            i.i32_gt_u().select();
            i.local_set(hl);
            // #5014: the source block is not read again, so its hold
            // becomes the source window's start (block + offset).
            i.local_get(sh).local_get(hso).i32_wrap_i64().i32_add().local_set(sh);
            let to = |i: &mut wasm_encoder::InstructionSink<'_>| {
                i.local_get(dh).local_get(hdo).i32_wrap_i64().i32_add();
            };
            let from = |i: &mut wasm_encoder::InstructionSink<'_>| {
                i.local_get(sh);
            };
            let count = |i: &mut wasm_encoder::InstructionSink<'_>| {
                i.local_get(hl);
            };
            match fixed {
                Some(l) => crate::bytes_copy::emit_short_copy(&mut i, &to, &from, &count, l as u64),
                None => {
                    let long = self.work.helper(crate::work::Helper::WindowMove);
                    crate::bytes_copy::emit_exact_copy(&mut i, &to, &from, &count, long);
                }
            }
            i.end();
        }
        if fixed.is_some() {
            i.end();
        }
        i.local_get(dh);
        let _ = i;
        self.emit_bytes_writeback(&recv)?;
        self.release_i32();
        self.release_i64();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        self.release_i32();
        Ok(None)
    }
}
