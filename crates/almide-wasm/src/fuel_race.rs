use crate::emitter::Emitter;
use crate::fuel::omega_replay;
use crate::host_ops::RaceStep;
use crate::*;
use wasm_encoder::BlockType;

impl Emitter<'_> {
    pub(crate) fn lower_race_prim(&mut self, symbol: &str, args: &[almide_ir::IrExpr]) -> Result<Option<SliceTy>, EmitError> {
        let live = omega_replay() < 0;
        let step = symbol.strip_prefix(&almide_ir::runtime_use::race_prim("")).unwrap_or(symbol);
        match (step, args) {
            ("open", [ns]) => self.race_open(ns, live)?,
            ("go", [race, arm]) => self.race_may_start(race, arm, live)?,
            ("enter", [race]) => {
                self.lower(race, Some(INT))?;
                let until = self.hold_i64()?;
                self.f.instructions().local_set(until);
                self.race_step(RaceStep::Enter);
                let mut i = self.f.instructions();
                i.drop();
                i.global_get(G_T_DEADLINE);
                if live {
                    i.local_get(until).global_get(G_T_DEADLINE).i64_lt_s().if_(BlockType::Empty);
                    i.local_get(until).global_set(G_T_DEADLINE);
                    i.end();
                }
                self.release_i64();
            }
            ("exit", [saved]) => {
                self.lower(saved, Some(INT))?;
                let hs = self.hold_i64()?;
                self.f.instructions().local_set(hs);
                self.close_deadline(hs);
                self.f.instructions().global_get(G_T_VERDICT).i64_eqz().i32_eqz().if_(BlockType::Empty);
                self.race_step(RaceStep::Cut);
                self.f.instructions().drop().end().i64_const(0);
                self.release_i64();
            }
            ("claim", [_, arm, ok]) => {
                self.lower(arm, Some(INT))?;
                self.lower(ok, Some(INT))?;
                let (ha, hk) = (self.hold_i64()?, self.hold_i64()?);
                self.f.instructions().local_set(hk).local_set(ha);
                self.race_call(RaceStep::Claim, Some((ha, hk)));
                self.release_i64();
                self.release_i64();
            }
            ("turn", [arm]) => {
                self.lower(arm, Some(INT))?;
                let ha = self.hold_i64()?;
                self.f.instructions().local_set(ha);
                self.race_call(RaceStep::Turn, Some((ha, ha)));
                self.release_i64();
            }
            ("close", [_]) => {
                self.race_step(RaceStep::Close);
                let won = self.hold_i64()?;
                self.f.instructions().local_set(won);
                if live {
                    self.emit_det_cut_check();
                }
                self.f.instructions().local_get(won);
                self.release_i64();
            }
            _ => return Ok(None),
        }
        Ok(Some(INT))
    }

    fn race_open(&mut self, ns: &almide_ir::IrExpr, live: bool) -> Result<(), EmitError> {
        self.lower(ns, Some(INT))?;
        let hn = self.hold_i64()?;
        let until = self.hold_i64()?;
        self.f.instructions().local_set(hn);
        self.race_step(RaceStep::Open);
        self.f.instructions().drop();
        if live {
            self.fs_call_0(crate::fs_meta::OP_METER_CLOCK)?;
        } else {
            self.f.instructions().i64_const(0);
        }
        let mut i = self.f.instructions();
        i.local_get(hn).i64_add().local_set(until);
        i.i64_const(i64::MAX - 1).local_get(until);
        i.local_get(hn).i64_const(0).i64_gt_s().local_get(until).local_get(hn).i64_lt_s().i32_and();
        i.select();
        let _ = i;
        self.release_i64();
        self.release_i64();
        Ok(())
    }

    fn race_may_start(&mut self, race: &almide_ir::IrExpr, arm: &almide_ir::IrExpr, live: bool) -> Result<(), EmitError> {
        self.lower(race, Some(INT))?;
        self.lower(arm, Some(INT))?;
        let until = self.hold_i64()?;
        let ha = self.hold_i64()?;
        self.f.instructions().local_set(ha).local_set(until);
        if live {
            let mut i = self.f.instructions();
            i.local_get(until).global_get(G_T_DEADLINE).local_get(until).global_get(G_T_DEADLINE).i64_lt_s().select().local_set(until);
            let _ = i;
            self.race_step(RaceStep::Undecided);
            self.fs_call_0(crate::fs_meta::OP_METER_CLOCK)?;
            self.f.instructions().local_get(until).i64_lt_s().i64_extend_i32_u().i64_and();
        } else {
            self.f.instructions().local_get(ha).i64_const(omega_replay()).i64_eq().i64_extend_i32_u();
        }
        self.release_i64();
        self.release_i64();
        Ok(())
    }

    pub(crate) fn race_step(&mut self, step: RaceStep) {
        self.race_call(step, None);
    }

    fn race_call(&mut self, step: RaceStep, claim: Option<(u32, u32)>) {
        self.note_host_op(crate::fs_meta::OP_RACE);
        let mut i = self.f.instructions();
        i.i32_const(crate::fs_meta::OP_RACE).i32_const(step as i32);
        match claim {
            Some((arm, ok)) => i.local_get(arm).i32_wrap_i64().local_get(ok).i32_wrap_i64(),
            None => i.i32_const(0).i32_const(0),
        };
        i.i32_const(0).call(F_FS_CALL);
    }
}
