use almide_ir::{CallTarget, IrExpr, IrExprKind};
use wasm_encoder::{BlockType, ValType};

use crate::emitter::Emitter;
use crate::work::Helper;
use crate::host_exports::FAN_MODULE;
use crate::*;

pub(crate) fn returns_promise(f: &almide_ir::IrFunction) -> bool {
    f.extern_attrs.iter().any(|a| a.target.as_str() == "wasm" && a.returns_promise)
}

pub(crate) struct HookCall<'a> {
    hook: usize,
    args: &'a [IrExpr],
    wrap_ok: bool,
}

fn overlap_enabled() -> bool {
    crate::host_exports::js_host() && !almide_base::env::flag("ALMIDE_FAN_SEQUENTIAL")
}

fn computed(a: &IrExpr) -> bool {
    matches!(
        a.kind,
        IrExprKind::Var { .. }
            | IrExprKind::LitInt { .. }
            | IrExprKind::LitFloat { .. }
            | IrExprKind::LitStr { .. }
            | IrExprKind::LitBool { .. }
    )
}

pub(crate) fn declared_protocol(
    table: &FnTable,
    work: &FnWork,
    hook_effect: &dyn Fn(usize) -> bool,
) -> Vec<crate::imports::Declared> {
    let base = work.helper_base.get();
    let hook_name = |hook: usize| table.infos[hook].import.as_ref().map_or(String::new(), |(_, n)| n.clone());
    let helpers = work.helpers.borrow();
    let any_effect = helpers.iter().any(|h| matches!(h, Helper::FanStart { hook, .. } if hook_effect(*hook as usize)));
    helpers
        .iter()
        .enumerate()
        .filter_map(|(pos, h)| {
            let (name, effect) = match h {
                Helper::FanStart { hook, .. } => (format!("start:{}", hook_name(*hook as usize)), hook_effect(*hook as usize)),
                Helper::FanWait => ("wait".to_string(), any_effect),
                Helper::FanTake { hook, .. } => (format!("take:{}", hook_name(*hook as usize)), hook_effect(*hook as usize)),
                _ => return None,
            };
            Some(crate::imports::Declared { index: base + pos as u32, module: FAN_MODULE.to_string(), name, narrow: Vec::new(), effect })
        })
        .collect()
}

pub(crate) fn helper_params(h: &Helper) -> Option<Vec<ValType>> {
    match h {
        Helper::FanStart { params, .. } => Some(params.clone()),
        Helper::FanWait => Some(Vec::new()),
        Helper::FanTake { .. } => Some(vec![ValType::I32]),
        _ => None,
    }
}

pub(crate) fn helper_result(h: &Helper) -> Option<Option<ValType>> {
    match h {
        Helper::FanStart { .. } => Some(Some(ValType::I32)),
        Helper::FanWait => Some(None),
        Helper::FanTake { ret, .. } => Some(*ret),
        _ => None,
    }
}

pub(crate) fn helper_body(h: &Helper) -> Option<wasm_encoder::Function> {
    if !matches!(h, Helper::FanStart { .. } | Helper::FanWait | Helper::FanTake { .. }) {
        return None;
    }
    let mut f = wasm_encoder::Function::new([]);
    f.instructions().unreachable().end();
    Some(f)
}

