//! Body lowering: the Emitter and its value/statement machinery.

use std::collections::{HashMap, HashSet};

use almide_ir::{IrExpr, IrExprKind, UnOp, VarId};
use wasm_encoder::{BlockType, Function, ValType};

use crate::*;
// Diverging values in a value slot (#3144): a child of the emitter.
#[path = "diverge.rs"]
pub(crate) mod diverge;
use diverge::is_diverging_call;

#[path = "node_marks.rs"]
pub(crate) mod node_marks;

// ── body lowering ───────────────────────────────────────────────────────

pub(crate) struct Emitter<'a> {
    pub(crate) pool: &'a mut Pool,
    pub(crate) locals: &'a HashMap<VarId, (u32, SliceTy)>,
    /// Locals below this index are PARAMS. The COW gate judges a `mut`
    /// param like any var (#3342): the C-132 write-back hands its buffer
    /// back, so a copy is caller-visible (bytes_param_writeback).
    pub(crate) rc_param_ceiling: u32,
    /// Whether a `return_call` site may release ANY frame credit (params
    /// and rc_owned locals alike): the raw-address rule (func.rs
    /// `populate_tail_release_set`) — a body that derives no raw pointer.
    /// A prim-using body keeps every release on the (dead) epilogue, i.e.
    /// leaks rather than frees a block a raw view may still read (#1988:
    /// releasing a display helper's Str local before its tail call
    /// printed freelist bytes in examples/lisp.almd). Consumed by
    /// exit_plan.rs only.
    pub(crate) tail_release_allowed: bool,
    /// Local indices of the DROPPABLE params (env_shift applied) — with
    /// `rc_owned`, the frame's credits: every exit edge (exit_plan.rs)
    /// partitions them into released ⊎ carried. A tail call REPLACES the
    /// frame, so the epilogue never runs there and a droppable param (a
    /// Str accumulator in TCO) leaked every hop before the tail-site
    /// release (spec/churn/string_accumulator_churn's grow_tco half
    /// OOM'd at the commissioning); the error and guard exits leaked
    /// them until #2001. Args are +1'd by rc_arg_guard BEFORE a tail
    /// release, so a pass-through param survives its own dec.
    pub(crate) rc_frame_params: Vec<u32>,
    /// #2117: frame params whose credit the ARGUMENTS of the tail call being
    /// lowered have already spent — `build(acc + s, …)` routed through
    /// `$str_append`, which consumes `acc` and answers the new block. The
    /// loop-back rebinds the param either way; releasing it at the exit as
    /// well would be the double free the exit plan exists to prevent, so the
    /// plan is told rather than the release quietly skipped. Set for one
    /// exit and cleared by it.
    pub(crate) tail_consumed: std::collections::BTreeSet<u32>,
    /// #2976: the params a raw-rule loop-form self call still releases at
    /// the loop-back (`exit_plan::raw_address_sources`); empty elsewhere.
    pub(crate) loop_back_releasable: std::collections::BTreeSet<u32>,
    /// #4607: the owner locals of a loop-form frame (exit_plan.rs
    /// `populate_loop_carried`); `loop_carried_raw` is the subset a raw
    /// address may be read through. Empty outside a self tail-calling body.
    pub(crate) loop_carried: std::collections::BTreeSet<u32>,
    pub(crate) loop_carried_raw: std::collections::BTreeSet<u32>,
    /// This fn's own wasm index (see FnPlan::self_index).
    pub(crate) self_index: Option<u32>,
    /// Locals the Bind/Assign routes made OWNERS of a droppable block
    /// (RC-3): exactly these get the fall-through epilogue dec. Pattern
    /// and loop binds never enter — they borrow their subject's
    /// interior. BTreeSet: the dec order must be deterministic.
    pub(crate) rc_owned: std::collections::BTreeSet<u32>,
    /// The type each owned local (and droppable param) holds — the typed
    /// release at every exit (`dec_fn_of_local`, #2010 stage 2b).
    pub(crate) owned_ty: std::collections::HashMap<u32, SliceTy>,
    /// The module-call nodes whose result the caller OWNS (#1990 / #2004):
    /// the registry-table path (callee-owned convention) and the native
    /// arms that DECLARE an owned result (arm.rs) mark the call's `CallTarget` node
    /// here as they complete; `rc_owned_result` looks the bound / passed
    /// / returned expression's tail call up by that identity — exact
    /// through any `{ let t = …; op(t) }` wrapping (arg_temps.rs) and any
    /// nesting, where a completion-order stamp was not. A value-position
    /// `if` whose arms `lower_if_arms` normalized to one credit each is
    /// marked here too, by its own `IrExpr` node (#2317). Keyed by node
    /// address, so it only accepts nodes that outlive it: a tree the emitter
    /// builds and lowers must be `pin`ned in it (node_marks.rs, #3143).
    pub(crate) owned_call_marks: node_marks::NodeMarks,
    /// #4277: each value-position `if` `lower_if_arms` emitted, by its node,
    /// and the `rc::site_window` id anchoring it to its shipped `if` / `else`
    /// — a select site recorded over that `if` later reuses the anchor.
    /// and (#4631) its then- and else-arm anchors (`arm_anchor`).
    pub(crate) if_sites: std::collections::HashMap<*const almide_ir::IrExpr, (u64, [Option<u64>; 2])>,
    /// The window an enclosing unit `if` just tested (bytes_rw.rs
    /// `proven_room`): (buffer var, position var, width), taken by the set.
    pub(crate) room_proven: Option<(VarId, VarId, i64)>,
    pub(crate) room_held: Option<(VarId, VarId, i64)>,
    /// The frame variable a top-level `${part}` reads (set by
    /// `lower_interp_part`, taken by `emit_display_value`): a declared repr
    /// that owns its param takes a share of it, recorded on that variable.
    pub(crate) display_src: Option<u32>,
    /// Temporaries the arms of the module call being lowered BORROWED
    /// (`lower_arg`, arm.rs): released by the enclosing `arm_scope`. Each
    /// entry is a local of the BORROW pool — disjoint from the scratch
    /// pools, because an arm releases and re-acquires scratch holds
    /// between the argument's lowering and the op's end (a hold taken
    /// there would land on the temporary's slot: fs_write_errno's
    /// `rename` decremented its own Result block, 2026-09-07).
    pub(crate) borrowed_temps: Vec<(u32, SliceTy)>,
    /// #1961: the borrow-pool depth of the region window site whose own
    /// arguments are being lowered (`None` inside any nested call): the
    /// one temporary parked there is reclaimed by the restore, not released.
    pub(crate) region_site: Option<usize>,
    /// The witness object of that parked temporary, for its `w` (region.rs).
    pub(crate) region_parked: Option<u32>,
    /// First local of the borrow pool (`BORROW_POOL` i32 slots).
    pub(crate) borrow_base: u32,
    /// Every exit `emit_exit` wrote, with the byte offset it started at —
    /// the E083 validator (exit_plan.rs) reads the bytes back against it.
    pub(crate) exit_ledger: Vec<crate::exit_plan::ExitRecord>,
    /// #3377: named list rests the exit plan releases (arm_rests.rs).
    pub(crate) arm_rests: crate::patterns::arm_rests::ArmRests,
    // NOTE: rc_owned and rc_frame_params are BOTH dec'd by the
    // epilogue — a local in the two sets at once is a double free. Use
    // rc_own(), never a raw insert (#1770: a mut-param writeback's
    // Assign made the PARAM an "owner", the epilogue dec'd it twice,
    // and the freed-but-returned buffer's freelist link zeroed its
    // first payload word).
    pub(crate) table: &'a FnTable,
    pub(crate) types: &'a TypeTable,
    pub(crate) calls: &'a mut HashSet<usize>,
    /// The containing function's return slice type — `!` PROPAGATES (not
    /// aborts) in pure fns returning Option/Result, so those are refused.
    pub(crate) fn_ret: Option<SliceTy>,
    pub(crate) cursor_local: u32,
    pub(crate) tmp_i32_local: u32,
    /// Match/unwrap subject scratch. Shared across nesting levels — safe
    /// because a subject is only read during its own tests, which finish
    /// before any nested match/unwrap in a SELECTED arm's body runs.
    /// A GUARDED chain is the exception (a guard lowers between two
    /// tests of one subject), so `lower_match_at` parks that subject in
    /// a hold instead (#2464).
    pub(crate) scr_i32_local: u32,
    pub(crate) scr_i64_local: u32,
    /// Lowering `main`: a propagated `!` error ABORTS (the interp's
    /// main-level Flow::Return(Err) contract — "Error: {msg}" + exit 1).
    pub(crate) in_main: bool,
    /// How many line-buffer builds this body is lexically inside while it
    /// lowers (#2312): 0 = the next build opened here is OUTERMOST in its
    /// function. `line_bounded.rs` reads it with `in_main`.
    pub(crate) build_depth: u32,
    /// Function-value work: funcref-table entries, call_indirect types,
    /// lifted lambdas (W-1/W-2).
    pub(crate) work: &'a FnWork,
    /// Top-let globals ((space, VarId) → wasm global index + type): the
    /// fallback when a Var/Assign misses the locals map. Spaced (#1596):
    /// separately-lowered modules each restart VarIds at 0, so the bare
    /// id is ambiguous — lookups pair it with `var_space`.
    pub(crate) globals: &'a HashMap<crate::GVar, (u32, SliceTy)>,
    /// Hints only: a runtime equality guard is required before specialization.
    pub(crate) global_constants: &'a HashMap<crate::GVar, i64>,
    /// Which VarTable this function's VarIds index (0 = the entry
    /// program, i+1 = `ir.modules[i]`).
    pub(crate) var_space: u32,
    /// Deferred head-only range binds (C-238): VarId → (start local,
    /// end local, inclusive). No block exists for these vars.
    pub(crate) deferred_ranges: &'a HashMap<VarId, (u32, u32, bool)>,
    /// USER code: loop heads / entries / dyn ops charge the deterministic
    /// meter (ALS-DT2). Pool bodies and synthesized helpers never charge.
    pub(crate) metered: bool,
    /// C-319 shared-cell vars: the local holds a one-slot heap cell's
    /// ADDRESS; reads load through it, writes store through it.
    pub(crate) cells: &'a std::collections::HashSet<VarId>,
    /// #3691: the frame's tombstone vars (map_remove.rs) — a read settles
    /// their block unless `raw_map_read` (a keyed read through the index).
    pub(crate) tomb_vars: &'a std::collections::HashSet<VarId>,
    pub(crate) raw_map_read: bool,
    /// #4208: the receiver nodes (by address) of the functional removes
    /// being lowered in tail position of their var's rebind or fold step
    /// (`map_remove::tail_removes_of`) — only these may leave holes.
    pub(crate) tomb_tail: std::collections::HashSet<usize>,
    /// #3104 / #3337: what the statement being lowered may MOVE
    /// (writeback_move.rs) — set by the block walk, taken by the assign
    /// (the temp) and by the call site (the vars handed to `mut` params).
    pub(crate) moves: crate::writeback_move::BlockMoves,
    /// C-320: Some((saved_local, depth_entry_local)) when this fn is a
    /// region ARM — a cut here runs the exit bookkeeping its early
    /// return would otherwise skip (guarded by depth > depth-at-entry,
    /// so a post-exit cut never double-books).
    pub(crate) region_repair: Option<(u32, u32)>,
    /// Some((extra, break_delta)) inside a loop body: `extra` counts the
    /// statement-walker labels opened since the loop's continue target,
    /// so `continue` = br(extra) and `break` = br(extra + break_delta).
    /// Statement-position if / guard / match arms count their labels in
    /// (#2745); VALUE position (`lower`) suspends it to None — a jump
    /// there walls honestly.
    pub(crate) loop_ctl: Option<(u32, u32)>,
    /// #2319: VarId → the i64 local holding that list's ELEMENT COUNT,
    /// loaded once before a loop the scan proved never rebinds it
    /// (len_hoist.rs). A bounds check inside the loop reads the local
    /// instead of re-loading and dividing the length per access. Only the
    /// count is cached — the block ADDRESS is re-read every time, so a COW
    /// copy under an element store stays correct.
    pub(crate) hoisted_counts: HashMap<VarId, u32>,
    pub(crate) room_limits: HashMap<(VarId, u8), u32>,
    /// #2150: VarId → the i32 flag a loop cleared before entry for a list
    /// it reaches only through element reads and stores (cow_hoist.rs). A
    /// store judges copy-on-write only while the flag is clear, then sets it.
    pub(crate) cow_flags: HashMap<VarId, u32>,
    /// #2980: lists a counting loop judged copy-on-write in its preheader
    /// (cow_hoist.rs, the pre-judge) — their stores inside it skip the judge.
    pub(crate) cow_prejudged: HashSet<VarId>,
    pub(crate) judged_global: Option<VarId>,
    /// #3345: bounds facts (bounds_facts.rs; `None` = off), payload pointers (payload_ptr.rs).
    pub(crate) bounds_facts: Option<Vec<(VarId, VarId, i64)>>,
    pub(crate) payload_ptrs: HashMap<VarId, u32>,
    /// #4611: integer range facts (int_range.rs) — `Int` locals' known
    /// intervals where the code being lowered runs.
    pub(crate) int_ranges: HashMap<VarId, crate::int_range::Range>,
    pub(crate) len_floors: HashMap<VarId, i64>,
    /// #4611: the entry ranges a `while` statement hands its loop, keyed
    /// by the address of the loop's condition (int_range.rs).
    pub(crate) loop_entry_ranges: Option<(usize, HashMap<VarId, crate::int_range::Range>)>,
    /// One-shot tail-position marker: set by `lower_tail`, TAKEN at
    /// `lower`'s entry so it never leaks into operand lowering. A direct
    /// call in tail position with a matching return type emits
    /// `return_call` — constant stack for deep (incl. mutual) recursion.
    pub(crate) in_tail: bool,
    /// The Try / Unwrap see-through armed this tail (below): the Named
    /// arm MUST `return_call` — the wrap path after it is dead code.
    /// Taken by lower_call_at.
    pub(crate) try_see_through: bool,
    /// #1696 phase A: armed by lower_fn when the straightline gate
    /// admits the body — the Bind route and the epilogue record their
    /// RC events here; the certificate is pushed to the witness sink.
    pub(crate) witness: Option<crate::witness::WitnessRecorder>,
    /// Positive while lowering an if/match arm. A droppable PARAM reassigned
    /// under a branch has no sound ownership story (one path frees the
    /// caller's block, the other keeps it — #1688 shipped wrong bytes
    /// silently); the C-132 fold removes the shapes it can prove, and
    /// `lower_assign` WALLS the rest via this counter.
    pub(crate) branch_depth: u32,
    /// The module this function belongs to (None = entry program) —
    /// intra-module Named calls resolve module-qualified FIRST.
    pub(crate) cur_module: Option<&'a str>,
    pub(crate) hold_i32_base: u32,
    pub(crate) hold_i32_depth: u32,
    pub(crate) hold_i64_base: u32,
    pub(crate) hold_i64_depth: u32,
    pub(crate) hold_f64_base: u32,
    pub(crate) hold_f64_depth: u32,
    pub(crate) scr_f64_local: u32,
    /// ALS-C11 (ADR-0039): the comparison being emitted is the collection
    /// key equality (Set membership, Map key lookup), not `==` — its Float
    /// leaf equates every NaN. Set only inside a key-equality helper body.
    pub(crate) key_eq: bool,
    pub(crate) f: &'a mut Function,
}

