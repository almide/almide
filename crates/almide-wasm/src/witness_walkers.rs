use crate::emitter::Emitter;
use crate::SliceTy;

#[derive(Clone, Copy)]
pub(crate) enum WalkAcc {
    Carried(Option<u32>),
    Outer(u32),
}

impl Emitter<'_> {
    pub(crate) fn witness_line_open(&mut self, cb: &almide_ir::IrExpr, acc: WalkAcc) -> Option<u32> {
        match acc {
            WalkAcc::Carried(a) => self.witness_callback_open(cb, a),
            WalkAcc::Outer(a) => {
                let w = self.witness.as_mut()?;
                w.note_arg(cb as *const almide_ir::IrExpr as usize);
                w.loop_open();
                let almide_ir::IrExprKind::Lambda { params, .. } = &cb.kind else { return None };
                for (var, _) in params {
                    if let Some(&(idx, ty)) = self.locals.get(var)
                        && idx != a
                    {
                        self.witness_view_local(idx, ty);
                    }
                }
            }
        }
        Some(self.witness.as_mut()?.temp_born())
    }

    pub(crate) fn witness_walk_share(&mut self, acc: Option<u32>, line: Option<u32>) {
        let Some(w) = self.witness.as_mut() else { return };
        if let Some(l) = acc
            && !w.arg_share_move(l)
        {
            w.poison();
        }
        if let Some(o) = line {
            w.temp_ops(o, "am");
        }
    }

    pub(crate) fn witness_line_close(&mut self, line: Option<u32>) {
        if let (Some(w), Some(o)) = (self.witness.as_mut(), line) {
            w.temp_ops(o, "d");
        }
        self.witness_loop_close();
    }

    pub(crate) fn witness_walk_result(&mut self, acc: SliceTy) {
        if !self.rc_droppable(acc) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        let o = w.temp_born();
        w.branch_open();
        w.branch_arm();
        w.temp_ops(o, "d");
        w.branch_arm();
        w.temp_ops(o, "m");
        w.branch_close();
    }

    pub(crate) fn witness_walk_stored(&mut self, acc: SliceTy) {
        if self.rc_droppable(acc)
            && let Some(w) = self.witness.as_mut()
        {
            w.temp_move();
        }
    }

    pub(crate) fn witness_fallible_walk(&mut self, acc: Option<(u32, SliceTy)>, owned_body: bool) -> bool {
        if self.witness.is_none() {
            return false;
        }
        if !owned_body {
            self.witness_decline("fs-fallible:borrowed-body");
            return false;
        }
        if let Some((l, t)) = acc
            && self.rc_droppable(t)
        {
            if !self.elem_is_handle(t) {
                self.witness_decline("fs-fallible:flat-acc");
                return false;
            }
            if let Some(w) = self.witness.as_mut() {
                w.carried_owned(l);
            }
        }
        true
    }

    pub(crate) fn witness_fallible_result(&mut self, record: bool, acc: u32, t: SliceTy) {
        if !record || !self.rc_droppable(t) {
            return;
        }
        let Some(w) = self.witness.as_mut() else { return };
        w.branch_open();
        w.branch_arm();
        let ok = w.dec_local(acc);
        w.branch_arm();
        w.branch_open();
        w.branch_arm();
        let ok = ok && w.dec_local(acc);
        w.branch_arm();
        let ok = ok && w.move_local(acc);
        w.branch_close();
        w.branch_close();
        if !ok {
            w.poison();
        }
    }

    pub(crate) fn witness_fallible_open(&mut self, record: bool) {
        if record {
            self.witness_branch_open();
            self.witness_branch_arm();
        }
    }

    pub(crate) fn witness_fallible_carrier(&mut self, record: bool) -> Option<u32> {
        if !record {
            return None;
        }
        Some(self.witness.as_mut()?.temp_born())
    }

    pub(crate) fn witness_fallible_close(&mut self, c: Option<u32>, ok_first: bool, rebind: Option<u32>) {
        let (Some(w), Some(o)) = (self.witness.as_mut(), c) else { return };
        let ok_arm = |w: &mut crate::witness::WitnessRecorder| {
            w.temp_ops(o, "d");
            rebind.is_none_or(|l| w.assign(l, true, None))
        };
        w.branch_open();
        w.branch_arm();
        let fine = if ok_first {
            ok_arm(w)
        } else {
            w.temp_ops(o, "m");
            true
        };
        w.branch_arm();
        let fine = fine
            && if ok_first {
                w.temp_ops(o, "m");
                true
            } else {
                ok_arm(w)
            };
        w.branch_close();
        w.branch_arm();
        w.branch_close();
        if !fine {
            w.poison();
        }
    }

    pub(crate) fn witness_prefetch_open(&mut self, cb: &almide_ir::IrExpr) {
        if let Some(w) = self.witness.as_mut() {
            w.note_arg(cb as *const almide_ir::IrExpr as usize);
        }
    }

    pub(crate) fn witness_prefetch_map_step(&mut self) {
        if self.witness.is_none() {
            return;
        }
        self.witness_branch_open();
        self.witness_branch_arm();
        let c = self.witness.as_mut().map(|w| w.temp_born());
        self.witness_fan_step(c, false, crate::STR);
        self.witness_branch_arm();
        self.witness_branch_close();
    }

    pub(crate) fn witness_prefetch_any_step(&mut self) {
        let c = self.witness.as_mut().map(|w| w.temp_born());
        self.witness_fan_step(c, true, crate::STR);
    }

    pub(crate) fn witness_fan_block_arm(&mut self, carrier: bool, owned: bool) {
        if carrier && owned {
            self.witness_discard();
        }
    }

    pub(crate) fn witness_fan_block_slot(&mut self, arm: &almide_ir::IrExpr, carrier: bool, p: SliceTy, owned: bool) {
        if self.witness.is_none() || !self.rc_droppable(p) {
            return;
        }
        if owned {
            if let Some(w) = self.witness.as_mut() {
                w.temp_move();
            }
        } else if !self.elem_is_handle(p) {
            self.witness_decline("fan:flat-slot");
        } else if carrier {
            if let Some(w) = self.witness.as_mut() {
                w.view_share_move();
            }
        } else {
            self.witness_share_or_move(arm, "fan:borrowed-slot");
        }
    }

    pub(crate) fn witness_par_room(&mut self) -> Option<u32> {
        self.witness.as_mut().map(|w| w.temp_born())
    }

    pub(crate) fn witness_par_served(&mut self, tuple: bool) {
        let Some(w) = self.witness.as_mut() else { return };
        w.branch_open();
        w.branch_arm();
        w.loop_open();
        if tuple {
            w.temp_move();
        }
        w.loop_close();
    }

    pub(crate) fn witness_par_fallback(&mut self, fallback: &almide_ir::IrExpr) {
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(fallback as *const almide_ir::IrExpr as usize);
        w.branch_arm();
    }

    pub(crate) fn witness_par_close(&mut self, rooms: [Option<u32>; 2]) {
        let Some(w) = self.witness.as_mut() else { return };
        w.branch_close();
        for o in rooms.into_iter().flatten() {
            w.temp_ops(o, "d");
        }
    }
}
