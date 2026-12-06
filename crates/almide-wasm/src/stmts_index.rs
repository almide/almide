//! `xs[i] = v` — the index-assign route, split from stmts.rs for the
//! 800-line file discipline (the route is unchanged).

use std::collections::HashMap;
use almide_ir::{IrExpr, VarId};
use wasm_encoder::BlockType;
use crate::emitter::Emitter;
use crate::*;

impl Emitter<'_> {
    /// Register a local as an epilogue-released owner. A droppable PARAM
    /// can land here too (a mut-param writeback's Assign) — the epilogue's
    /// param pass skips locals in this set, so each local is released
    /// exactly once (#1770: both passes firing on one local double-freed
    /// the returned buffer, and its freelist link zeroed the first
    /// payload word).
    /// Judge a LOCAL list copy-on-write into `hb` and write the result back
    /// to its slot. Inside a loop that reaches the list only element-wise
    /// (cow_hoist.rs, #2150) the judge runs once per loop entry: the first
    /// store judges and sets the flag, and nothing in that loop can share
    /// the list again, so every later store's judge would return its
    /// argument.
    pub(crate) fn emit_local_cow(&mut self, target: VarId, cow: u32, hb: u32) {
        let idx = self.locals[&target].0;
        let flag = self.cow_flag_of(target);
        // #4005: each judge call's anchor goes to the bounds sink, so the
        // byte-level operand check knows the call keeps the list's count.
        if self.cow_prejudged.contains(&target) {
            // The loop's preheader already judged it (cow_hoist.rs).
            self.f.instructions().local_get(idx).local_set(hb);
            self.witness_judged_earlier(idx);
        } else if let Some(flag) = flag {
            self.f.instructions().local_get(flag).i32_eqz().if_(BlockType::Empty).local_get(idx).call(cow);
            crate::witness::bounds::judge(self.f);
            let mut i = self.f.instructions();
            i.local_set(idx);
            i.i32_const(1).local_set(flag).end();
            i.local_get(idx).local_set(hb);
        } else {
            self.f.instructions().local_get(idx).call(cow);
            crate::witness::bounds::judge(self.f);
            self.f.instructions().local_set(hb).local_get(hb).local_set(idx);
        }
    }

    /// The element-slot judge of `target`, run early: a counting loop's
    /// preheader (cow_hoist.rs, the pre-judge, #2980) judges the list its
    /// first store would have judged, so it is this route's judge moved, and
    /// the #2344 argument is this route's: lists are never pooled. An
    /// enclosing loop's flag is honoured and set.
    pub(crate) fn emit_prejudge_cow(&mut self, target: VarId) {
        let (idx, declared) = self.locals[&target];
        let cow = self.cow_fn_of(declared);
        let flag = self.cow_flag_of(target);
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

    /// `xs[i] = v` — copy-on-write (split from lower_stmt for the complexity budget).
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
                // A C-319 cell (a var a closure writes through) holds the
                // list's ADDRESS one load deeper; the route reads through the
                // cell and the COW judge writes the result back into it.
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
                // Interp order: index, then value, then the bounds check.
                self.lower(index, Some(INT))?;
                let hi = self.hold_i64()?;
                self.f.instructions().local_set(hi);
                self.lower(value, Some(el))?;
                // A handle element stored into the spine is a holder: a
                // borrowed rhs takes its +1 here (#2010 stage 2b).
                self.rc_share_guard(value, el);
                // #2755: the value moves into the slot behind the guard.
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
                // OOB → the exact native frame + exit 1.
                let msg = self.pool.intern("index out of bounds");
                // ONE UNSIGNED compare (#2319), the store twin of the read
                // check in emitter.rs: `idx >=u count` covers the negative
                // index too, and a loop that cannot change this list's length
                // already has the count in a local.
                let hoisted = if in_cell { None } else { self.hoisted_count_of(*target) };
                // #3345: an earlier check of this same `xs[i]` still decides
                // it (bounds_facts.rs) — the check is not emitted again.
                let known = is_local && !in_cell && self.bounds_known(*target, index);
                // #4005: a cell or a global is never a fact candidate — a
                // fresh loose slot, decided by its own check alone.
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
                // RC-5: the COW judge, not an unconditional copy — a
                // uniquely-held list takes the store IN PLACE, a shared one
                // copies and releases one source ref. The old
                // $block_copy-per-write materialized a fresh generation on
                // EVERY index write and never freed the outgrown one, so n
                // writes into a preallocated list retained O(n²) bytes
                // (#1729: the prealloc/fft rows OOM'd at 2^16 writes where
                // the live payload is 512 KiB).
                let cow = self.cow_fn_of(declared);
                if in_cell {
                    let idx = self.locals[target].0;
                    self.emit_read_mut_var_cow(target, idx, declared, false)?;
                    self.f.instructions().local_set(hb);
                } else if is_local {
                    self.emit_local_cow(*target, cow, hb);
                    self.witness_mut_rebind(*target, false);
                } else {
                    get_target(self.f, self.locals, self.globals);
                    self.f.instructions().call(cow);
                    crate::witness::bounds::judge(self.f);
                    self.f.instructions().local_set(hb);
                    let g = self.globals[&(self.var_space, *target)].0;
                    self.f.instructions().local_get(hb).global_set(g);
                    self.witness_mut_rebind(*target, true);
                }
                // The replaced element's credit goes with it.
                // #3345: the address through the loop's payload pointer when
                // it has one, with an index `v + c` folded into the offset
                // (payload_ptr.rs) — the read path's shape.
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

    /// `b[i] = v` on a Bytes var (#2747): native's checked store of `v as
    /// u8` — the low byte, so 300 stores 44 and -1 stores 255 — and out of
    /// range the list store's abort frame, never C-229's no-op `bytes.set`.
    /// Same order as the list route (index, value, bounds, then the COW
    /// judge), so a buffer an alias still holds is copied before the store.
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
        // #4005: a Bytes index is never a fact candidate (a loose slot).
        let site = crate::witness::bounds::site(None);
        let count = if is_local { self.hoisted_count_of(*target) } else { None };
        self.bytes_room_one(hb, hi, count);
        let msg = self.pool.intern("index out of bounds");
        self.f.instructions().i32_eqz().if_(BlockType::Empty).i32_const(msg as i32);
        crate::witness::bounds::check(site, self.f);
        self.emit_error_frame_abort();
        self.witness_abort_site();
        self.f.instructions().end();
        match slot {
            None => self.emit_local_cow(*target, F_COW, hb),
            Some(g) => {
                self.f.instructions().global_get(g).call(F_COW);
                crate::witness::bounds::judge(self.f);
                self.f.instructions().local_tee(hb).global_set(g);
            }
        }
        // #2755: the judge rebinds the var (the copy, or the same block).
        self.witness_mut_rebind(*target, slot.is_some());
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
