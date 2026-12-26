use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_list_order_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        match (func, args) {
            ("take", [xs, n]) => self.lower_list_take(xs, n),
            ("min" | "max", [xs]) => self.lower_list_min_max(func, xs).map(Some),
            ("remove_at", [xs, idx]) => self.lower_list_remove_at(xs, idx).map(Some),
            ("reverse", [xs]) => self.lower_list_reverse(xs).map(Some),
            ("drop_end", [xs, n]) => self.lower_list_drop_end(xs, n).map(Some),
            ("take_end", [xs, n]) => self.lower_list_take_end(xs, n).map(Some),
            ("sort", [xs]) => {
                let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
                    SliceTy::List(h) => h,
                    other => return unsup(&format!("list-sort-of:{other:?}")),
                };
                let elem = self.types.el(h);
                let copy = self.copy_fn_of(SliceTy::List(h));
                self.f.instructions().call(copy);
                self.emit_merge_sort(elem)?;
                Ok(Some(Some(Lowered::owned(SliceTy::List(h)))))
            }
            ("chunk", [xs, n_arg]) => self.lower_list_chunk(func, xs, n_arg).map(Some),
            ("sort_by", [xs, cb]) => self.lower_list_sort_by(xs, cb).map(Some),
            ("drop", [xs, n]) => {
                let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
                    SliceTy::List(h) => h,
                    other => return unsup(&format!("list-drop-of:{other:?}")),
                };
                let stride = self.types.el(h).slot_size() as i32;
                let hb = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                let hn = self.hold_i64()?;
                let hc = self.hold_i32()?;
                let ho = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_set(hn);
                i.local_get(hn).i64_const(0).local_get(hn).i64_const(0).i64_gt_s().select().local_set(hn);
                i.i32_const(0);
                i.local_get(hb).i32_load(len_memarg()).i64_extend_i32_u();
                i.local_get(hn).i64_const(stride as i64).i64_mul().i64_sub().i32_wrap_i64();
                i.local_get(hn).i64_const(0).i64_lt_s();
                i.local_get(hn)
                    .local_get(hb)
                    .i32_load(len_memarg())
                    .i32_const(stride)
                    .i32_div_u()
                    .i64_extend_i32_u()
                    .i64_ge_s();
                i.i32_or();
                i.select().local_set(hc);
                i.local_get(hc).call(F_ALLOC).local_set(ho);
                i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(hb)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .local_get(hb)
                    .i32_load(len_memarg())
                    .i32_add()
                    .local_get(hc)
                    .i32_sub();
                i.local_get(hc);
                i.call(F_COPY);
                let _ = i;
                self.emit_inc_elems(ho, self.types.el(h));
                self.f.instructions().local_get(ho);
                self.release_i32();
                self.release_i32();
                self.release_i64();
                self.release_i32();
                Ok(Some(Some(Lowered::owned(SliceTy::List(h)))))
            }
            ("insert", [xs, idx, v]) => {
                let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
                    SliceTy::List(h) => h,
                    other => return unsup(&format!("list-insert-of:{other:?}")),
                };
                let elem = self.types.el(h);
                let stride = elem.slot_size() as i32;
                let hb = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                self.lower_arg(idx, Some(INT), ArgMode::Borrow)?;
                let hn = self.hold_i64()?;
                self.f.instructions().local_set(hn);
                self.lower_arg(v, Some(elem), ArgMode::Retain)?;
                let hv = self.hold_val(elem)?;
                let hoff = self.hold_i32()?;
                let ho = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_set(hv);
                i.local_get(hb).i32_load(len_memarg());
                i.local_get(hn).i64_const(stride as i64).i64_mul().i32_wrap_i64();
                i.local_get(hn)
                    .i64_const(0)
                    .i64_lt_s()
                    .local_get(hn)
                    .local_get(hb)
                    .i32_load(len_memarg())
                    .i32_const(stride)
                    .i32_div_u()
                    .i64_extend_i32_u()
                    .i64_gt_s()
                    .i32_or();
                i.select().local_set(hoff);
                i.local_get(hb).i32_load(len_memarg()).i32_const(stride).i32_add().call(F_ALLOC).local_set(ho);
                i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(hoff);
                i.call(F_COPY);
                i.local_get(ho).local_get(hoff).i32_add();
                i.local_get(hv);
                let _ = i;
                self.store_ty_slot(elem, 0);
                let mut i = self.f.instructions();
                i.local_get(ho)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .local_get(hoff)
                    .i32_add()
                    .i32_const(stride)
                    .i32_add();
                i.local_get(hb)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .local_get(hoff)
                    .i32_add();
                i.local_get(hb).i32_load(len_memarg()).local_get(hoff).i32_sub();
                i.call(F_COPY);
                let _ = i;
                if let Some(inc) = self.inc_elems_fn(elem) {
                    let dec = self.dec_fn_of(elem);
                    let mut i = self.f.instructions();
                    i.local_get(ho).call(inc);
                    i.local_get(ho).local_get(hoff).i32_add().i32_load(slot_memarg(0)).call(dec);
                    let _ = i;
                    self.arm_temp_released();
                }
                self.f.instructions().local_get(ho);
                self.release_i32();
                self.release_i32();
                self.release_val(elem);
                self.release_i64();
                self.release_i32();
                Ok(Some(Some(Lowered::owned(SliceTy::List(h)))))
            }
            _ => Ok(None),
        }
    }

    fn lower_list_min_max(
        &mut self,
        func: &str,
        xs: &IrExpr,
    ) -> ArmResult {

                let is_min = func == "min";
                let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
                let wide = elem.slot_size() == 8;
                let hbest = self.hold_i64()?;
                let hcur = self.hold_i64()?;
                let hfound = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.i32_const(0).local_set(hfound);
                i.block(BlockType::Empty).loop_(BlockType::Empty);
                i.local_get(ih).local_get(ch).i32_ge_u().br_if(1);
                i.local_get(bh)
                    .local_get(ih)
                    .i32_const(elem.slot_size() as i32)
                    .i32_mul()
                    .i32_add();
                if wide {
                    i.i64_load(slot_memarg(0));
                } else {
                    i.i32_load(slot_memarg(0)).i64_extend_i32_u();
                }
                i.local_set(hcur);
                i.local_get(hfound).i32_eqz().if_(BlockType::Empty);
                i.local_get(hcur).local_set(hbest);
                i.i32_const(1).local_set(hfound);
                i.else_();
                match elem {
                    FLOAT => {
                        for l in [hcur, hbest] {
                            crate::list_sort::push_float_order_key(&mut i, l);
                        }
                        if is_min {
                            i.i64_lt_s();
                        } else {
                            i.i64_gt_s();
                        }
                    }
                    INT => {
                        i.local_get(hcur).local_get(hbest);
                        if is_min {
                            i.i64_lt_s();
                        } else {
                            i.i64_gt_s();
                        }
                    }
                    BOOL => {
                        i.local_get(hcur).local_get(hbest);
                        if is_min {
                            i.i64_lt_u();
                        } else {
                            i.i64_gt_u();
                        }
                    }
                    STR => {
                        i.local_get(hcur).i32_wrap_i64();
                        i.local_get(hbest).i32_wrap_i64();
                        i.call(F_STR_CMP).i32_const(0);
                        if is_min {
                            i.i32_lt_s();
                        } else {
                            i.i32_gt_s();
                        }
                    }
                    _ => {
                        i.local_get(hcur).i32_wrap_i64();
                        i.local_get(hbest).i32_wrap_i64();
                        let _ = i;
                        self.emit_val_cmp(elem)?;
                        i = self.f.instructions();
                        i.i32_const(0);
                        if is_min {
                            i.i32_lt_s();
                        } else {
                            i.i32_gt_s();
                        }
                    }
                }
                i.if_(BlockType::Empty);
                i.local_get(hcur).local_set(hbest);
                i.end();
                i.end();
                i.local_get(ih).i32_const(1).i32_add().local_set(ih);
                i.br(0).end().end();
                let _ = i;
                let hres = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_get(hfound).if_(BlockType::Result(ValType::I32));
                i.i32_const(elem.slot_size() as i32).call(F_ALLOC).local_tee(hres);
                let site = self.fw_opt_site(elem);
                let mut i = self.f.instructions();
                i.local_get(hbest);
                let m = slot_memarg(almide_layout::OPTION_FIELD);
                if wide {
                    i.i64_store(m);
                } else {
                    i.i32_wrap_i64().i32_store(m);
                }
                self.fw_store(site, 0);
                let mut i = self.f.instructions();
                i.local_get(hres);
                i.else_();
                i.i32_const(0);
                i.end();
                let _ = i;
                self.share_option_payload_top(elem);
                self.release_i32();
                self.release_i32();
                self.release_i64();
                self.release_i64();
                self.release_i32();
                self.release_i32();
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(elem)))))
    }


    fn lower_list_chunk(
        &mut self,
        func: &str,
        xs: &IrExpr,
        n_arg: &IrExpr,
    ) -> ArmResult {

                let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
                    SliceTy::List(h) => h,
                    other => return unsup(&format!("list-{func}-of:{other:?}")),
                };
                let elem = self.types.el(h);
                let stride = elem.slot_size() as i32;
                let inc_elems = self.inc_elems_fn(elem);
                let hxs = self.hold_i32()?;
                self.f.instructions().local_set(hxs);
                self.lower_arg(n_arg, Some(INT), ArgMode::Borrow)?;
                let hn = self.hold_i64()?;
                let msg = self.pool.intern("chunk size must be positive");
                {
                    let mut i = self.f.instructions();
                    i.local_set(hn);
                    i.local_get(hn).i64_const(0).i64_le_s();
                    i.if_(BlockType::Empty);
                    i.i32_const(msg as i32);
                }
                self.emit_error_frame_abort();
                let htot = self.hold_i64()?;
                let hnum = self.hold_i32()?;
                let ho = self.hold_i32()?;
                let hk = self.hold_i32()?;
                let hrow = self.hold_i32()?;
                let hcs = self.hold_i64()?;
                {
                    let mut i = self.f.instructions();
                    i.end();
                    i.local_get(hxs)
                        .i32_load(len_memarg())
                        .i32_const(stride)
                        .i32_div_u()
                        .i64_extend_i32_u()
                        .local_set(htot);
                    i.local_get(hn).i64_const(0).i64_lt_s().if_(BlockType::Empty);
                    i.local_get(htot)
                        .i64_const(1)
                        .local_get(htot)
                        .i64_const(0)
                        .i64_gt_s()
                        .select()
                        .local_set(hn);
                    i.end();
                    i.local_get(htot).local_get(hn).i64_div_s();
                    i.local_get(htot).local_get(hn).i64_rem_s().i64_const(0).i64_ne().i64_extend_i32_u();
                    i.i64_add().i32_wrap_i64().local_set(hnum);
                    i.local_get(hnum).i32_const(2).i32_shl().call(F_ALLOC).local_set(ho);
                    i.i32_const(0).local_set(hk);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(hk).local_get(hnum).i32_ge_u().br_if(1);
                    i.local_get(htot).local_get(hk).i64_extend_i32_u().local_get(hn).i64_mul().i64_sub();
                    i.local_get(hn);
                    i.local_get(hn);
                    i.local_get(htot).local_get(hk).i64_extend_i32_u().local_get(hn).i64_mul().i64_sub();
                    i.i64_gt_s().select().local_set(hcs);
                    i.local_get(hcs).i32_wrap_i64().i32_const(stride).i32_mul().call(F_ALLOC).local_set(hrow);
                    i.local_get(hrow).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                    i.local_get(hxs).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                    i.local_get(hk)
                        .i64_extend_i32_u()
                        .local_get(hn)
                        .i64_mul()
                        .i32_wrap_i64()
                        .i32_const(stride)
                        .i32_mul()
                        .i32_add();
                    i.local_get(hcs).i32_wrap_i64().i32_const(stride).i32_mul();
                    i.memory_copy(0, 0);
                    if let Some(inc) = inc_elems {
                        i.local_get(hrow).call(inc);
                    }
                    i.local_get(ho).local_get(hk).i32_const(2).i32_shl().i32_add();
                    i.local_get(hrow).i32_store(slot_memarg(0));
                    i.local_get(hk).i32_const(1).i32_add().local_set(hk);
                    i.br(0).end().end();
                    i.local_get(ho);
                }
                self.release_i64();
                self.release_i32();
                self.release_i32();
                self.release_i32();
                self.release_i32();
                self.release_i64();
                self.release_i64();
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(SliceTy::List(h))))))
    }

    fn lower_list_sort_by(&mut self, xs: &IrExpr, cb: &IrExpr) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let Some(k) = slice_ty_of(&body.ty, self.types) else {
            return unsup(&format!("list-sort-by-key:{}", ty_name(&body.ty)));
        };
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-sort-by-of:{other:?}")),
        };
        let elem = self.types.el(h);
        let (vstride, kstride) = (elem.slot_size() as i32, k.slot_size() as i32);
        let copy = self.copy_fn_of(SliceTy::List(h));
        self.f.instructions().call(copy);
        let hb = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hkeys = self.hold_i32()?;
        let hi = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_tee(hb);
            i.i32_load(len_memarg()).i32_const(vstride).i32_div_u().local_set(hn);
            i.local_get(hn).i32_const(kstride).i32_mul().call(F_ALLOC).local_set(hkeys);
            i.i32_const(0).local_set(hi);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hi).local_get(hn).i32_ge_u().br_if(1);
            i.local_get(hb).local_get(hi).i32_const(vstride).i32_mul().i32_add();
        }
        self.load_ty_slot(elem, 0);
        self.f.instructions().local_set(params[0]);
        self.witness_callback_open(cb, None);
        self.f
            .instructions()
            .local_get(hkeys)
            .local_get(hi)
            .i32_const(kstride)
            .i32_mul()
            .i32_add();
        self.lower(body, Some(k))?;
        self.rc_share_guard(body, k);
        self.witness_store(body, k);
        self.witness_loop_close();
        self.store_ty_slot(k, 0);
        {
            let mut i = self.f.instructions();
            i.local_get(hi).i32_const(1).i32_add().local_set(hi);
            i.br(0).end().end();
        }
        self.emit_merge_sort_by(k, elem, hkeys, hb, hn)?;
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }
}

