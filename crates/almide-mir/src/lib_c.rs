
/// A function parameter: a value the caller supplies, with its [`Repr`]. A heap
/// param is BORROWED (the v1 calling convention): the CALLER retains ownership
/// and releases it; the callee gets a live handle but no owned reference. So a
/// param contributes NO `+1` to the ownership certificate — an owned-param `+1`
/// would be synthetic (no runtime `Alloc`/`rc_inc` backs it), the gate-blind
/// use-after-free class. A body that needs to consume or return a param must
/// first `Dup` it (acquire its own reference). A scalar param carries no
/// ownership. (Per-param move-mode signatures are a later refinement.)
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MirParam {
    pub value: ValueId,
    pub repr: Repr,
}

/// A MIR function: params, a flat ownership-explicit op sequence, and an
/// optional returned value (moved out — a [`Op::Consume`] of `ret` is implied at
/// the boundary).
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct MirFunction {
    pub name: String,
    pub params: Vec<MirParam>,
    pub ops: Vec<Op>,
    pub ret: Option<ValueId>,
    /// The host [`Capability`]s this function is PERMITTED to reach (its effect
    /// signature, lowered). The capability witness checks the capabilities the
    /// body actually uses against this declared bound — accept ⟹ no undeclared
    /// host effect (proofs/CapabilityBound.v). Empty = a pure/sandboxed function.
    pub declared_caps: Vec<Capability>,
    /// RENDER-ONLY side table: a value → the i64-SLOT INDICES that hold an OWNED heap
    /// handle, for a MIXED scalar+heap record/tuple block (e.g. `R { name: String, n: Int }`
    /// = `[0]`). It refines the recursive free of an [`Op::DropListStr`] on such a value:
    /// instead of the uniform "free EVERY slot" loop (correct only for a homogeneous
    /// `List[String]`), the render frees exactly these slots, then the block. A value
    /// ABSENT from this table keeps the uniform-loop behavior (`List[String]` / all-heap
    /// aggregate). This carries NO ownership semantics — the certificate sees a `DropListStr`
    /// as the SAME single `d` regardless (each heap field was already accounted `m`/consumed
    /// at its move-in store), exactly as for `List[String]`. So it is a pure rendering
    /// refinement (like the `DropValue` tag dispatch) — NOT a new op or certificate event.
    pub heap_slot_masks: BTreeMap<ValueId, Vec<usize>>,
    /// The MOVE parameters (#4006 class P, `native_move_params`): heap params
    /// the caller hands its reference over to at the call, so the body starts
    /// holding one (rc 1) instead of borrowing (rc 0). Every other heap param
    /// keeps the borrow convention above. Empty unless the native render's
    /// pass made one; the certificate states each param's mode
    /// (`certificate_native_calls`, proofs/NativeCalls.v).
    pub owned_params: BTreeSet<ValueId>,
    /// The IN-OUT parameters (`native_inout`): a `mut` heap param the caller
    /// lends for the call (`&mut` on this render). The body holds it as an
    /// owned slot — it may release the old object and rebind the slot in
    /// place — and hands the slot's object back with a `Consume` at every
    /// exit, so the reference the caller lent now names the slot's final
    /// object. The caller neither moves nor copies the argument (mode 0 in
    /// the native-calls witness); the callee's line opens with the lent `i`
    /// and closes with that hand-back `m`.
    pub inout_params: BTreeSet<ValueId>,
    /// The op indices of the call-site MOVES: a `Consume` right after a
    /// `CallFn` that hands that argument to a move parameter of its callee.
    /// The certificate writes these as the call-site move-out `M` on the
    /// argument's line, which proofs/NativeCalls.v binds to the site.
    pub call_moves: BTreeSet<usize>,
    /// RENDER-ONLY side table: an aggregate allocation → its declared type
    /// (spelled as `render_native_rec::block_key`). The native render uses
    /// that type's struct, enum or container, including an inlined Value
    /// constructor. The block's ops and the certificate are unchanged.
    pub aggregate_blocks: BTreeMap<ValueId, String>,
    /// RENDER-ONLY side table: a scalar value a straight-line reassignment of
    /// a `var` bound → the value that `var` was declared with. The native
    /// render declares the new local where the `var` was declared, so mutable
    /// locals keep their source order (`native_slot_order`). No op and no
    /// certificate event reads it.
    pub slot_origins: BTreeMap<ValueId, ValueId>,
}