/// Hold-pool sizes: nesting deeper than this is refused, never corrupted.
/// (16: the string scanners — lines/chars/pad — hold up to 7 at once and
/// sit inside expression contexts already holding several.)
pub(crate) const HOLD_I32_POOL: u32 = 24;
pub(crate) const HOLD_I64_POOL: u32 = 16;
pub(crate) const HOLD_F64_POOL: u32 = 8;
/// Borrowed argument temporaries in flight (arm.rs `lower_arg`): one per
/// droppable call-result argument of the module calls currently nested.
pub(crate) const BORROW_POOL: u32 = 8;

impl Emitter<'_> {
    pub(crate) fn hold_i32(&mut self) -> Result<u32, EmitError> {
        if self.hold_i32_depth >= HOLD_I32_POOL {
            return unsup("hold-depth-i32");
        }
        let idx = self.hold_i32_base + self.hold_i32_depth;
        self.hold_i32_depth += 1;
        Ok(idx)
    }

    pub(crate) fn release_i32(&mut self) {
        self.hold_i32_depth -= 1;
    }

    pub(crate) fn hold_i64(&mut self) -> Result<u32, EmitError> {
        if self.hold_i64_depth >= HOLD_I64_POOL {
            return unsup("hold-depth-i64");
        }
        let idx = self.hold_i64_base + self.hold_i64_depth;
        self.hold_i64_depth += 1;
        Ok(idx)
    }

    pub(crate) fn release_i64(&mut self) {
        self.hold_i64_depth -= 1;
    }

    pub(crate) fn hold_f64(&mut self) -> Result<u32, EmitError> {
        if self.hold_f64_depth >= HOLD_F64_POOL {
            return unsup("hold-depth-f64");
        }
        let idx = self.hold_f64_base + self.hold_f64_depth;
        self.hold_f64_depth += 1;
        Ok(idx)
    }

    pub(crate) fn release_f64(&mut self) {
        self.hold_f64_depth -= 1;
    }

    /// xs[i]: bounds-checked element load. Out of bounds takes the exact
    /// native abort frame — `Error: index out of bounds` on stderr, exit 1
    /// (a bare trap here left stderr EMPTY, the cross-target divergence
    /// develop's xtarget gate caught at the commissioning: stdout and exit
    /// matched, the message did not).
    fn lower_index_access(
        &mut self,
        object: &IrExpr,
        index: &IrExpr,
    ) -> Result<SliceTy, EmitError> {
        // #2319: an enclosing loop may have loaded this list's count already.
        let list_var = match &object.kind {
            almide_ir::IrExprKind::Var { id } => Some(*id),
            _ => None,
        };
        let hoisted = list_var.and_then(|id| self.hoisted_count_of(id));
        // #3345: an earlier check of this same `xs[i]` still decides it.
        let known = list_var.is_some_and(|id| self.bounds_known(id, index));
        let elem = match self.lower(object, None)? {
            SliceTy::List(h) => self.types.el(h),
            crate::bytes::BYTES => return self.lower_bytes_index(index, hoisted),
            other => return Err(EmitError::Unsupported(format!("index-of:{other:?}"))),
        };
        let stride = elem.slot_size();
        let hold = self.hold_i32()?;
        self.f.instructions().local_set(hold);
        self.lower(index, Some(INT))?;
        let idx = self.hold_i64()?;
        // #4005: the witness records the check and the read where emitted.
        let site = self.bounds_site(list_var, index);
        if known {
            self.f.instructions().local_set(idx);
        } else {
            self.f.instructions().local_tee(idx);
            self.emit_read_bounds_check(hold, hoisted, stride, site);
        }
        if let Some(id) = list_var {
            self.bounds_note(id, index, !known);
        }
        let off = self.emit_elem_addr(list_var, hold, idx, index, i64::from(stride))?;
        self.load_slot_off(elem, off);
        crate::witness::bounds::access(site, false, self.f);
        self.release_i64();
        self.release_i32();
        Ok(elem)
    }

    /// The read's bounds check of the index on the stack (consumed).
    fn emit_read_bounds_check(&mut self, hold: u32, hoisted: Option<u32>, stride: u32, site: Option<crate::witness::bounds::Site>) {
        let msg = self.pool.intern("index out of bounds");
        // ONE UNSIGNED compare (#2319): `idx >=u count` is `idx < 0 || idx >= count`
        // (a negative i64 reads above any count); two signed compares cost 7 % of
        // spectralnorm's inner loop.
        {
            let mut i = self.f.instructions();
            match hoisted {
                // The count came from the local a loop loaded it into.
                Some(count) => { i.local_get(count); }
                None => {
                    i.local_get(hold).i32_load(len_memarg()).i32_const(stride as i32).i32_div_u();
                    i.i64_extend_i32_u();
                }
            }
            i.i64_ge_u();
            i.if_(BlockType::Empty);
        }
        let then_at = self.arm_anchor_here();
        self.f.instructions().i32_const(msg as i32);
        crate::witness::bounds::check(site, self.f);
        // #2755: out of bounds ABORTS — a recorded abort terminal on its own arm.
        self.witness_branch_open();
        self.witness_branch_arm();
        self.witness_branch_anchor(then_at);
        self.abort_frame();
        let through_at = self.arm_anchor();
        self.witness_branch_arm();
        self.witness_branch_anchor(through_at);
        self.witness_branch_close();
        self.f.instructions().end();
        self.arm_anchor_bind(through_at);
    }

    /// The main-level / pure-fn abort frame for a failed `!`: the exact
    /// native contract — `Error: {msg}` on stderr, exit 1. The message
    /// block address is on the stack.
    pub(crate) fn emit_error_frame_abort(&mut self) {
        let prefix = self.pool.intern("Error: ");
        let hm = self.tmp_i32_local;
        self.f.instructions().local_set(hm);
        self.f.instructions().i32_const(prefix as i32).local_get(hm).call(F_CONCAT);
        self.f
            .instructions()
            .call(F_EPRINTLN_BLOCK)
            .i32_const(1)
            .call(F_EXIT_IMPORT)
            .unreachable();
    }

    /// A hold from the pool matching the slice type's wasm value type.
    pub(crate) fn hold_val(&mut self, ty: SliceTy) -> Result<u32, EmitError> {
        match ty.val_type() {
            ValType::I64 => self.hold_i64(),
            ValType::F64 => self.hold_f64(),
            _ => self.hold_i32(),
        }
    }

    pub(crate) fn release_val(&mut self, ty: SliceTy) {
        match ty.val_type() {
            ValType::I64 => self.release_i64(),
            ValType::F64 => self.release_f64(),
            _ => self.release_i32(),
        }
    }

    /// The WASM-level Result type of a Named callee (the IR `ty` on the
    /// call is the RAW ok type — the effect ABI is a backend layer), or
    /// None when the operand is not a resolvable Named call. Feeds the
    /// Try/Unwrap tail see-through guard.
    fn effect_tail_callee_ret(&self, e: &IrExpr) -> Option<SliceTy> {
        let IrExprKind::Call {
            target: almide_ir::CallTarget::Named { name }, ..
        } = &e.kind
        else {
            return None;
        };
        let name = name.as_str();
        // Mirror lower_call_at's dispatch order: a ctor wins the name.
        if self.types.ctors.contains_key(name) {
            return None;
        }
        let i = self
            .cur_module
            .and_then(|m| self.table.by_name.get(&format!("{m}.{name}")))
            .or_else(|| self.table.by_name.get(name))
            .copied()?;
        let info = &self.table.infos[i];
        if info.refuse.is_some() || info.import.is_some() {
            return None;
        }
        info.ret
    }

    /// Lower `e` in TAIL position (the value becomes the function's
    /// return): direct calls become `return_call`.
    pub(crate) fn lower_tail(
        &mut self,
        e: &IrExpr,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        self.in_tail = true;
        self.lower(e, want)
    }

    pub(crate) fn lower(&mut self, e: &IrExpr, want: Option<SliceTy>) -> Result<SliceTy, EmitError> {
        // VALUE position suspends the loop context (#2745): its labels
        // (value-typed if/block/match) are not counted, and a `break` /
        // `continue` under a partially built operand stack would skip the
        // releases of the temporaries on it — such a jump walls honestly
        // (`expr:Break` / `expr:Continue`) instead of branching to the
        // wrong depth. A loop lowered in here opens its own context.
        let saved = self.loop_ctl.take();
        // A node lowered again is marked by its latest lowering only (#3139).
        self.owned_call_marks.forget(e);
        let r = self.lower_node_or_never(e, want);
        self.loop_ctl = saved;
        crate::decline_site::note(&r, e.span);
        r
    }

    pub(crate) fn lower_node(&mut self, e: &IrExpr, want: Option<SliceTy>) -> Result<SliceTy, EmitError> {
        let tail = std::mem::take(&mut self.in_tail);
        let got = match &e.kind {
            IrExprKind::LitInt { value } => {
                self.f.instructions().i64_const(*value);
                INT
            }
            // `["k": v, …]` — a map literal. Desugars to the SAME
            // insertion-ordered upsert `map.from_list` runs (last write
            // wins on duplicate keys, the interp's insert-per-entry
            // semantics) by synthesizing the pairs list.
            IrExprKind::MapLiteral { entries } => self.lower_map_literal(e, entries, want)?,
            IrExprKind::EmptyMap => {
                let ty = want.map_or_else(|| self.infer(e), Ok)?;
                let SliceTy::Map(..) = ty else {
                    return unsup(&format!("ty-mismatch:empty-map-vs-{ty:?}"));
                };
                // An empty map block: zero entries, same shape map.new emits.
                self.f.instructions().i32_const(0).call(F_ALLOC);
                ty
            }
            // Unit as a VALUE (an effect ok payload, a Unit bind).
            IrExprKind::Unit => {
                self.f.instructions().i32_const(0);
                SliceTy::Unit
            }
            IrExprKind::LitFloat { value } => {
                // A Float32-typed literal narrows AT BIRTH (C-182) —
                // the widened carrier holds the f32-representable value.
                let v = if matches!(e.ty, almide_types::types::Ty::Float32) {
                    *value as f32 as f64
                } else {
                    *value
                };
                self.f.instructions().f64_const(v.into());
                FLOAT
            }
            IrExprKind::LitBool { value } => {
                self.f.instructions().i32_const(i32::from(*value));
                BOOL
            }
            IrExprKind::LitStr { value } => {
                let base = self.pool.intern(value);
                self.f.instructions().i32_const(base as i32);
                STR
            }
            IrExprKind::Var { id } => {
                if let Some(&(idx, ty)) = self.locals.get(id) {
                    self.f.instructions().local_get(idx);
                    self.witness_read(id, idx, ty);
                    if self.cells.contains(id) {
                        self.load_ty_slot(ty, 0);
                    }
                    self.settle_tomb_read(id, ty);
                    ty
                } else if let Some(&(gidx, ty)) = self.globals.get(&(self.var_space, *id)) {
                    self.f.instructions().global_get(gidx);
                    ty
                } else {
                    return unsup("var:unmapped");
                }
            }
            IrExprKind::FnRef { name } => self.lower_fn_ref(e, name, want)?,
            IrExprKind::Lambda { params, body, .. } => {
                self.lower_lambda_value(e, params, body, want)?
            }
            IrExprKind::Fan { exprs } => self.lower_fan_block(e, exprs)?,
            IrExprKind::RuntimeCall { symbol, args } => {
                // The slice SYNTAX `xs[a..b]` desugars to this runtime
                // symbol — one impl with `list.slice` (as in native rt).
                if symbol.as_str() == "almide_rt_list_slice" && args.len() == 3 {
                    match self.arm_scope(|em| em.lower_list_call("slice", args, None))? {
                        Some(t) => t.ty,
                        None => return unsup("rt:list-slice-unit"),
                    }
                } else if symbol.as_str() == "almide_rt_bytes_slice" && args.len() == 3 {
                    // `b[a..<c]` on Bytes: the same runtime fn `bytes.slice` is (#2747).
                    match self.arm_scope(|em| em.lower_bytes_call("slice", args, false))? {
                        Some(t) => t.ty,
                        None => return unsup("rt:bytes-slice-unit"),
                    }
                } else if let Some(t) = self.lower_budget_prim(symbol.as_str(), args)? {
                    t
                } else {
                    return unsup(&format!("rt:{}", symbol.as_str()));
                }
            }
            // TCO sees THROUGH `Try{Call self}` / `Unwrap{Call self}`
            // (#557 / C-069): when the callee's Result type IS this
            // effect fn's Result, propagate-err-or-rewrap-ok is the
            // identity, so the call happens in TRUE tail position
            // (return_call, O(1) stack). Restricted to Named calls —
            // the one arm guaranteed to honor `tail` when ret == fn_ret,
            // so the un-taken wrap path after us is provably dead.
            IrExprKind::Try { expr } | IrExprKind::Unwrap { expr }
                if tail
                    && matches!(self.fn_ret, Some(SliceTy::Result(..)))
                    && self.effect_tail_callee_ret(expr) == self.fn_ret =>
            {
                self.in_tail = true;
                self.try_see_through = true;
                self.lower(expr, self.fn_ret)?;
                // The Named arm return_calls (ret == fn_ret by the guard),
                // so control NEVER returns here — the stack is polymorphic
                // and the dead wrap path after us only needs to type-check.
                // Report the surrounding expectation, not the Result.
                match want.or_else(|| slice_ty_of(&e.ty, self.types)) {
                    Some(t) => t,
                    None => return unsup("try-tail-untyped"),
                }
            }
            IrExprKind::Call { target, args, .. } => {
                // The expr's own checker type first; the SURROUNDING
                // expectation as fallback — a generic ctor in argument
                // position (FNil inside FCons) has an unresolved own
                // type but a fully-instanced want.
                let hint = slice_ty_of(&e.ty, self.types).or(want);
                match self.lower_call_at(target, args, tail, hint)? {
                    Some(ty) => ty,
                    // A void call in value position under a Unit want:
                    // materialize the unit value.
                    None if want == Some(SliceTy::Unit) => {
                        self.f.instructions().i32_const(0);
                        SliceTy::Unit
                    }
                    // A diverging call in a value-producing arm (#2769:
                    // `if c then panic(m) else v`) or operand (#3144): the
                    // stack is polymorphic past it, so it types as whatever
                    // its slot expects (`diverge.rs`).
                    None if is_diverging_call(target) || e.ty == almide_types::types::Ty::Never => {
                        self.diverged_call_value(target, want)?
                    }
                    None => return unsup("call-unit-in-value"),
                }
            }
            IrExprKind::UnOp { op, operand } => match op {
                UnOp::NegInt => {
                    self.f.instructions().i64_const(0);
                    self.lower(operand, Some(INT))?;
                    self.f.instructions().i64_sub();
                    // #4163: a sized int's negation wraps at its width, as binary `-` does.
                    self.emit_narrow_wrap(&e.ty, &operand.ty);
                    INT
                }
                UnOp::Not => {
                    self.lower(operand, Some(BOOL))?;
                    self.f.instructions().i32_eqz();
                    BOOL
                }
                UnOp::NegFloat => {
                    self.lower(operand, Some(FLOAT))?;
                    self.f.instructions().f64_neg();
                    FLOAT
                }
            },
            IrExprKind::BinOp { op, left, right } => self.lower_binop(*op, left, right)?,
            IrExprKind::Block { stmts, expr } => {
                // The statement walk's moves (#3104, #3337) hold in value
                // position too: a non-Unit `mut` call's write-back block.
                self.lower_block_stmts(stmts, expr.as_deref())?;
                let Some(t) = expr else { return unsup("expr:Block-no-tail") };
                self.in_tail = tail;
                let outer = self.judged_global;
                self.judged_global = self.judged_after(stmts.last(), t).or(outer);
                let got = self.lower(t, want);
                self.judged_global = outer;
                got?
            }
            IrExprKind::If { .. } | IrExprKind::Match { .. } => {
                self.lower_control(e, want, tail)?
            }
            // Value-position interpolation: build in the line buffer, then
            // capture as a real block; the cursor global restores so the
            // buffer region is reusable (and nested builds stay sound).
            IrExprKind::StringInterp { parts } => {
                let start = self.lower_interp_build(parts)?;
                self.f
                    .instructions()
                    .local_get(start)
                    .local_get(self.cursor_local)
                    .call(F_BUF_TO_BLOCK)
                    .local_get(start)
                    .global_set(G_LINE_CURSOR);
                // The build clobbered the shared cursor local — restore it
                // to the captured region's start, or an ENCLOSING display
                // append lands past the inner bytes and doubles the text
                // (fuzz seeds 1/7/9/… the day the display engine landed).
                self.f
                    .instructions()
                    .local_get(start)
                    .local_set(self.cursor_local);
                self.release_i32();
                STR
            }
            _ => self.lower_data(e, want)?,
        };
        self.settle_want(e, got, want)
    }

    /// Data-shaped values: sum constructors, unwraps, records, lists.
    /// (Split from `lower` for complexity budget; the `want` check happens
    /// in `lower`'s shared tail.)
    pub(crate) fn lower_data(
        &mut self,
        e: &IrExpr,
        want: Option<SliceTy>,
    ) -> Result<SliceTy, EmitError> {
        let got = match &e.kind {
            _ if is_sum_shape(&e.kind) => self.lower_sum(e, want)?,
            _ if matches!(
                &e.kind,
                IrExprKind::Record { .. }
                    | IrExprKind::SpreadRecord { .. }
                    | IrExprKind::Member { .. }
                    | IrExprKind::Tuple { .. }
                    | IrExprKind::TupleIndex { .. }
            ) => self.lower_record(e, want)?,
            IrExprKind::Range { start, end, inclusive } => {
                self.lower_range_value(start, end, *inclusive, want)?
            }
            // List literal: alloc, then store each element through a hold
            // local (kept live across element lowering — the pool makes
            // nesting safe by construction).
            IrExprKind::List { elements } => {
                let (hty, elem, h) = match want.map_or_else(|| self.infer(e), Ok)? {
                    SliceTy::List(h) => (SliceTy::List(h), self.types.el(h), h),
                    other => return unsup(&format!("ty-mismatch:list-vs-{other:?}")),
                };
                let stride = elem.slot_size();
                let hold = self.hold_i32()?;
                self.f
                    .instructions()
                    .i32_const((elements.len() as u32 * stride) as i32)
                    .call(F_ALLOC)
                    .local_set(hold);
                // #4013: a construction site; each slot is recorded as its store is emitted.
                let site = crate::witness::init::site(almide_layout::PAYLOAD, stride, elements.len(), h.index() as u32, self.f);
                for (i, el) in elements.iter().enumerate() {
                    self.f.instructions().local_get(hold);
                    self.lower(el, Some(elem))?;
                    self.rc_share_guard(el, elem);
                    self.witness_store(el, elem);
                    self.store_ty_slot(elem, i as u32 * stride);
                    crate::witness::init::store(site, i, self.f);
                }
                self.f.instructions().local_get(hold);
                self.release_i32();
                hty
            }
            // m[k]: exactly map.get — a miss is `none`, never an abort
            // (the interp's map_lookup contract).
            IrExprKind::MapAccess { object, key } => {
                // Pinned: clones whose marks are keyed by address (#3143).
                let args = self.owned_call_marks.pin_args(vec![(**object).clone(), (**key).clone()]);
                // #2755: audited like the `map.get` call it is (calls_modules.rs).
                let before = self.witness.as_ref().map(|w| w.arg_hooks());
                match self.arm_scope(|em| {
                    let l = em.lower_map_call("get", &args, want)?;
                    if let Some(before) = before {
                        em.witness_module_result("map.get", &args, before);
                    }
                    Ok(l)
                })? {
                    // #2969: the arm's fresh Option cell is this node's —
                    // marked, or a bind takes a second credit on it.
                    Some(t) => {
                        if t.own == crate::arm::Own::Owned {
                            self.owned_call_marks.mark(e);
                        }
                        t.ty
                    }
                    None => return unsup("map-access-void"),
                }
            }
            IrExprKind::IndexAccess { object, index } => self.lower_index_access(object, index)?,
            // Refused ON PURPOSE (C-268: a typed hole carries no cross-target
            // promise), reachable or not — the durable E082 repro pins this.
            IrExprKind::Todo { .. } => return unsup("expr:Todo"),
            other => return unsup(&format!("expr:{}", expr_kind_name(other))),
        };
        Ok(got)
    }

    pub(crate) fn store_ty_slot(&mut self, t: SliceTy, payload_relative: u32) {
        let m = slot_memarg(payload_relative);
        match t.val_type() {
            ValType::I64 => self.f.instructions().i64_store(m),
            ValType::F64 => self.f.instructions().f64_store(m),
            _ => self.f.instructions().i32_store(m),
        };
    }

    pub(crate) fn load_ty_slot(&mut self, t: SliceTy, payload_relative: u32) {
        let m = slot_memarg(payload_relative);
        match t.val_type() {
            ValType::I64 => self.f.instructions().i64_load(m),
            ValType::F64 => self.f.instructions().f64_load(m),
            _ => self.f.instructions().i32_load(m),
        };
    }

    // ── inference (non-emitting) ────────────────────────────────────────

    /// Non-emitting slice-type resolution — used where wasm needs a block
    /// type before an arm is lowered. Reads the CHECKER's annotation
    /// (`IrExpr.ty`), the authoritative type on every node; an unmappable
    /// annotation is an honest reason, and `lower`'s own result is still
    /// verified against the hint afterwards (defense in depth).
    pub(crate) fn infer(&self, e: &IrExpr) -> Result<SliceTy, EmitError> {
        match slice_ty_of(&e.ty, self.types) {
            Some(t) => Ok(t),
            None => unsup(&format!("infer-ty:{}", ty_name(&e.ty))),
        }
    }
}

#[path = "emitter_control.rs"]
mod control;
use control::is_sum_shape;
