use almide_ir::IrExpr;
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_list_window(
        &mut self,
        xs: &IrExpr,
        n: &IrExpr,
    ) -> ArmResult {
        let e = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => self.types.el(h),
            other => return unsup(&format!("list-window-of:{other:?}")),
        };
        let stride = e.slot_size() as i32;
        let inc_elems = self.inc_elems_fn(e);
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hb);
        self.lower_arg(n, Some(INT), ArgMode::Borrow)?;
        let hn64 = self.hold_i64()?;
        let hw = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let hk = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let die = self.pool.intern("Error: window size must be positive");
        let mut i = self.f.instructions();
        i.local_set(hn64);
        i.local_get(hn64).i64_const(0).i64_le_s().if_(BlockType::Empty);
        i.i32_const(die as i32).call(F_EPRINTLN_BLOCK);
        i.i32_const(1).call(F_EXIT_IMPORT).unreachable();
        i.end();
        i.local_get(hn64).i64_const(0).i64_lt_s();
        i.local_get(hn64);
        i.local_get(hb).i32_load(len_memarg()).i32_const(stride).i32_div_u().i64_extend_i32_u();
        i.i64_gt_s();
        i.i32_or().if_(BlockType::Result(ValType::I32));
        i.i32_const(0).call(F_ALLOC);
        i.else_();
        i.local_get(hn64).i32_wrap_i64().local_set(hw);
        i.local_get(hb)
            .i32_load(len_memarg())
            .i32_const(stride)
            .i32_div_u()
            .local_get(hw)
            .i32_sub()
            .i32_const(1)
            .i32_add()
            .local_set(hc);
        i.local_get(hc).i32_const(4).i32_mul().call(F_ALLOC).local_set(ho);
        i.i32_const(0).local_set(hk);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hk).local_get(hc).i32_ge_u().br_if(1);
        i.local_get(hw).i32_const(stride).i32_mul().call(F_ALLOC);
        let _ = i;
        let hwin = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_set(hwin);
        i.local_get(hwin).i32_const(almide_layout::PAYLOAD as i32).i32_add();
        i.local_get(hb)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(hk)
            .i32_const(stride)
            .i32_mul()
            .i32_add();
        i.local_get(hw).i32_const(stride).i32_mul();
        i.memory_copy(0, 0);
        if let Some(inc) = inc_elems {
            i.local_get(hwin).call(inc);
        }
        i.local_get(ho).local_get(hk).i32_const(4).i32_mul().i32_add();
        i.local_get(hwin).i32_store(slot_memarg(0));
        i.local_get(hk).i32_const(1).i32_add().local_set(hk);
        i.br(0).end().end();
        i.local_get(ho);
        i.end();
        let _ = i;
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i64();
        self.release_i32();
        let inner = self.types.intern(e);
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(SliceTy::List(inner))))))
    }

    pub(crate) fn lower_list_map_fnvalue(
        &mut self,
        xs: &IrExpr,
        cb: &IrExpr,
    ) -> ArmResult {
        let got = self.lower_arg(cb, None, ArgMode::Borrow)?;
        let SliceTy::Fn(sig) = got else {
            return unsup("list-hof-nonlambda");
        };
        let def = self.types.fn_sig_def(sig);
        if def.params.len() != 1 {
            return unsup("list-hof-arity");
        }
        let Some(u) = def.ret else {
            return unsup("list-map-fn-unit");
        };
        let henv = self.hold_i32()?;
        self.f.instructions().local_set(henv);
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        if def.params[0] != elem {
            return unsup("list-map-fn-param");
        }
        let hx = self.hold_for(elem)?;
        let rh = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_get(ch).i32_const(u.slot_size() as i32).i32_mul().call(F_ALLOC).local_set(rh);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.hof_elem_into(elem, bh, ch, ih, hx);
        self.witness_loop_open();
        let shares = self.rc_droppable(elem) && self.elem_is_handle(elem);
        if shares {
            self.witness_view_local(hx, elem);
        } else if self.rc_droppable(elem) {
            self.witness_decline("list-map:closure-flat-elem");
        }
        {
            let mut i = self.f.instructions();
            i.local_get(rh).local_get(ih).i32_const(u.slot_size() as i32).i32_mul().i32_add();
            i.local_get(henv);
            i.local_get(hx);
        }
        self.share_handle_top(elem);
        if shares {
            self.witness_walk_share(Some(hx), None);
        }
        self.f.instructions().local_get(henv).i32_load(slot_memarg(0));
        let ti = self.work.itype(
            vec![ValType::I32, elem.val_type()],
            Some(u.val_type()),
        );
        self.f.instructions().call_indirect(0, ti);
        self.store_ty_slot(u, 0);
        if self.rc_droppable(u)
            && let Some(w) = self.witness.as_mut()
        {
            w.temp_move();
        }
        self.witness_loop_close();
        self.hof_step(ih);
        self.f.instructions().local_get(rh);
        self.release_i32();
        self.release_for(elem);
        for _ in 0..3 {
            self.release_i32();
        }
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(u)))))
    }

    pub(crate) fn lower_list_unique_by(
        &mut self,
        xs: &IrExpr,
        cb: &IrExpr,
    ) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let kt = self.infer(body)?;
        let SliceTy::Scalar(_) = kt else {
            return self.lower_list_unique_by_deep(kt, elem, (bh, ch, ih), cb, body);
        };
        let indexed = crate::map_index::index_key(kt).is_some();
        let scan = if indexed {
            self.keyed_find(kt)?
        } else if kt == FLOAT {
            self.work.helper(crate::work::Helper::ScanF64)
        } else {
            self.scan_helper(kt)?
        };
        let (append, forget) = if indexed { (self.keyed_append(kt), self.keyed_remove(kt)) } else { (None, None) };
        let reserve = self.work.helper(crate::work::Helper::MapReserve);
        let kstride = kt.slot_size() as i32;
        let stride = elem.slot_size() as i32;
        let push = match kt.slot_size() {
            8 => F_LIST_PUSH_8,
            _ => F_LIST_PUSH_4,
        };
        let hold = self.hold_i32()?;
        let hseen = self.hold_i32()?;
        let hout = self.hold_i32()?;
        let hkept = self.hold_i32()?;
        let hkey = self.hold_for(kt)?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).call(F_ALLOC).local_set(hseen);
            i.local_get(ch).i32_const(stride).i32_mul().call(F_ALLOC).local_set(hout);
            i.i32_const(0).local_set(hkept);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.witness_callback_open(cb, None);
        self.lower(body, Some(kt))?;
        let key_dec = self.elem_is_handle(kt).then(|| self.dec_fn_of(kt));
        if key_dec.is_some() && !self.rc_owned_result(body) {
            self.rc_inc_top();
        }
        let key = if key_dec.is_some() { self.witness_credit_take(body, kt) } else { None };
        self.witness_seen_key(key);
        {
            let mut i = self.f.instructions();
            i.local_set(hkey);
            i.local_get(hseen).i32_const(kstride).i32_const(0).local_get(hkey);
            i.call(scan).i32_eqz().if_(BlockType::Empty);
        }
        if indexed {
            self.emit_keyed_push(KeyedPush { acc: hseen, old: hold, val: hkey, ty: kt, share: false, append, reserve });
        } else {
            let mut i = self.f.instructions();
            i.local_get(hseen).local_get(hkey);
            if kt.val_type() == ValType::F64 {
                i.i64_reinterpret_f64();
            }
            i.call(push).local_set(hseen);
        }
        {
            let mut i = self.f.instructions();
            i.local_get(hout).local_get(hkept).i32_const(stride).i32_mul().i32_add();
            i.local_get(params[0]);
        }
        self.store_ty_slot(elem, 0);
        let seen_dec = self.dec_fn_of(SliceTy::List(self.types.intern(kt)));
        {
            let mut i = self.f.instructions();
            i.local_get(hkept).i32_const(1).i32_add().local_set(hkept);
            if let Some(dec) = key_dec {
                i.else_().local_get(hkey).call(dec);
            }
            i.end();
        }
        self.hof_step(ih);
        {
            let mut i = self.f.instructions();
            i.local_get(hout).local_get(hkept).i32_const(stride).i32_mul().i32_store(len_memarg());
            if let Some(forget) = forget {
                i.local_get(hseen).i32_const(0).call(forget).drop();
            }
            i.local_get(hseen).call(seen_dec);
        }
        self.arm_temp_released();
        self.emit_inc_elems(hout, elem);
        self.f.instructions().local_get(hout);
        self.release_for(kt);
        for _ in 0..7 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(elem)))))
    }
}

