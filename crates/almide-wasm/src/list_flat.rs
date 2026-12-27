use almide_ir::IrExpr;
use wasm_encoder::{BlockType, ValType};
use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    fn try_flat_map_literal_tail(&mut self, body: &IrExpr, hacc: u32) -> Result<Option<ETy>, EmitError> {
        let Some((stmts, elements, bi)) = self.flat_map_literal_tail(body)? else {
            return Ok(None);
        };
        let el = self.types.el(bi);
        for s in stmts {
            self.lower_stmt(s)?;
        }
        for e in elements {
            self.f.instructions().local_get(hacc);
            self.lower_arg(e, Some(el), ArgMode::Borrow)?;
            if el == FLOAT {
                self.f.instructions().i64_reinterpret_f64();
            }
            self.f.instructions().call(F_LIST_PUSH_8).local_set(hacc);
        }
        Ok(Some(bi))
    }

    #[allow(clippy::type_complexity)]
    fn flat_map_literal_tail<'b>(&mut self, body: &'b IrExpr) -> Result<Option<(&'b [almide_ir::IrStmt], &'b [IrExpr], ETy)>, EmitError> {
        let (stmts, tail): (&[almide_ir::IrStmt], &IrExpr) = match &body.kind {
            almide_ir::IrExprKind::Block { stmts, expr: Some(t) } => (stmts, t),
            almide_ir::IrExprKind::List { .. } => (&[], body),
            _ => return Ok(None),
        };
        let almide_ir::IrExprKind::List { elements } = &tail.kind else {
            return Ok(None);
        };
        let SliceTy::List(bi) = self.infer(tail)? else {
            return Ok(None);
        };
        let scalar = matches!(self.types.el(bi), SliceTy::Scalar(Scalar::Int | Scalar::Float));
        Ok(scalar.then_some((stmts, elements.as_slice(), bi)))
    }

    fn push_chunk_slots(&mut self, hacc: u32, hs: u32, stride: i32) -> Result<(), EmitError> {
        let hj = self.hold_i32()?;
        let he = self.hold_i32()?;
        let mut i = self.f.instructions();
        i.local_get(hs).i32_load(len_memarg()).i32_const(stride).i32_div_u().local_set(he);
        i.i32_const(0).local_set(hj);
        i.block(BlockType::Empty).loop_(BlockType::Empty);
        i.local_get(hj).local_get(he).i32_ge_u().br_if(1);
        i.local_get(hacc);
        i.local_get(hs).local_get(hj).i32_const(stride).i32_mul().i32_add();
        if stride == 8 {
            i.i64_load(slot_memarg(0)).call(F_LIST_PUSH_8);
        } else {
            i.i32_load(slot_memarg(0)).call(F_LIST_PUSH_4);
        }
        i.local_set(hacc);
        i.local_get(hj).i32_const(1).i32_add().local_set(hj);
        i.br(0).end().end();
        self.release_i32();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn lower_list_flat_map(&mut self, xs: &IrExpr, cb: &IrExpr) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let parked = self.borrowed_temps.len();
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let take = self.take_site_open((cb, 0), parked, elem, (bh, ih), params[0])?;
        let hs = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        match self.flat_map_literal_tail(body)? {
            Some((_, elements, _)) => {
                let mut i = self.f.instructions();
                i.local_get(ch).i32_const(8 * elements.len() as i32).i32_mul().call(F_ALLOC).local_tee(hacc);
                i.i32_const(0).i32_store(len_memarg());
            }
            None => {
                self.f.instructions().i32_const(0).call(F_ALLOC).local_set(hacc);
            }
        }
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.witness_callback_open(cb, None);
        self.take_site_enter(&take);
        if let Some(bi) = self.try_flat_map_literal_tail(body, hacc)? {
            self.take_site_leave(&take)?;
            self.witness_loop_close();
            self.hof_step(ih);
            self.f.instructions().local_get(hacc);
            for _ in 0..5 + u32::from(take.is_some()) {
                self.release_i32();
            }
            return Ok(Some(Lowered::owned(SliceTy::List(bi))));
        }
        let got = self.lower(body, None)?;
        self.take_site_leave(&take)?;
        let SliceTy::List(bi) = got else {
            return unsup(&format!("flat-map-body:{got:?}"));
        };
        let el = self.types.el(bi);
        if matches!(el, SliceTy::Scalar(Scalar::Int | Scalar::Float)) {
            if !self.rc_owned_result(crate::rc_ownership::rc_tail(body)) {
                self.rc_inc_top();
            }
            self.witness_shared_released(body, got);
            self.f.instructions().local_set(hs);
            self.push_chunk_slots(hacc, hs, 8)?;
            self.f.instructions().local_get(hs).call(F_DEC_FLAT);
        } else {
            let chunk_owned = self.rc_owned_result(crate::rc_ownership::rc_tail(body));
            self.f.instructions().local_set(hs);
            self.emit_inc_elems(hs, el);
            self.push_chunk_slots(hacc, hs, 4)?;
            if chunk_owned {
                let dec = self.dec_fn_of(got);
                self.f.instructions().local_get(hs).call(dec);
            }
            self.witness_owned_released(body, got);
        }
        self.witness_loop_close();
        self.hof_step(ih);
        self.f.instructions().local_get(hacc);
        for _ in 0..5 + u32::from(take.is_some()) {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(bi))))
    }

    pub(crate) fn lower_list_filter_map(&mut self, xs: &IrExpr, cb: &IrExpr) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let parked = self.borrowed_temps.len();
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let take = self.take_site_open((cb, 0), parked, elem, (bh, ih), params[0])?;
        let hr = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        match self.flat_map_literal_tail(body)? {
            Some((_, elements, _)) => {
                let mut i = self.f.instructions();
                i.local_get(ch).i32_const(8 * elements.len() as i32).i32_mul().call(F_ALLOC).local_tee(hacc);
                i.i32_const(0).i32_store(len_memarg());
            }
            None => {
                self.f.instructions().i32_const(0).call(F_ALLOC).local_set(hacc);
                self.fw_empty_site();
            }
        }
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.witness_callback_open(cb, None);
        self.take_site_enter(&take);
        let got = self.lower(body, None)?;
        self.take_site_leave(&take)?;
        let SliceTy::Option(oi) = got else {
            return unsup(&format!("filter-map-body:{got:?}"));
        };
        let b = self.types.el(oi);
        self.f.instructions().local_tee(hr).if_(BlockType::Empty);
        let some_at = self.arm_anchor_here();
        self.f.instructions().local_get(hacc).local_get(hr);
        self.load_ty_slot(b, almide_layout::OPTION_FIELD);
        if b.val_type() == ValType::F64 {
            self.f.instructions().i64_reinterpret_f64();
        }
        let push = match b.slot_size() {
            8 => F_LIST_PUSH_8,
            _ => F_LIST_PUSH_4,
        };
        self.share_handle_top(b);
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(some_at);
        self.witness_payload_share(b);
        let none_at = self.arm_anchor();
        self.witness_branch_arm();
        self.witness_branch_anchor(none_at);
        self.witness_branch_close();
        self.f.instructions().call(push).local_set(hacc).end();
        self.arm_anchor_bind(none_at);
        if self.rc_owned_result(crate::rc_ownership::rc_tail(body)) && self.rc_droppable(got) {
            let dec = self.dec_fn_of(got);
            self.f.instructions().local_get(hr).call(dec);
        }
        self.witness_owned_released(body, got);
        self.witness_loop_close();
        self.hof_step(ih);
        self.f.instructions().local_get(hacc);
        for _ in 0..5 + u32::from(take.is_some()) {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::List(self.types.intern(b)))))
    }

    pub(crate) fn lower_list_partition(&mut self, xs: &IrExpr, cb: &IrExpr) -> ArmResult {
        let (params, body) = self.hof_lambda(cb, 1)?;
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        let stride = elem.slot_size() as i32;
        let hy = self.hold_i32()?;
        let hn = self.hold_i32()?;
        let hwy = self.hold_i32()?;
        let hwn = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_get(ch).i32_const(stride).i32_mul().call(F_ALLOC).local_set(hy);
            i.local_get(ch).i32_const(stride).i32_mul().call(F_ALLOC).local_set(hn);
            i.i32_const(0).local_set(hwy);
            i.i32_const(0).local_set(hwn);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.lower_inlined_predicate(cb, body)?;
        self.f.instructions().if_(BlockType::Empty);
        for (side, w) in [(hy, hwy), (hn, hwn)] {
            self.f
                .instructions()
                .local_get(side)
                .local_get(w)
                .i32_const(stride)
                .i32_mul()
                .i32_add()
                .local_get(params[0]);
            self.store_ty_slot(elem, 0);
            self.f.instructions().local_get(w).i32_const(1).i32_add().local_set(w);
            if side == hy {
                self.f.instructions().else_();
            }
        }
        self.f.instructions().end();
        self.hof_step(ih);
        for (side, w) in [(hy, hwy), (hn, hwn)] {
            self.f
                .instructions()
                .local_get(side)
                .local_get(w)
                .i32_const(stride)
                .i32_mul()
                .i32_store(len_memarg());
            self.emit_inc_elems(side, elem);
        }
        let el = self.types.intern(elem);
        let ti = self.types.tuple(vec![SliceTy::List(el), SliceTy::List(el)]);
        let def = self.types.tuple_def(ti);
        let (off_y, off_n, size) = (def.fields[0].1, def.fields[1].1, def.size);
        {
            let hr = self.tmp_i32_local;
            let mut i = self.f.instructions();
            i.i32_const(size as i32).call(F_ALLOC).local_set(hr);
            i.local_get(hr).local_get(hy).i32_store(slot_memarg(off_y));
            i.local_get(hr).local_get(hn).i32_store(slot_memarg(off_n));
            i.local_get(hr);
        }
        for _ in 0..7 {
            self.release_i32();
        }
        Ok(Some(Lowered::owned(SliceTy::Tuple(ti))))
    }
}
