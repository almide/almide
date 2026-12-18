use super::*;

impl Emitter<'_> {
    pub(crate) fn lower_assign(&mut self, var: &almide_ir::VarId, value: &IrExpr) -> Result<(), EmitError> {
                let moved = self.take_moved_temp(value);
                if self.routine(|r: &bool| *r, |em| em.try_str_append_assign(var, value))? {
                    self.settle_owed_empty(None, value);
                    return Ok(());
                }
                if self.routine(|r: &bool| *r, |em| em.try_list_append_assign(var, value))? {
                    self.settle_owed_empty(None, value);
                    return Ok(());
                }
                if self.routine(|r: &bool| *r, |em| em.try_map_set_assign(var, value))? {
                    self.settle_owed_empty(None, value);
                    return Ok(());
                }
                let (local, declared) = match self.locals.get(var) {
                    Some(&(idx, d)) => (Some(idx), d),
                    None => match self.globals.get(&(self.var_space, *var)) {
                        Some(&(gidx, d)) => (None, {
                            let _ = gidx;
                            d
                        }),
                        None => return unsup("assign:unmapped"),
                    },
                };
                self.note_dying(value, Some(*var), true);
                self.with_tomb_tail(*var, value, |em| em.lower(value, Some(declared)))?;
                self.note_dying(value, Some(*var), false);
                if self.rc_droppable(declared) && !self.rc_owned_result(value) && moved.is_none() {
                    self.rc_inc_top();
                }
                let rhs_spends_var = self.assign_rhs_spends_var(value, *var);
                // `m = t` right after `t = f(m)` moved m into the call: the slot
                // holds NULL, and there is nothing to release (#5509).
                let old_is_null = local.is_some_and(|idx| self.known_empty.contains(&idx))
                    && !self.cells.contains(var)
                    && matches!(value.kind, almide_ir::IrExprKind::Var { id } if id != *var);
                let releases_old = !rhs_spends_var && !old_is_null;
                if let Some(idx) = local
                    && !self.cells.contains(var)
                    && self.rc_droppable(declared)
                    && !rhs_spends_var
                {
                    if releases_old {
                        let dec = self.dec_fn_of(declared);
                        self.f.instructions().local_get(idx).call(dec);
                    }
                    self.rc_own(idx, declared);
                }
                if self.rc_droppable(declared)
                    && let Some(idx) = self.witness_holder(*var, local.is_none())
                {
                    match moved {
                        Some(src) => self.witness_transfer(idx, releases_old, src),
                        None => self.witness_assign(idx, releases_old, rhs_spends_var, value),
                    }
                }
                if let Some(idx) = local
                    && self.cells.contains(var)
                    && self.rc_droppable(declared)
                    && !rhs_spends_var
                {
                    let dec = self.dec_fn_of(declared);
                    self.f.instructions().local_get(idx);
                    self.load_ty_slot(declared, 0);
                    self.f.instructions().call(dec);
                }
                match local {
                    Some(idx) => self.emit_store_var(*var, idx, declared)?,
                    None => {
                        let gidx = self.globals[&(self.var_space, *var)].0;
                        if self.rc_droppable(declared) && !rhs_spends_var {
                            let dec = self.dec_fn_of(declared);
                            self.f.instructions().global_get(gidx).call(dec);
                        }
                        self.f.instructions().global_set(gidx);
                    }
                }
                self.empty_moved_temp(moved);
                self.settle_owed_empty(moved, value);
                Ok(())
    }
}

impl Emitter<'_> {
    pub(crate) fn lower_field_assign(
        &mut self,
        target: &almide_ir::VarId,
        path: &[almide_base::intern::Sym],
        value: &IrExpr,
    ) -> Result<(), EmitError> {
        let moved = self.take_moved_temp(value);
        if moved.is_none() && self.routine(|r: &bool| *r, |em| em.try_field_append_assign(target, path, value))? {
            return Ok(());
        }
        let spends_var = self.assign_rhs_spends_var(value, *target);
        self.field_assign_with(target, path, spends_var, |s, fty| {
            s.lower(value, Some(fty))?;
            if moved.is_none() {
                s.rc_share_guard(value, fty);
            }
            s.witness_field_value(value, fty, moved, spends_var);
            Ok(())
        })?;
        self.empty_moved_temp(moved);
        self.settle_owed_empty(moved, value);
        Ok(())
    }
}