fn unique_by_key_equatable(kt: SliceTy) -> bool {
    kt != SliceTy::Unit && crate::equality::has_structural_eq(kt)
}

impl Emitter<'_> {
    fn lower_list_unique_by_deep(
        &mut self,
        kt: SliceTy,
        elem: SliceTy,
        loop_: (u32, u32, u32),
        cb: &IrExpr,
        body: &IrExpr,
    ) -> ArmResult {
        let param = self.hof_lambda(cb, 1)?.0[0];
        if !unique_by_key_equatable(kt) {
            return unsup(&format!("list-unique-by-key:{kt:?}"));
        }
        let (bh, ch, ih) = loop_;
        let stride = elem.slot_size() as i32;
        let hseen = self.hold_i32()?;
        let hout = self.hold_i32()?;
        let hkept = self.hold_i32()?;
        let hkey = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).call(F_ALLOC).local_set(hseen);
            i.local_get(ch).i32_const(stride).i32_mul().call(F_ALLOC).local_set(hout);
            i.i32_const(0).local_set(hkept);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.hof_elem_into(elem, bh, ch, ih, param);
        self.witness_callback_open(cb, None);
        self.lower(body, Some(kt))?;
        self.rc_share_guard(body, kt);
        let key = self.witness_credit_take(body, kt);
        self.witness_seen_key(key);
        self.f.instructions().local_set(hkey);
        self.emit_seen_key_scan(kt, hseen, hkey)?;
        let key_dec = self.dec_fn_of(kt);
        let seen_dec = self.dec_fn_of(SliceTy::List(self.types.intern(kt)));
        {
            let mut i = self.f.instructions();
            i.i32_eqz().if_(BlockType::Empty);
            i.local_get(hseen).local_get(hkey);
            i.call(F_LIST_PUSH_4).local_set(hseen);
            i.local_get(hout).local_get(hkept).i32_const(stride).i32_mul().i32_add();
            i.local_get(param);
        }
        self.store_ty_slot(elem, 0);
        {
            let mut i = self.f.instructions();
            i.local_get(hkept).i32_const(1).i32_add().local_set(hkept);
            i.else_().local_get(hkey).call(key_dec);
            i.end();
        }
        self.hof_step(ih);
        {
            let mut i = self.f.instructions();
            i.local_get(hout).local_get(hkept).i32_const(stride).i32_mul().i32_store(len_memarg());
            i.local_get(hseen).call(seen_dec);
        }
        self.arm_temp_released();
        self.emit_inc_elems(hout, elem);
        self.f.instructions().local_get(hout);
        for _ in 0..7 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(elem)))))
    }

    fn emit_seen_key_scan(&mut self, kt: SliceTy, hseen: u32, hkey: u32) -> Result<(), EmitError> {
        let hj = self.hold_i32()?;
        let hf = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hf);
            i.i32_const(0).local_set(hj);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hj).local_get(hseen).i32_load(len_memarg()).i32_ge_u().br_if(1);
            i.local_get(hseen).local_get(hj).i32_add().i32_load(slot_memarg(0));
            i.local_get(hkey);
        }
        self.emit_val_eq(kt)?;
        {
            let mut i = self.f.instructions();
            i.if_(BlockType::Empty);
            i.i32_const(1).local_set(hf);
            i.br(2);
            i.end();
            i.local_get(hj).i32_const(4).i32_add().local_set(hj);
            i.br(0).end().end();
            i.local_get(hf);
        }
        self.release_i32();
        self.release_i32();
        Ok(())
    }
}

