use almide_ir::{IrExpr, VarId};

use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn emit_store_var(
        &mut self,
        id: VarId,
        idx: u32,
        ty: SliceTy,
    ) -> Result<(), EmitError> {
        self.known_empty.remove(&idx);
        if self.cells.contains(&id) {
            let hv = self.hold_val(ty)?;
            self.f.instructions().local_set(hv);
            self.f.instructions().local_get(idx).local_get(hv);
            self.store_ty_slot(ty, 0);
            self.release_val(ty);
        } else {
            self.f.instructions().local_set(idx);
        }
        Ok(())
    }

    pub(crate) fn mut_var(&self, id: &VarId) -> Option<(u32, SliceTy, bool)> {
        self.locals
            .get(id)
            .map(|&(i, t)| (i, t, false))
            .or_else(|| self.globals.get(&(self.var_space, *id)).map(|&(i, t)| (i, t, true)))
    }

    pub(crate) fn emit_read_mut_var(&mut self, id: &VarId, idx: u32, ty: SliceTy, global: bool) {
        if global {
            self.f.instructions().global_get(idx);
        } else {
            self.f.instructions().local_get(idx);
            self.witness_read(id, idx, ty);
            if self.cells.contains(id) {
                self.load_ty_slot(ty, 0);
            }
        }
    }

    pub(crate) fn emit_read_mut_var_cow(
        &mut self,
        id: &VarId,
        idx: u32,
        ty: SliceTy,
        global: bool,
    ) -> Result<(), EmitError> {
        if global && self.judged_global == Some(*id) && ty == crate::bytes::BYTES {
            self.emit_read_judged_global(*id, idx);
            return Ok(());
        }
        self.emit_read_mut_var(id, idx, ty, global);
        if ty == crate::bytes::BYTES && self.is_unique(*id) {
            // A Buf: nothing else holds its block, so it is written as it is.
            self.emit_assert_unique_on_stack();
            if global {
                // As a store through an index into a module-level Buf: the
                // variable is recorded as holding its block afresh, so the
                // module arm that writes it is audited.
                self.witness_mut_rebind(*id, true);
            } else {
                self.settle_tomb_read(id, ty);
                self.witness_mut_read(*id, false);
            }
            return Ok(());
        }
        if matches!(ty, SliceTy::List(_) | SliceTy::Scalar(Scalar::Bytes)) {
            let scr = self.scr_i32_local;
            let cow = self.cow_fn_of(ty);
            crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::WriteShared);
            if cow == crate::F_COW && (global || !self.cells.contains(id)) {
                // The value is read back from the variable, not from `scr`:
                // past the test, `scr` holds either block, and a value read
                // from it could be either one to the ownership check.
                self.f.instructions().local_set(scr);
                self.emit_is_shared(scr);
                self.f.instructions().if_(wasm_encoder::BlockType::Empty).local_get(scr).call(cow);
                crate::witness::bounds::judge(self.f);
                self.emit_store_mut_var(*id, idx, ty, global)?;
                self.f.instructions().end();
                self.emit_read_mut_var(id, idx, ty, global);
            } else {
                self.f.instructions().call(cow);
                crate::witness::bounds::judge(self.f);
                self.f.instructions().local_set(scr);
                self.f.instructions().local_get(scr);
                self.emit_store_mut_var(*id, idx, ty, global)?;
                self.f.instructions().local_get(scr);
            }
            self.witness_mut_rebind(*id, global);
        } else {
            if !global {
                self.settle_tomb_read(id, ty);
            }
            self.witness_mut_read(*id, global);
        }
        Ok(())
    }

    pub(crate) fn emit_store_mut_var(
        &mut self,
        id: VarId,
        idx: u32,
        ty: SliceTy,
        global: bool,
    ) -> Result<(), EmitError> {
        if global {
            self.f.instructions().global_set(idx);
            Ok(())
        } else {
            self.emit_store_var(id, idx, ty)
        }
    }

    pub(crate) fn emit_rebind_mut_var_fresh(
        &mut self,
        id: VarId,
        idx: u32,
        ty: SliceTy,
        global: bool,
    ) -> Result<(), EmitError> {
        if self.rc_droppable(ty) {
            let hn = self.hold_i32()?;
            self.f.instructions().local_set(hn);
            self.emit_read_mut_var(&id, idx, ty, global);
            let dec = self.dec_fn_of(ty);
            self.f.instructions().call(dec).local_get(hn);
            self.release_i32();
            self.emit_store_mut_var(id, idx, ty, global)?;
            self.witness_mut_rebind(id, global);
            return Ok(());
        }
        self.emit_store_mut_var(id, idx, ty, global)
    }

    pub(crate) fn raw_effect_else(&self, want: SliceTy, ret_direct: Option<&IrExpr>, else_: &IrExpr) -> Option<SliceTy> {
        let SliceTy::Result(o, _) = want else { return None };
        if ret_direct.is_some() {
            return None;
        }
        let raw = self.types.el(o);
        let ety = slice_ty_of(&else_.ty, self.types)?;
        (ety == raw && ety != want).then_some(raw)
    }

    pub(crate) fn lower_raw_effect_exit(&mut self, else_: &IrExpr, raw: SliceTy, want: SliceTy) -> Result<(), EmitError> {
        if raw == SliceTy::Unit {
            self.lower_stmt_expr(else_)?;
            self.f.instructions().i32_const(0);
        } else {
            self.lower(else_, Some(raw))?;
            if self.rc_droppable(raw) && !self.rc_owned_result(else_) {
                self.rc_inc_top();
            }
        }
        self.wrap_ok(raw, want)
    }

    pub(crate) fn wrap_ok(&mut self, raw: SliceTy, ret: SliceTy) -> Result<(), EmitError> {
        let SliceTy::Result(o, _) = ret else {
            return unsup("effect-wrap-non-result");
        };
        let side = self.types.el(o);
        if side != raw {
            return unsup("effect-wrap-ty-mismatch");
        }
        let hv = self.hold_val(raw)?;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hv);
        self.f
            .instructions()
            .i32_const(16)
            .call(F_ALLOC)
            .local_tee(hb);
        let site = self.fw_res_site(raw);
        self.f.instructions().i32_const(0).i32_store(slot_memarg(almide_layout::SUM_TAG));
        self.fw_store(site, 0);
        self.f.instructions().local_get(hb).local_get(hv);
        self.store_ty_slot(raw, almide_layout::SUM_FIELD);
        self.fw_store(site, 1);
        self.f.instructions().local_get(hb);
        self.release_i32();
        self.release_val(raw);
        Ok(())
    }

    pub(crate) fn make_mut_place_unique(&mut self, arg: &IrExpr) -> Result<(), EmitError> {
        use almide_ir::IrExprKind;
        let mut steps: Vec<Result<almide_base::intern::Sym, usize>> = Vec::new();
        let mut cur = arg;
        let id = loop {
            match &cur.kind {
                IrExprKind::Member { object, field } => {
                    steps.push(Ok(*field));
                    cur = object;
                }
                IrExprKind::TupleIndex { object, index } => {
                    steps.push(Err(*index));
                    cur = object;
                }
                IrExprKind::Var { id } => break *id,
                _ => return Ok(()),
            }
        };
        if steps.is_empty() {
            return Ok(());
        }
        steps.reverse();
        let Some((idx, root_ty, global)) = self.mut_var(&id) else { return Ok(()) };
        if !self.rc_droppable(root_ty) {
            return Ok(());
        }
        let cow = self.cow_fn_of(root_ty);
        crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::FieldPathShared);
        let root = self.hold_i32()?;
        self.emit_read_mut_var(&id, idx, root_ty, global);
        self.f.instructions().call(cow).local_tee(root);
        self.emit_store_mut_var(id, idx, root_ty, global)?;
        let mut holds = vec![root];
        let mut parent_ty = root_ty;
        for (k, step) in steps.iter().enumerate() {
            let (fty, off) = match step {
                Ok(field) => self.record_field_slot(parent_ty, field)?,
                Err(slot) => {
                    let SliceTy::Tuple(ti) = parent_ty else { break };
                    match self.types.tuple_def(ti).fields.get(*slot) {
                        Some(&f) => f,
                        None => break,
                    }
                }
            };
            let leaf = k + 1 == steps.len();
            let judged = if leaf {
                matches!(fty, SliceTy::List(_) | SliceTy::Scalar(Scalar::Bytes))
            } else {
                self.rc_droppable(fty) && !matches!(fty, SliceTy::Map(..) | SliceTy::Set(_))
            };
            if !judged {
                break;
            }
            let parent = holds[holds.len() - 1];
            let cow = self.cow_fn_of(fty);
            let h = self.hold_i32()?;
            self.f.instructions().local_get(parent);
            self.load_ty_slot(fty, off);
            self.f.instructions().call(cow).local_set(h).local_get(parent).local_get(h);
            self.store_ty_slot(fty, off);
            holds.push(h);
            parent_ty = fty;
        }
        for _ in &holds {
            self.release_i32();
        }
        Ok(())
    }
}