/// A whole MIR program.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct MirProgram {
    pub functions: Vec<MirFunction>,
    /// `pub fn` export roots (#457 — the fns the v0 emitter also exports). Each entry:
    /// (export_name — the `@export(wasm, "sym")` override or the fn name, internal fn
    /// name, per-param is_float, ret: None = void / Some(is_float)). A Float-bearing
    /// signature renders through a thin `f64.reinterpret_i64` wrapper so the export
    /// presents REAL f64s (the v0 ABI) while the internal fn keeps the i64-bits
    /// convention. Populated by the pipeline from the MAIN program's Public non-test
    /// non-generic functions; empty everywhere else.
    pub exports: Vec<(String, String, Vec<bool>, Option<bool>)>,
    /// The number of MUTABLE module-level `var` storage slots. Slot `i` lives at linear
    /// address [`mg_slot_addr`]`(i)` — the 8-byte region `[MG_SLOT_BASE, MG_SLOT_BASE +
    /// 8*count)` carved between the print line buffer (which ends at `MG_SLOT_BASE`) and
    /// the bump allocator (whose base the renderer shifts to `MG_SLOT_BASE + 8*count`).
    /// A count of 0 renders byte-identically to a program with no mutable globals.
    pub mutable_global_count: u32,
}

/// The base linear-memory address of the mutable-global slot region (== the renderer's
/// `HEAP_BASE`; with no mutable globals the bump allocator starts exactly here).
pub const MG_SLOT_BASE: u32 = 8192;

pub(crate) const fn mg_slot_addr(index: u32) -> u32 {
    MG_SLOT_BASE + 8 * index
}

/// What an ownership violation is.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum ViolationKind {
    /// A `drop` of a value whose owner count is already 0.
    DoubleFree,
    /// A `dup`/`borrow`/`make_unique`/`pure`-use of a freed value.
    UseAfterFree,
    /// A `consume` of a value already moved out (count 0).
    UseAfterMove,
    /// A heap value still owned (count > 0) at function end.
    Leak,
    /// The two arms of an `IfThen`/`Else`/`EndIf` branch leave an object at
    /// DIFFERENT owner counts — whichever way the branch goes at runtime, the
    /// later accounting is wrong for the other path (a path-dependent leak or
    /// double-free). Mirrors the proven checker's `CBranch` agreement rule.
    BranchDisagreement,
}

/// A located ownership violation.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Violation {
    /// Index into `func.ops`; equals `ops.len()` for an end-of-function leak.
    pub op_index: usize,
    pub value: ValueId,
    pub kind: ViolationKind,
}

struct OwnershipScan {
    object_of: FlatMap<ValueId>,
    rc: FlatMap<i64>,
    dead: FlatMap<bool>,
    borrowed: BTreeSet<ValueId>,
    branches: Vec<BranchFrame>,
    violations: Vec<Violation>,
    diverged: bool,
    addr_of: FlatMap<ValueId>,
    child_parent: BTreeMap<ValueId, ValueId>,
    out_of_path: BTreeSet<ValueId>,
    rebound: BTreeSet<ValueId>,
    rebound_frames: Vec<(BTreeSet<ValueId>, BTreeSet<ValueId>)>,
    carriers: BTreeSet<ValueId>,
    consts: BTreeMap<ValueId, i64>,
    slot_roots: BTreeMap<ValueId, i64>,
    carried: BTreeMap<ValueId, ValueId>,
    owning_merges: std::collections::HashSet<ValueId>,
    slot_objects: u32,
    cow_dups: BTreeSet<ValueId>,
}

    struct BranchFrame {
        entry_rc: FlatMap<i64>,
        entry_dead: FlatMap<bool>,
        entry_object_of: FlatMap<ValueId>,
        entry_keys: Vec<ValueId>,
        then_exit: Option<ArmExit>,
        dst: Option<ValueId>,
        moved_in: bool,
        then_diverged: bool,
    }

impl OwnershipScan {
    fn step_add_address_alias(&mut self, dst: ValueId, a: ValueId, b: ValueId) {
        match (self.object_of.get(&a).copied(), self.object_of.get(&b).copied()) {
            (Some(o), None) | (None, Some(o)) => {
                self.object_of.insert(dst, o);
            }
            _ => {}
        }
        if self.rebound.contains(&a) || self.rebound.contains(&b) {
            self.rebound.insert(dst);
        }
        match (self.address_object(a), self.address_object(b)) {
            (Some(o), None) | (None, Some(o)) => {
                self.addr_of.insert(dst, o);
            }
            _ => {}
        }
    }