impl Emitter<'_> {
    pub(crate) fn emit_indexed_dedup(&mut self, h: ETy, elem: SliceTy) -> ArmResult {
        let stride = elem.slot_size() as i32;
        let find = self.keyed_find(elem)?;
        let append = self.keyed_append(elem);
        let forget = self.keyed_remove(elem);
        let reserve = self.work.helper(crate::work::Helper::MapReserve);
        let hb = self.hold_i32()?;
        let hc = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        let ho = self.hold_i32()?;
        let hx = self.hold_val(elem)?;
        {
            let mut i = self.f.instructions();
            i.local_set(hb);
            i.i32_const(0).call(F_ALLOC).local_set(hacc);
            self.fw_empty_site();
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hc);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(hc).local_get(hb).i32_load(len_memarg()).i32_ge_u().br_if(1);
            i.local_get(hb).local_get(hc).i32_add();
        }
        self.load_ty_slot(elem, 0);
        {
            let mut i = self.f.instructions();
            i.local_set(hx);
            i.local_get(hacc).i32_const(stride).i32_const(0).local_get(hx).call(find);
            i.i32_eqz().if_(BlockType::Empty);
        }
        self.emit_keyed_push(KeyedPush { acc: hacc, old: ho, val: hx, ty: elem, share: false, append, reserve });
        {
            let mut i = self.f.instructions();
            i.end();
            i.local_get(hc).i32_const(stride).i32_add().local_set(hc);
            i.br(0).end().end();
            if let Some(forget) = forget {
                i.local_get(hacc).i32_const(0).call(forget).drop();
            }
        }
        self.emit_inc_elems(hacc, elem);
        self.f.instructions().local_get(hacc);
        self.release_val(elem);
        for _ in 0..4 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }
}

pub(crate) struct KeyedPush {
    pub(crate) acc: u32,
    pub(crate) old: u32,
    pub(crate) val: u32,
    pub(crate) ty: SliceTy,
    pub(crate) share: bool,
    pub(crate) append: Option<u32>,
    pub(crate) reserve: u32,
}

impl Emitter<'_> {
    pub(crate) fn emit_keyed_push(&mut self, KeyedPush { acc, old, val, ty, share, append, reserve }: KeyedPush) {
        let stride = ty.slot_size() as i32;
        self.f
            .instructions()
            .local_get(acc)
            .local_set(old)
            .local_get(acc)
            .i32_const(stride)
            .call(reserve)
            .local_tee(acc)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(acc)
            .i32_load(len_memarg())
            .i32_add()
            .local_get(val);
        if share {
            self.arm_share_handle_top(ty);
        }
        self.store_ty_slot_raw(ty);
        let mut i = self.f.instructions();
        i.local_get(acc).local_get(acc).i32_load(len_memarg()).i32_const(stride).i32_add().i32_store(len_memarg());
        if let Some(append) = append {
            i.local_get(old).local_get(acc).i32_const(stride).i32_const(0).call(append).drop();
        }
    }
}
