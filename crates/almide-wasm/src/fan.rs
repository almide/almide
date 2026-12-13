use almide_ir::{CallTarget, IrExpr, IrExprKind};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::*;

#[path = "fan_js_async.rs"]
pub(crate) mod js_async;

#[path = "fan_block.rs"]
mod block;
use block::{FanCarrier, FanVal};

impl Emitter<'_> {
    fn note_fan_ops(&self) {
        for op in [40, 41, 42] {
            self.note_host_op(op);
        }
    }

    pub(crate) fn lower_fan_call(
        &mut self,
        func: &str,
        args: &[IrExpr],
    ) -> Result<Option<Option<Lowered>>, EmitError> {
        let dbg = almide_base::env::flag("ALMIDE_DBG_FAN");
        let out = match (func, args) {
            (f, _) if f.starts_with(crate::fan_par::PAR_PREFIX) => {
                if dbg {
                    eprintln!("[fan-dbg] {f}: instance-parallel offer");
                }
                Some(self.lower_fan_par(f, args)?)
            }
            ("map", [xs, cb]) if body_is_fs_read_text(cb) => {
                if dbg {
                    eprintln!("[fan-dbg] fan.map: prefetch lowering engaged");
                }
                Some(Lowered::owned(self.lower_fan_map_fs_prefetch(xs, cb)?))
            }
            ("any" | "any_map", [xs, cb]) if body_is_fs_read_text(cb) => {
                if dbg {
                    eprintln!("[fan-dbg] fan.{func}: prefetch-any lowering engaged");
                }
                Some(Lowered::owned(self.lower_fan_any_fs_prefetch(xs, cb)?))
            }
            ("map" | "any" | "any_map", [xs, cb]) => {
                if dbg {
                    eprintln!("[fan-dbg] fan.{func}: sequential accumulator");
                }
                let first_ok_wins = func != "map";
                let IrExprKind::Lambda { body: raw_body, .. } = &cb.kind else {
                    return unsup("list-hof-nonlambda");
                };
                let stripped = strip_callback_try(raw_body);
                let closure = if crate::fs_meta::expr_propagates(stripped) {
                    let got = self.lower_arg(cb, None, ArgMode::Borrow)?;
                    let SliceTy::Fn(sig) = got else {
                        return unsup(&format!("fan-{func}-callee:{got:?}"));
                    };
                    let def = self.types.fn_sig_def(sig);
                    let (&[pty], Some(ret)) = (def.params.as_slice(), def.ret) else {
                        return unsup(&format!("fan-{func}-callee-sig"));
                    };
                    let ti = self.work.itype(vec![ValType::I32, pty.val_type()], Some(ret.val_type()));
                    let hcl = self.hold_i32()?;
                    self.f.instructions().local_set(hcl);
                    Some((hcl, ti, pty, ret))
                } else {
                    None
                };
                let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
                let (param, body) = match closure {
                    Some((_, _, pty, _)) => {
                        if pty != elem {
                            return unsup(&format!("fan-{func}-callee-param"));
                        }
                        (self.hold_for(elem)?, None)
                    }
                    None => {
                        let (params, _) = self.hof_lambda(cb, 1)?;
                        (params[0], Some(stripped))
                    }
                };
                let hr = self.hold_i32()?;
                let hacc = self.hold_i32()?;
                let herr = if first_ok_wins { None } else { Some(self.hold_i32()?) };
                {
                    let mut i = self.f.instructions();
                    i.i32_const(0).local_set(hr);
                    if let Some(herr) = herr {
                        i.i32_const(0).call(F_ALLOC).local_set(hacc);
                        i.i32_const(0).local_set(herr);
                    }
                    i.block(BlockType::Empty).loop_(BlockType::Empty);
                }
                let acc_obj = if herr.is_some() { self.witness.as_mut().map(|w| w.temp_born()) } else { None };
                self.hof_elem_into(elem, bh, ch, ih, param);
                self.witness_callback_open(cb, None);
                if closure.is_some() && self.rc_droppable(elem) {
                    if self.elem_is_handle(elem) {
                        self.witness_view_local(param, elem);
                    } else {
                        self.witness_decline("fan:closure-route");
                    }
                }
                let got = match (closure, body) {
                    (Some((hcl, ti, _, ret)), _) => {
                        self.f.instructions().local_get(hcl).local_get(param);
                        self.share_handle_top(elem);
                        if self.rc_droppable(elem) && self.elem_is_handle(elem) {
                            self.witness_walk_share(Some(param), None);
                        }
                        self.f.instructions().local_get(hcl).i32_load(slot_memarg(0));
                        self.f.instructions().call_indirect(0, ti);
                        ret
                    }
                    (None, Some(body)) => self.lower(body, None)?,
                    (None, None) => return unsup(&format!("fan-{func}-shape")),
                };
                let SliceTy::Result(o, er) = got else {
                    return unsup(&format!("fan-{func}-body:{got:?}"));
                };
                let b = self.types.el(o);
                let owned = closure.is_some() || body.is_some_and(|x| self.rc_owned_result(x));
                if !owned {
                    self.rc_inc_top();
                }
                let carrier_dec = self.dec_fn_of(got);
                let wc = self.witness_fan_carrier(owned);
                {
                    let mut i = self.f.instructions();
                    i.local_set(hr);
                    i.local_get(hr).i32_load(slot_memarg(almide_layout::SUM_TAG));
                    match herr {
                        None => {
                            i.i32_eqz().br_if(1);
                            i.local_get(hr).call(carrier_dec);
                            i.i32_const(0).local_set(hr);
                        }
                        Some(herr) => {
                            i.if_(BlockType::Empty);
                            i.local_get(herr).i32_eqz().if_(BlockType::Empty);
                            i.local_get(hr).local_set(herr);
                            i.else_();
                            i.local_get(hr).call(carrier_dec);
                            i.end();
                            i.else_();
                        }
                    }
                }
                if herr.is_some() {
                    self.f.instructions().local_get(hacc).local_get(hr);
                    self.load_ty_slot(b, almide_layout::SUM_FIELD);
                    if b.val_type() == ValType::F64 {
                        self.f.instructions().i64_reinterpret_f64();
                    }
                    let push = match b.slot_size() {
                        8 => F_LIST_PUSH_8,
                        _ => F_LIST_PUSH_4,
                    };
                    self.f.instructions().call(push).local_set(hacc);
                    self.f.instructions().local_get(hr).call(F_DEC_FLAT);
                    let mut i = self.f.instructions();
                    i.end();
                    i.i32_const(0).local_set(hr);
                }
                self.witness_fan_step(wc, first_ok_wins, b);
                self.hof_step(ih);
                self.witness_loop_close();
                {
                    let mut i = self.f.instructions();
                    if let Some(herr) = herr {
                        i.local_get(herr).local_set(hr);
                    }
                    i.local_get(hr).i32_eqz().if_(BlockType::Empty);
                    if first_ok_wins {
                        let msg = self.pool.intern("fan.any: all candidates failed");
                        i.i32_const(16)
                            .call(F_ALLOC)
                            .local_tee(hr)
                            .i32_const(1)
                            .i32_store(slot_memarg(almide_layout::SUM_TAG));
                        i.local_get(hr)
                            .i32_const(msg as i32)
                            .i32_store(slot_memarg(almide_layout::SUM_FIELD));
                    } else {
                        i.i32_const(16)
                            .call(F_ALLOC)
                            .local_tee(hr)
                            .i32_const(0)
                            .i32_store(slot_memarg(almide_layout::SUM_TAG));
                        i.local_get(hr)
                            .local_get(hacc)
                            .i32_store(slot_memarg(almide_layout::SUM_FIELD));
                    }
                }
                if !first_ok_wins {
                    let acc_dec = self.dec_fn_of(SliceTy::List(self.types.intern(b)));
                    self.f.instructions().else_().local_get(hacc).call(acc_dec);
                    if let (Some(o), Some(w)) = (acc_obj, self.witness.as_mut()) {
                        w.branch_open();
                        w.branch_arm();
                        w.temp_ops(o, "m");
                        w.branch_arm();
                        w.temp_ops(o, "d");
                        w.branch_close();
                    }
                }
                {
                    let mut i = self.f.instructions();
                    i.end();
                    i.local_get(hr);
                }
                if herr.is_some() {
                    self.release_i32();
                }
                self.release_i32();
                self.release_i32();
                if closure.is_some() {
                    self.release_for(elem);
                }
                for _ in 0..3 {
                    self.release_i32();
                }
                if closure.is_some() {
                    self.release_i32();
                }
                Some(Lowered::owned(if first_ok_wins {
                    SliceTy::Result(o, er)
                } else {
                    let lb = self.types.intern(SliceTy::List(self.types.intern(b)));
                    SliceTy::Result(lb, er)
                }))
            }
            ("any", [thunks]) => Some(self.lower_fan_any_thunks(thunks)?),
            _ => return Ok(None),
        };
        Ok(Some(out))
    }

    pub(crate) fn lower_fan_block(&mut self, e: &IrExpr, exprs: &[IrExpr]) -> Result<SliceTy, EmitError> {
        let overlap = self.fan_overlap_block(exprs);
        if almide_base::env::flag("ALMIDE_DBG_FAN") {
            eprintln!("[fan-dbg] fan block: {}", if overlap.is_some() { "js-host overlap lowering engaged" } else { "sequential arms" });
        }
        let slots = match &overlap {
            Some(calls) => self.fan_overlap_block_start(calls)?,
            None => Vec::new(),
        };
        let mut abort = if self.fan_err_propagates() { None } else { Some(self.fan_abort_open()?) };
        let mut vals: Vec<FanVal<'_>> = Vec::new();
        let mut carriers: Vec<FanCarrier> = Vec::new();
        for (k, arm) in exprs.iter().enumerate() {
            let got = match &overlap {
                Some(calls) => {
                    self.witness_prefetch_open(arm);
                    self.f.instructions().local_get(slots[k]);
                    self.fan_take(&calls[k])?
                }
                None => self.lower(arm, None)?,
            };
            self.fan_block_arm(got, arm, abort.as_mut(), &mut vals, &mut carriers)?;
        }
        self.fan_block_decide(abort.as_ref(), &carriers, &vals)?;
        let (out, owned_out) = self.fan_block_value(&vals)?;
        if owned_out {
            self.owned_call_marks.mark(e);
        }
        for (_, p, ..) in vals.iter().rev() {
            self.release_val(*p);
        }
        for _ in 0..carriers.len() + slots.len() {
            self.release_i32();
        }
        if let Some(a) = &abort {
            self.fan_abort_release(a);
        }
        Ok(out)
    }

    fn lower_fan_any_fs_prefetch(
        &mut self,
        xs: &IrExpr,
        cb: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        self.note_fan_ops();
        self.witness_prefetch_open(cb);
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        if elem != STR {
            return unsup(&format!("fan-prefetch-any-elem:{elem:?}"));
        }
        let hp = self.hold_i32()?;
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, hp);
        {
            let mut i = self.f.instructions();
            i.i32_const(40);
            i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hp).i32_load(len_memarg());
            i.i32_const(0).local_get(ih);
            i.call(F_FS_CALL).drop();
        }
        self.hof_step(ih);
        let hr = self.hold_i32()?;
        let h64 = self.hold_i64()?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hr);
            i.i32_const(0).local_set(ih);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.witness_loop_open();
        self.hof_elem_into(elem, bh, ch, ih, hp);
        {
            let mut i = self.f.instructions();
            i.i32_const(41);
            i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hp).i32_load(len_memarg());
            i.i32_const(0).local_get(ih);
            i.call(F_FS_CALL).local_set(h64);
            i.local_get(h64);
        }
        let got = self.fs_result_string()?;
        debug_assert!(matches!(got, SliceTy::Result(..)));
        let res_dec = self.dec_fn_of(got);
        {
            let mut i = self.f.instructions();
            i.local_set(hp);
            i.local_get(hp).i32_load(slot_memarg(almide_layout::SUM_TAG));
            i.i32_eqz().if_(BlockType::Empty);
            i.local_get(hp).local_set(hr);
            i.else_();
            i.local_get(hp).call(res_dec);
            i.end();
            i.local_get(hr).i32_const(0).i32_ne().br_if(1);
        }
        self.witness_prefetch_any_step();
        self.hof_step(ih);
        self.witness_loop_close();
        {
            let mut i = self.f.instructions();
            i.local_get(ih).i32_const(1).i32_add().local_set(ih);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(ih).local_get(ch).i32_ge_u().br_if(1);
            i.i32_const(42);
            i.i32_const(0).i32_const(0);
            i.i32_const(0).local_get(ih);
            i.call(F_FS_CALL).drop();
            i.local_get(ih).i32_const(1).i32_add().local_set(ih);
            i.br(0).end().end();
            i.local_get(hr).i32_eqz().if_(BlockType::Empty);
        }
        let msg = self.pool.intern("fan.any: all candidates failed");
        {
            let mut i = self.f.instructions();
            i.i32_const(16)
                .call(F_ALLOC)
                .local_tee(hr)
                .i32_const(1)
                .i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hr)
                .i32_const(msg as i32)
                .i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.end();
            i.local_get(hr);
        }
        for _ in 0..5 {
            self.release_i32();
        }
        self.release_i64();
        let sh = self.types.intern(STR);
        Ok(SliceTy::Result(sh, sh))
    }

    fn lower_fan_map_fs_prefetch(
        &mut self,
        xs: &IrExpr,
        cb: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        self.note_fan_ops();
        self.witness_prefetch_open(cb);
        let (elem, bh, ch, ih) = self.hof_loop_open(xs)?;
        if elem != STR {
            return unsup(&format!("fan-prefetch-elem:{elem:?}"));
        }
        let hp = self.hold_i32()?;
        self.f.instructions().block(BlockType::Empty).loop_(BlockType::Empty);
        self.hof_elem_into(elem, bh, ch, ih, hp);
        {
            let mut i = self.f.instructions();
            i.i32_const(40);
            i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hp).i32_load(len_memarg());
            i.i32_const(0).local_get(ih);
            i.call(F_FS_CALL).drop();
        }
        self.hof_step(ih);
        let hr = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        let h64 = self.hold_i64()?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hr);
            i.i32_const(0).call(F_ALLOC).local_set(hacc);
            i.i32_const(0).local_set(ih);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.witness_loop_open();
        self.hof_elem_into(elem, bh, ch, ih, hp);
        {
            let mut i = self.f.instructions();
            i.i32_const(41);
            i.local_get(hp).i32_const(almide_layout::PAYLOAD as i32).i32_add();
            i.local_get(hp).i32_load(len_memarg());
            i.i32_const(0).local_get(ih);
            i.call(F_FS_CALL).local_set(h64);
            i.local_get(hr).i32_eqz().if_(BlockType::Empty);
            i.local_get(h64);
        }
        let got = self.fs_result_string()?;
        debug_assert!(matches!(got, SliceTy::Result(..)));
        {
            let mut i = self.f.instructions();
            i.local_set(hp);
            i.local_get(hp).i32_load(slot_memarg(almide_layout::SUM_TAG));
            i.if_(BlockType::Empty);
            i.local_get(hp).local_set(hr);
            i.else_();
            i.local_get(hacc).local_get(hp);
            i.i32_load(slot_memarg(almide_layout::SUM_FIELD));
            i.call(F_LIST_PUSH_4).local_set(hacc);
            i.local_get(hp).call(F_DEC_FLAT);
            i.end();
            i.end();
        }
        self.witness_prefetch_map_step();
        self.hof_step(ih);
        self.witness_loop_close();
        let sh = self.types.intern(STR);
        let acc_dec = self.dec_fn_of(SliceTy::List(sh));
        {
            let mut i = self.f.instructions();
            i.local_get(hr).i32_eqz().if_(BlockType::Empty);
            i.i32_const(16)
                .call(F_ALLOC)
                .local_tee(hr)
                .i32_const(0)
                .i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hr)
                .local_get(hacc)
                .i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.else_();
            i.local_get(hacc).call(acc_dec);
            i.end();
            i.local_get(hr);
        }
        for _ in 0..6 {
            self.release_i32();
        }
        self.release_i64();
        let lh = self.types.intern(SliceTy::List(sh));
        Ok(SliceTy::Result(lh, sh))
    }
}

