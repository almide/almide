use almide_ir::{IrExpr, IrExprKind, VarId};
use wasm_encoder::{BlockType, ValType};

use crate::bytes::{byte_k, BYTES};
use crate::emitter::Emitter;
use crate::*;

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

pub(crate) fn is_scalar_buffer_store(module: &str, func: &str) -> bool {
    module == "bytes" && func.starts_with("__set_")
}

pub(crate) fn is_window_store(module: &str, func: &str) -> bool {
    crate::bytes_decl::writes_within(module, func) == Some(0)
}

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
        i.local_get(hs64);
        i.local_get(hn).i32_const(1).local_get(hn).i32_const(0).i32_gt_u().select();
        i.i64_extend_i32_u();
        i.local_get(hs64);
        i.local_get(hn).i32_const(1).local_get(hn).i32_const(0).i32_gt_u().select();
        i.i64_extend_i32_u();
        i.i64_lt_s().select();
        i.i32_wrap_i64().local_set(hs);
        i.local_get(hn).local_get(hs).i32_add().i32_const(1).i32_sub();
        i.local_get(hs).i32_div_u();
        i.i32_const(4).i32_mul().call(F_ALLOC).local_set(ho);
        i.i32_const(0).local_set(hw);
        i.i32_const(0).local_set(hoff);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hoff).local_get(hn).i32_ge_u().br_if(1);
        i.local_get(hs);
        i.local_get(hn).local_get(hoff).i32_sub();
        i.local_get(hs).local_get(hn).local_get(hoff).i32_sub().i32_lt_u();
        i.select().local_set(hc);
        i.local_get(hc).call(F_ALLOC);
        i.local_tee(hc);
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
    pub(crate) fn lower_bytes_index(&mut self, index: &IrExpr, count: Option<u32>) -> Result<SliceTy, EmitError> {
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(index, Some(INT), ArgMode::Borrow)?;
        let ih = self.hold_i64()?;
        self.f.instructions().local_set(ih);
        let site = crate::witness::bounds::site(None);
        self.bytes_room_one(bh, ih, count);
        let msg = self.pool.intern("index out of bounds");
        self.f.instructions().i32_eqz().if_(BlockType::Empty).i32_const(msg as i32);
        crate::witness::bounds::check(site, self.f);
        self.emit_error_frame_abort();
        self.witness_abort_site();
        let mut i = self.f.instructions();
        i.end();
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add().i64_load8_u(byte_k(0));
        crate::witness::bounds::access(site, false, self.f);
        self.release_i64();
        self.release_i32();
        Ok(INT)
    }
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
    pub(crate) fn bytes_room_one(&mut self, bh: u32, ih: u32, count: Option<u32>) {
        let mut i = self.f.instructions();
        i.local_get(ih);
        match count {
            Some(c) => i.local_get(c),
            None => i.local_get(bh).i32_load(len_memarg()).i64_extend_i32_u(),
        };
        i.i64_lt_u();
    }
    fn load_le(&mut self, width: u8, signed: bool, float: bool, k: u8) {
        let mut i = self.f.instructions();
        match (width, signed) {
            _ if float => i.f64_load(byte_k(k)),
            (1, true) => i.i64_load8_s(byte_k(k)),
            (1, false) => i.i64_load8_u(byte_k(k)),
            (2, true) => i.i64_load16_s(byte_k(k)),
            (2, false) => i.i64_load16_u(byte_k(k)),
            (4, true) => i.i64_load32_s(byte_k(k)),
            (4, false) => i.i64_load32_u(byte_k(k)),
            _ => i.i64_load(byte_k(k)),
        };
    }
    pub(crate) fn lower_bytes_read_bits(
        &mut self,
        b: &IrExpr,
        pos: &IrExpr,
        width: u8,
        signed: bool,
        be: bool,
        float: bool,
    ) -> Result<(), EmitError> {
        let proven = match (self.room_proven.take(), &b.kind, &pos.kind) {
            (Some((pb, pp, w)), IrExprKind::Var { id: bid }, IrExprKind::Var { id: pid }) => {
                pb == *bid && pp == *pid && i64::from(width) <= w
            }
            _ => false,
        };
        let whole_float = float && width == 8 && !be;
        if !be && (proven || self.room_free(b, pos, width)) {
            let (from, k) = self.cut_place(b, pos, width).unwrap_or((pos, 0));
            self.lower_arg(b, Some(BYTES), ArgMode::Borrow)?;
            let bh = self.hold_i32()?;
            self.f.instructions().local_set(bh);
            self.lower_arg(from, Some(INT), ArgMode::Borrow)?;
            self.f.instructions().i32_wrap_i64().local_get(bh).i32_add();
            self.load_le(width, signed, whole_float, k);
            self.release_i32();
            return Ok(());
        }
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
        i.if_(BlockType::Result(if whole_float { ValType::F64 } else { ValType::I64 }));
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add();
        if be {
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
            let _ = i;
            self.load_le(width, signed, whole_float, 0);
        }
        let mut i = self.f.instructions();
        i.else_();
        if whole_float {
            i.f64_const(0.0.into());
        } else {
            i.i64_const(0);
        }
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i64();
        self.release_i32();
        Ok(())
    }
    fn store_float(&mut self, b: &IrExpr, pos: &IrExpr, bh: u32, ih: u32, proven: bool) -> Result<(), EmitError> {
        let hv = self.hold_f64()?;
        self.f.instructions().local_set(hv);
        let checked = !proven && !self.room_free(b, pos, 8);
        if checked {
            self.room_at(b, pos, bh, ih, 8);
            self.f.instructions().if_(BlockType::Empty);
        }
        let mut i = self.f.instructions();
        i.local_get(bh).local_get(ih).i32_wrap_i64().i32_add();
        i.local_get(hv).f64_const(wasm_encoder::Ieee64::new(0x7FF8_0000_0000_0000));
        i.local_get(hv).local_get(hv).f64_eq().select();
        i.f64_store(byte_k(0));
        if checked {
            i.end();
        }
        self.release_f64();
        self.release_i64();
        self.release_i32();
        Ok(())
    }
    pub(crate) fn lower_bytes_set(
        &mut self,
        b: &IrExpr,
        pos: &IrExpr,
        v: &IrExpr,
        width: u8,
        be: bool,
        float: bool,
    ) -> Result<(), EmitError> {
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
                let scr = self.scr_i32_local;
                let rebound = self.emit_local_cow(*id, F_COW, scr);
                self.witness_local_cow(*id, rebound);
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
            self.lower_arg(v, Some(FLOAT), ArgMode::Borrow)?;
            if width == 8 && !be {
                return self.store_float(b, pos, bh, ih, proven);
            }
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
                self.lower_bytes_read_bits(b, i, 1, false, false, false)?;
                self.f.instructions().i64_const(0).i64_ne();
                Ok(Some(Some(Lowered::scalar(BOOL))))
            }
            ("read_u8", [b, i]) => {
                self.lower_bytes_read_bits(b, i, 1, false, false, false)?;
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
                    false,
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
                let be = func.ends_with("_be");
                self.lower_bytes_read_bits(b, i, width, false, be, true)?;
                if width == 4 {
                    self.f.instructions().i32_wrap_i64().f32_reinterpret_i32().f64_promote_f32();
                } else if be {
                    self.f.instructions().f64_reinterpret_i64();
                }
                Ok(Some(Some(Lowered::scalar(FLOAT))))
            }
            ("read_f16_le", [b, i]) => {
                self.lower_bytes_read_bits(b, i, 2, false, false, false)?;
                self.f.instructions().i32_wrap_i64().call(F_F16_TO_F64);
                Ok(Some(Some(Lowered::scalar(FLOAT))))
            }
            _ => Ok(None),
        }
    }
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

    pub(crate) fn proven_room(&self, cond: &IrExpr, then: &IrExpr) -> Option<(VarId, VarId, i64)> {
        use almide_ir::{BinOp, CallTarget};
        let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } = &then.kind else { return None };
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