    fn step(&mut self, i: usize, op: &Op) {
        self.check_defined_uses(i, op);
        if let Op::ConstInt { dst, value } = op {
            self.record_const(*dst, *value);
        }
        self.step_op(i, op);
        self.end_slot_roots(op);
    }

    fn step_op(&mut self, i: usize, op: &Op) {
        match op {
            Op::Charge { .. } => {}
            Op::ChargeDyn { src, .. } => self.check_borrowed_use(i, *src),
            Op::Alloc { dst, repr, .. } => {
                debug_assert!(repr.is_heap(), "Alloc of a non-heap repr is malformed MIR");
                self.own_fresh_object(*dst);
            }
            Op::ListLit { dst, .. } => self.own_fresh_object(*dst),
            Op::ListGetScalar { list, .. } | Op::ListSetScalar { list, .. } => {
                self.check_borrowed_use(i, *list)
            }
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b } => {
                self.step_add_address_alias(*dst, *a, *b)
            }
            Op::Const { dst: _ }
            | Op::ConstInt { .. }
            | Op::FuncRef { .. }
            | Op::IntBinOp { .. }
            | Op::LoopStart
            | Op::LoopBreakUnless { .. }
            | Op::LoopEnd => {}
            Op::Dup { dst, src } => self.acquire_reference(i, *dst, *src),
            Op::Drop { v }
            | Op::DropListStr { v }
            | Op::DropValue { v }
            | Op::DropListValue { v }
            | Op::DropListStrValue { v }
            | Op::DropListStrStr { v }
            | Op::DropListIntStr { v }
            | Op::DropListStrInt { v }
            | Op::DropResultListValue { v }
            | Op::DropResultValue { v }
            | Op::DropResultStrInt { v }
            | Op::DropResultValueInt { v }
            | Op::DropResultListValueInt { v }
            | Op::DropResultListStrInt { v }
            | Op::DropResultListStr { v }
            | Op::DropListListStr { v }
            | Op::DropVariant { v, .. }
            | Op::DropWrapperRec { v, .. } => {
                self.release_or_report(i, *v, ViolationKind::DoubleFree)
            }
            Op::Consume { v } => self.release_or_report(i, *v, ViolationKind::UseAfterMove),
            Op::Borrow { v } | Op::MakeUnique { v } => self.check_borrowed_use(i, *v),
            Op::Pure { dst: _, uses } => self.check_pure_uses(i, uses),
            Op::Call { args, dst, result, .. }
            | Op::CallFn { args, dst, result, .. }
            | Op::CallImport { args, dst, result, .. }
            | Op::CallIndirect { args, dst, result, .. } => {
                self.borrow_call_args_and_own_result(i, args, dst, result)
            }
            Op::IfThen { dst, .. } => self.enter_branch_frame(*dst),
            Op::Else { val } => self.switch_to_else_arm(*val),
            Op::EndIf { val } => self.join_branch_arms(i, *val),
            Op::Prim { kind: PrimKind::RegionRestore, args, .. } if !args.is_empty() => {
                self.release_or_report(i, args[0], ViolationKind::DoubleFree)
            }
            Op::Prim { kind, dst, args } => {
                self.check_dereference(i, kind, *dst, args);
                self.apply_prim_rc_event(kind, dst, args)
            }
            Op::SetLocal { local, src } => self.rebind_local_slot(*local, *src),
            Op::Return { val } => self.diverge_return(i, *val),
        }
    }

    fn diverge_return(&mut self, i: usize, val: Option<ValueId>) {
        if let Some(v) = val {
            if self.object_of.contains_key(&v)
                && release(&self.object_of, &mut self.rc, &mut self.dead, &self.borrowed, v)
                    .is_err()
            {
                self.violations.push(violation(i, v, ViolationKind::UseAfterMove));
            }
        }
        for (o, c) in self.rc.iter() {
            if *c > 0 {
                self.violations.push(violation(i, *o, ViolationKind::Leak));
            }
        }
        self.diverged = true;
    }

    fn own_fresh_object(&mut self, dst: ValueId) {
        self.object_of.insert(dst, dst);
        self.rc.insert(dst, 1);
        self.dead.insert(dst, false);
    }

    fn check_borrowed_use(&mut self, i: usize, v: ValueId) {
        if self.live(v).is_none() {
            self.violations.push(violation(i, v, ViolationKind::UseAfterFree));
        }
    }

    fn acquire_reference(&mut self, i: usize, dst: ValueId, src: ValueId) {
        if let Some(o) = self.live(src) {
            if self.cow_copy(dst, o) {
                return;
            }
            *self.rc.entry(o).or_insert(0) += 1;
            self.object_of.insert(dst, o);
            self.dead.insert(dst, false);
        } else {
            self.violations.push(violation(i, src, ViolationKind::UseAfterFree));
        }
    }

    fn release_or_report(&mut self, i: usize, v: ValueId, on_failure: ViolationKind) {
        match release(&self.object_of, &mut self.rc, &mut self.dead, &self.borrowed, v) {
            Ok(()) => {}
            Err(()) => self.violations.push(violation(i, v, on_failure)),
        }
    }

    fn check_pure_uses(&mut self, i: usize, uses: &[ValueId]) {
        for v in uses {
            if self.object_of.contains_key(v)
                && self.live(*v).is_none()
            {
                self.violations.push(violation(i, *v, ViolationKind::UseAfterFree));
            }
        }
    }

    fn borrow_call_args_and_own_result(
        &mut self,
        i: usize,
        args: &[CallArg],
        dst: &Option<ValueId>,
        result: &Option<Repr>,
    ) {
        for a in args {
            if let CallArg::Handle(v) = a {
                if !self.call_arg_live(*v) {
                    self.violations.push(violation(i, *v, ViolationKind::UseAfterFree));
                }
            }
        }
        if let (Some(d), Some(r)) = (dst, result) {
            if r.is_heap() {
                self.own_fresh_object(*d);
            }
        }
    }

    fn enter_branch_frame(&mut self, dst: Option<ValueId>) {
        self.enter_rebound_frame();
        self.branches.push(BranchFrame {
            entry_rc: self.rc.clone(),
            entry_dead: self.dead.clone(),
            entry_object_of: self.object_of.clone(),
            entry_keys: self.defined_keys(),
            then_exit: None,
            dst,
            moved_in: false,
            then_diverged: false,
        });
    }

    fn switch_to_else_arm(&mut self, val: Option<ValueId>) {
        let diverged = std::mem::take(&mut self.diverged);
        let moved = if diverged { false } else { self.merge_val_move(val) };
        self.leave_rebound_arm(false);
        if let Some(entry) = self.branches.last_mut().map(|fr| std::mem::take(&mut fr.entry_keys)) {
            self.retire_arm_keys(&entry);
            self.branches.last_mut().expect("the open branch").entry_keys = entry;
        }
        if let Some(fr) = self.branches.last_mut() {
            fr.moved_in |= moved;
            fr.then_diverged = diverged;
            fr.then_exit = Some((
                std::mem::replace(&mut self.rc, fr.entry_rc.clone()),
                std::mem::replace(&mut self.dead, fr.entry_dead.clone()),
                std::mem::replace(&mut self.object_of, fr.entry_object_of.clone()),
            ));
        }
    }

    fn join_branch_arms(&mut self, i: usize, val: Option<ValueId>) {
        let pending = std::mem::take(&mut self.diverged);
        let moved = if pending { false } else { self.merge_val_move(val) };
        self.leave_rebound_arm(true);
        if let Some(mut fr) = self.branches.pop() {
            self.retire_arm_keys(&fr.entry_keys);
            let else_seen = fr.then_exit.is_some();
            let (then_diverged, else_diverged) = if else_seen {
                (fr.then_diverged, pending)
            } else {
                (fr.then_diverged || pending, false)
            };
            fr.moved_in |= moved;
            let dst = fr.dst.filter(|_| fr.moved_in);
            match (then_diverged, else_diverged) {
                (false, false) => {}
                (true, false) => {
                    if !else_seen {
                        self.rc = fr.entry_rc;
                        self.dead = fr.entry_dead;
                        self.object_of = fr.entry_object_of;
                    }
                    if let Some(d) = dst {
                        self.own_merge(d);
                    }
                    return;
                }
                (false, true) => {
                    let (then_rc, then_dead, then_obj) = self.take_then_arm_exit(fr);
                    self.rc = then_rc;
                    self.dead = then_dead;
                    self.object_of = then_obj;
                    if let Some(d) = dst {
                        self.own_merge(d);
                    }
                    return;
                }
                (true, true) => {
                    self.rc = fr.entry_rc;
                    self.dead = fr.entry_dead;
                    self.object_of = fr.entry_object_of;
                    self.diverged = true;
                    return;
                }
            }
            let entry = else_seen.then(|| (std::mem::take(&mut fr.entry_object_of), std::mem::take(&mut fr.entry_rc)));
            let (mut then_rc, then_dead, mut then_obj) = self.take_then_arm_exit(fr);
            if self.rebound_apart(&then_dead, &then_obj) {
                let (objects, counts) = entry.as_ref().map_or((&self.object_of, &self.rc), |(o, r)| (o, r));
                let entry_objects: BTreeSet<ValueId> = objects.values().chain(counts.keys()).copied().collect();
                self.unify_rebound_slots(&entry_objects, &mut then_rc, &then_dead, &mut then_obj);
            }
            self.check_branch_agreement(i, &then_rc);
            self.merge_branch_exits(then_rc, then_dead);
            self.object_of = then_obj.merged(&self.object_of, |_, els| *els);
            if let Some(d) = dst {
                self.own_merge(d);
            }
        }
    }

    fn merge_val_move(&mut self, val: Option<ValueId>) -> bool {
        let Some(v) = val else { return false };
        let Some(&o) = self.object_of.get(&v) else { return false };
        if self.dead.get(&v).copied().unwrap_or(true) {
            return true;
        }
        if self.rc.get(&o).copied().unwrap_or(0) >= 1 {
            let _ = release(&self.object_of, &mut self.rc, &mut self.dead, &self.borrowed, v);
            return true;
        }
        false
    }

    fn take_then_arm_exit(&mut self, fr: BranchFrame) -> ArmExit {
        match fr.then_exit {
            Some(t) => t,
            None => {
                (
                    std::mem::replace(&mut self.rc, fr.entry_rc),
                    std::mem::replace(&mut self.dead, fr.entry_dead),
                    std::mem::replace(&mut self.object_of, fr.entry_object_of),
                )
            }
        }
    }

    /// Whether a slot live on both arms names a different object on each.
    fn rebound_apart(&self, then_dead: &FlatMap<bool>, then_obj: &FlatMap<ValueId>) -> bool {
        then_obj.beside(&self.object_of).any(|(h, oa, ob)| {
            matches!((oa, ob), (Some(a), Some(b)) if a != b)
                && !then_dead.get(&h).copied().unwrap_or(true)
                && !self.dead.get(&h).copied().unwrap_or(true)
        })
    }

    fn unify_rebound_slots(
        &mut self,
        entry_objects: &BTreeSet<ValueId>,
        then_rc: &mut FlatMap<i64>,
        then_dead: &FlatMap<bool>,
        then_obj: &mut FlatMap<ValueId>,
    ) {
        let slots: Vec<ValueId> = then_obj.keys().copied().collect();
        for h in slots {
            let Some(&oa) = then_obj.get(&h) else { continue };
            let Some(&ob) = self.object_of.get(&h) else { continue };
            let live_both = !then_dead.get(&h).copied().unwrap_or(true)
                && !self.dead.get(&h).copied().unwrap_or(true);
            if oa == ob || !live_both {
                continue;
            }
            if !entry_objects.contains(&oa) {
                rename_object(then_obj, then_rc, oa, ob);
            } else if !entry_objects.contains(&ob) {
                rename_object(&mut self.object_of, &mut self.rc, ob, oa);
            } else {
                self.move_slot_reference(h, (oa, ob), then_rc, then_obj);
            }
        }
    }

    fn check_branch_agreement(&mut self, i: usize, then_rc: &FlatMap<i64>) {
        for (k, a, b) in then_rc.beside(&self.rc) {
            if a.copied().unwrap_or(0) != b.copied().unwrap_or(0) {
                self.violations.push(violation(i, k, ViolationKind::BranchDisagreement));
            }
        }
    }

    fn merge_branch_exits(
        &mut self,
        then_rc: FlatMap<i64>,
        then_dead: FlatMap<bool>,
    ) {
        self.rc = then_rc.merged(&self.rc, |a, b| *a.max(b));
        self.dead = then_dead.merged(&self.dead, |a, b| *a || *b);
    }
}

include!("lib_c_scan.rs");

include!("lib_d.rs");
include!("lib_p2.rs");
