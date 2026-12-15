use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_set_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
        ret_hint: Option<SliceTy>,
    ) -> ArmResult {
        match (func, args) {
            ("union" | "intersection" | "difference", [a, b]) => {
                self.lower_set_algebra(func, a, b)
            }
            ("filter", [s, cb]) => match self.lower_list_filter(s, cb)? {
                Some(Lowered { ty: SliceTy::List(h), .. }) => Ok(Some(Lowered::owned(SliceTy::Set(h)))),
                other => Ok(other),
            },
            ("is_subset" | "is_disjoint", [a, b]) => self.lower_set_relation(func, a, b),
            ("remove", [s, x]) => self.lower_set_remove(s, x),
            ("symmetric_difference", [a, b]) => self.lower_set_symdiff(a, b),
            ("map", [s, cb]) => self.lower_set_hof_map(s, cb),
            ("all", [s, cb]) => self.lower_list_all(s, cb),
            ("any", [s, cb]) => self.lower_list_any(s, cb),
            _ => self.lower_set_call_b(func, args, ret_hint),
        }
    }

    fn lower_set_algebra(
        &mut self,
        func: &str,
        a: &IrExpr,
        b: &IrExpr,
    ) -> ArmResult {
        let e = match self.lower_arg(a, None, ArgMode::Borrow)? {
            SliceTy::Set(h) => self.types.el(h),
            other => return unsup(&format!("set-op-of:{other:?}")),
        };
        let ah = self.hold_i32()?;
        self.f.instructions().local_set(ah);
        match self.lower_arg(b, None, ArgMode::Borrow)? {
            SliceTy::Set(h) if self.types.el(h) == e => {}
            other => return unsup(&format!("set-algebra-of:{other:?}")),
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        let scan = self.keyed_find(e)?;
        let stride = e.slot_size() as i32;
        let union = func == "union";
        let keep_found = func == "intersection";
        let hcur = self.hold_i32()?;
        let hend = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hx = self.hold_for(e)?;
        {
            let mut i = self.f.instructions();
            if union {
                i.i32_const(0).local_set(hw);
                i.local_get(bh).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hcur);
                i.local_get(hcur).local_get(bh).i32_load(len_memarg()).i32_add().local_set(hend);
                i.block(BlockType::Empty).loop_(BlockType::Empty);
                i.local_get(hcur).local_get(hend).i32_ge_u().br_if(1);
                i.local_get(hcur);
            }
        }
        if union {
            self.load_ty_slot_at(e);
            let mut i = self.f.instructions();
            i.local_set(hx);
            i.local_get(ah).i32_const(stride).i32_const(0).local_get(hx);
            i.call(scan).i32_eqz().if_(BlockType::Empty);
            i.local_get(hw).i32_const(stride).i32_add().local_set(hw);
            i.end();
            i.local_get(hcur).i32_const(stride).i32_add().local_set(hcur);
            i.br(0).end().end();
            i.local_get(ah).i32_load(len_memarg()).local_get(hw).i32_add();
            i.call(F_ALLOC).local_set(ho);
            i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(ah).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(ah).i32_load(len_memarg());
            i.memory_copy(0, 0);
            i.local_get(ho)
                .i32_const(almide_layout::PAYLOAD as i32)
                .i32_add()
                .local_get(ah)
                .i32_load(len_memarg())
                .i32_add()
                .local_set(hw);
            i.local_get(bh).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hcur);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hcur).local_get(hend).i32_ge_u().br_if(1);
            i.local_get(hcur);
            let _ = i;
            self.load_ty_slot_at(e);
            let mut i = self.f.instructions();
            i.local_set(hx);
            i.local_get(ah).i32_const(stride).i32_const(0).local_get(hx);
            i.call(scan).i32_eqz().if_(BlockType::Empty);
            i.local_get(hw).local_get(hcur).i32_const(stride);
            i.memory_copy(0, 0);
            i.local_get(hw).i32_const(stride).i32_add().local_set(hw);
            i.end();
            i.local_get(hcur).i32_const(stride).i32_add().local_set(hcur);
            i.br(0).end().end();
        } else {
            let mut i = self.f.instructions();
            i.local_get(ah).i32_load(len_memarg()).call(F_ALLOC).local_set(ho);
            i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hw);
            i.local_get(ah).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hcur);
            i.local_get(hcur).local_get(ah).i32_load(len_memarg()).i32_add().local_set(hend);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hcur).local_get(hend).i32_ge_u().br_if(1);
            i.local_get(hcur);
            let _ = i;
            self.load_ty_slot_at(e);
            let mut i = self.f.instructions();
            i.local_set(hx);
            i.local_get(bh).i32_const(stride).i32_const(0).local_get(hx);
            i.call(scan);
            if keep_found {
                i.i32_eqz();
            }
            i.i32_eqz().if_(BlockType::Empty);
            i.local_get(hw).local_get(hcur).i32_const(stride);
            i.memory_copy(0, 0);
            i.local_get(hw).i32_const(stride).i32_add().local_set(hw);
            i.end();
            i.local_get(hcur).i32_const(stride).i32_add().local_set(hcur);
            i.br(0).end().end();
            i.local_get(ho);
            i.local_get(hw).local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add().i32_sub();
            i.i32_store(len_memarg());
        }
        let st = SliceTy::Set(self.types.intern(e));
        self.emit_inc_entries(ho, st, None);
        self.f.instructions().local_get(ho);
        self.release_for(e);
        for _ in 0..6 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(st)))
    }

    fn lower_set_relation(&mut self, func: &str, a: &IrExpr, b: &IrExpr) -> ArmResult {
        let want_found = i32::from(func == "is_subset");
        let e = match self.lower_arg(a, None, ArgMode::Borrow)? {
            SliceTy::Set(h) => self.types.el(h),
            other => return unsup(&format!("set-op-of:{other:?}")),
        };
        let ah = self.hold_i32()?;
        self.f.instructions().local_set(ah);
        match self.lower_arg(b, None, ArgMode::Borrow)? {
            SliceTy::Set(h) if self.types.el(h) == e => {}
            other => return unsup(&format!("set-rel-of:{other:?}")),
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        let scan = self.keyed_find(e)?;
        let stride = e.slot_size() as i32;
        let hcur = self.hold_i32()?;
        let hend = self.hold_i32()?;
        let hres = self.hold_i32()?;
        let hx = self.hold_for(e)?;
        let mut i = self.f.instructions();
        i.i32_const(1).local_set(hres);
        i.local_get(ah)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_set(hcur);
        i.local_get(hcur).local_get(ah).i32_load(len_memarg()).i32_add().local_set(hend);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hcur).local_get(hend).i32_ge_u().br_if(1);
        i.local_get(hcur);
        let _ = i;
        self.load_ty_slot_at(e);
        let mut i = self.f.instructions();
        i.local_set(hx);
        i.local_get(bh).i32_const(stride).i32_const(0).local_get(hx);
        i.call(scan).i32_const(0).i32_ne();
        i.i32_const(want_found).i32_ne().if_(BlockType::Empty);
        i.i32_const(0).local_set(hres);
        i.br(2);
        i.end();
        i.local_get(hcur).i32_const(stride).i32_add().local_set(hcur);
        i.br(0).end().end();
        i.local_get(hres);
        let _ = i;
        self.release_for(e);
        for _ in 0..5 {
            self.release_i32();
        }
        Ok(Some(Lowered::scalar(BOOL)))
    }

    fn lower_set_remove(&mut self, s: &IrExpr, x: &IrExpr) -> ArmResult {
        if let Some(owned) = self.try_set_remove_owned(s, x)? {
            return Ok(Some(owned));
        }
        let (sh, _xh, eh, e) = self.set_scan(s, x, ArgMode::Borrow)?;
        self.emit_set_remove_copy(sh, eh, e)?;
        self.release_i32();
        self.release_for(e);
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::Set(self.types.intern(e)))))
    }

    pub(crate) fn emit_set_remove_copy(&mut self, sh: u32, eh: u32, e: SliceTy) -> Result<(), EmitError> {
        let stride = e.slot_size() as i32;
        let ho = self.hold_i32()?;
        let hp = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_get(eh).i32_eqz().if_(BlockType::Empty);
        i.local_get(sh).call(F_BLOCK_COPY).local_set(ho);
        i.else_();
        i.local_get(eh)
            .local_get(sh)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .i32_sub()
            .local_set(hp);
        i.local_get(sh).i32_load(len_memarg()).i32_const(stride).i32_sub();
        i.call(F_ALLOC).local_set(ho);
        i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(sh).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hp);
        i.memory_copy(0, 0);
        i.local_get(ho)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hp)
            .i32_add();
        i.local_get(eh).i32_const(stride).i32_add();
        i.local_get(sh)
            .i32_load(len_memarg())
            .local_get(hp)
            .i32_sub()
            .i32_const(stride)
            .i32_sub();
        i.memory_copy(0, 0);
        i.end();
        let _ = i;
        let st = SliceTy::Set(self.types.intern(e));
        self.emit_inc_entries(ho, st, None);
        self.f.instructions().local_get(ho);
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    fn lower_set_symdiff(&mut self, a: &IrExpr, b: &IrExpr) -> ArmResult {
        let e = match self.lower_arg(a, None, ArgMode::Borrow)? {
            SliceTy::Set(h) => self.types.el(h),
            other => return unsup(&format!("set-op-of:{other:?}")),
        };
        let ah = self.hold_i32()?;
        self.f.instructions().local_set(ah);
        match self.lower_arg(b, None, ArgMode::Borrow)? {
            SliceTy::Set(h) if self.types.el(h) == e => {}
            other => return unsup(&format!("set-symdiff-of:{other:?}")),
        }
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        let scan = self.keyed_find(e)?;
        let stride = e.slot_size() as i32;
        let ho = self.hold_i32()?;
        let hw = self.hold_i32()?;
        let hcur = self.hold_i32()?;
        let hend = self.hold_i32()?;
        let hx = self.hold_for(e)?;
        {
            let mut i = self.f.instructions();
            i.local_get(ah)
                .i32_load(len_memarg())
                .local_get(bh)
                .i32_load(len_memarg())
                .i32_add()
                .call(F_ALLOC)
                .local_set(ho);
            i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hw);
        }
        for (src, other) in [(ah, bh), (bh, ah)] {
            let mut i = self.f.instructions();
            i.local_get(src)
                .i32_const(almide_layout::PAYLOAD as i32)
                .i32_add()
                .local_set(hcur);
            i.local_get(hcur).local_get(src).i32_load(len_memarg()).i32_add().local_set(hend);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hcur).local_get(hend).i32_ge_u().br_if(1);
            i.local_get(hcur);
            let _ = i;
            self.load_ty_slot_at(e);
            let mut i = self.f.instructions();
            i.local_set(hx);
            i.local_get(other).i32_const(stride).i32_const(0).local_get(hx);
            i.call(scan).i32_eqz().if_(BlockType::Empty);
            i.local_get(hw).local_get(hcur).i32_const(stride);
            i.memory_copy(0, 0);
            i.local_get(hw).i32_const(stride).i32_add().local_set(hw);
            i.end();
            i.local_get(hcur).i32_const(stride).i32_add().local_set(hcur);
            i.br(0).end().end();
        }
        {
            let mut i = self.f.instructions();
            i.local_get(ho);
            i.local_get(hw)
                .local_get(ho)
                .i32_const(almide_layout::PAYLOAD as i32)
                .i32_add()
                .i32_sub();
            i.i32_store(len_memarg());
        }
        let st = SliceTy::Set(self.types.intern(e));
        self.emit_inc_entries(ho, st, None);
        self.f.instructions().local_get(ho);
        self.release_for(e);
        for _ in 0..6 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(st)))
    }

    fn lower_set_hof_map(&mut self, s: &IrExpr, cb: &IrExpr) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let e = match self.lower_arg(s, None, ArgMode::Borrow)? {
            SliceTy::Set(h) => self.types.el(h),
            other => return unsup(&format!("set-map-of:{other:?}")),
        };
        let b_ty = self.infer(body)?;
        let SliceTy::Scalar(_) = b_ty else { return unsup("set-map-elem-nonscalar") };
        let indexed = crate::map_index::index_key(b_ty).is_some();
        let scan = if indexed { self.keyed_find(b_ty)? } else { self.scan_helper(b_ty)? };
        let append = if indexed { self.keyed_append(b_ty) } else { None };
        let reserve = self.work.helper(crate::work::Helper::MapReserve);
        let stride = e.slot_size() as i32;
        let bstride = b_ty.slot_size() as i32;
        let hold = self.hold_i32()?;
        let sh = self.hold_i32()?;
        self.f.instructions().local_set(sh);
        let hcur = self.hold_i32()?;
        let hend = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        let hv = self.hold_for(b_ty)?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).call(F_ALLOC).local_set(hacc);
            i.local_get(sh)
                .i32_const(almide_layout::PAYLOAD as i32)
                .i32_add()
                .local_set(hcur);
            i.local_get(hcur).local_get(sh).i32_load(len_memarg()).i32_add().local_set(hend);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hcur).local_get(hend).i32_ge_u().br_if(1);
            i.local_get(hcur);
        }
        self.load_ty_slot_at(e);
        self.f.instructions().local_set(params[0]);
        self.witness_callback_open(cb, None);
        self.lower(body, Some(b_ty))?;
        let owned = self.rc_owned_result(body);
        self.witness_member_step(body, b_ty, owned);
        {
            let mut i = self.f.instructions();
            i.local_set(hv);
            i.local_get(hacc).i32_const(bstride).i32_const(0).local_get(hv);
            i.call(scan).if_(BlockType::Empty);
        }
        if owned {
            self.emit_release_hold(hv, b_ty);
        }
        self.f.instructions().else_();
        if indexed {
            let push = crate::list_search::KeyedPush { acc: hacc, old: hold, val: hv, ty: b_ty, share: !owned, append, reserve };
            self.emit_keyed_push(push);
        } else {
            self.f.instructions().local_get(hacc).local_get(hv);
            if !owned {
                self.arm_share_handle_top(b_ty);
            }
            if b_ty.val_type() == wasm_encoder::ValType::F64 {
                self.f.instructions().i64_reinterpret_f64();
            }
            let push = match b_ty.slot_size() {
                8 => F_LIST_PUSH_8,
                _ => F_LIST_PUSH_4,
            };
            self.f.instructions().call(push).local_set(hacc);
        }
        {
            let mut i = self.f.instructions();
            i.end();
            i.local_get(hcur).i32_const(stride).i32_add().local_set(hcur);
            i.br(0).end().end();
            i.local_get(hacc);
        }
        self.release_for(b_ty);
        for _ in 0..5 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::Set(self.types.intern(b_ty)))))
    }

    fn set_scan(&mut self, s: &IrExpr, x: &IrExpr, x_mode: ArgMode) -> Result<(u32, u32, u32, SliceTy), EmitError> {
        self.set_scan_raw(s, x, x_mode, false)
    }

    fn set_scan_raw(&mut self, s: &IrExpr, x: &IrExpr, x_mode: ArgMode, raw: bool) -> Result<(u32, u32, u32, SliceTy), EmitError> {
        let e = match self.lower_map_receiver(s, raw)? {
            SliceTy::Set(h) => self.types.el(h),
            other => return unsup(&format!("set-op-of:{other:?}")),
        };
        let sh = self.hold_i32()?;
        self.f.instructions().local_set(sh);
        let xh = self.hold_for(e)?;
        self.lower_arg(x, Some(e), x_mode)?;
        self.f.instructions().local_set(xh);
        let scan = self.keyed_find(e)?;
        let eh = self.hold_i32()?;
        self.f
            .instructions()
            .local_get(sh)
            .i32_const(e.slot_size() as i32)
            .i32_const(0)
            .local_get(xh)
            .call(scan)
            .local_set(eh);
        Ok((sh, xh, eh, e))
    }
}

