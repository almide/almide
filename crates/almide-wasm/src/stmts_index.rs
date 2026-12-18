use std::collections::HashMap;
use almide_ir::{IrExpr, VarId};
use wasm_encoder::BlockType;
use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    pub(crate) fn emit_is_shared(&mut self, block: u32) {
        let rc = wasm_encoder::MemArg { offset: u64::from(almide_layout::RC.offset), align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None };
        let mut i = self.f.instructions();
        i.local_get(block).global_get(G_LINE_END).i32_ge_u();
        i.local_get(block).i32_load(rc).i32_const(1).i32_gt_u();
        i.i32_and();
    }

    /// A variable the source declared `Buf` (#5509), written as it is. One a
    /// closure captured lives in a cell, and the closure's environment may
    /// still hold its block when it is written (a closure lent to `list.map`
    /// and the like): it keeps the shared test.
    pub(crate) fn is_unique(&self, id: VarId) -> bool {
        self.work.unique_vars.contains(&(self.var_space, id)) && !self.cells.contains(&id)
    }

    /// With `ALMIDE_BUF_ASSERT=1` at compile time, a write through a `Buf`
    /// traps when its block is shared: the run checks the checker's claim.
    /// Off, nothing is emitted.
    pub(crate) fn emit_assert_unique(&mut self, block: u32) {
        if std::env::var_os("ALMIDE_BUF_ASSERT").is_none() {
            return;
        }
        self.emit_is_shared(block);
        self.f.instructions().if_(BlockType::Empty).unreachable().end();
    }

    pub(crate) fn emit_assert_unique_on_stack(&mut self) {
        if std::env::var_os("ALMIDE_BUF_ASSERT").is_none() {
            return;
        }
        let scr = self.scr_i32_local;
        self.f.instructions().local_tee(scr);
        self.emit_assert_unique(scr);
    }

    /// Takes the block of `target` for a write into `hb`. False when no
    /// copy-on-write call was made (a Buf, which nothing else holds): the
    /// variable keeps its block, and there is no rebind to record.
    pub(crate) fn emit_local_cow(&mut self, target: VarId, cow: u32, hb: u32) -> bool {
        let idx = self.locals[&target].0;
        let flag = self.cow_flag_of(target);
        if cow == F_COW && self.is_unique(target) {
            self.emit_assert_unique(idx);
            self.f.instructions().local_get(idx).local_set(hb);
            return false;
        } else if self.cow_prejudged.contains(&target) {
            self.f.instructions().local_get(idx).local_set(hb);
            self.witness_judged_earlier(idx);
        } else if let Some(flag) = flag {
            crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::WriteSharedOncePerLoop);
            self.f.instructions().local_get(flag).i32_eqz().if_(BlockType::Empty).local_get(idx).call(cow);
            crate::witness::bounds::judge(self.f);
            let mut i = self.f.instructions();
            i.local_set(idx);
            i.i32_const(1).local_set(flag).end();
            i.local_get(idx).local_set(hb);
        } else if cow == F_COW {
            crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::WriteShared);
            self.emit_is_shared(idx);
            self.f.instructions().if_(BlockType::Empty).local_get(idx).call(cow);
            crate::witness::bounds::judge(self.f);
            self.f.instructions().local_set(idx).end();
            self.f.instructions().local_get(idx).local_set(hb);
        } else {
            crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::WriteShared);
            self.f.instructions().local_get(idx).call(cow);
            crate::witness::bounds::judge(self.f);
            self.f.instructions().local_set(hb).local_get(hb).local_set(idx);
        }
        true
    }

    /// The witness side of [`Self::emit_local_cow`]: a rebind when the block
    /// was taken by a call, a read of the variable when it was written as it is.
    pub(crate) fn witness_local_cow(&mut self, target: VarId, rebound: bool) {
        if rebound {
            self.witness_mut_rebind(target, false);
        } else {
            self.witness_mut_read(target, false);
        }
    }

    pub(crate) fn emit_prejudge_cow(&mut self, target: VarId) {
        let (idx, declared) = self.locals[&target];
        let cow = self.cow_fn_of(declared);
        let flag = self.cow_flag_of(target);
        if cow == F_COW && self.is_unique(target) {
            return;
        }
        crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::WriteSharedHoisted);
        if let Some(flag) = flag {
            self.f.instructions().local_get(flag).i32_eqz().if_(BlockType::Empty).local_get(idx).call(cow);
            crate::witness::bounds::judge(self.f);
            self.f.instructions().local_set(idx).i32_const(1).local_set(flag).end();
        } else {
            self.f.instructions().local_get(idx).call(cow);
            crate::witness::bounds::judge(self.f);
            self.f.instructions().local_set(idx);
        }
        self.witness_mut_rebind(target, false);
    }

    pub(crate) fn lower_index_assign(
        &mut self,
        target: &VarId,
        index: &IrExpr,
        value: &IrExpr,
    ) -> Result<(), EmitError> {

                let (is_local, declared) = match self.locals.get(target) {
                    Some(&(_, d)) => (true, d),
                    None => match self.globals.get(&(self.var_space, *target)) {
                        Some(&(_, d)) => (false, d),
                        None => return unsup("index-assign:unmapped"),
                    },
                };
                let in_cell = is_local && self.cells.contains(target);
                if declared == crate::bytes::BYTES {
                    if in_cell {
                        return unsup("cell-write:bytes-index-assign");
                    }
                    return self.lower_bytes_index_assign(target, is_local, index, value);
                }
                let SliceTy::List(h) = declared else {
                    return unsup(&format!("index-assign-ty:{declared:?}"));
                };
                let el = self.types.el(h);
                let stride = el.slot_size() as i64;
                self.lower(index, Some(INT))?;
                let hi = self.hold_i64()?;
                self.f.instructions().local_set(hi);
                self.lower(value, Some(el))?;
                self.rc_share_guard(value, el);
                self.witness_store(value, el);
                let hv = self.hold_val(el)?;
                let hb = self.hold_i32()?;
                self.f.instructions().local_set(hv);
                let var_space = self.var_space;
                let get_target = |f: &mut wasm_encoder::Function, locals: &HashMap<VarId, (u32, SliceTy)>, globals: &HashMap<GVar, (u32, SliceTy)>| {
                    if in_cell {
                        let mut i = f.instructions();
                        i.local_get(locals[target].0);
                        i.i32_load(slot_memarg(0));
                    } else if is_local {
                        f.instructions().local_get(locals[target].0);
                    } else {
                        f.instructions().global_get(globals[&(var_space, *target)].0);
                    }
                };
                let msg = self.pool.intern("index out of bounds");
                let hoisted = if in_cell { None } else { self.hoisted_count_of(*target) };
                let known = is_local && !in_cell && self.bounds_known(*target, index);
                let site = self.bounds_site((is_local && !in_cell).then_some(*target), index);
                if !known {
                    self.f.instructions().local_get(hi);
                    match hoisted {
                        Some(count) => {
                            self.f.instructions().local_get(count);
                        }
                        None => {
                            get_target(self.f, self.locals, self.globals);
                            let mut i = self.f.instructions();
                            i.i32_load(len_memarg())
                                .i64_extend_i32_u()
                                .i64_const(stride)
                                .i64_div_u();
                        }
                    }
                    {
                        let mut i = self.f.instructions();
                        i.i64_ge_u().if_(BlockType::Empty);
                        i.i32_const(msg as i32);
                    }
                    crate::witness::bounds::check(site, self.f);
                    self.emit_error_frame_abort();
                    self.witness_abort_site();
                    self.f.instructions().end();
                    if is_local && !in_cell {
                        self.bounds_note(*target, index, true);
                    }
                }
                let cow = self.cow_fn_of(declared);
                if in_cell {
                    let idx = self.locals[target].0;
                    self.emit_read_mut_var_cow(target, idx, declared, false)?;
                    self.f.instructions().local_set(hb);
                } else if is_local {
                    let rebound = self.emit_local_cow(*target, cow, hb);
                    self.witness_local_cow(*target, rebound);
                } else {
                    get_target(self.f, self.locals, self.globals);
                    crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::WriteShared);
                    self.f.instructions().call(cow);
                    crate::witness::bounds::judge(self.f);
                    self.f.instructions().local_set(hb);
                    let g = self.globals[&(self.var_space, *target)].0;
                    self.f.instructions().local_get(hb).global_set(g);
                    self.witness_mut_rebind(*target, true);
                }
                let list = (is_local && !in_cell).then_some(*target);
                if let Some(dec) = self.elem_is_handle(el).then(|| self.dec_fn_of(el)) {
                    self.slot_release(|em| {
                        let off = em.emit_elem_addr(list, hb, hi, index, stride)?;
                        em.f.instructions().i32_load(wasm_encoder::MemArg { offset: off, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None }).call(dec);
                        crate::witness::bounds::access(site, false, em.f);
                        Ok(())
                    })?;
                }
                let off = self.emit_elem_addr(list, hb, hi, index, stride)?;
                self.f.instructions().local_get(hv);
                self.store_slot_off(el, off);
                crate::witness::bounds::access(site, true, self.f);
                self.release_i32();
                self.release_val(el);
                self.release_i64();
                Ok(())
    }

    fn lower_bytes_index_assign(
        &mut self,
        target: &VarId,
        is_local: bool,
        index: &IrExpr,
        value: &IrExpr,
    ) -> Result<(), EmitError> {
        self.lower(index, Some(INT))?;
        let hi = self.hold_i64()?;
        self.f.instructions().local_set(hi);
        self.lower(value, Some(INT))?;
        let hv = self.hold_i64()?;
        let hb = self.hold_i32()?;
        self.f.instructions().local_set(hv);
        let slot = if is_local { None } else { Some(self.globals[&(self.var_space, *target)].0) };
        match slot {
            None => self.f.instructions().local_get(self.locals[target].0).local_set(hb),
            Some(g) => self.f.instructions().global_get(g).local_set(hb),
        };
        let site = crate::witness::bounds::site(None);
        let count = if is_local { self.hoisted_count_of(*target) } else { None };
        self.bytes_room_one(hb, hi, count);
        let msg = self.pool.intern("index out of bounds");
        self.f.instructions().i32_eqz().if_(BlockType::Empty).i32_const(msg as i32);
        crate::witness::bounds::check(site, self.f);
        self.emit_error_frame_abort();
        self.witness_abort_site();
        self.f.instructions().end();
        let mut rebound = true;
        let global_in_place = slot.is_some() && self.is_unique(*target);
        match slot {
            None => {
                rebound = self.emit_local_cow(*target, F_COW, hb);
            }
            Some(g) if self.is_unique(*target) => {
                self.f.instructions().global_get(g).local_set(hb);
                self.emit_assert_unique(hb);
            }
            Some(g) => {
                crate::copy_sites::note(self.var_space, crate::copy_sites::Reason::WriteShared);
                self.f.instructions().global_get(g).local_set(hb);
                self.emit_is_shared(hb);
                self.f.instructions().if_(BlockType::Empty).local_get(hb).call(F_COW);
                crate::witness::bounds::judge(self.f);
                self.f.instructions().local_tee(hb).global_set(g).end();
                self.f.instructions().global_get(g).local_set(hb);
            }
        }
        if global_in_place {
            self.witness_global_in_place(*target);
        } else if slot.is_some() {
            self.witness_mut_rebind(*target, true);
        } else {
            self.witness_local_cow(*target, rebound);
        }
        let mut i = self.f.instructions();
        i.local_get(hb).local_get(hi).i32_wrap_i64().i32_add().local_get(hv);
        i.i64_store8(crate::bytes::byte_k(0));
        crate::witness::bounds::access(site, true, self.f);
        self.release_i32();
        self.release_i64();
        self.release_i64();
        Ok(())
    }
}
