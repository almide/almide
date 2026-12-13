//! Bytes read/set matrix (C-229 totality) + the append-family
//! builders — split from bytes.rs for the file budget. The layout
//! doctrine lives in bytes.rs's module doc.

use almide_ir::{IrExpr, IrExprKind, VarId};
use wasm_encoder::{BlockType, ValType};

use crate::bytes::{byte_k, BYTES};
use crate::emitter::Emitter;
use crate::*;

/// A byte buffer's scalar READ on the structural leg (#4944): a position
/// read of the typed byte IO matrix (`bytes.__read_*`, not the `_at` /
/// `_array` forms, which answer a block), its fused `?? d` form
/// (`bytes.__read_*#or`), the one-byte read with a fallback
/// (`front_desugar::BYTES_GET_OR`) and the room test
/// (`front_desugar::BYTES_ROOM`).
/// Each takes the buffer by borrow, answers a scalar and writes nothing, so a
/// call site may hand the buffer to a `mut` param right after it
/// (writeback_move.rs `other_arg_holds`).
pub(crate) fn is_scalar_buffer_read(module: &str, func: &str) -> bool {
    let read = |f: &str| f.starts_with("__read_") && !f.ends_with("_at") && !f.ends_with("_array");
    module == "bytes"
        && (func == crate::emit::front_desugar::BYTES_ROOM
            || func == crate::emit::front_desugar::BYTES_GET_OR
            || func.strip_suffix(crate::bytes::READ_OR_SUFFIX).is_some_and(read)
            || (read(func) && !func.contains('#')))
}

pub(crate) fn read_span(func: &str) -> Option<(i128, i128)> {
    let read = func.strip_prefix("__read_")?;
    let bits = if read == "u8" {
        8
    } else if read.contains("16") {
        16
    } else if read.contains("32") {
        32
    } else {
        return None;
    };
    let half = 1i128 << (bits - 1);
    match read.as_bytes().first() {
        Some(b'u') => Some((0, 2 * half - 1)),
        Some(b'i') => Some((-half, half - 1)),
        _ => None,
    }
}

/// A byte buffer's scalar STORE in place: a position write of the typed
/// byte IO matrix (`bytes.__set_*`). It writes through the receiver without
/// replacing its block (`lower_bytes_set`), so a loop that reaches a buffer
/// only through these and the reads above judges copy-on-write once
/// (cow_hoist.rs).
pub(crate) fn is_scalar_buffer_store(module: &str, func: &str) -> bool {
    module == "bytes" && func.starts_with("__set_")
}

/// A byte buffer's WINDOW store in place: a fn declared `@writes_within` its
/// receiver (bytes_decl.rs — a copy into it, a copy inside it, a fill). Each
/// reads its receiver through the COW gate first and then writes the block
/// it holds without replacing it (the receiver protocol, bytes_recv.rs), so
/// like a scalar store it leaves the buffer uniquely held and counts as a
/// store for the once-per-entry judge (cow_hoist.rs).
pub(crate) fn is_window_store(module: &str, func: &str) -> bool {
    crate::bytes_decl::writes_within(module, func) == Some(0)
}

/// Argument `k` of an op is only BORROWED and read: the buffer of a scalar
/// read, and a buffer the fn is declared to `@reads_only` (bytes_decl.rs —
/// the buffer whose length is asked, a window copy's source). The arm takes
/// no credit of it, writes nothing through it and keeps no handle to it, so
/// a caller's block may be lent to it (param_borrow.rs) and a loop may read
/// a buffer through it without sharing it (cow_hoist.rs).
pub(crate) fn borrows_buffer(module: &str, func: &str, k: usize) -> bool {
    (k == 0 && is_scalar_buffer_read(module, func)) || crate::equal_run::lends(module, func, k) || crate::bytes_decl::reads_only(module, func, k)
}

pub(crate) fn is_total_read_expr(e: &IrExpr) -> bool {
    match &e.kind {
        IrExprKind::LitInt { .. } | IrExprKind::LitFloat { .. } | IrExprKind::LitBool { .. } | IrExprKind::Var { .. } => true,
        IrExprKind::UnOp { operand, .. } => is_total_read_expr(operand),
        IrExprKind::BinOp { op, left, right } => {
            !almide_ir::speculation::binop_may_trap(*op, right) && is_total_read_expr(left) && is_total_read_expr(right)
        }
        IrExprKind::Call { target: almide_ir::CallTarget::Module { module, func, .. }, args, .. } => {
            is_scalar_buffer_read(module.as_str(), func.as_str())
                && args.iter().all(|a| matches!(a.kind, IrExprKind::Var { .. } | IrExprKind::LitInt { .. }))
        }
        _ => false,
    }
}

