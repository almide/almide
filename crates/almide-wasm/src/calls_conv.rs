use almide_ir::{IrExpr, IrExprKind};

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn lower_conv_arg(
        &mut self,
        a: &IrExpr,
        want: SliceTy,
        owned_pos: bool,
        true_tail: bool,
        must_transfer: bool,
    ) -> Result<bool, EmitError> {
        let is_static = matches!(a.kind, IrExprKind::LitStr { .. });
        let fresh = self.rc_droppable(want) && self.rc_owned_result(a) && !is_static;
        let tail_safe = !true_tail
            || is_static
            || matches!(&a.kind, IrExprKind::Var { id }
                if self.locals.get(id).is_some_and(|&(idx, _)| {
                    idx < self.rc_param_ceiling && !self.rc_frame_params.contains(&idx)
                }));
        let borrowed_pos = self.rc_droppable(want) && !owned_pos;
        let no_transfer = borrowed_pos && !tail_safe && !must_transfer;
        let moved = !borrowed_pos || (must_transfer && !tail_safe);
        self.modes_arg(want, moved);
        if moved {
            self.rc_arg_guard(a, want);
            self.witness_arg(a, want);
        } else {
            if fresh {
                if self.borrowed_temps.len() as u32 >= crate::emitter::BORROW_POOL {
                    return Err(EmitError::Unsupported("borrow-depth".into()));
                }
                let h = self.borrow_base + self.borrowed_temps.len() as u32;
                self.f.instructions().local_tee(h);
                self.borrowed_temps.push((h, want));
            }
            self.witness_arg_borrowed(a, want, fresh);
        }
        Ok(no_transfer)
    }

    pub(crate) fn modes_arg(&self, want: SliceTy, moved: bool) {
        if self.rc_droppable(want) {
            crate::witness::modes::site_arg(moved);
        }
    }
}
