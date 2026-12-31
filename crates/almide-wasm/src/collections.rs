use almide_ir::{IrExpr, IrExprKind};
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

pub(crate) fn entry_layout(k: SliceTy, v: SliceTy) -> (u32, u32, u32) {
    let (offs, size) = almide_layout::pack_fields(&[k.slot_size(), v.slot_size()]);
    (offs[0], offs[1], size)
}

impl Emitter<'_> {
    pub(crate) fn scan_helper(&mut self, k: SliceTy) -> Result<u32, EmitError> {
        match k {
            INT => Ok(F_SCAN_W64),
            BOOL => Ok(F_SCAN_W32),
            STR => Ok(F_SCAN_STR),
            FLOAT => Ok(self.work.helper(Helper::ScanF64Key)),
            _ if crate::equality::has_structural_eq(k) => {
                let key = self.types.intern(k);
                Ok(self.work.helper(Helper::ScanDeep { key }))
            }
            other => unsup(&format!("map-key:{other:?}")),
        }
    }

    pub(crate) fn hold_for(&mut self, t: SliceTy) -> Result<u32, EmitError> {
        match t.val_type() {
            wasm_encoder::ValType::I64 => self.hold_i64(),
            wasm_encoder::ValType::F64 => self.hold_f64(),
            _ => self.hold_i32(),
        }
    }

    pub(crate) fn release_for(&mut self, t: SliceTy) {
        match t.val_type() {
            wasm_encoder::ValType::I64 => self.release_i64(),
            wasm_encoder::ValType::F64 => self.release_f64(),
            _ => self.release_i32(),
        }
    }

    #[allow(clippy::type_complexity)]
    fn map_scan(
        &mut self,
        m: &IrExpr,
        key: &IrExpr,
        (key_mode, raw): (ArgMode, bool),
    ) -> Result<(u32, u32, u32, SliceTy, SliceTy, (u32, u32, u32)), EmitError> {
        let (k, v) = match self.lower_map_receiver(m, raw)? {
            SliceTy::Map(kh, vh) => (self.types.el(kh), self.types.el(vh)),
            other => return unsup(&format!("map-op-of:{other:?}")),
        };
        let lay = entry_layout(k, v);
        let mh = self.hold_i32()?;
        self.f.instructions().local_set(mh);
        let kh = self.hold_for(k)?;
        self.lower_arg(key, Some(k), key_mode)?;
        self.f.instructions().local_set(kh);
        let scan = self.keyed_find(k)?;
        let eh = self.hold_i32()?;
        self.f
            .instructions()
            .local_get(mh)
            .i32_const(lay.2 as i32)
            .i32_const(lay.0 as i32)
            .local_get(kh);
        self.f.instructions().call(scan).local_set(eh);
        Ok((mh, kh, eh, k, v, lay))
    }

    pub(crate) fn emit_copy_grow(&mut self, base_hold: u32, extra: u32) -> Result<(u32, u32), EmitError> {
        let payload = almide_layout::PAYLOAD as i32;
        let len_hold = self.hold_i32()?;
        let rh = self.hold_i32()?;
        self.f
            .instructions()
            .local_get(base_hold)
            .i32_load(len_memarg())
            .local_tee(len_hold)
            .i32_const(extra as i32)
            .i32_add()
            .call(F_ALLOC)
            .local_set(rh);
        self.f.instructions().local_get(rh).i32_const(payload).i32_add();
        self.f.instructions().local_get(base_hold).i32_const(payload).i32_add();
        self.f.instructions().local_get(len_hold);
        self.f.instructions().memory_copy(0, 0);
        Ok((len_hold, rh))
    }

    pub(crate) fn lower_map_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
        ret_hint: Option<SliceTy>,
    ) -> ArmResult {
        match (func, args) {
            ("new", []) => {
                let Some(ty @ SliceTy::Map(..)) = ret_hint else {
                    return unsup("map-new-needs-context");
                };
                self.f.instructions().i32_const(0).call(F_ALLOC);
                Ok(Some(Lowered::owned(ty)))
            }
            ("len", [m]) => {
                let holed = self.tomb_receiver(m);
                let (k, v) = match self.lower_map_receiver(m, holed)? {
                    SliceTy::Map(kh, vh) => (self.types.el(kh), self.types.el(vh)),
                    other => return unsup(&format!("map-op-of:{other:?}")),
                };
                self.emit_map_live_count(entry_layout(k, v).2, holed)?;
                self.f.instructions().i64_extend_i32_u();
                Ok(Some(Lowered::scalar(INT)))
            }
            ("is_empty", [m]) => {
                let holed = self.tomb_receiver(m);
                let SliceTy::Map(kh, vh) = self.lower_map_receiver(m, holed)? else {
                    return unsup("map-op-of:non-map");
                };
                if holed {
                    let (k, v) = (self.types.el(kh), self.types.el(vh));
                    self.emit_map_live_count(entry_layout(k, v).2, true)?;
                    self.f.instructions().i32_eqz();
                } else {
                    self.f.instructions().i32_load(len_memarg()).i32_eqz();
                }
                Ok(Some(Lowered::scalar(BOOL)))
            }
            ("contains", [m, key]) => {
                let (_mh, _kh, eh, k, ..) = self.map_scan(m, key, (ArgMode::Borrow, true))?;
                self.f.instructions().local_get(eh).i32_const(0).i32_ne();
                self.release_i32();
                self.release_for(k);
                self.release_i32();
                Ok(Some(Lowered::scalar(BOOL)))
            }
            ("get", [m, key]) => {
                let (_mh, _kh, eh, k, v, lay) = self.map_scan(m, key, (ArgMode::Borrow, true))?;
                self.f
                    .instructions()
                    .local_get(eh)
                    .i32_eqz()
                    .if_(BlockType::Result(wasm_encoder::ValType::I32));
                self.f.instructions().i32_const(almide_layout::NULL_ADDR as i32);
                self.f.instructions().else_();
                let vh = self.hold_i32()?;
                self.f
                    .instructions()
                    .i32_const(v.slot_size() as i32)
                    .call(F_ALLOC)
                    .local_tee(vh);
                let site = self.fw_opt_site(v);
                self.f.instructions().local_get(eh).i32_const(lay.1 as i32).i32_add();
                self.load_ty_slot_at(v);
                self.arm_share_handle_top(v);
                self.store_built_opt(site, v);
                self.f.instructions().local_get(vh);
                self.release_i32();
                self.f.instructions().end();
                self.release_i32();
                self.release_for(k);
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(v)))))
            }
            ("set", [m, key, value]) => {
                if let Some(owned) = self.try_map_set_owned(m, key, value)? {
                    return Ok(Some(owned));
                }
                let (mh, kh_local, eh, k, v, lay) = self.map_scan(m, key, (ArgMode::Retain, false))?;
                if self.witness_src_local(key).is_none() && self.rc_droppable(k) {
                    self.witness_rc_hold_move(kh_local);
                }
                let vh = self.hold_for(v)?;
                self.lower_arg(value, Some(v), ArgMode::Retain)?;
                self.f.instructions().local_set(vh);
                let holds = crate::map_inplace::MapSetHolds { mh, kh: kh_local, eh, vh };
                self.emit_map_set_copy(holds, k, v, lay)?;
                self.release_for(v);
                self.release_i32();
                self.release_for(k);
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::Map(self.types.intern(k), self.types.intern(v)))))
            }
            ("insert", [m, key, value]) => {
                if let Some((id, path)) = crate::list_mut::record_field_receiver(m) {
                    return self.lower_map_field_write(&id, &path, m, "set", args);
                }
                let IrExprKind::Var { id } = &m.kind else {
                    return unsup("map-insert-nonvar");
                };
                if self.try_map_set_in_place(id, key, value)? {
                    return Ok(None);
                }
                let Some((var_idx, var_ty, vglob)) = self.mut_var(id) else {
                    return unsup("var:unmapped");
                };
                let ret = self.lower_map_call("set", args, ret_hint)?;
                self.emit_rebind_mut_var_fresh(*id, var_idx, var_ty, vglob)?;
                let _ = ret;
                Ok(None)
            }
            ("clear", [m]) => {
                if self.lower_field_clear(m)? {
                    return Ok(None);
                }
                let IrExprKind::Var { id } = &m.kind else {
                    return unsup("map-clear-nonvar");
                };
                let Some((var_idx, var_ty, vglob)) = self.mut_var(id) else {
                    return unsup("var:unmapped");
                };
                let SliceTy::Map(..) = var_ty else {
                    return unsup(&format!("map-clear-of:{var_ty:?}"));
                };
                self.f.instructions().i32_const(0).call(F_ALLOC);
                self.emit_rebind_mut_var_fresh(*id, var_idx, var_ty, vglob)?;
                Ok(None)
            }
            ("find", [m, cb]) => self.lower_map_find(m, cb),
            ("update", [m, key, cb]) => self.lower_map_update(m, key, cb),
            ("upsert", [m, key, init, cb]) => self.lower_map_upsert(m, key, init, cb),
            ("filter", [m, cb]) => self.lower_map_filter(m, cb),
            ("all" | "any" | "count", [m, cb]) => self.lower_map_pred(func, m, cb),
            ("map", [m, cb]) => self.lower_map_map(m, cb),
            ("merge", [a, b]) => match self.try_map_merge_owned(a, b)? {
                Some(owned) => Ok(Some(owned)),
                None => self.lower_map_merge(a, b),
            },
            ("remove", [m, key]) => {
                if let Some(owned) = self.try_map_remove_owned(m, key)? {
                    return Ok(Some(owned));
                }
                let (mh, _kh, eh, k, v, _) = self.map_scan(m, key, (ArgMode::Borrow, false))?;
                self.emit_map_remove_copy(crate::map_remove::RemoveHolds { mh, eh }, k, v)?;
                self.release_i32();
                self.release_for(k);
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::Map(self.types.intern(k), self.types.intern(v)))))
            }
            ("keys" | "values", [m]) => {
                let keys = func == "keys";
                let (k, v) = match self.lower_arg(m, None, ArgMode::Borrow)? {
                    SliceTy::Map(kh, vh) => (self.types.el(kh), self.types.el(vh)),
                    other => return unsup(&format!("map-{func}-of:{other:?}")),
                };
                let (koff, voff, esz) = entry_layout(k, v);
                let (side, soff) = if keys { (k, koff) } else { (v, voff) };
                let stride = side.slot_size() as i32;
                let hm = self.hold_i32()?;
                let hcur = self.hold_i32()?;
                let hend = self.hold_i32()?;
                let ho = self.hold_i32()?;
                let hw = self.hold_i32()?;
                let mut i = self.f.instructions();
                i.local_set(hm);
                i.local_get(hm).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hcur);
                i.local_get(hcur).local_get(hm).i32_load(len_memarg()).i32_add().local_set(hend);
                i.local_get(hm)
                    .i32_load(len_memarg())
                    .i32_const(esz as i32)
                    .i32_div_u()
                    .i32_const(stride)
                    .i32_mul()
                    .call(F_ALLOC)
                    .local_set(ho);
                i.local_get(ho).i32_const(almide_layout::PAYLOAD as i32).i32_add().local_set(hw);
                i.block(BlockType::Empty).loop_(BlockType::Empty);
                i.local_get(hcur).local_get(hend).i32_ge_u().br_if(1);
                i.local_get(hw);
                i.local_get(hcur).i32_const(soff as i32).i32_add();
                let _ = i;
                self.load_ty_slot_at(side);
                self.store_ty_slot_at(side);
                let mut i = self.f.instructions();
                i.local_get(hw).i32_const(stride).i32_add().local_set(hw);
                i.local_get(hcur).i32_const(esz as i32).i32_add().local_set(hcur);
                i.br(0).end().end();
                let _ = i;
                self.emit_inc_elems(ho, side);
                self.f.instructions().local_get(ho);
                for _ in 0..5 {
                    self.release_i32();
                }
                Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(side)))))
            }
            ("to_list", [m]) => {
                let (kh, vh) = match self.lower_arg(m, None, ArgMode::Borrow)? {
                    SliceTy::Map(kh, vh) => (kh, vh),
                    other => return unsup(&format!("map-entries-of:{other:?}")),
                };
                let (k, v) = (self.types.el(kh), self.types.el(vh));
                let (offs, esize) = almide_layout::pack_fields(&[k.slot_size(), v.slot_size()]);
                let pair_ti = self.types.tuple(vec![k, v]);
                let pdef = self.types.tuple_def(pair_ti);
                let (pk, pv, psize) = (pdef.fields[0].1, pdef.fields[1].1, pdef.size);
                let hm = self.hold_i32()?;
                let hn = self.hold_i32()?;
                let ho = self.hold_i32()?;
                let hi = self.hold_i32()?;
                let hp = self.hold_i32()?;
                self.f.instructions().local_set(hm);
                self.f
                    .instructions()
                    .local_get(hm)
                    .i32_load(len_memarg())
                    .i32_const(esize as i32)
                    .i32_div_u()
                    .local_set(hn);
                self.f
                    .instructions()
                    .local_get(hn)
                    .i32_const(2)
                    .i32_shl()
                    .call(F_ALLOC)
                    .local_set(ho);
                self.f.instructions().i32_const(0).local_set(hi);
                self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
                self.f.instructions().local_get(hi).local_get(hn).i32_ge_u().br_if(1);
                self.f.instructions().i32_const(psize as i32).call(F_ALLOC).local_set(hp);
                let site = self.fw_shape_site(psize, &[(pk, Self::fw_slot_width(k)), (pv, Self::fw_slot_width(v))]);
                for (at, (src_off, dst_off, t)) in [(offs[0], pk, k), (offs[1], pv, v)].into_iter().enumerate() {
                    self.f.instructions().local_get(hp);
                    self.f
                        .instructions()
                        .local_get(hm)
                        .local_get(hi)
                        .i32_const(esize as i32)
                        .i32_mul()
                        .i32_add();
                    self.load_ty_slot(t, src_off);
                    self.arm_share_handle_top(t);
                    self.store_ty_slot(t, dst_off);
                    self.fw_store(site, at);
                }
                self.f
                    .instructions()
                    .local_get(ho)
                    .local_get(hi)
                    .i32_const(2)
                    .i32_shl()
                    .i32_add()
                    .local_get(hp)
                    .i32_store(slot_memarg(0));
                self.f.instructions().local_get(hi).i32_const(1).i32_add().local_set(hi);
                self.f.instructions().br(0).end().end();
                self.f.instructions().local_get(ho);
                for _ in 0..5 {
                    self.release_i32();
                }
                Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(SliceTy::Tuple(pair_ti))))))
            }
            ("fold", [m, init, cb]) => {
                let (params, body) = self.hof_lambda(cb, 3)?;
                let (acc_p, k_p, v_p) = (params[0], params[1], params[2]);
                let Some(b) = slice_ty_of(&init.ty, self.types) else {
                    return unsup(&format!("map-fold-acc:{}", ty_name(&init.ty)));
                };
                let (got, keep) = self.lower_fold_source(m, init)?;
                let (k, v) = match got {
                    SliceTy::Map(kh, vh) => (self.types.el(kh), self.types.el(vh)),
                    other => return unsup(&format!("map-fold-of:{other:?}")),
                };
                let (koff, voff, esz) = entry_layout(k, v);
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
                    i.local_get(cur).i32_const(koff as i32).i32_add();
                }
                self.load_ty_slot_at(k);
                self.f.instructions().local_set(k_p);
                self.f.instructions().local_get(cur).i32_const(voff as i32).i32_add();
                self.load_ty_slot_at(v);
                self.f.instructions().local_set(v_p);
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
                    i.local_get(cur).i32_const(esz as i32).i32_add().local_set(cur);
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
            ("from_list", [pairs]) => {
                let (k, v, pair_ti) = match self.lower_arg(pairs, None, ArgMode::Borrow)? {
                    SliceTy::List(h) => match self.types.el(h) {
                        SliceTy::Tuple(ti) => {
                            let def = self.types.tuple_def(ti);
                            if def.fields.len() != 2 {
                                return unsup("map-from-list-arity");
                            }
                            (def.fields[0].0, def.fields[1].0, ti)
                        }
                        other => return unsup(&format!("map-from-of:{other:?}")),
                    },
                    other => return unsup(&format!("map-from-of:{other:?}")),
                };
                if !crate::equality::has_structural_eq(k) {
                    return unsup("map-key-nonscalar");
                }
                let pair_def = self.types.tuple_def(pair_ti);
                let (koff_p, voff_p) = (pair_def.fields[0].1, pair_def.fields[1].1);
                let fns = self.map_set_fns(k, v)?;
                let bh = self.hold_i32()?;
                let ch = self.hold_i32()?;
                let ih = self.hold_i32()?;
                let rh = self.hold_i32()?;
                let ph = self.hold_i32()?;
                let kh = self.hold_for(k)?;
                let vh = self.hold_for(v)?;
                self.f.instructions().local_tee(bh);
                self.f
                    .instructions()
                    .i32_load(len_memarg())
                    .i32_const(4)
                    .i32_div_u()
                    .local_set(ch)
                    .i32_const(0)
                    .local_set(ih)
                    .i32_const(0)
                    .call(F_ALLOC)
                    .local_set(rh);
                self.fw_empty_site();
                self.witness_rc_hold_move(rh);
                self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
                self.f.instructions().local_get(ih).local_get(ch).i32_ge_u().br_if(1);
                self.f
                    .instructions()
                    .local_get(bh)
                    .local_get(ih)
                    .i32_const(4)
                    .i32_mul()
                    .i32_add()
                    .i32_load(slot_memarg(0))
                    .local_set(ph);
                self.f
                    .instructions()
                    .local_get(ph)
                    .i32_const((almide_layout::PAYLOAD + koff_p) as i32)
                    .i32_add();
                self.load_ty_slot_at(k);
                self.arm_share_handle_top(k);
                self.f.instructions().local_set(kh);
                if self.elem_is_handle(k) {
                    self.witness_rc_hold_move(kh);
                }
                self.f
                    .instructions()
                    .local_get(ph)
                    .i32_const((almide_layout::PAYLOAD + voff_p) as i32)
                    .i32_add();
                self.load_ty_slot_at(v);
                self.arm_share_handle_top(v);
                self.f.instructions().local_set(vh);
                self.emit_map_set_judged(rh, kh, vh, (k, v), fns)?;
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
                self.release_for(v);
                self.release_for(k);
                self.release_i32();
                self.release_i32();
                self.release_i32();
                self.release_i32();
                self.release_i32();
                Ok(Some(Lowered::owned(SliceTy::Map(self.types.intern(k), self.types.intern(v)))))
            }
            _ => self.lower_linked_call("map", func, args, false),
        }
    }

    pub(crate) fn load_ty_slot_at(&mut self, t: SliceTy) {
        let m = wasm_encoder::MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        match t.val_type() {
            wasm_encoder::ValType::I64 => self.f.instructions().i64_load(m),
            wasm_encoder::ValType::F64 => self.f.instructions().f64_load(m),
            _ => self.f.instructions().i32_load(m),
        };
    }

    pub(crate) fn store_ty_slot_at(&mut self, t: SliceTy) {
        let m = wasm_encoder::MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        match t.val_type() {
            wasm_encoder::ValType::I64 => self.f.instructions().i64_store(m),
            wasm_encoder::ValType::F64 => self.f.instructions().f64_store(m),
            _ => self.f.instructions().i32_store(m),
        };
    }

    pub(crate) fn store_ty_slot_raw(&mut self, t: SliceTy) {
        let m = wasm_encoder::MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        match t.val_type() {
            wasm_encoder::ValType::I64 => self.f.instructions().i64_store(m),
            wasm_encoder::ValType::F64 => self.f.instructions().f64_store(m),
            _ => self.f.instructions().i32_store(m),
        };
    }

    fn lower_map_field_write(
        &mut self,
        id: &almide_ir::VarId,
        path: &[almide_base::intern::Sym],
        m: &IrExpr,
        op: &str,
        args: &[IrExpr],
    ) -> ArmResult {
        let call = self.owned_call_marks.pin(IrExpr {
            kind: IrExprKind::Call {
                target: almide_ir::CallTarget::Module {
                    module: almide_base::intern::sym("map"),
                    func: almide_base::intern::sym(op),
                    def_id: None,
                },
                args: args.to_vec(),
                type_args: vec![],
            },
            ty: m.ty.clone(),
            span: None,
            def_id: None,
        });
        self.lower_field_assign(id, path, &call)?;
        args.iter().for_each(|a| self.witness_inline_arg(a));
        Ok(None)
    }
}
