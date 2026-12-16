use almide_ir::{IrExpr, IrExprKind};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    fn owned_edit_source(&mut self, xs: &IrExpr, operands: &[&IrExpr]) -> Result<Option<ETy>, EmitError> {
        match self.owned_reuse_source(xs, operands, None)? {
            None => Ok(None),
            Some(SliceTy::List(h)) => Ok(Some(h)),
            Some(got) => unsup(&format!("list-edit-of:{got:?}")),
        }
    }

    pub(crate) fn owned_reuse_source(
        &mut self,
        xs: &IrExpr,
        operands: &[&IrExpr],
        expect: Option<SliceTy>,
    ) -> Result<Option<SliceTy>, EmitError> {
        if self.metered {
            return Ok(None);
        }
        let dying = self.owned_receiver(xs, operands).flatten();
        if dying.is_none() && matches!(xs.kind, IrExprKind::Var { .. }) {
            return Ok(None);
        }
        self.owned_call_marks.set_moving(xs, dying.is_some());
        let got = self.lower_arg(xs, expect, ArgMode::Retain)?;
        self.owned_call_marks.set_moving(xs, false);
        if let Some((id, idx, _)) = dying {
            self.empty_dying(id, idx);
        }
        let cow = self.cow_fn_of(got);
        self.f.instructions().call(cow);
        Ok(Some(got))
    }

    fn edit_source(&mut self, xs: &IrExpr, operands: &[&IrExpr], what: &str) -> Result<ETy, EmitError> {
        if let Some(h) = self.owned_edit_source(xs, operands)? {
            return Ok(h);
        }
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-{what}-of:{other:?}")),
        };
        let copy = self.copy_fn_of(SliceTy::List(h));
        crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::EditCopies);
        self.f.instructions().call(copy);
        Ok(h)
    }

    pub(crate) fn lower_list_remove_at(
        &mut self,
        xs: &IrExpr,
        idx: &IrExpr,
    ) -> ArmResult {
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-remove-at-of:{other:?}")),
        };
        let stride = self.types.el(h).slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(idx, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let hl = self.hold_i32()?;
        let hin = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hn);
        i.local_get(hb).i32_load(len_memarg()).local_set(hl);
        i.local_get(hn).i64_const(0).i64_ge_s();
        i.local_get(hn);
        i.local_get(hl).i32_const(stride).i32_div_u().i64_extend_i32_u();
        i.i64_lt_s().i32_and().local_set(hin);
        i.local_get(hn).i64_const(i64::from(stride)).i64_mul().i32_wrap_i64();
        i.local_get(hl);
        i.local_get(hin).select().local_set(hk);
        i.local_get(hl);
        i.i32_const(stride).i32_const(0).local_get(hin).select();
        i.i32_sub().call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hk);
        i.memory_copy(0, 0);
        i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hk).i32_add();
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hk).i32_add();
        i.i32_const(stride).i32_const(0).local_get(hin).select().i32_add();
        i.local_get(hl).local_get(hk).i32_sub();
        i.i32_const(stride).i32_const(0).local_get(hin).select().i32_sub();
        i.memory_copy(0, 0);
        let _ = i;
        self.emit_inc_elems(ho, self.types.el(h));
        self.f.instructions().local_get(ho);
        for _ in 0..5 {
            self.release_i32();
        }
        self.release_i64();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    pub(crate) fn lower_list_reverse(&mut self, xs: &IrExpr) -> ArmResult {
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-reverse-of:{other:?}")),
        };
        let stride = self.types.el(h).slot_size() as i32;
        let hb = self.hold_i32()?;
        let hl = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hb);
        i.local_get(hb).i32_load(len_memarg()).local_set(hl);
        i.local_get(hl).call(F_ALLOC).local_set(ho);
        i.i32_const(0).local_set(hc);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hc).local_get(hl).i32_ge_u().br_if(1);
        i.local_get(ho)
            .local_get(hl)
            .i32_add()
            .i32_const(stride)
            .i32_sub()
            .local_get(hc)
            .i32_sub();
        i.local_get(hb).local_get(hc).i32_add();
        if stride == 8 {
            i.i64_load(slot_memarg(0)).i64_store(slot_memarg(0));
        } else {
            i.i32_load(slot_memarg(0)).i32_store(slot_memarg(0));
        }
        i.local_get(hc).i32_const(stride).i32_add().local_set(hc);
        i.br(0).end().end();
        let _ = i;
        self.emit_inc_elems(ho, self.types.el(h));
        self.f.instructions().local_get(ho);
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    pub(crate) fn lower_list_set(
        &mut self,
        xs: &IrExpr,
        idx: &IrExpr,
        v: &IrExpr,
    ) -> ArmResult {
        let h = self.edit_source(xs, &[idx, v], "set")?;
        let et = self.types.el(h);
        let stride = et.slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(idx, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        self.f.instructions().local_set(hn);
        self.lower_arg(v, Some(et), ArgMode::Retain)?;
        let old_dec = self.elem_is_handle(et).then(|| self.dec_fn_of(et));
        enum Hv {
            I64(u32),
            F64(u32),
            I32(u32),
        }
        let hv = match et.val_type() {
            ValType::I64 => Hv::I64(self.hold_i64()?),
            ValType::F64 => Hv::F64(self.hold_f64()?),
            _ => Hv::I32(self.hold_i32()?),
        };
        let (Hv::I64(hvi) | Hv::F64(hvi) | Hv::I32(hvi)) = hv;
        self.f.instructions().local_set(hvi);
        let mut i = self.f.instructions();
        i.local_get(hn).i64_const(0).i64_ge_s();
        i.local_get(hn);
        i.local_get(hb).i32_load(len_memarg()).i32_const(stride).i32_div_u().i64_extend_i32_u();
        i.i64_lt_s().i32_and().if_(BlockType::Empty);
        if let Some(dec) = old_dec {
            let _ = i;
            self.slot_release(|em| {
                let mut i = em.f.instructions();
                i.local_get(hb).local_get(hn).i32_wrap_i64().i32_const(stride).i32_mul().i32_add();
                i.i32_load(slot_memarg(0)).call(dec);
                Ok(())
            })?;
            i = self.f.instructions();
        }
        i.local_get(hb)
            .local_get(hn)
            .i32_wrap_i64()
            .i32_const(stride)
            .i32_mul()
            .i32_add()
            .local_get(hvi);
        let _ = i;
        self.store_ty_slot(et, 0);
        if let Some(dec) = old_dec {
            self.f.instructions().else_().local_get(hvi).call(dec);
            self.arm_retained_released(v);
        }
        self.f.instructions().end().local_get(hb);
        match hv {
            Hv::I64(_) => self.release_i64(),
            Hv::F64(_) => self.release_f64(),
            Hv::I32(_) => self.release_i32(),
        }
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    pub(crate) fn lower_list_take_end(
        &mut self,
        xs: &IrExpr,
        n: &IrExpr,
    ) -> ArmResult {
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-take-end-of:{other:?}")),
        };
        let stride = self.types.el(h).slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let hl = self.hold_i32()?;
        let hst = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hn);
        i.local_get(hn).i64_const(0).local_get(hn).i64_const(0).i64_gt_s().select().local_set(hn);
        i.local_get(hb).i32_load(len_memarg()).local_set(hl);
        i.i32_const(0);
        i.local_get(hl);
        i.local_get(hn).i64_const(i64::from(stride)).i64_mul().i32_wrap_i64();
        i.i32_sub();
        i.local_get(hn).i64_const(0).i64_lt_s();
        i.local_get(hn);
        i.local_get(hl).i32_const(stride).i32_div_u().i64_extend_i32_u();
        i.i64_ge_s().i32_or();
        i.select().local_set(hst);
        i.local_get(hl).local_get(hst).i32_sub().call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hst)
            .i32_add();
        i.local_get(hl).local_get(hst).i32_sub();
        i.memory_copy(0, 0);
        let _ = i;
        self.emit_inc_elems(ho, self.types.el(h));
        self.f.instructions().local_get(ho);
        for _ in 0..4 {
            self.release_i32();
        }
        self.release_i64();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    pub(crate) fn lower_list_drop_end(
        &mut self,
        xs: &IrExpr,
        n: &IrExpr,
    ) -> ArmResult {
        if let Some(h) = self.owned_edit_source(xs, &[n])? {
            return self.drop_end_in_place(h, n);
        }
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-drop-end-of:{other:?}")),
        };
        let stride = self.types.el(h).slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let hl = self.hold_i32()?;
        let hend = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hn);
        i.local_get(hn).i64_const(0).local_get(hn).i64_const(0).i64_gt_s().select().local_set(hn);
        i.local_get(hb).i32_load(len_memarg()).local_set(hl);
        i.i32_const(0);
        i.local_get(hl);
        i.local_get(hn).i64_const(i64::from(stride)).i64_mul().i32_wrap_i64();
        i.i32_sub();
        i.local_get(hn).i64_const(0).i64_lt_s();
        i.local_get(hn);
        i.local_get(hl).i32_const(stride).i32_div_u().i64_extend_i32_u();
        i.i64_ge_s().i32_or();
        i.select().local_set(hend);
        i.local_get(hend).call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hend);
        i.memory_copy(0, 0);
        let _ = i;
        self.emit_inc_elems(ho, self.types.el(h));
        self.f.instructions().local_get(ho);
        for _ in 0..4 {
            self.release_i32();
        }
        self.release_i64();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    fn drop_end_in_place(&mut self, h: ETy, n: &IrExpr) -> ArmResult {
        let et = self.types.el(h);
        let stride = et.slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let hl = self.hold_i32()?;
        let hend = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hn);
        i.local_get(hn).i64_const(0).local_get(hn).i64_const(0).i64_gt_s().select().local_set(hn);
        i.local_get(hb).i32_load(len_memarg()).local_set(hl);
        i.i32_const(0);
        i.local_get(hl);
        i.local_get(hn).i64_const(i64::from(stride)).i64_mul().i32_wrap_i64();
        i.i32_sub();
        i.local_get(hn).i64_const(0).i64_lt_s();
        i.local_get(hn);
        i.local_get(hl).i32_const(stride).i32_div_u().i64_extend_i32_u();
        i.i64_ge_s().i32_or();
        i.select().local_set(hend);
        let _ = i;
        if self.elem_is_handle(et) {
            let dec = self.dec_fn_of(et);
            let mut i = self.f.instructions();
            i.local_get(hend).local_set(hc);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hc).local_get(hl).i32_ge_u().br_if(1);
            i.local_get(hb).local_get(hc).i32_add().i32_load(slot_memarg(0)).call(dec);
            i.local_get(hc).i32_const(stride).i32_add().local_set(hc);
            i.br(0).end().end();
            let _ = i;
            self.arm_temp_released();
        }
        let mut i = self.f.instructions();
        i.local_get(hb).local_get(hend).i32_store(len_memarg());
        i.local_get(hb);
        for _ in 0..4 {
            self.release_i32();
        }
        self.release_i64();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    pub(crate) fn lower_list_index_of(
        &mut self,
        xs: &IrExpr,
        x: &IrExpr,
    ) -> ArmResult {
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-index-of-of:{other:?}")),
        };
        let elem = self.types.el(h);
        if !crate::equality::has_structural_eq(elem) {
            return unsup(&format!("list-index-of-elem:{elem:?}"));
        }
        let stride = elem.slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(x, Some(elem), ArgMode::Borrow)?;
        let hx = self.hold_val(elem)?;
        self.f.instructions().local_set(hx);
        let hc = self.hold_i32()?;
        let hi = self.hold_i32()?;
        let hr = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_get(hb).i32_load(len_memarg()).i32_const(stride).i32_div_u().local_set(hc);
        i.i32_const(0).local_set(hi);
        i.i32_const(0).local_set(hr);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hi).local_get(hc).i32_ge_u().br_if(1);
        i.local_get(hb).local_get(hi).i32_const(stride).i32_mul().i32_add();
        let _ = i;
        self.load_ty_slot(elem, 0);
        let mut i = self.f.instructions();
        i.local_get(hx);
        match elem {
            INT => {
                i.i64_eq();
            }
            FLOAT => {
                i.f64_eq();
            }
            STR => {
                i.call(F_STR_EQ);
            }
            BOOL => {
                i.i32_eq();
            }
            _ => {
                let _ = i;
                self.emit_val_eq(elem)?;
                i = self.f.instructions();
            }
        }
        i.if_(BlockType::Empty);
        i.i32_const(8).call(F_ALLOC).local_tee(hr);
        i.local_get(hi).i64_extend_i32_u();
        i.i64_store(slot_memarg(almide_layout::OPTION_FIELD));
        i.br(2);
        i.end();
        i.local_get(hi).i32_const(1).i32_add().local_set(hi);
        i.br(0).end().end();
        i.local_get(hr);
        let _ = i;
        for _ in 0..3 {
            self.release_i32();
        }
        self.release_val(elem);
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(INT)))))
    }

    pub(crate) fn lower_list_update(
        &mut self,
        xs: &IrExpr,
        idx: &IrExpr,
        cb: &IrExpr,
    ) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let h = self.edit_source(xs, &[idx, cb], "update")?;
        let et = self.types.el(h);
        let stride = et.slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(idx, Some(INT), ArgMode::Borrow)?;
        let hn = self.hold_i64()?;
        let ha = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hn);
        i.local_get(hn).i64_const(0).i64_ge_s();
        i.local_get(hn);
        i.local_get(hb).i32_load(len_memarg()).i32_const(stride).i32_div_u().i64_extend_i32_u();
        i.i64_lt_s().i32_and().if_(BlockType::Empty);
        i.local_get(hb)
            .local_get(hn)
            .i32_wrap_i64()
            .i32_const(stride)
            .i32_mul()
            .i32_add()
            .local_set(ha);
        i.local_get(ha);
        let _ = i;
        self.load_ty_slot(et, 0);
        self.f.instructions().local_set(params[0]);
        self.witness_once_open(cb);
        self.lower(body, Some(et))?;
        if self.rc_droppable(et) && !self.rc_owned_result(body) {
            self.rc_inc_top();
        }
        self.witness_guarded(body, et);
        self.witness_once_arm();
        self.witness_once_close();
        let hv = self.hold_val(et)?;
        self.f.instructions().local_set(hv);
        if self.elem_is_handle(et) {
            let dec = self.dec_fn_of(et);
            self.slot_release(|em| {
                em.f.instructions().local_get(ha).i32_load(slot_memarg(0)).call(dec);
                Ok(())
            })?;
        }
        self.f.instructions().local_get(ha).local_get(hv);
        self.store_ty_slot(et, 0);
        self.release_val(et);
        self.f.instructions().end().local_get(hb);
        self.release_i32();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    pub(crate) fn lower_list_swap(
        &mut self,
        xs: &IrExpr,
        ia: &IrExpr,
        ib: &IrExpr,
    ) -> ArmResult {
        let h = self.edit_source(xs, &[ia, ib], "swap")?;
        let stride = self.types.el(h).slot_size() as i32;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(ia, Some(INT), ArgMode::Borrow)?;
        let hi = self.hold_i64()?;
        self.f.instructions().local_set(hi);
        self.lower_arg(ib, Some(INT), ArgMode::Borrow)?;
        let hj = self.hold_i64()?;
        let hc = self.hold_i32()?;
        let hp = self.hold_i32()?;
        let hq = self.hold_i32()?;
        let ht = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.local_set(hj);
        i.local_get(hb).i32_load(len_memarg()).i32_const(stride).i32_div_u().local_set(hc);
        i.local_get(hi).i64_const(0).i64_ge_s();
        i.local_get(hi).local_get(hc).i64_extend_i32_u().i64_lt_s().i32_and();
        i.local_get(hj).i64_const(0).i64_ge_s().i32_and();
        i.local_get(hj).local_get(hc).i64_extend_i32_u().i64_lt_s().i32_and();
        i.if_(BlockType::Empty);
        i.local_get(hb).local_get(hi).i32_wrap_i64().i32_const(stride).i32_mul().i32_add();
        i.local_set(hp);
        i.local_get(hb).local_get(hj).i32_wrap_i64().i32_const(stride).i32_mul().i32_add();
        i.local_set(hq);
        if stride == 8 {
            i.local_get(hp).i64_load(slot_memarg(0)).local_set(ht);
            i.local_get(hp).local_get(hq).i64_load(slot_memarg(0)).i64_store(slot_memarg(0));
            i.local_get(hq).local_get(ht).i64_store(slot_memarg(0));
        } else {
            i.local_get(hp).i32_load(slot_memarg(0)).i64_extend_i32_u().local_set(ht);
            i.local_get(hp).local_get(hq).i32_load(slot_memarg(0)).i32_store(slot_memarg(0));
            i.local_get(hq).local_get(ht).i32_wrap_i64().i32_store(slot_memarg(0));
        }
        i.end();
        i.local_get(hb);
        let _ = i;
        self.release_i64();
        for _ in 0..3 {
            self.release_i32();
        }
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }
}