impl Emitter<'_> {
    pub(crate) fn lower_fan_module_call(&mut self, func: &str, args: &[IrExpr]) -> Result<Option<Option<Lowered>>, EmitError> {
        match self.lower_fan_overlap_call(func, args)? {
            Some(t) => Ok(Some(Some(Lowered::owned(t)))),
            None => self.lower_fan_call(func, args),
        }
    }

    fn lower_fan_overlap_call(&mut self, func: &str, args: &[IrExpr]) -> Result<Option<SliceTy>, EmitError> {
        let ("map" | "any" | "any_map", [xs, cb]) = (func, args) else { return Ok(None) };
        let Some(call) = self.fan_overlap_elem(cb) else { return Ok(None) };
        if almide_base::env::flag("ALMIDE_DBG_FAN") {
            eprintln!("[fan-dbg] fan.{func}: js-host overlap lowering engaged");
        }
        let t = if func == "map" { self.lower_fan_map_overlap(xs, cb, &call)? } else { self.lower_fan_any_overlap(xs, cb, &call)? };
        Ok(Some(t))
    }

    fn async_hook(&self, target: &CallTarget) -> Option<usize> {
        let i = match target {
            CallTarget::Named { name } => self.resolve_named_fn(name.as_str())?,
            CallTarget::Module { module, func, .. } => *self.table.by_name.get(&format!("{module}.{func}"))?,
            _ => return None,
        };
        let info = &self.table.infos[i];
        let promise = info.import.as_ref().is_some_and(|(m, n)| crate::host_exports::is_async_import(m, n));
        (promise && info.refuse.is_none()).then_some(i)
    }

    fn hook_call<'a>(&self, e: &'a IrExpr) -> Option<HookCall<'a>> {
        let IrExprKind::Call { target, args, .. } = &e.kind else { return None };
        let hook = self.async_hook(target)?;
        let info = &self.table.infos[hook];
        if !args.iter().all(computed) || args.len() != info.params.len() {
            return None;
        }
        let payload = match info.ret? {
            SliceTy::Result(o, er) if self.types.el(er) == STR => self.types.el(o),
            t => t,
        };
        matches!(payload, SliceTy::Scalar(_)).then_some(HookCall { hook, args, wrap_ok: false })
    }

    pub(crate) fn fan_overlap_elem<'a>(&self, cb: &'a IrExpr) -> Option<HookCall<'a>> {
        if !overlap_enabled() {
            return None;
        }
        let IrExprKind::Lambda { params, body, .. } = &cb.kind else { return None };
        if params.len() != 1 {
            return None;
        }
        let body = crate::fan::strip_callback_try(body);
        match &body.kind {
            IrExprKind::ResultOk { expr } => {
                let call = self.hook_call(expr)?;
                let ret = self.table.infos[call.hook].ret;
                matches!(ret, Some(SliceTy::Scalar(_))).then_some(HookCall { wrap_ok: true, ..call })
            }
            _ => {
                let call = self.hook_call(body)?;
                matches!(self.table.infos[call.hook].ret, Some(SliceTy::Result(..))).then_some(call)
            }
        }
    }

    pub(crate) fn fan_overlap_block<'a>(&self, arms: &'a [IrExpr]) -> Option<Vec<HookCall<'a>>> {
        if !overlap_enabled() || arms.is_empty() {
            return None;
        }
        arms.iter().map(|a| self.hook_call(a)).collect()
    }

    fn fan_start(&mut self, call: &HookCall<'_>) -> Result<(), EmitError> {
        let params = self.table.infos[call.hook].params.clone();
        let helper = self.work.helper(Helper::FanStart {
            hook: call.hook as u32,
            params: params.iter().map(|t| t.val_type()).collect(),
        });
        self.arm_scope(|em| {
            for (a, want) in call.args.iter().zip(&params) {
                em.lower_arg(a, Some(*want), ArgMode::Borrow)?;
            }
            em.f.instructions().call(helper);
            Ok(())
        })
    }

    fn fan_wait(&mut self) {
        let helper = self.work.helper(Helper::FanWait);
        self.f.instructions().call(helper);
    }

    pub(crate) fn fan_take(&mut self, call: &HookCall<'_>) -> Result<SliceTy, EmitError> {
        let Some(ret) = self.table.infos[call.hook].ret else {
            return unsup("fan-overlap-unit");
        };
        let helper = self.work.helper(Helper::FanTake { hook: call.hook as u32, ret: Some(ret.val_type()) });
        self.f.instructions().call(helper);
        Ok(ret)
    }

    pub(crate) fn fan_overlap_block_start(&mut self, calls: &[HookCall<'_>]) -> Result<Vec<u32>, EmitError> {
        let mut slots = Vec::new();
        for call in calls {
            let h = self.hold_i32()?;
            self.fan_start(call)?;
            self.f.instructions().local_set(h);
            slots.push(h);
        }
        self.fan_wait();
        Ok(slots)
    }

    fn elem_types(&mut self, call: &HookCall<'_>) -> Result<(SliceTy, SliceTy), EmitError> {
        match self.table.infos[call.hook].ret {
            Some(r @ SliceTy::Result(o, _)) if !call.wrap_ok => Ok((self.types.el(o), r)),
            Some(b @ SliceTy::Scalar(_)) if call.wrap_ok => {
                let r = SliceTy::Result(self.types.intern(b), self.types.intern(STR));
                Ok((b, r))
            }
            other => unsup(&format!("fan-overlap-ret:{other:?}")),
        }
    }

    fn fan_overlap_phase_a(&mut self, call: &HookCall<'_>, cb: &IrExpr, (elem, bh, ch, ih): (SliceTy, u32, u32, u32)) -> Result<u32, EmitError> {
        let (params, _) = self.hof_lambda(cb, 1)?;
        let hs = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_get(ch).i32_const(4).i32_mul().call(F_ALLOC).local_set(hs);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.hof_elem_into(elem, bh, ch, ih, params[0]);
        self.f.instructions().local_get(hs).local_get(ih).i32_const(4).i32_mul().i32_add();
        self.fan_start(call)?;
        self.f.instructions().i32_store(slot_memarg(0));
        self.hof_step(ih);
        self.fan_wait();
        self.f.instructions().i32_const(0).local_set(ih);
        Ok(hs)
    }

    fn fan_overlap_take_at(&mut self, call: &HookCall<'_>, hs: u32, ch: u32, ih: u32) -> Result<SliceTy, EmitError> {
        {
            let mut i = self.f.instructions();
            i.local_get(ih).local_get(ch).i32_ge_u().br_if(1);
            i.local_get(hs).local_get(ih).i32_const(4).i32_mul().i32_add();
            i.i32_load(slot_memarg(0));
        }
        self.fan_take(call)
    }

    fn fan_overlap_push(&mut self, hacc: u32, hv: u32, b: SliceTy) {
        let mut i = self.f.instructions();
        i.local_get(hacc).local_get(hv);
        if b.val_type() == ValType::F64 {
            i.i64_reinterpret_f64();
        }
        let push = if b.slot_size() == 8 { F_LIST_PUSH_8 } else { F_LIST_PUSH_4 };
        i.call(push).local_set(hacc);
    }

    pub(crate) fn lower_fan_map_overlap(&mut self, xs: &IrExpr, cb: &IrExpr, call: &HookCall<'_>) -> Result<SliceTy, EmitError> {
        self.witness_prefetch_open(cb);
        let (b, _) = self.elem_types(call)?;
        let lp = self.hof_loop_open(xs)?;
        let (_, _, ch, ih) = lp;
        let hs = self.fan_overlap_phase_a(call, cb, lp)?;
        let slots_obj = self.witness.as_mut().map(|w| w.temp_born());
        let hr = self.hold_i32()?;
        let hacc = self.hold_i32()?;
        let hv = self.hold_val(b)?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hr);
            i.i32_const(0).call(F_ALLOC).local_set(hacc);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        let acc_obj = self.witness.as_mut().map(|w| w.temp_born());
        self.witness_loop_open();
        self.fan_overlap_take_at(call, hs, ch, ih)?;
        if call.wrap_ok {
            self.f.instructions().local_set(hv);
            self.fan_overlap_push(hacc, hv, b);
            self.witness_overlap_moved(b);
        } else {
            let hp = self.hold_i32()?;
            {
                let mut i = self.f.instructions();
                i.local_set(hp);
                i.local_get(hp).i32_load(slot_memarg(almide_layout::SUM_TAG));
                i.if_(BlockType::Empty);
                i.local_get(hp).local_set(hr);
                i.br(2);
                i.end();
                i.local_get(hp);
            }
            let c = self.witness_overlap_carrier();
            self.load_ty_slot(b, almide_layout::SUM_FIELD);
            self.f.instructions().local_set(hv);
            self.fan_overlap_push(hacc, hv, b);
            self.f.instructions().local_get(hp).call(F_DEC_FLAT);
            self.witness_overlap_moved(b);
            self.witness_temp_ops(c, "d");
            self.release_i32();
        }
        self.hof_step(ih);
        self.witness_loop_close();
        let acc_dec = self.dec_fn_of(SliceTy::List(self.types.intern(b)));
        {
            let mut i = self.f.instructions();
            i.local_get(hs).call(F_DEC_FLAT);
            i.local_get(hr).i32_eqz().if_(BlockType::Empty);
            i.i32_const(16).call(F_ALLOC).local_tee(hr).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hr).local_get(hacc).i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.else_();
            i.local_get(hacc).call(acc_dec);
            i.end();
            i.local_get(hr);
        }
        self.witness_temp_ops(slots_obj, "d");
        if let (Some(o), Some(w)) = (acc_obj, self.witness.as_mut()) {
            w.branch_open();
            w.branch_arm();
            w.temp_ops(o, "m");
            w.branch_arm();
            w.temp_ops(o, "d");
            w.branch_close();
        }
        self.release_val(b);
        for _ in 0..6 {
            self.release_i32();
        }
        let lb = self.types.intern(SliceTy::List(self.types.intern(b)));
        Ok(SliceTy::Result(lb, self.types.intern(STR)))
    }

    pub(crate) fn lower_fan_any_overlap(&mut self, xs: &IrExpr, cb: &IrExpr, call: &HookCall<'_>) -> Result<SliceTy, EmitError> {
        self.witness_prefetch_open(cb);
        let (b, res) = self.elem_types(call)?;
        let lp = self.hof_loop_open(xs)?;
        let (_, _, ch, ih) = lp;
        let hs = self.fan_overlap_phase_a(call, cb, lp)?;
        let slots_obj = self.witness.as_mut().map(|w| w.temp_born());
        let hr = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.i32_const(0).local_set(hr);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
        }
        self.witness_loop_open();
        self.fan_overlap_take_at(call, hs, ch, ih)?;
        if call.wrap_ok {
            let hv = self.hold_val(b)?;
            self.f.instructions().local_set(hv);
            self.f.instructions().i32_const(16).call(F_ALLOC).local_tee(hr).i32_const(0).i32_store(slot_memarg(almide_layout::SUM_TAG));
            self.f.instructions().local_get(hr).local_get(hv);
            self.store_ty_slot(b, almide_layout::SUM_FIELD);
            self.witness_overlap_moved(b);
            self.f.instructions().br(1);
            self.witness_loop_jump();
            self.release_val(b);
        } else {
            let res_dec = self.dec_fn_of(res);
            let hp = self.hold_i32()?;
            {
                let mut i = self.f.instructions();
                i.local_set(hp);
                i.local_get(hp).i32_load(slot_memarg(almide_layout::SUM_TAG)).i32_eqz();
                i.if_(BlockType::Empty);
                i.local_get(hp).local_set(hr).br(2);
                i.end();
                i.local_get(hp).call(res_dec);
            }
            let c = self.witness_overlap_carrier();
            self.witness_temp_ops(c, "d");
            self.release_i32();
        }
        self.hof_step(ih);
        self.witness_loop_close();
        let msg = self.pool.intern("fan.any: all candidates failed");
        {
            let mut i = self.f.instructions();
            i.local_get(hs).call(F_DEC_FLAT);
            i.local_get(hr).i32_eqz().if_(BlockType::Empty);
            i.i32_const(16).call(F_ALLOC).local_tee(hr).i32_const(1).i32_store(slot_memarg(almide_layout::SUM_TAG));
            i.local_get(hr).i32_const(msg as i32).i32_store(slot_memarg(almide_layout::SUM_FIELD));
            i.end();
            i.local_get(hr);
        }
        self.witness_temp_ops(slots_obj, "d");
        for _ in 0..5 {
            self.release_i32();
        }
        Ok(res)
    }

    fn witness_overlap_carrier(&mut self) -> Option<u32> {
        let w = self.witness.as_mut()?;
        let c = w.temp_born();
        w.branch_open();
        w.branch_arm();
        w.temp_ops(c, "m");
        w.loop_jump();
        w.branch_arm();
        w.branch_close();
        Some(c)
    }

    fn witness_overlap_moved(&mut self, b: SliceTy) {
        if self.rc_droppable(b)
            && let Some(w) = self.witness.as_mut()
        {
            w.temp_move();
        }
    }

    fn witness_temp_ops(&mut self, o: Option<u32>, ops: &str) {
        if let (Some(o), Some(w)) = (o, self.witness.as_mut()) {
            w.temp_ops(o, ops);
        }
    }
}
