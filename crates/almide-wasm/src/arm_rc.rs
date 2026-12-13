use crate::emitter::Emitter;
use crate::SliceTy;

impl Emitter<'_> {
    pub(crate) fn arm_temp_released(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            let o = w.temp_born();
            w.temp_ops(o, "d");
        }
    }

    pub(crate) fn arm_share_stored(&mut self) {
        if let Some(w) = self.witness.as_mut() {
            w.view_share_move();
        }
    }

    pub(crate) fn arm_retained_released(&mut self, arg: &almide_ir::IrExpr) {
        if self.witness.as_ref().is_some_and(|w| !w.dead()) && self.witness_src_local(arg).is_none() {
            crate::witness::rc::event('d', None);
        }
    }

    pub(crate) fn arm_release_hold(&mut self, hold: u32, ty: SliceTy, arg: &almide_ir::IrExpr) {
        self.emit_release_hold(hold, ty);
        if self.elem_is_handle(ty) {
            self.arm_retained_released(arg);
        }
    }

    pub(crate) fn arm_share_handle_top(&mut self, t: SliceTy) {
        if self.elem_is_handle(t) {
            self.rc_inc_top();
            self.arm_share_stored();
        }
    }
}