impl Emitter<'_> {
    fn lower_set_call_b(
        &mut self,
        func: &str,
        args: &[IrExpr],
        ret_hint: Option<SliceTy>,
    ) -> ArmResult {
        match (func, args) {
            ("new", []) => {
                let Some(ty @ SliceTy::Set(_)) = ret_hint else {
                    return unsup("set-new-needs-context");
                };
                self.f.instructions().i32_const(0).call(F_ALLOC);
                Ok(Some(Lowered::owned(ty)))
            }
            ("len", [s]) => {
                let holed = self.tomb_receiver(s);
                let e = match self.lower_map_receiver(s, holed)? {
                    SliceTy::Set(h) => self.types.el(h),
                    other => return unsup(&format!("set-op-of:{other:?}")),
                };
                self.emit_map_live_count(e.slot_size(), holed)?;
                self.f.instructions().i64_extend_i32_u();
                Ok(Some(Lowered::scalar(INT)))
            }
            ("is_empty", [s]) => {
                let holed = self.tomb_receiver(s);
                let SliceTy::Set(h) = self.lower_map_receiver(s, holed)? else {
                    return unsup("set-op-of:non-set");
                };
                if holed {
                    let e = self.types.el(h);
                    self.emit_map_live_count(e.slot_size(), true)?;
                    self.f.instructions().i32_eqz();
                } else {
                    self.f.instructions().i32_load(len_memarg()).i32_eqz();
                }
                Ok(Some(Lowered::scalar(BOOL)))
            }
            ("to_list", [s]) => {
                let e = match self.lower_arg(s, None, ArgMode::Borrow)? {
                    SliceTy::Set(h) => self.types.el(h),
                    other => return unsup(&format!("set-op-of:{other:?}")),
                };
                let lt = SliceTy::List(self.types.intern(e));
                let copy = self.copy_fn_of(lt);
                self.f.instructions().call(copy);
                Ok(Some(Lowered::owned(lt)))
            }
            ("contains", [s, x]) => {
                let (_sh, _xh, eh, e) = self.set_scan_raw(s, x, ArgMode::Borrow, true)?;
                self.f.instructions().local_get(eh).i32_const(0).i32_ne();
                self.release_i32();
                self.release_for(e);
                self.release_i32();
                Ok(Some(Lowered::scalar(BOOL)))
            }
            ("insert", [s, x]) => {
                if let Some(owned) = self.try_set_insert_owned(s, x)? {
                    return Ok(Some(owned));
                }
                let (sh, xh, eh, e) = self.set_scan(s, x, ArgMode::Retain)?;
                self.f
                    .instructions()
                    .local_get(eh)
                    .i32_const(0)
                    .i32_ne()
                    .if_(BlockType::Result(wasm_encoder::ValType::I32));
                self.arm_release_hold(xh, e, x);
                self.f.instructions().local_get(sh);
                self.rc_inc_top();
                self.witness_arm_share_out(s);
                self.f.instructions().else_();
                let (len_h, rh) = self.emit_copy_grow(sh, e.slot_size())?;
                let st = SliceTy::Set(self.types.intern(e));
                self.emit_inc_entries(rh, st, Some(len_h));
                self.f
                    .instructions()
                    .local_get(rh)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .local_get(len_h)
                    .i32_add()
                    .local_get(xh);
                self.store_ty_slot_raw(e);
                self.f.instructions().local_get(rh);
                self.release_i32();
                self.release_i32();
                self.f.instructions().end();
                self.release_i32();
                self.release_for(e);
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::Set(self.types.intern(e)))))
            }
            ("fold", [s, init, cb]) => {
                let (params, body) = self.hof_lambda(cb, 2)?;
                let (acc_p, x_p) = (params[0], params[1]);
                let Some(b) = slice_ty_of(&init.ty, self.types) else {
                    return unsup(&format!("set-fold-acc:{}", ty_name(&init.ty)));
                };
                let (got, keep) = self.lower_fold_source(s, init)?;
                let e = match got {
                    SliceTy::Set(h) => self.types.el(h),
                    other => return unsup(&format!("set-fold-of:{other:?}")),
                };
                let stride = e.slot_size() as i32;
                let bh = self.hold_i32()?;
                let cur = self.hold_i32()?;
                let end = self.hold_i32()?;
                self.f.instructions().local_set(bh);
                self.lower_arg(init, Some(b), ArgMode::Retain)?;
                self.f.instructions().local_set(acc_p);
                {
                    let mut i = self.f.instructions();
                    i.local_get(bh)
                        .i32_const(almide_layout::PAYLOAD as i32)
                        .i32_add()
                        .local_set(cur);
                    i.local_get(cur).local_get(bh).i32_load(len_memarg()).i32_add().local_set(end);
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                    i.local_get(cur).local_get(end).i32_ge_u().br_if(1);
                    i.local_get(cur);
                }
                self.load_ty_slot_at(e);
                self.f.instructions().local_set(x_p);
                self.witness_callback_open(cb, Some(acc_p));
                self.lower_fold_body(cb, body, b)?;
                self.rc_share_guard(body, b);
                if let Some(dec) = self.elem_is_handle(b).then(|| self.dec_fn_of(b)) {
                    self.f.instructions().local_get(acc_p).call(dec);
                }
                self.witness_fold_step(body, acc_p, b);
                self.f.instructions().local_set(acc_p);
                self.witness_loop_close();
                {
                    let mut i = self.f.instructions();
                    i.local_get(cur).i32_const(stride).i32_add().local_set(cur);
                    i.br(0);
                    i.end();
                    i.end();
                    i.local_get(acc_p);
                }
                self.release_fold_source(bh, keep.then_some(got));
                self.release_i32();
                self.release_i32();
                self.release_i32();
                Ok(Some(Lowered::owned(b)))
            }
            ("from_list", [xs]) => {
                let e = match self.lower_arg(xs, None, ArgMode::Borrow)? {
                    SliceTy::List(h) => self.types.el(h),
                    other => return unsup(&format!("set-from-of:{other:?}")),
                };
                if !crate::equality::has_structural_eq(e) {
                    return unsup("set-elem-nonscalar");
                }
                let stride = e.slot_size();
                let scan = self.keyed_find(e)?;
                let append = self.keyed_append(e);
                let reserve = self.work.helper(crate::work::Helper::MapReserve);
                let bh = self.hold_i32()?;
                let ch = self.hold_i32()?;
                let ih = self.hold_i32()?;
                let rh = self.hold_i32()?;
                let oh = self.hold_i32()?;
                let xh = self.hold_for(e)?;
                self.f.instructions().local_tee(bh);
                self.f
                    .instructions()
                    .i32_load(len_memarg())
                    .i32_const(stride as i32)
                    .i32_div_u()
                    .local_set(ch)
                    .i32_const(0)
                    .local_set(ih)
                    .i32_const(0)
                    .call(F_ALLOC)
                    .local_set(rh);
                self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
                self.f.instructions().local_get(ih).local_get(ch).i32_ge_u().br_if(1);
                self.f
                    .instructions()
                    .local_get(bh)
                    .local_get(ih)
                    .i32_const(stride as i32)
                    .i32_mul()
                    .i32_add();
                self.load_ty_slot(e, 0);
                self.f.instructions().local_set(xh);
                self.f
                    .instructions()
                    .local_get(rh)
                    .i32_const(stride as i32)
                    .i32_const(0)
                    .local_get(xh)
                    .call(scan)
                    .i32_eqz()
                    .if_(BlockType::Empty);
                self.f
                    .instructions()
                    .local_get(rh)
                    .local_set(oh)
                    .local_get(rh)
                    .i32_const(stride as i32)
                    .call(reserve)
                    .local_tee(rh)
                    .i32_const(almide_layout::PAYLOAD as i32)
                    .i32_add()
                    .local_get(rh)
                    .i32_load(len_memarg())
                    .i32_add()
                    .local_get(xh);
                self.arm_share_handle_top(e);
                self.store_ty_slot_raw(e);
                {
                    let mut i = self.f.instructions();
                    i.local_get(rh)
                        .local_get(rh)
                        .i32_load(len_memarg())
                        .i32_const(stride as i32)
                        .i32_add()
                        .i32_store(len_memarg());
                    if let Some(append) = append {
                        i.local_get(oh).local_get(rh).i32_const(stride as i32).i32_const(0).call(append).drop();
                    }
                    i.end();
                }
                self.f
                    .instructions()
                    .local_get(ih)
                    .i32_const(1)
                    .i32_add()
                    .local_set(ih)
                    .br(0)
                    .end()
                    .end();
                self.f.instructions().local_get(rh);
                self.release_for(e);
                self.release_i32();
                self.release_i32();
                self.release_i32();
                self.release_i32();
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::Set(self.types.intern(e)))))
            }
            _ => self.lower_linked_call("set", func, args, false),
        }
    }
}
