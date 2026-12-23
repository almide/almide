use almide_ir::{IrExpr, IrExprKind};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_list_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
        ret_hint: Option<SliceTy>,
    ) -> ArmResult {
        let _ = &ret_hint;
        if let Some(out) = self.lower_list_order_call(func, args)? {
            return Ok(out);
        }
        if let Some(out) = self.lower_list_mut_call(func, args, ret_hint)? {
            return Ok(out);
        }
        match (func, args) {
            ("len" | "length" | "first" | "last" | "__sum_int" | "dedup" | "__product_int"
            | "flatten" | "unique" | "enumerate", [xs]) => {
                self.lower_list_unary_named(func, xs)
            }
            ("get" | "__join_string" | "find" | "find_index" | "contains" | "index_of" | "intersperse"
            | "zip" | "map" | "filter" | "any" | "all" | "count" | "take_while"
            | "drop_while" | "reduce" | "flat_map" | "filter_map"
            | "window" | "unique_by" | "group_by" | "partition", [a, b]) => {
                self.lower_list_pair_named(func, a, b)
            }
            ("set" | "swap" | "update" | "scan" | "zip_with" | "slice"
            | "fold", [a, b, c]) => {
                self.lower_list_triple_named(func, a, b, c)
            }
            _ => self.lower_linked_call("list", func, args, false),
        }
    }

    fn lower_list_len_arm(&mut self, xs: &IrExpr) -> ArmResult {
        let elem = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => self.types.el(h),
            other => return unsup(&format!("list-len-of:{other:?}")),
        };
        self.f
            .instructions()
            .i32_load(len_memarg())
            .i32_const(elem.slot_size() as i32)
            .i32_div_u()
            .i64_extend_i32_u();
        Ok(Some(Lowered::scalar(INT)))
    }

    fn lower_list_get_arm(&mut self, xs: &IrExpr, idx: &IrExpr) -> ArmResult {
        let h = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => h,
            other => return unsup(&format!("list-get-of:{other:?}")),
        };
        self.lower_arg(idx, Some(INT), ArgMode::Borrow)?;
        let helper = match self.types.el(h).slot_size() {
            8 => F_LIST_GET_8,
            _ => F_LIST_GET_4,
        };
        self.f.instructions().call(helper);
        self.share_option_payload_top(self.types.el(h));
        Ok(Some(Lowered::owned(SliceTy::Option(h))))
    }

    fn lower_list_first_arm(&mut self, xs: &IrExpr) -> ArmResult {
        let elem = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => self.types.el(h),
            other => return unsup(&format!("list-first-of:{other:?}")),
        };
        self.f.instructions().i64_const(0);
        let helper = match elem.slot_size() {
            8 => F_LIST_GET_8,
            _ => F_LIST_GET_4,
        };
        self.f.instructions().call(helper);
        self.share_option_payload_top(elem);
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(elem)))))
    }

    fn lower_list_join_arm(&mut self, xs: &IrExpr, sep: &IrExpr) -> ArmResult {
        match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) if self.types.el(h) == STR => {}
            other => return unsup(&format!("list-join-of:{other:?}")),
        }
        self.lower_arg(sep, Some(STR), ArgMode::Borrow)?;
        self.f.instructions().call(F_LIST_JOIN);
        Ok(Some(Lowered::owned(STR)))
    }

    fn lower_list_enumerate(&mut self, xs: &IrExpr) -> ArmResult {
        let elem = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => self.types.el(h),
            other => return unsup(&format!("list-enumerate-of:{other:?}")),
        };
        let pair_ti = self.types.tuple(vec![INT, elem]);
        let pdef = self.types.tuple_def(pair_ti);
        let (ioff, eoff, psize) =
            (pdef.fields[0].1, pdef.fields[1].1, pdef.size);
        let stride = elem.slot_size();
        let bh = self.hold_i32()?;
        let ch = self.hold_i32()?;
        let ih = self.hold_i32()?;
        let rh = self.hold_i32()?;
        let ph = self.hold_i32()?;
        self.f.instructions().local_tee(bh);
        self.f
            .instructions()
            .i32_load(len_memarg())
            .i32_const(stride as i32)
            .i32_div_u()
            .local_set(ch)
            .i32_const(0)
            .local_set(ih);
        self.f
            .instructions()
            .local_get(ch)
            .i32_const(4)
            .i32_mul()
            .call(F_ALLOC)
            .local_set(rh);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.f.instructions().local_get(ih).local_get(ch).i32_ge_u().br_if(1);
        self.f.instructions().i32_const(psize as i32).call(F_ALLOC).local_set(ph);
        self.f
            .instructions()
            .local_get(ph)
            .local_get(ih)
            .i64_extend_i32_u();
        self.store_ty_slot(INT, ioff);
        self.f.instructions().local_get(ph);
        self.f
            .instructions()
            .local_get(bh)
            .local_get(ih)
            .i32_const(stride as i32)
            .i32_mul()
            .i32_add();
        self.load_ty_slot(elem, 0);
        self.arm_share_handle_top(elem);
        self.store_ty_slot(elem, eoff);
        self.f
            .instructions()
            .local_get(rh)
            .local_get(ih)
            .i32_const(4)
            .i32_mul()
            .i32_add()
            .local_get(ph);
        self.store_ty_slot(SliceTy::Tuple(pair_ti), 0);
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
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(SliceTy::Tuple(pair_ti))))))
    }

    fn lower_list_slice(&mut self, xs: &IrExpr, a: &IrExpr, b: &IrExpr) -> ArmResult {
        let (h, elem) = match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => (h, self.types.el(h)),
            other => return unsup(&format!("list-slice-of:{other:?}")),
        };
        let stride = elem.slot_size() as i64;
        let inc_elems = self.inc_elems_fn(elem);
        let tmp = self.tmp_i32_local;
        let bh = self.hold_i32()?;
        self.f.instructions().local_set(bh);
        self.lower_arg(a, Some(INT), ArgMode::Borrow)?;
        let ah = self.hold_i64()?;
        self.f.instructions().local_set(ah).local_get(ah).i64_const(0).local_get(ah).i64_const(0).i64_gt_s().select().local_set(ah);
        self.lower_arg(b, Some(INT), ArgMode::Borrow)?;
        let eh = self.hold_i64()?;
        let mut ins = self.f.instructions();
        ins.local_set(eh);
        ins.local_get(eh).i64_const(0).local_get(eh).i64_const(0).i64_gt_s().select().local_tee(eh);
        ins.local_get(bh)
            .i32_load(len_memarg())
            .i64_extend_i32_u()
            .i64_const(stride)
            .i64_div_s();
        ins.local_get(eh);
        ins.local_get(bh)
            .i32_load(len_memarg())
            .i64_extend_i32_u()
            .i64_const(stride)
            .i64_div_s();
        ins.i64_lt_s();
        ins.local_get(eh).i64_const(0).i64_ge_s().i32_and();
        ins.select().local_set(eh);
        ins.local_get(ah).i64_const(0).i64_lt_s();
        ins.local_get(ah).local_get(eh).i64_ge_s();
        ins.i32_or().if_(BlockType::Result(ValType::I32));
        ins.i32_const(0).call(F_ALLOC);
        ins.else_();
        ins.local_get(eh)
            .local_get(ah)
            .i64_sub()
            .i64_const(stride)
            .i64_mul()
            .i32_wrap_i64()
            .call(F_ALLOC)
            .local_tee(self.tmp_i32_local)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add();
        ins.local_get(bh)
            .i32_const(almide_layout::PAYLOAD as i32)
            .i32_add()
            .local_get(ah)
            .i64_const(stride)
            .i64_mul()
            .i32_wrap_i64()
            .i32_add();
        ins.local_get(eh)
            .local_get(ah)
            .i64_sub()
            .i64_const(stride)
            .i64_mul()
            .i32_wrap_i64();
        ins.memory_copy(0, 0);
        if let Some(inc) = inc_elems {
            ins.local_get(tmp).call(inc);
        }
        ins.local_get(tmp);
        ins.end();
        self.release_i64();
        self.release_i64();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(h))))
    }

    fn lower_list_find(&mut self, xs: &IrExpr, cb: &IrExpr) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let rh = self.hold_i32()?;
        self.f.instructions().i32_const(0).local_set(rh);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.witness_callback_open(cb, None);
        self.lower(body, Some(BOOL))?;
        self.witness_find_hit(params[0], elem);
        self.f.instructions().if_(BlockType::Empty);
        self.f
            .instructions()
            .i32_const(elem.slot_size() as i32)
            .call(F_ALLOC)
            .local_tee(rh)
            .local_get(params[0]);
        self.share_handle_top(elem);
        self.store_ty_slot(elem, almide_layout::OPTION_FIELD);
        self.f.instructions().br(2);
        self.f.instructions().end();
        self.hof_step(ih);
        self.f.instructions().local_get(rh);
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(elem)))))
    }

    fn lower_list_find_index(
        &mut self,
        xs: &IrExpr,
        cb: &IrExpr,
    ) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let rh = self.hold_i32()?;
        self.f.instructions().i32_const(0).local_set(rh);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.lower_inlined_predicate(cb, body)?;
        self.f.instructions().if_(BlockType::Empty);
        self.f
            .instructions()
            .i32_const(8)
            .call(F_ALLOC)
            .local_tee(rh)
            .local_get(ih)
            .i64_extend_i32_u();
        self.store_ty_slot(INT, almide_layout::OPTION_FIELD);
        self.f.instructions().br(2);
        self.f.instructions().end();
        self.hof_step(ih);
        self.f.instructions().local_get(rh);
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::Option(self.types.intern(INT)))))
    }

    fn lower_list_contains(&mut self, xs: &IrExpr, x: &IrExpr) -> ArmResult {
        let got = self.lower_list_index_of(xs, x)?;
        let _ = got;
        let h = self.hold_i32()?;
        self.f.instructions().local_tee(h).i32_const(0).i32_ne().local_get(h).call(F_DEC_FLAT);
        self.arm_temp_released();
        self.release_i32();
        Ok(Some(Lowered::scalar(BOOL)))
    }

    fn lower_list_length_arm(&mut self, xs: &IrExpr) -> ArmResult {
        match self.lower_arg(xs, None, ArgMode::Borrow)? {
            SliceTy::List(h) => {
                let stride = self.types.el(h).slot_size() as i32;
                self.f
                    .instructions()
                    .i32_load(len_memarg())
                    .i32_const(stride)
                    .i32_div_u()
                    .i64_extend_i32_u();
                Ok(Some(Lowered::scalar(INT)))
            }
            other => unsup(&format!("list-length-of:{other:?}")),
        }
    }



    fn lower_list_fold_arm(&mut self, xs: &IrExpr, init: &IrExpr, cb: &IrExpr) -> ArmResult {
        if let Some(out) = self.lower_enumerate_fold(xs, init, cb)? {
            return Ok(out);
        }
        if let Some(out) = self.lower_list_fold_fused(xs, init, cb)? {
            return Ok(out);
        }
        self.lower_list_fold(xs, init, cb)
    }

    fn lower_list_unary_named(
        &mut self,
        func: &str,
        xs: &IrExpr,
    ) -> ArmResult {
        match func {
            "len" => self.lower_list_len_arm(xs),
            "length" => self.lower_list_length_arm(xs),
            "first" => self.lower_list_first_arm(xs),
            "last" => self.lower_list_last(xs),
            "__sum_int" => self.lower_list_sum(xs),
            "dedup" => self.lower_list_dedup(xs),
            "__product_int" => self.lower_list_product(xs),
            "flatten" => self.lower_list_flatten(xs),
            "unique" => self.lower_list_unique(xs),
            _ => self.lower_list_enumerate(xs),
        }
    }

    fn lower_list_pair_named(
        &mut self,
        func: &str,
        a: &IrExpr,
        b: &IrExpr,
    ) -> ArmResult {
        match func {
            "get" => self.lower_list_get_arm(a, b),
            "__join_string" => self.lower_list_join_arm(a, b),
            "find" => self.lower_list_find(a, b),
            "find_index" => self.lower_list_find_index(a, b),
            "contains" => self.lower_list_contains(a, b),
            "index_of" => self.lower_list_index_of(a, b),
            "intersperse" => self.lower_list_intersperse(a, b),
            "zip" => self.lower_list_zip(a, b, None),
            "map" => self.lower_list_map(a, b),
            "filter" => self.lower_list_filter(a, b),
            "any" => self.lower_list_any(a, b),
            "all" => self.lower_list_all(a, b),
            "count" => self.lower_list_count(a, b),
            _ => self.lower_list_pair_named_b(func, a, b),
        }
    }

    fn lower_list_triple_named(
        &mut self,
        func: &str,
        a: &IrExpr,
        b: &IrExpr,
        c: &IrExpr,
    ) -> ArmResult {
        match func {
            "set" => self.lower_list_set(a, b, c),
            "swap" => self.lower_list_swap(a, b, c),
            "update" => self.lower_list_update(a, b, c),
            "scan" => self.lower_list_scan(a, b, c),
            "zip_with" => self.lower_list_zip(a, b, Some(c)),
            "slice" => self.lower_list_slice(a, b, c),
            _ => self.lower_list_fold_arm(a, b, c),
        }
    }

    pub(crate) fn hof_lambda<'e>(
        &mut self,
        cb: &'e IrExpr,
        arity: usize,
    ) -> Result<(Vec<u32>, &'e IrExpr), EmitError> {
        let IrExprKind::Lambda { params, body, .. } = &cb.kind else {
            return unsup("list-hof-nonlambda");
        };
        if params.len() != arity {
            return unsup("list-hof-arity");
        }
        let mut idxs = Vec::new();
        for (var, _) in params {
            let Some(&(idx, _)) = self.locals.get(var) else {
                return unsup("bind:unmapped");
            };
            idxs.push(idx);
        }
        Ok((idxs, body))
    }

    pub(crate) fn hof_loop_open(
        &mut self,
        xs: &IrExpr,
    ) -> Result<(SliceTy, u32, u32, u32), EmitError> {
        let got = self.lower_arg(xs, None, ArgMode::Borrow)?;
        self.hof_loop_header(got)
    }

    pub(crate) fn hof_loop_header(&mut self, got: SliceTy) -> Result<(SliceTy, u32, u32, u32), EmitError> {
        let elem = match got {
            SliceTy::List(h) | SliceTy::Set(h) => self.types.el(h),
            other => return unsup(&format!("list-hof-of:{other:?}")),
        };
        let bh = self.hold_i32()?;
        let ch = self.hold_i32()?;
        let ih = self.hold_i32()?;
        self.f.instructions().local_tee(bh);
        self.f
            .instructions()
            .i32_load(len_memarg())
            .i32_const(elem.slot_size() as i32)
            .i32_div_u()
            .local_set(ch)
            .i32_const(0)
            .local_set(ih);
        Ok((elem, bh, ch, ih))
    }

    pub(crate) fn hof_elem_into(&mut self, elem: SliceTy, bh: u32, ch: u32, ih: u32, param: u32) {
        self.f.instructions().local_get(ih).local_get(ch).i32_ge_u().br_if(1);
        self.f
            .instructions()
            .local_get(bh)
            .local_get(ih)
            .i32_const(elem.slot_size() as i32)
            .i32_mul()
            .i32_add();
        self.load_ty_slot(elem, 0);
        self.f.instructions().local_set(param);
    }

    pub(crate) fn hof_step(&mut self, ih: u32) {
        self.f.instructions().local_get(ih).i32_const(1).i32_add().local_set(ih).br(0).end().end();
    }


    fn lower_list_map(
        &mut self,
        xs: &IrExpr,
        cb: &IrExpr,
    ) -> ArmResult {
        if !matches!(&cb.kind, IrExprKind::Lambda { .. }) || crate::fs_meta::body_propagates(cb) {
            return self.lower_list_map_fnvalue(xs, cb);
        }
        let (params, body) = self.hof_lambda(cb, 1)?;
        let Some(u) = slice_ty_of(&body.ty, self.types) else {
            return unsup(&format!("list-map-ret:{}", ty_name(&body.ty)));
        };
        let parked = self.borrowed_temps.len();
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let consumed = self.borrowed_temps.len() > parked && self.rc_droppable(elem) && self.elem_is_handle(elem);
        let taken = match &cb.kind {
            IrExprKind::Lambda { params: ps, .. } if consumed => ps.first().and_then(|(p, _)| self.sole_moved_read(body, *p)),
            _ => None,
        };
        let take = match taken {
            Some(read) => Some((read, self.list_take_open(bh)?)),
            None => None,
        };
        let rh = self.hold_i32()?;
        self.f
            .instructions()
            .local_get(ch)
            .i32_const(u.slot_size() as i32)
            .i32_mul()
            .call(F_ALLOC)
            .local_set(rh);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        match take {
            Some((read, t)) => {
                self.witness_taking_callback_open(cb, params[0]);
                self.list_take_elem(t, elem, (bh, ih), params[0]);
                self.owned_call_marks.set_taken(read, params[0]);
            }
            None => self.witness_callback_open(cb, None),
        }
        self.f
            .instructions()
            .local_get(rh)
            .local_get(ih)
            .i32_const(u.slot_size() as i32)
            .i32_mul()
            .i32_add();
        self.lower(body, Some(u))?;
        self.rc_share_guard(body, u);
        self.witness_store(body, u);
        if let Some((read, _)) = take
            && self.owned_call_marks.end_taken(read) != 1
        {
            return unsup("list-map-take:read");
        }
        self.store_ty_slot(u, 0);
        self.witness_loop_close();
        self.hof_step(ih);
        self.f.instructions().local_get(rh);
        self.release_i32();
        if take.is_some() {
            self.release_i32();
        }
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(u)))))
    }

    pub(crate) fn lower_list_filter(
        &mut self,
        xs: &IrExpr,
        cb: &IrExpr,
    ) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let stride = elem.slot_size() as i32;
        let rh = self.hold_i32()?;
        let hw = self.hold_i32()?;
        self.f
            .instructions()
            .local_get(ch)
            .i32_const(stride)
            .i32_mul()
            .call(F_ALLOC)
            .local_set(rh);
        self.f.instructions().i32_const(0).local_set(hw);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.witness_callback_open(cb, None);
        self.lower(body, Some(BOOL))?;
        self.witness_loop_close();
        self.f.instructions().if_(BlockType::Empty);
        self.f
            .instructions()
            .local_get(rh)
            .local_get(hw)
            .i32_const(stride)
            .i32_mul()
            .i32_add()
            .local_get(params[0]);
        self.store_ty_slot(elem, 0);
        self.f.instructions().local_get(hw).i32_const(1).i32_add().local_set(hw);
        self.f.instructions().end();
        self.hof_step(ih);
        {
            let mut i = self.f.instructions();
            i.local_get(rh).local_get(hw).i32_const(stride).i32_mul().i32_store(len_memarg());
        }
        self.emit_inc_elems(rh, elem);
        self.f.instructions().local_get(rh);
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        self.release_i32();
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(elem)))))
    }

    pub(crate) fn lower_list_fold(
        &mut self,
        xs: &IrExpr,
        init: &IrExpr,
        cb: &IrExpr,
    ) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 2)?;
        let (acc_p, x_p) = (params[0], params[1]);
        let Some(b) = slice_ty_of(&init.ty, self.types) else {
            return unsup(&format!("list-fold-acc:{}", ty_name(&init.ty)));
        };
        let src = self.loop_src_open(xs, init)?;
        self.lower_arg(init, Some(b), ArgMode::Retain)?;
        self.f.instructions().local_set(acc_p);
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.loop_src_exit(src);
        self.loop_src_load(src);
        self.f.instructions().local_set(x_p);
        self.witness_callback_open(cb, Some(acc_p));
        let acc_var = match &cb.kind {
            IrExprKind::Lambda { params, .. } => params.first().map(|(v, _)| *v),
            _ => None,
        };
        match acc_var {
            Some(acc) => self.with_tomb_tail(acc, body, |em| em.lower_fold_body(cb, body, b))?,
            None => self.lower_fold_body(cb, body, b)?,
        }
        self.rc_share_guard(body, b);
        if let Some(dec) = self.elem_is_handle(b).then(|| self.dec_fn_of(b)) {
            self.f.instructions().local_get(acc_p).call(dec);
        }
        self.witness_fold_step(body, acc_p, b);
        self.f.instructions().local_set(acc_p);
        self.witness_loop_close();
        self.loop_src_step(src);
        self.f.instructions().local_get(acc_p);
        if let Some(acc) = acc_var {
            self.settle_tomb_read(&acc, b);
        }
        self.loop_src_close(src);
        Ok(Some(Lowered::owned(b)))
    }

}

impl Emitter<'_> {
    fn lower_list_pair_named_b(
        &mut self,
        func: &str,
        a: &IrExpr,
        b: &IrExpr,
    ) -> ArmResult {
        match func {
            "take_while" => self.lower_list_take_while(a, b),
            "drop_while" => self.lower_list_drop_while(a, b),
            "reduce" => self.lower_list_reduce(a, b),
            "flat_map" => self.lower_list_flat_map(a, b),
            "window" => self.lower_list_window(a, b),
            "unique_by" => self.lower_list_unique_by(a, b),
            "group_by" => self.lower_list_group_by(a, b),
            "partition" => self.lower_list_partition(a, b),
            _ => self.lower_list_filter_map(a, b),
        }
    }
}
