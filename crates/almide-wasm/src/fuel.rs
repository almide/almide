pub(crate) use almide_ir::meter_plan::{meter_plan, program_has_regions};

use crate::emitter::Emitter;
use crate::*;
use wasm_encoder::BlockType;

const NS_PER_MS: i64 = 1_000_000;

#[derive(Clone, Copy)]
pub(crate) enum RegionRepair {
    Budget { saved: u32, depth: u32 },
    Deadline { saved: u32 },
    RaceArm { saved: u32 },
}

impl Emitter<'_> {
    pub(crate) fn lower_budget_prim(
        &mut self,
        symbol: &str,
        args: &[almide_ir::IrExpr],
    ) -> Result<Option<SliceTy>, EmitError> {
        const CM1: i64 = almide_types::time_units::CM1_NS_PER_CHARGE;
        match (symbol, args) {
            ("almide_rt_prim_budget_enter", [ns]) => {
                self.lower(ns, Some(INT))?;
                let hu = self.hold_i64()?;
                let hs = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.i64_const(CM1).i64_div_s().local_set(hu);
                i.global_get(G_DET_FUEL).local_set(hs);
                i.local_get(hu).global_set(G_DET_ENTRY);
                i.local_get(hu).local_get(hs).i64_lt_s().if_(BlockType::Empty);
                i.local_get(hu).global_set(G_DET_FUEL);
                i.end();
                i.global_get(G_DET_DEPTH).i32_const(1).i32_add().global_set(G_DET_DEPTH);
                i.local_get(hs);
                let _ = i;
                self.release_i64();
                self.release_i64();
                Ok(Some(INT))
            }
            ("almide_rt_prim_budget_exit", [saved]) => {
                self.lower(saved, Some(INT))?;
                let hs = self.hold_i64()?;
                let hc = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_set(hs);
                i.global_get(G_DET_FUEL).i64_const(0).i64_lt_s().i64_extend_i32_u();
                i.global_set(G_DET_VERDICT);
                i.global_get(G_DET_ENTRY).global_get(G_DET_FUEL).i64_sub().local_set(hc);
                i.local_get(hc).global_set(G_DET_SPEND);
                i.local_get(hs).local_get(hc).i64_sub().global_set(G_DET_FUEL);
                i.global_get(G_DET_DEPTH).i32_const(0).i32_gt_s().if_(BlockType::Empty);
                i.global_get(G_DET_DEPTH).i32_const(1).i32_sub().global_set(G_DET_DEPTH);
                i.end();
                i.i64_const(0);
                let _ = i;
                self.release_i64();
                self.release_i64();
                Ok(Some(INT))
            }
            (race, _) if race.starts_with(&almide_ir::runtime_use::race_prim("")) => self.lower_race_prim(race, args),
            ("almide_rt_prim_timeout_enter", [ns]) => {
                self.lower(ns, Some(INT))?;
                let hn = self.hold_i64()?;
                let hd = self.hold_i64()?;
                let mut i = self.f.instructions();
                i.local_set(hn);
                i.global_get(G_T_DEADLINE).local_set(hd);
                let _ = i;
                if crate::fuel::omega_replay() >= 0 {
                    self.f.instructions().i64_const(0);
                } else {
                    self.fs_call_0(crate::fs_meta::OP_METER_CLOCK)?;
                }
                let mut i = self.f.instructions();
                i.local_get(hn).i64_add().local_set(hn);
                i.local_get(hn).global_get(G_T_DEADLINE).i64_lt_s().if_(BlockType::Empty);
                i.local_get(hn).global_set(G_T_DEADLINE);
                i.end();
                i.local_get(hd);
                let _ = i;
                self.release_i64();
                self.release_i64();
                Ok(Some(INT))
            }
            ("almide_rt_prim_timeout_exit", [saved]) => {
                self.lower(saved, Some(INT))?;
                let hs = self.hold_i64()?;
                self.f.instructions().local_set(hs);
                self.close_deadline(hs);
                self.f.instructions().i64_const(0);
                self.release_i64();
                Ok(Some(INT))
            }
            ("almide_rt_prim_timeout_hit", []) => {
                self.f.instructions().global_get(G_T_VERDICT);
                Ok(Some(INT))
            }
            ("almide_rt_prim_budget_exhausted", []) => {
                self.f.instructions().global_get(G_DET_VERDICT);
                Ok(Some(INT))
            }
            ("almide_rt_prim_budget_spend", []) => {
                self.f.instructions().global_get(G_DET_SPEND);
                Ok(Some(INT))
            }
            (crate::cut_callbacks::CUT_TEST, []) => {
                self.emit_was_cut();
                self.f.instructions().i64_extend_i32_u();
                Ok(Some(INT))
            }
            (crate::cut_points::OP_BEFORE, []) => {
                self.emit_det_cut_check();
                self.f.instructions().i64_const(0);
                Ok(Some(INT))
            }
            (crate::cut_points::OP_AFTER, []) => {
                self.emit_past_deadline_cut();
                self.f.instructions().i64_const(0);
                Ok(Some(INT))
            }
            (crate::cut_points::WAIT_BEFORE, []) => {
                self.emit_det_cut_check();
                self.emit_wait_limit(true);
                self.f.instructions().i64_const(0);
                Ok(Some(INT))
            }
            (crate::cut_points::WAIT_AFTER, []) => {
                self.emit_wait_limit(false);
                self.emit_wait_cut();
                self.f.instructions().i64_const(0);
                Ok(Some(INT))
            }
            (crate::cut_points::CUT_CHECK, []) => {
                self.emit_cut_check();
                self.f.instructions().i64_const(0);
                Ok(Some(INT))
            }
            _ => Ok(None),
        }
    }
}