pub(crate) fn strip_callback_try(body: &IrExpr) -> &IrExpr {
    match &body.kind {
        IrExprKind::Try { expr } => expr.as_ref(),
        IrExprKind::ResultOk { expr } => match &expr.kind {
            IrExprKind::Unwrap { expr: inner }
                if matches!(&inner.ty,
                            Ty::Applied(c, _)
                            if matches!(c, TypeConstructorId::Result)) =>
            {
                inner.as_ref()
            }
            _ => body,
        },
        _ => body,
    }
}

pub(crate) fn body_is_fs_read_text(cb: &IrExpr) -> bool {
    let IrExprKind::Lambda { params, body, .. } = &cb.kind else {
        return false;
    };
    let [(param, _)] = params.as_slice() else {
        return false;
    };
    let body = strip_callback_try(body);
    let IrExprKind::Call { target: CallTarget::Module { module, func, .. }, args, .. } =
        &body.kind
    else {
        return false;
    };
    module.as_str() == "fs"
        && func.as_str() == "read_text"
        && matches!(args.as_slice(),
                    [IrExpr { kind: IrExprKind::Var { id }, .. }] if id == param)
}

impl Emitter<'_> {
    fn lower_fan_any_thunks(&mut self, thunks: &IrExpr) -> Result<Lowered, EmitError> {
        let IrExprKind::List { elements } = &thunks.kind else {
            return unsup("fan-any-nonliteral-thunks");
        };
        let hr = self.hold_i32()?;
        self.f.instructions().block(BlockType::Empty);
        let mut result_ty: Option<SliceTy> = None;
        self.witness_inline_arg(thunks);
        let mut sites = 0;
        for (k, arm) in elements.iter().enumerate() {
            let (_p, body) = self.hof_lambda(arm, 0)?;
            let body = strip_callback_try(body);
            let got = self.lower(body, None)?;
            match got {
                SliceTy::Result(..) => {
                    let owned = self.rc_owned_result(body);
                    if !owned {
                        self.rc_inc_top();
                    }
                    let wc = self.witness_fan_carrier(owned);
                    sites += u32::from(self.witness_any_arm(wc));
                    let dec = self.dec_fn_of(got);
                    let mut i = self.f.instructions();
                    i.local_set(hr);
                    i.local_get(hr)
                        .i32_load(slot_memarg(almide_layout::SUM_TAG))
                        .i32_eqz()
                        .br_if(0);
                    i.local_get(hr).call(dec);
                    result_ty.get_or_insert(got);
                }
                pure => {
                    self.witness_any_pure_arm(body, pure, k + 1 == elements.len());
                    let hv = self.hold_val(pure)?;
                    self.f.instructions().local_set(hv);
                    self.f
                        .instructions()
                        .i32_const(16)
                        .call(F_ALLOC)
                        .local_tee(hr)
                        .i32_const(0)
                        .i32_store(slot_memarg(almide_layout::SUM_TAG));
                    self.f.instructions().local_get(hr).local_get(hv);
                    self.store_ty_slot(pure, almide_layout::SUM_FIELD);
                    self.release_val(pure);
                    self.f.instructions().br(0);
                    result_ty
                        .get_or_insert(SliceTy::Result(self.types.intern(pure), {
                            self.types.intern(STR)
                        }));
                }
            }
        }
        {
            let msg = self.pool.intern("fan.any: all candidates failed");
            let mut i = self.f.instructions();
            i.i32_const(16)
                .call(F_ALLOC)
                .local_tee(hr)
                .i32_const(1)
                .i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hr)
                .i32_const(msg as i32)
                .i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.end();
            i.local_get(hr);
        }
        for _ in 0..sites {
            self.witness_branch_close();
        }
        self.release_i32();
        let Some(t) = result_ty else {
            return unsup("fan-any-armless");
        };
        Ok(Lowered::owned(t))
    }
}