impl Emitter<'_> {

    /// chunks: `b.chunks(size)` — size <= 0 yields the empty list; a
    /// size past the buffer is one whole chunk (the i64 clamp precedes
    /// every i32 narrowing).
    pub(crate) fn lower_bytes_chunks(&mut self, b: &IrExpr, size: &IrExpr) -> ArmResult {
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(size, Some(INT), ArgMode::Borrow)?;
        let hs64 = self.hold_i64()?;
        let hs = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hoff = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hs64);
        i.local_get(hb).i32_load(len_memarg()).local_set(hn);
        i.local_get(hs64).i64_const(0).i64_le_s().if_(BlockType::Result(ValType::I32));
        i.i32_const(0).call(F_ALLOC);
        i.else_();
        // s = min(size, max(n, 1)) — an i32-safe stride that still means
        // "one chunk" for any size >= n
        i.local_get(hs64);
        i.local_get(hn).i32_const(1).local_get(hn).i32_const(0).i32_gt_u().select();
        i.i64_extend_i32_u();
        i.local_get(hs64);
        i.local_get(hn).i32_const(1).local_get(hn).i32_const(0).i32_gt_u().select();
        i.i64_extend_i32_u();
        i.i64_lt_s().select();
        i.i32_wrap_i64().local_set(hs);
        // count = ceil(n / s); out = List[Bytes] (4-byte handles)
        i.local_get(hn).local_get(hs).i32_add().i32_const(1).i32_sub();
        i.local_get(hs).i32_div_u();
        i.i32_const(4).i32_mul().call(F_ALLOC).local_set(ho);
        i.i32_const(0).local_set(hw);
        i.i32_const(0).local_set(hoff);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hoff).local_get(hn).i32_ge_u().br_if(1);
        // c = min(s, n - off)
        i.local_get(hs);
        i.local_get(hn).local_get(hoff).i32_sub();
        i.local_get(hs).local_get(hn).local_get(hoff).i32_sub().i32_lt_u();
        i.select().local_set(hc);
        i.local_get(hc).call(F_ALLOC);
        i.local_tee(hc); // reuse: chunk handle (byte count now spent)
        i.i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_get(hoff).i32_add();
        i.local_get(hc).i32_load(len_memarg());
        i.memory_copy(0, 0);
        i.local_get(ho).local_get(hw).i32_add().local_get(hc).i32_store(slot_memarg(0));
        i.local_get(hw).i32_const(4).i32_add().local_set(hw);
        i.local_get(hoff).local_get(hc).i32_load(len_memarg()).i32_add().local_set(hoff);
        i.br(0).end().end();
        i.local_get(ho);
        i.end();
        let _ = i;
        for _ in 0..7 {
            self.release_i32();
        }
        self.release_i64();
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(BYTES)))))
    }
    /// `b[i]` on Bytes (#2747), the Bytes block already on the stack: the
    /// byte as an Int, and out of range the list index's abort frame
    /// (`Error: index out of bounds`, exit 1) — native's checked index into
    /// the same buffer. Not C-229's defaulting read: the index syntax traps
    /// on every leg.
    pub(crate) fn lower_bytes_index(&mut self, index: &IrExpr, count: Option<u32>) -> Result<SliceTy, EmitError> {
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(index, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        self.f.instructions().local_set(ih);
        // #4005: a Bytes index is never a fact candidate (a loose slot).
        let site = crate::witness::bounds::site(None);
        self.bytes_room_one(bh, ih, count);
        let msg = self.pool.intern("index out of bounds");
        self.f.instructions().i32_eqz().if_(BlockType::Empty).i32_const(msg as i32);
        crate::witness::bounds::check(site, self.f);
        self.emit_error_frame_abort();
        // #2755: out of bounds ABORTS — a recorded abort terminal on its arm.
        self.witness_abort_site();
        let mut i = self.f.instructions();
        i.end();
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add().i64_load8_u(byte_k(0));
        crate::witness::bounds::access(site, false, self.f);
        self.release_i64();
        self.release_i32();
        Ok(INT)
    }
    /// C-229 totality: a read DEFAULTS and a write NO-OPS when the window
    /// [pos, pos+width) leaves the buffer — negative pos included, never a
    /// trap.
    /// Leaves the in-room boolean (i32) on the stack.
    pub(crate) fn bytes_room(&mut self, bh: u32, ih: u32, width: u8) {
        if width == 1 {
            return self.bytes_room_one(bh, ih, None);
        }
        let mut i = self.f.instructions();
        i.local_get(ih);
        i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u();
        i.i64_const(i64::from(width)).i64_sub();
        i.local_get(ih).i64_sub().i64_or();
        i.i64_const(32).i64_shr_u().i64_eqz();
    }
    /// ONE BYTE asks one question (#5021): `0 <= pos <= len - 1` is
    /// `pos <u len` — a negative pos reads as 2^63 or more, above every
    /// length, the empty buffer's included — so a byte-compare loop's two
    /// reads per byte compare once each. `count`: the length the enclosing loop
    /// read once (len_hoist.rs), when the buffer is a local it hoisted;
    /// else the length is loaded here. almide-anchor-check holds this shape
    /// to the access (`operands/covers.rs`, `room1_of`).
    pub(crate) fn bytes_room_one(&mut self, bh: u32, ih: u32, count: Option<u32>) {
        let mut i = self.f.instructions();
        i.local_get(ih);
        match count {
            Some(c) => i.local_get(c),
            None => i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u(),
        };
        i.i64_lt_u();
    }
    /// The whole scalar-read family as ONE shape: guard → window bits as
    /// i64 (sign-extended per the surface), out of room → 0. Floats, bool
    /// and f16 convert the bits afterwards — 0 bits IS each type's
    /// native default (0.0 / false), so the default needs no second path.
    pub(crate) fn lower_bytes_read_bits(
        &mut self,
        b: &IrExpr,
        pos: &IrExpr,
        width: u8,
        signed: bool,
        be: bool,
    ) -> Result<(), EmitError> {
        // The arm of an `if` whose condition already asked this window's
        // room (`proven_room`, #4944): the read skips its own test, as a set does.
        let proven = match (self.room_proven.take(), &b.kind, &pos.kind) {
            (Some((pb, pp, w)), IrExprKind::Var { id: bid }, IrExprKind::Var { id: pid }) => {
                pb == *bid && pp == *pid && i64::from(width) <= w
            }
            _ => false,
        };
        self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(pos, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        let ha = self.hold_i32()?;
        self.f.instructions().local_set(ih);
        if proven {
            self.f.instructions().i32_const(1);
        } else {
            self.room_at(b, pos, bh, ih, width);
        }
        let mut i = self.f.instructions();
        i.if_(BlockType::Result(ValType::I64));
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add();
        if be {
            // compose MSB-first: acc = (acc << 8) | byte[k]
            i.local_set(ha);
            i.local_get(ha).i64_load8_u(byte_k(0));
            for k in 1..width {
                i.i64_const(8).i64_shl();
                i.local_get(ha).i64_load8_u(byte_k(k)).i64_or();
            }
            if signed {
                match width {
                    2 => {
                        i.i64_extend16_s();
                    }
                    4 => {
                        i.i64_extend32_s();
                    }
                    _ => {}
                }
            }
        } else {
            match (width, signed) {
                (1, true) => i.i64_load8_s(byte_k(0)),
                (1, false) => i.i64_load8_u(byte_k(0)),
                (2, true) => i.i64_load16_s(byte_k(0)),
                (2, false) => i.i64_load16_u(byte_k(0)),
                (4, true) => i.i64_load32_s(byte_k(0)),
                (4, false) => i.i64_load32_u(byte_k(0)),
                _ => i.i64_load(byte_k(0)),
            };
        }
        i.else_().i64_const(0).end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i32();
        Ok(())
    }
    /// The scalar-set family: value bits ALWAYS evaluate (argument order
    /// is unconditional), then the guarded store — or nothing.
    pub(crate) fn lower_bytes_set(
        &mut self,
        b: &IrExpr,
        pos: &IrExpr,
        v: &IrExpr,
        width: u8,
        be: bool,
        float: bool,
    ) -> Result<(), EmitError> {
        // RC-5: this family mutates IN PLACE through the receiver with
        // no write-back — under share-at-bind the receiver may be held
        // by a snapshot, so a Var receiver reads through the COW gate
        // (which also repoints the var at the unique copy), and a record
        // var's field through the two-level record+field gate. A temporary
        // (a call result, a fresh value) is mutated and dropped, as native
        // does. Any other receiver — a nested path (`o.inner.buf`), an
        // element — has an owner this leg does not model, and a store
        // through a block that owner may share is exactly the aliasing
        // miscompile the two gates exist for (the nested path printed the
        // write through its alias); it keeps bytes_recv.rs's honest wall.
        let proven = match (self.room_proven.take(), &b.kind, &pos.kind) {
            (Some((pb, pp, w)), IrExprKind::Var { id: bid }, IrExprKind::Var { id: pid }) => {
                pb == *bid && pp == *pid && i64::from(width) <= w
            }
            _ => false,
        };
        if let almide_ir::IrExprKind::Var { id } = &b.kind
            && let Some((var_idx, var_ty, vglob)) = self.mut_var(id)
            && var_ty == BYTES
        {
            if !vglob && self.cow_hoisted(*id) {
                // #3345: this loop judges the buffer once (cow_hoist.rs) —
                // the route `b[i] = v` takes, with the same rebind event.
                let scr = self.scr_i32_local;
                self.emit_local_cow(*id, F_COW, scr);
                self.witness_mut_rebind(*id, false);
                self.f.instructions().local_get(scr);
            } else {
                self.emit_read_mut_var_cow(id, var_idx, var_ty, vglob)?;
            }
        } else if !self.emit_read_field_bytes_cow(b)? {
            if matches!(b.kind, almide_ir::IrExprKind::Member { .. } | almide_ir::IrExprKind::IndexAccess { .. } | almide_ir::IrExprKind::TupleIndex { .. }) {
                return unsup("bytes-set-nonvar");
            }
            self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(pos, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        self.f.instructions().local_set(ih);
        if float {
            // A float set is a NaN-observation boundary like every bytes
            // float writer: the append family's one NaN rule (C-210, #3658).
            self.lower_arg(v, Some(FLOAT), ArgMode::Borrow)?;
            self.emit_float_obs_bits(u32::from(width))?;
        } else {
            self.room_held = match (proven, &b.kind, &pos.kind) {
                (true, IrExprKind::Var { id: bid }, IrExprKind::Var { id: pid }) if is_total_read_expr(v) => {
                    Some((*bid, *pid, i64::from(width)))
                }
                _ => None,
            };
            let value = self.lower_arg(v, Some(INT), ArgMode::Borrow);
            self.room_held = None;
            value?;
        }
        let hv = self.hold_i64()?;
        let ha = self.hold_i32()?;
        self.f.instructions().local_set(hv);
        if !proven {
            self.room_at(b, pos, bh, ih, width);
            self.f.instructions().if_(BlockType::Empty);
        }
        let mut i = self.f.instructions();
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add();
        if be {
            i.local_set(ha);
            for k in 0..width {
                i.local_get(ha).local_get(hv);
                let sh = i64::from(width - 1 - k) * 8;
                if sh > 0 {
                    i.i64_const(sh).i64_shr_u();
                }
                i.i64_store8(byte_k(k));
            }
        } else {
            i.local_get(hv);
            match width {
                1 => i.i64_store8(byte_k(0)),
                2 => i.i64_store16(byte_k(0)),
                4 => i.i64_store32(byte_k(0)),
                _ => i.i64_store(byte_k(0)),
            };
        }
        if !proven {
            i.end();
        }
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(())
    }
    /// The C-229 scalar read/set matrix — every width, both
    /// endiannesses, TOTAL: an out-of-room read is the type's default,
    /// an out-of-room set is a no-op (negative and top-of-i64 positions
    /// included). Err(..) inside; Ok(None) = not a matrix surface.
    pub(crate) fn lower_bytes_rw(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let width_of = |f: &str| {
            if f.contains("16") {
                2
            } else if f.contains("32") {
                4
            } else {
                8
            }
        };
        match (func, args) {
            ("read_bool", [b, i]) => {
                self.lower_bytes_read_bits(b, i, 1, false, false)?;
                self.f.instructions().i64_const(0).i64_ne();
                Ok(Some(Some(Lowered::scalar(BOOL))))
            }
            // One byte (#5292): what `bytes.get_u8` inlines to (readers.rs).
            ("read_u8", [b, i]) => {
                self.lower_bytes_read_bits(b, i, 1, false, false)?;
                Ok(Some(Some(Lowered::scalar(INT))))
            }
            ("read_u16_le" | "read_u16_be" | "read_i16_le" | "read_i16_be" | "read_u32_le"
            | "read_u32_be" | "read_i32_le" | "read_i32_be" | "read_i64_le" | "read_i64_be", [b, i]) => {
                self.lower_bytes_read_bits(
                    b,
                    i,
                    width_of(func),
                    func.starts_with("read_i"),
                    func.ends_with("_be"),
                )?;
                Ok(Some(Some(Lowered::scalar(INT))))
            }
            ("set_u8", [b, i, v]) => {
                self.lower_bytes_set(b, i, v, 1, false, false)?;
                Ok(Some(None))
            }
            ("set_u16_le" | "set_u16_be" | "set_i16_le" | "set_i16_be" | "set_u32_le"
            | "set_u32_be" | "set_i32_le" | "set_i32_be" | "set_i64_le" | "set_i64_be", [b, i, v]) => {
                self.lower_bytes_set(b, i, v, width_of(func), func.ends_with("_be"), false)?;
                Ok(Some(None))
            }
            ("set_f32_le" | "set_f32_be" | "set_f64_le" | "set_f64_be", [b, i, v]) => {
                self.lower_bytes_set(b, i, v, width_of(func), func.ends_with("_be"), true)?;
                Ok(Some(None))
            }
            ("read_f32_le" | "read_f32_be" | "read_f64_le" | "read_f64_be", [b, i]) => {
                let width = width_of(func);
                self.lower_bytes_read_bits(b, i, width, false, func.ends_with("_be"))?;
                if width == 4 {
                    self.f.instructions().i32_wrap_i64().f32_reinterpret_i32().f64_promote_f32();
                } else {
                    self.f.instructions().f64_reinterpret_i64();
                }
                Ok(Some(Some(Lowered::scalar(FLOAT))))
            }
            // f16 bits through the same total window; 0 bits = 0.0.
            ("read_f16_le", [b, i]) => {
                self.lower_bytes_read_bits(b, i, 2, false, false)?;
                self.f.instructions().i32_wrap_i64().call(F_F16_TO_F64);
                Ok(Some(Some(Lowered::scalar(FLOAT))))
            }
            _ => Ok(None),
        }
    }
    /// `bytes.__read_*#or(b, pos, w, d)` (#4944): a checked reader's `?? d`
    /// read in place — the room test of the `w`-byte window once, then the
    /// read (its own test skipped: the window is proven, the read no wider),
    /// or `d`. `b` and `pos` are variables or literals (the inliner binds
    /// anything else), so the read's re-lowering of them reads the same
    /// values; `d` is a literal or a variable, lowered only on the none path.
    pub(crate) fn lower_bytes_read_or(&mut self, read: &str, args: &[IrExpr]) -> ArmResult {
        let [b, pos, w, d] = args else { return unsup("bytes-read-or-arity") };
        let Some(ty) = crate::ty::slice_ty_of(&d.ty, self.types) else { return unsup("bytes-read-or-type") };
        let IrExprKind::LitInt { value: width } = w.kind else { return unsup("bytes-read-or-width") };
        let held = match (self.room_held, &b.kind, &pos.kind) {
            (Some((hb, hp, hw)), IrExprKind::Var { id: bid }, IrExprKind::Var { id: pid }) if hb == *bid && hp == *pid && width <= hw => {
                Some((*bid, *pid, width))
            }
            _ => None,
        };
        if held.is_some() {
            self.room_proven = held;
            let lowered = self.lower_bytes_rw(read, &args[..2]);
            self.room_proven = None;
            if !matches!(lowered?, Some(Some(_))) {
                return unsup("bytes-read-or-read");
            }
            return Ok(Some(Lowered::scalar(ty)));
        }
        // The original argument nodes, never copies: the module-call audit
        // (`witness_module_result`) looks for the hook each one fired.
        self.lower_bytes_room_test(b, pos, w)?;
        self.f.instructions().if_(BlockType::Result(ty.val_type()));
        self.room_proven = match (&b.kind, &pos.kind) {
            (IrExprKind::Var { id: bid }, IrExprKind::Var { id: pid }) => Some((*bid, *pid, width)),
            _ => None,
        };
        let lowered = self.lower_bytes_rw(read, &args[..2]);
        self.room_proven = None;
        if !matches!(lowered?, Some(Some(_))) {
            return unsup("bytes-read-or-read");
        }
        self.f.instructions().else_();
        self.lower_arg(d, Some(ty), ArgMode::Borrow)?;
        self.f.instructions().end();
        Ok(Some(Lowered::scalar(ty)))
    }

    /// A unit `if` whose condition is the room test of a byte window and
    /// whose then-arm is exactly one in-place set of that window — what a
    /// checked writer becomes once inlined (inline_calls.rs `writer_body`).
    /// The set's own room test (`bytes_room`) asks the same question of the
    /// same block, so the arm's set may skip it: Some((b, p, W)), taken by
    /// `lower_bytes_set`, which checks its receiver and position are those
    /// variables and its width at most W. Sound because nothing runs between
    /// the condition and the set's room test but the set's own receiver
    /// read — its COW gate copies the block at the same length and writes
    /// no local — and its position read, so `p` and the length still hold
    /// what the condition read; the set's value is evaluated after both are
    /// held, as the skipped test would have used those same held values.
    pub(crate) fn proven_room(&self, cond: &IrExpr, then: &IrExpr) -> Option<(VarId, VarId, i64)> {
        use almide_ir::{BinOp, CallTarget};
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &then.kind else { return None };
        // A set, or (#4944) a position read of the scalar matrix — what a
        // checked reader's `if` becomes once inlined (inline_calls/readers.rs).
        let f = func.as_str();
        let read = f.starts_with("__read_") && !f.ends_with("_at") && !f.ends_with("_array");
        if module.as_str() != "bytes" || !(is_scalar_buffer_store("bytes", f) || read) {
            return None;
        }
        let (Some(IrExprKind::Var { id: b }), Some(IrExprKind::Var { id: p })) =
            (args.first().map(|a| &a.kind), args.get(1).map(|a| &a.kind))
        else {
            return None;
        };
        let var = |e: &IrExpr, v: &VarId| matches!(&e.kind, IrExprKind::Var { id } if id == v);
        // The room test as one op (`front_desugar::BYTES_ROOM`, #4944).
        if let IrExprKind::Call { target: CallTarget::Module { module: rm, func: rf, .. }, args: ra, .. } = &cond.kind
            && rm.as_str() == "bytes"
            && rf.as_str() == crate::emit::front_desugar::BYTES_ROOM
        {
            return match ra.as_slice() {
                [rb, rp, rw] => match (&rb.kind, &rp.kind, &rw.kind) {
                    (IrExprKind::Var { id: rb }, IrExprKind::Var { id: rp }, IrExprKind::LitInt { value: w }) => {
                        (rb == b && rp == p && *w > 0).then_some((*b, *p, *w))
                    }
                    _ => None,
                },
                _ => None,
            };
        }
        let IrExprKind::BinOp { op: BinOp::And, left, right } = &cond.kind else { return None };
        let IrExprKind::BinOp { op: BinOp::Gte, left: l0, right: zero } = &left.kind else { return None };
        let IrExprKind::BinOp { op: BinOp::Lte, left: l1, right: room } = &right.kind else { return None };
        let IrExprKind::BinOp { op: BinOp::SubInt, left: len, right: w } = &room.kind else { return None };
        let IrExprKind::Call { target: CallTarget::Module { module: lm, func: lf, .. }, args: largs, .. } = &len.kind else {
            return None;
        };
        let (IrExprKind::LitInt { value: 0 }, IrExprKind::LitInt { value: w }) = (&zero.kind, &w.kind) else { return None };
        let reads_b = lm.as_str() == "bytes" && lf.as_str() == "len" && largs.len() == 1 && var(&largs[0], b);
        (var(l0, p) && var(l1, p) && reads_b && *w > 0).then_some((*b, *p, *w))
    }
}
