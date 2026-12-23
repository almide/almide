use almide_ir::IrPattern;

use crate::emitter::Emitter;
use crate::*;

#[derive(Default)]
pub(crate) struct ArmRests {
    live: Vec<(u32, SliceTy)>,
    loop_floor: usize,
}

impl ArmRests {
    pub(crate) fn locals(&self) -> impl Iterator<Item = u32> + '_ {
        self.live.iter().map(|&(l, _)| l)
    }

    pub(crate) fn ty_of(&self, local: u32) -> Option<SliceTy> {
        self.live.iter().find(|&&(l, _)| l == local).map(|&(_, t)| t)
    }

    pub(crate) fn contains(&self, local: u32) -> bool {
        self.live.iter().any(|&(l, _)| l == local)
    }

    pub(crate) fn mark(&self) -> usize {
        self.live.len()
    }

    pub(crate) fn truncate(&mut self, mark: usize) {
        self.live.truncate(mark);
    }

    pub(crate) fn hold_local(&mut self, local: u32, ty: SliceTy) {
        self.live.push((local, ty));
    }
}

impl Emitter<'_> {
    fn rest_locals(&self, p: &IrPattern) -> Vec<(u32, SliceTy)> {
        let mut vars = Vec::new();
        crate::patterns::named_rests(p, &mut vars);
        vars.iter()
            .filter_map(|v| self.locals.get(v).copied())
            .filter(|&(_, ty)| self.rc_droppable(ty))
            .collect()
    }

    pub(crate) fn hold_arm_rests(&mut self, p: &IrPattern) {
        let rests = self.rest_locals(p);
        self.arm_rests.live.extend(rests);
    }

    pub(crate) fn settle_guard_rests(&mut self, p: &IrPattern) {
        let rests = self.rest_locals(p);
        if rests.is_empty() {
            return;
        }
        self.f.instructions().if_(wasm_encoder::BlockType::Result(wasm_encoder::ValType::I32));
        let then_at = self.arm_anchor_here();
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        self.f.instructions().i32_const(1).else_();
        let else_at = self.arm_anchor_here();
        self.witness_branch_arm();
        self.witness_branch_anchor(else_at);
        for (idx, ty) in rests {
            let dec = self.dec_fn_of(ty);
            self.f.instructions().local_get(idx).call(dec).i32_const(0).local_set(idx);
            if let Some(w) = self.witness.as_mut() {
                if !w.dec_local(idx) {
                    w.poison();
                }
                w.empty_local(idx);
            }
        }
        self.witness_branch_close();
        self.f.instructions().i32_const(0).end();
    }

    pub(crate) fn rest_verdict_local(&mut self, p: &IrPattern) -> Result<Option<u32>, EmitError> {
        if self.rest_locals(p).is_empty() {
            return Ok(None);
        }
        let v = self.hold_i32()?;
        self.f.instructions().i32_const(0).local_set(v);
        Ok(Some(v))
    }

    pub(crate) fn release_arm_rests(&mut self, p: &IrPattern) {
        for (idx, ty) in self.rest_locals(p) {
            self.release_arm_rest(idx, ty);
        }
    }

    pub(crate) fn release_arm_rest(&mut self, idx: u32, ty: SliceTy) {
        if let Some(k) = self.arm_rests.live.iter().rposition(|&(l, _)| l == idx) {
            self.arm_rests.live.remove(k);
        }
        let dec = self.dec_fn_of(ty);
        self.f.instructions().local_get(idx).call(dec);
        if let Some(w) = self.witness.as_mut() {
            w.rest_release(idx);
        }
    }

    pub(crate) fn open_loop_rests(&mut self) -> usize {
        std::mem::replace(&mut self.arm_rests.loop_floor, self.arm_rests.live.len())
    }

    pub(crate) fn close_loop_rests(&mut self, outer: usize) {
        self.arm_rests.loop_floor = outer;
    }

    pub(crate) fn release_jumped_rests(&mut self) {
        let jumped: Vec<(u32, SliceTy)> = self.arm_rests.live[self.arm_rests.loop_floor.min(self.arm_rests.live.len())..].to_vec();
        for (idx, ty) in jumped.into_iter().rev() {
            let dec = self.dec_fn_of(ty);
            self.f.instructions().local_get(idx).call(dec);
            self.witness_dec(idx);
        }
    }
}
