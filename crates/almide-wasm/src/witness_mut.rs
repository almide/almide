use crate::emitter::Emitter;
use crate::SliceTy;

pub(crate) fn var_key(id: almide_ir::VarId) -> usize {
    (1usize << (usize::BITS - 1)) | id.0 as usize
}

impl Emitter<'_> {
    pub(crate) fn witness_mut_rebind(&mut self, id: almide_ir::VarId, global: bool) {
        if self.witness.is_none() {
            return;
        }
        let local = self.witness_holder(id, global);
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(var_key(id));
        match local {
            Some(l) if w.assign(l, true, None) => {}
            _ => w.poison(),
        }
    }

    /// A module-level Buf written as it is (#5509): no copy-on-write call
    /// takes its block, so the holder is recorded as judged, with no release
    /// of the block it keeps.
    pub(crate) fn witness_global_in_place(&mut self, id: almide_ir::VarId) {
        if self.witness.is_none() {
            return;
        }
        let local = self.witness_holder(id, true);
        let Some(w) = self.witness.as_mut() else { return };
        w.note_arg(var_key(id));
        match local {
            Some(l) => {
                w.judged(l);
                if !w.assign(l, true, None) {
                    w.poison();
                }
            }
            None => w.poison(),
        }
    }

    pub(crate) fn witness_judged_earlier(&mut self, local: u32) {
        if let Some(w) = self.witness.as_mut() {
            w.judged(local);
        }
    }

    pub(crate) fn witness_holder(&mut self, id: almide_ir::VarId, global: bool) -> Option<u32> {
        let holder = if global {
            0xC000_0000 | self.globals.get(&(self.var_space, id))?.0
        } else if self.cells.contains(&id) {
            0xA000_0000 | self.locals.get(&id)?.0
        } else {
            return self.locals.get(&id).map(|&(l, _)| l);
        };
        self.witness.as_mut()?.outer_holder(holder);
        Some(holder)
    }

    pub(crate) fn witness_field_rebind(&mut self, id: almide_ir::VarId, global: bool, spends: bool, root: SliceTy) {
        if !spends && self.rc_droppable(root) {
            self.witness_mut_rebind(id, global);
        }
    }

    pub(crate) fn witness_read(&mut self, id: &almide_ir::VarId, idx: u32, ty: SliceTy) {
        if self.cells.contains(id) || !self.rc_droppable(ty) {
            return;
        }
        if let Some(w) = self.witness.as_mut() {
            w.read(idx);
        }
    }

    pub(crate) fn witness_mut_read(&mut self, id: almide_ir::VarId, global: bool) {
        if global || self.cells.contains(&id) {
            return;
        }
        if let Some(w) = self.witness.as_mut() {
            w.note_arg(var_key(id));
        }
    }

    pub(crate) fn witness_inline_arg(&mut self, e: &almide_ir::IrExpr) {
        if let Some(w) = self.witness.as_mut() {
            w.note_arg(e as *const almide_ir::IrExpr as usize);
        }
    }

    pub(crate) fn witness_any_arm(&mut self, c: Option<u32>) -> bool {
        let (Some(w), Some(o)) = (self.witness.as_mut(), c) else { return false };
        w.branch_open();
        w.branch_arm();
        w.temp_ops(o, "m");
        w.branch_arm();
        w.temp_ops(o, "d");
        true
    }

    pub(crate) fn witness_any_pure_arm(&mut self, e: &almide_ir::IrExpr, t: SliceTy, last: bool) {
        let moves = self.rc_droppable(t);
        let owned = self.rc_owned_result(e);
        let Some(w) = self.witness.as_mut() else { return };
        match (last, moves, owned) {
            (false, _, _) => w.decline("fan:any-after-pure-arm"),
            (true, true, true) => w.temp_move(),
            (true, true, false) => w.decline("fan:any-borrowed-pure-arm"),
            (true, false, _) => {}
        }
    }

    pub(crate) fn witness_field_value(&mut self, value: &almide_ir::IrExpr, t: SliceTy, moved: Option<u32>, spends: bool) {
        if self.witness.is_none() || !self.rc_droppable(t) {
            return;
        }
        if spends {
            self.witness_decline("field-assign:spends-var");
            return;
        }
        match moved {
            Some(l) => {
                if let Some(w) = self.witness.as_mut()
                    && !w.move_local(l)
                {
                    w.poison();
                }
            }
            None => self.witness_store(value, t),
        }
    }

    pub(crate) fn witness_cell_bind(&mut self, idx: u32, declared: SliceTy, value: &almide_ir::IrExpr) {
        if self.witness.is_none() {
            return;
        }
        if self.rc_droppable(declared) {
            self.witness_share_or_move(value, "bind:cell-borrowed-temp");
        }
        if let Some(w) = self.witness.as_mut() {
            w.bind_fresh(idx);
        }
    }

    pub(crate) fn witness_cell_capture(&mut self, idx: u32) {
        let Some(w) = self.witness.as_mut() else { return };
        if !w.arg_share_move(idx) {
            w.decline("capture:cell");
        }
    }
}
