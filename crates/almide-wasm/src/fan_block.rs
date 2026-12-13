use almide_ir::IrExpr;
use wasm_encoder::BlockType;

use crate::emitter::Emitter;
use crate::*;

pub(crate) type FanVal<'a> = (u32, SliceTy, bool, &'a IrExpr, bool);

pub(crate) struct FanAbort {
    msg: u32,
    first: Option<u32>,
    typed: Vec<(i32, u32, SliceTy, Option<Ty>)>,
}

pub(crate) struct FanCarrier {
    hold: u32,
    ty: SliceTy,
    owned: bool,
    obj: Option<u32>,
    hv: u32,
    p: SliceTy,
    conv: Option<(SliceTy, Option<Ty>)>,
}

impl Emitter<'_> {
    pub(crate) fn fan_err_propagates(&self) -> bool {
        self.fan_frame_err().is_some()
    }

    fn fan_frame_err(&self) -> Option<SliceTy> {
        match self.fn_ret {
            Some(SliceTy::Result(_, fe)) if !self.in_main => Some(self.types.el(fe)),
            _ => None,
        }
    }

    pub(crate) fn fan_keep_carrier(
        &mut self,
        ty: SliceTy,
        owned: bool,
        (hv, p): (u32, SliceTy),
        conv: Option<(SliceTy, Option<Ty>)>,
    ) -> Result<FanCarrier, EmitError> {
        let hold = self.hold_i32()?;
        self.f.instructions().local_set(hold);
        let obj = if owned { self.witness.as_mut().map(|w| w.temp_born()) } else { None };
        Ok(FanCarrier { hold, ty, owned, obj, hv, p, conv })
    }

    pub(crate) fn fan_return_first_err(&mut self, carriers: &[FanCarrier], pures: &[(u32, SliceTy)]) -> Result<(), EmitError> {
        for k in 0..carriers.len() {
            self.fan_err_site(carriers, k, pures)?;
        }
        Ok(())
    }

    fn fan_err_site(&mut self, carriers: &[FanCarrier], k: usize, pures: &[(u32, SliceTy)]) -> Result<(), EmitError> {
        let c = &carriers[k];
        self.f
            .instructions()
            .local_get(c.hold)
            .i32_load(slot_memarg(almide_layout::SUM_TAG))
            .if_(BlockType::Empty);
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        for o in carriers.iter().enumerate().filter(|&(j, o)| j != k && o.owned).map(|(_, o)| o) {
            let dec = self.dec_fn_of(o.ty);
            self.f.instructions().local_get(o.hold).call(dec);
            self.fan_witness_ops(o.obj, "d");
        }
        for &(h, t) in pures {
            let dec = self.dec_fn_of(t);
            self.f.instructions().local_get(h).call(dec);
            self.witness_discard();
        }
        if let Some((ert, err_ir)) = &c.conv {
            self.fan_err_site_converted(c, *ert, err_ir.as_ref())?;
            self.witness_branch_arm();
            self.witness_branch_close();
            return Ok(());
        }
        if !c.owned {
            self.f.instructions().local_get(c.hold).call(F_INC);
            if let Some(w) = self.witness.as_mut() {
                w.view_share_move();
            }
        }
        if let Some(w) = self.witness.as_mut() {
            w.arm_err_exit();
        }
        let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
        self.emit_exit(&plan);
        self.f.instructions().local_get(c.hold).return_();
        self.fan_witness_ops(c.obj, "m");
        if let Some(w) = self.witness.as_mut() {
            w.frame_replaced();
        }
        self.f.instructions().end();
        let through_at = self.arm_anchor_here();
        self.witness_branch_arm();
        self.witness_branch_anchor(through_at);
        self.witness_branch_close();
        Ok(())
    }

    fn fan_err_site_converted(&mut self, c: &FanCarrier, ert: SliceTy, err_ir: Option<&Ty>) -> Result<(), EmitError> {
        let hold = c.hold;
        self.emit_abort_message(ert, err_ir, |s| {
            s.f.instructions().local_get(hold);
            s.load_ty_slot(ert, almide_layout::SUM_FIELD);
        })?;
        let blk = self.hold_i32()?;
        self.f
            .instructions()
            .local_set(self.tmp_i32_local)
            .i32_const(16)
            .call(F_ALLOC)
            .local_tee(blk)
            .i32_const(1)
            .i32_store(slot_memarg(almide_layout::SUM_TAG))
            .local_get(blk)
            .local_get(self.tmp_i32_local)
            .i32_store(slot_memarg(almide_layout::SUM_FIELD));
        if c.owned {
            let dec = self.dec_fn_of(c.ty);
            self.f.instructions().local_get(hold).call(dec);
        }
        if let Some(w) = self.witness.as_mut() {
            w.temp_move();
        }
        self.fan_witness_ops(c.obj, "d");
        if let Some(w) = self.witness.as_mut() {
            w.arm_err_exit();
        }
        let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
        self.emit_exit(&plan);
        self.f.instructions().local_get(blk).return_();
        if let Some(w) = self.witness.as_mut() {
            w.temp_move();
            w.frame_replaced();
        }
        self.f.instructions().end();
        self.release_i32();
        Ok(())
    }

    pub(crate) fn fan_carrier_payload(&mut self, c: &FanCarrier) {
        self.f.instructions().local_get(c.hold);
        self.load_ty_slot(c.p, almide_layout::SUM_FIELD);
        self.f.instructions().local_set(c.hv);
        if c.owned {
            self.f.instructions().local_get(c.hold).call(F_DEC_FLAT);
            self.fan_witness_ops(c.obj, "d");
        }
    }

    fn fan_witness_ops(&mut self, obj: Option<u32>, ops: &str) {
        if let (Some(o), Some(w)) = (obj, self.witness.as_mut()) {
            w.temp_ops(o, ops);
        }
    }
}