impl Emitter<'_> {
    fn lower_list_take(&mut self, xs: &IrExpr, n: &IrExpr) -> Result<Option<Option<Lowered>>, EmitError> {
                let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
                    SliceTy::List(h) => h,
                    other => return unsup(&format!("list-take-of:{other:?}")),
                };
                let stride = self.types.el(h).slot_size() as i32;
                let hb = self.hold_i32()?;
                self.f.instructions().local_set(hb);
                self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
                let hn = self.hold_i64()?;
                let hc = self.hold_i32()?;
                let ho = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_set(hn);
                i.local_get(hn).i64_const(0).local_get(hn).i64_const(0).i64_gt_s().select().local_set(hn);
                i.local_get(hb).i32_load(len_memarg());
                i.local_get(hn).i64_const(stride as i64).i64_mul().i32_wrap_i64();
                i.local_get(hn).i64_const(0).i64_lt_s();
                i.local_get(hn);
                i.local_get(hb).i32_load(len_memarg()).i32_const(stride).i32_div_u().i64_extend_i32_u();
                i.i64_ge_s().i32_or();
                i.select().local_set(hc);
                i.local_get(hc).call(F_ALLOC).local_set(ho);
                i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(hb).i32_const(almide_layout::PAYLOAD as i32).i32_add();
                i.local_get(hc);
                i.memory_copy(0, 0);
                let _ = i;
                self.emit_inc_elems(ho, self.types.el(h));
                self.f.instructions().local_get(ho);
                self.release_i32();
                self.release_i32();
                self.release_i64();
                self.release_i32();
                Ok(Some(Some(Lowered::owned(SliceTy::List(h)))))
    }
}