impl Emitter<'_> {
    pub(crate) fn emit_det_charge_const(&mut self, n: i64) {
        if !self.metered || !self.charges {
            return;
        }
        let mut i = self.f.instructions();
        i.global_get(G_DET_FUEL).i64_const(n).i64_sub().global_set(G_DET_FUEL);
        let _ = i;
        self.emit_det_cut_check();
    }

    pub(crate) fn emit_det_cut_check(&mut self) {
        self.emit_det_cut_check_holding(None);
    }

    pub(crate) fn emit_det_cut_check_holding(&mut self, pending: Option<(u32, SliceTy)>) {
        if !self.metered {
            return;
        }
        let mut i = self.f.instructions();
        i.global_get(G_DET_DEPTH);
        i.if_(BlockType::Empty);
        i.global_get(G_DET_FUEL).i64_const(0).i64_lt_s();
        i.if_(BlockType::Empty);
        let _ = i;
        self.emit_cut_return(pending);
        let mut i = self.f.instructions();
        i.end();
        i.end();
        let _ = i;
        let mut i = self.f.instructions();
        i.global_get(G_T_DEADLINE).i64_const(i64::MAX).i64_ne();
        i.if_(BlockType::Empty);
        i.global_get(G_T_HIT).i32_eqz().if_(BlockType::Empty);
        let _ = i;
        let omega = crate::fuel::omega_replay();
        if omega >= 0 {
            let ord = self.omega_ord_global();
            let mut i = self.f.instructions();
            i.global_get(ord).i64_const(1).i64_add().global_set(ord);
            i.global_get(ord).i64_const(omega).i64_ge_s().if_(BlockType::Empty);
            i.i32_const(1).global_set(G_T_HIT);
            i.end();
            i.end();
        } else {
            self.note_host_op(crate::fs_meta::OP_METER_CLOCK);
            self.work.meter_reads_pending.set(self.work.meter_reads_pending.get() + 1);
            let mut i = self.f.instructions();
            i.i32_const(crate::fs_meta::OP_METER_CLOCK);
            i.i32_const(0).i32_const(0).i32_const(0).i32_const(0);
            i.call(F_FS_CALL);
            i.global_get(G_T_DEADLINE).i64_ge_s().if_(BlockType::Empty);
            i.i32_const(1).global_set(G_T_HIT);
            i.end();
            i.end();
        }
        let mut i = self.f.instructions();
        i.global_get(G_T_HIT);
        i.if_(BlockType::Empty);
        let _ = i;
        self.emit_cut_return(pending);
        let mut i = self.f.instructions();
        i.end();
        i.end();
    }

    pub(crate) fn sleep_until_the_deadline(&mut self, ms: u32) -> Result<(), EmitError> {
        if !self.metered || omega_replay() >= 0 {
            return Ok(());
        }
        let left = self.hold_i64()?;
        let mut i = self.f.instructions();
        i.global_get(G_T_DEADLINE).i64_const(i64::MAX).i64_ne().if_(BlockType::Empty);
        i.global_get(G_T_DEADLINE);
        let _ = i;
        self.work.meter_reads_pending.set(self.work.meter_reads_pending.get() + 1);
        self.fs_call_0(crate::fs_meta::OP_METER_CLOCK)?;
        let mut i = self.f.instructions();
        i.i64_sub().i64_const(NS_PER_MS - 1).i64_add().i64_const(NS_PER_MS).i64_div_s().local_set(left);
        i.local_get(left).local_get(ms).i64_lt_s().if_(BlockType::Empty);
        i.local_get(left).local_set(ms);
        i.i32_const(1).global_set(G_T_HIT);
        i.end();
        i.end();
        let _ = i;
        self.release_i64();
        Ok(())
    }

    pub(crate) fn emit_wait_cut(&mut self) {
        if !self.metered {
            return;
        }
        self.f.instructions().global_get(G_T_HIT).if_(BlockType::Empty);
        self.emit_cut_return(None);
        self.f.instructions().end();
    }

    fn emit_wait_limit(&mut self, on: bool) {
        if !self.metered || omega_replay() >= 0 {
            return;
        }
        self.note_host_op(crate::fs_meta::OP_WAIT_LIMIT);
        let mut i = self.f.instructions();
        i.i32_const(crate::fs_meta::OP_WAIT_LIMIT);
        i.global_get(G_T_DEADLINE).i32_wrap_i64();
        i.global_get(G_T_DEADLINE).i64_const(32).i64_shr_u().i32_wrap_i64();
        i.i32_const(i32::from(on)).i32_const(0).call(F_FS_CALL);
        if on {
            i.drop();
        } else {
            i.i32_wrap_i64().global_get(G_T_HIT).i32_or().global_set(G_T_HIT);
        }
    }

    fn emit_past_deadline_cut(&mut self) {
        if !self.metered || omega_replay() >= 0 {
            return;
        }
        self.note_host_op(crate::fs_meta::OP_METER_CLOCK);
        self.work.meter_reads_pending.set(self.work.meter_reads_pending.get() + 1);
        let mut i = self.f.instructions();
        i.global_get(G_T_DEADLINE).i64_const(i64::MAX).i64_ne().if_(BlockType::Empty);
        i.i32_const(crate::fs_meta::OP_METER_CLOCK);
        i.i32_const(0).i32_const(0).i32_const(0).i32_const(0).call(F_FS_CALL);
        i.global_get(G_T_DEADLINE).i64_ge_s().if_(BlockType::Empty);
        i.i32_const(1).global_set(G_T_HIT);
        i.end();
        i.end();
        let _ = i;
        self.emit_wait_cut();
    }

    fn emit_cut_check(&mut self) {
        if !self.metered {
            return;
        }
        self.emit_was_cut();
        self.f.instructions().if_(BlockType::Empty);
        self.emit_cut_return(None);
        self.f.instructions().end();
    }

    fn emit_was_cut(&mut self) {
        let mut i = self.f.instructions();
        i.global_get(G_DET_DEPTH).i32_const(0).i32_gt_s();
        i.global_get(G_DET_FUEL).i64_const(0).i64_lt_s().i32_and();
        i.global_get(G_T_HIT).i32_or();
    }

    pub(crate) fn close_deadline(&mut self, saved: u32) {
        let mut i = self.f.instructions();
        i.global_get(G_T_HIT).i64_extend_i32_u().global_set(G_T_VERDICT);
        i.global_get(G_T_HIT).local_get(saved).i64_const(i64::MAX).i64_ne().i32_and();
        i.local_get(saved).global_get(G_T_DEADLINE).i64_le_s().i32_and();
        i.global_set(G_T_HIT);
        i.local_get(saved).global_set(G_T_DEADLINE);
    }

    fn emit_region_repair(&mut self) {
        match self.region_repair {
            Some(RegionRepair::Budget { saved, depth }) => {
                let mut i = self.f.instructions();
                i.global_get(G_DET_DEPTH).local_get(depth).i32_gt_s();
                i.if_(BlockType::Empty);
                i.global_get(G_DET_FUEL).i64_const(0).i64_lt_s().i64_extend_i32_u();
                i.global_set(G_DET_VERDICT);
                i.global_get(G_DET_ENTRY).global_get(G_DET_FUEL).i64_sub();
                i.global_set(G_DET_SPEND);
                i.local_get(saved).global_get(G_DET_SPEND).i64_sub();
                i.global_set(G_DET_FUEL);
                i.global_get(G_DET_DEPTH).i32_const(1).i32_sub().global_set(G_DET_DEPTH);
                i.end();
            }
            Some(RegionRepair::Deadline { saved }) => {
                self.close_deadline(saved);
            }
            Some(RegionRepair::RaceArm { saved }) => {
                self.close_deadline(saved);
                self.race_step(crate::host_ops::RaceStep::Cut);
                self.f.instructions().drop();
            }
            None => {}
        }
    }

    fn emit_cut_return(&mut self, pending: Option<(u32, SliceTy)>) {
        self.emit_region_repair();
        if let Some((local, ty)) = pending {
            let dec = self.dec_fn_of(ty);
            self.f.instructions().local_get(local).call(dec);
        }
        if let Some(w) = self.witness.as_mut() {
            w.branch_open();
            w.branch_arm();
            if pending.is_some() {
                w.temp_discarded();
            }
            w.arm_err_exit();
        }
        let plan = self.exit_plan(crate::exit_plan::Continuation::ReturnError);
        self.emit_exit(&plan);
        if let Some(w) = self.witness.as_mut() {
            w.frame_replaced();
        }
        let mut i = self.f.instructions();
        match self.fn_ret {
            None => {}
            Some(t) => match t.val_type() {
                ValType::I64 => {
                    i.i64_const(0);
                }
                ValType::F64 => {
                    i.f64_const(0.0.into());
                }
                _ => {
                    i.i32_const(0);
                }
            },
        }
        i.return_();
        if let Some(w) = self.witness.as_mut() {
            w.branch_arm();
            w.branch_close();
        }
    }
}

pub(crate) fn omega_replay() -> i64 {
    almide_base::env::var("ALMIDE_OMEGA").and_then(|v| v.parse().ok()).unwrap_or(-1)
}

impl Emitter<'_> {
    pub(crate) fn omega_ord_global(&self) -> u32 {
        let top = self.globals.values().map(|&(slot, _)| slot + 1).max().unwrap_or(G_FIXED_COUNT);
        top + if crate::alloc_count::armed() { crate::alloc_count::EXPORTS.len() as u32 } else { 0 }
    }
}