impl Emitter<'_> {
    pub(crate) fn fan_block_arm<'a>(
        &mut self,
        got: SliceTy,
        arm: &'a IrExpr,
        abort: Option<&mut FanAbort>,
        vals: &mut Vec<FanVal<'a>>,
        carriers: &mut Vec<FanCarrier>,
    ) -> Result<(), EmitError> {
        let owned = self.rc_owned_result(arm);
        let SliceTy::Result(o, er) = got else {
            let hv = self.hold_val(got)?;
            self.f.instructions().local_set(hv);
            vals.push((hv, got, owned, arm, false));
            return Ok(());
        };
        let ert = self.types.el(er);
        let frame_err = self.fan_frame_err();
        let conv = (abort.is_none() && Some(ert) != frame_err && frame_err == Some(STR))
            .then(|| (ert, crate::display::ir_arg(Some(&arm.ty), 1).cloned()));
        if abort.is_none() && Some(ert) != frame_err && conv.is_none() {
            return unsup("fan-block-err-ty");
        }
        let p = self.types.el(o);
        let hv = self.hold_val(p)?;
        match abort {
            Some(a) => {
                let err_ir = crate::display::ir_arg(Some(&arm.ty), 1).cloned();
                self.fan_arm_first_err(a, hv, p, owned, (ert, err_ir))?
            }
            None => carriers.push(self.fan_keep_carrier(got, owned, (hv, p), conv)?),
        }
        vals.push((hv, p, owned, arm, true));
        Ok(())
    }

    pub(crate) fn fan_abort_open(&mut self) -> Result<FanAbort, EmitError> {
        let msg = self.hold_i32()?;
        self.f.instructions().i32_const(0).local_set(msg);
        Ok(FanAbort { msg, first: None, typed: Vec::new() })
    }

    pub(crate) fn fan_abort_release(&mut self, a: &FanAbort) {
        for &(_, _, t, _) in &a.typed {
            self.release_val(t);
        }
        if a.first.is_some() {
            self.release_i32();
        }
        self.release_i32();
    }

    pub(crate) fn fan_block_decide(
        &mut self,
        abort: Option<&FanAbort>,
        carriers: &[FanCarrier],
        vals: &[FanVal<'_>],
    ) -> Result<(), EmitError> {
        if let Some(a) = abort {
            self.f.instructions().local_get(a.msg).if_(BlockType::Empty);
            self.f.instructions().local_get(a.msg);
            self.emit_error_frame_abort();
            self.f.instructions().end();
            self.witness_abort_site();
            if let Some(first) = a.first {
                for (id, hp, ert, err_ir) in &a.typed {
                    self.fan_typed_abort_site(first, *id, *hp, *ert, err_ir.as_ref())?;
                }
            }
            return Ok(());
        }
        let pures: Vec<(u32, SliceTy)> = vals
            .iter()
            .filter(|&&(_, p, owned, _, carrier)| !carrier && owned && self.rc_droppable(p))
            .map(|&(hv, p, ..)| (hv, p))
            .collect();
        self.fan_return_first_err(carriers, &pures)?;
        for c in carriers {
            self.fan_carrier_payload(c);
        }
        Ok(())
    }

    fn fan_typed_abort_site(&mut self, first: u32, id: i32, hp: u32, ert: SliceTy, err_ir: Option<&Ty>) -> Result<(), EmitError> {
        self.f.instructions().local_get(first).i32_const(id).i32_eq().if_(BlockType::Empty);
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        let fresh = self.emit_abort_message(ert, err_ir, |s| {
            s.f.instructions().local_get(hp);
        })?;
        self.witness_abort_built(fresh);
        self.abort_frame();
        self.f.instructions().end();
        let through_at = self.arm_anchor_here();
        self.witness_branch_arm();
        self.witness_branch_anchor(through_at);
        self.witness_branch_close();
        Ok(())
    }

    fn fan_arm_first_err(
        &mut self,
        a: &mut FanAbort,
        hv: u32,
        p: SliceTy,
        owned: bool,
        (ert, err_ir): (SliceTy, Option<Ty>),
    ) -> Result<(), EmitError> {
        self.witness_fan_block_arm(true, owned);
        let typed = if ert == STR {
            None
        } else {
            let first = match a.first {
                Some(f) => f,
                None => {
                    let f = self.hold_i32()?;
                    self.f.instructions().i32_const(0).local_set(f);
                    a.first = Some(f);
                    f
                }
            };
            let hp = self.hold_val(ert)?;
            let id = a.typed.len() as i32 + 1;
            a.typed.push((id, hp, ert, err_ir));
            Some((first, id, hp))
        };
        let ha = self.hold_i32()?;
        {
            let mut i = self.f.instructions();
            i.local_set(ha);
            i.local_get(ha).i32_load(slot_memarg(almide_layout::SUM_TAG)).i32_const(0).i32_ne();
            i.local_get(a.msg).i32_eqz();
            i.i32_and();
            if let Some(first) = a.first {
                i.local_get(first).i32_eqz().i32_and();
            }
            i.if_(BlockType::Empty);
            i.local_get(ha);
        }
        self.load_ty_slot(ert, almide_layout::SUM_FIELD);
        match typed {
            None => {
                self.f.instructions().local_set(a.msg).end();
            }
            Some((first, id, hp)) => {
                self.f.instructions().local_set(hp).i32_const(id).local_set(first).end();
            }
        }
        self.f.instructions().local_get(ha);
        self.load_ty_slot(p, almide_layout::SUM_FIELD);
        self.f.instructions().local_set(hv);
        if owned {
            self.f.instructions().local_get(ha).call(F_DEC_FLAT);
        }
        self.release_i32();
        Ok(())
    }

    pub(crate) fn fan_block_value(&mut self, vals: &[FanVal<'_>]) -> Result<(SliceTy, bool), EmitError> {
        if let [(hv, p, owned, _, _)] = vals {
            self.f.instructions().local_get(*hv);
            return Ok((*p, *owned));
        }
        let tys: Vec<SliceTy> = vals.iter().map(|(_, p, ..)| *p).collect();
        let ti = self.types.tuple(tys);
        let def = self.types.tuple_def(ti);
        let hb = self.hold_i32()?;
        self.f.instructions().i32_const(def.size as i32).call(F_ALLOC).local_set(hb);
        for ((hv, p, owned, arm, carrier), (fty, off)) in vals.iter().zip(def.fields.clone()) {
            debug_assert_eq!(*p, fty);
            self.f.instructions().local_get(hb).local_get(*hv);
            if !owned {
                self.share_handle_top(*p);
            }
            self.witness_fan_block_slot(arm, *carrier, *p, *owned);
            self.store_ty_slot(*p, off);
        }
        self.f.instructions().local_get(hb);
        self.release_i32();
        Ok((SliceTy::Tuple(ti), true))
    }
}
