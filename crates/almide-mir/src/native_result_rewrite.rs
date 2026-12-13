//! NATIVE-ONLY Result carrier rewrite (T1-3).
//!
//! PRODUCERS are semantic since the result-family-from-type "desugar once"
//! slice: the materializers emit `Alloc { init: ResOkScalar }` /
//! `Alloc { init: ResErrStr }` (one op each), and this pass maps them 1:1 onto
//! `PrimKind::ResMakeOk` / `ResMakeErrStr` — a TOTAL single-op match. The
//! producer-window recognizer this replaced (a 5–6-op speculative pattern
//! match over ConstInt/Alloc/Handle/Store sequences, with #1100 buffering and
//! rollback) is GONE: it broke whenever a materializer's op sequence changed
//! shape (the 2026-08-14 fuel-lane wall was exactly that), which was the
//! definition of the disease. A materializer that has not been converted to a
//! semantic init keeps emitting raw block ops; they pass through untouched and
//! WALL at the native render exactly as an abandoned window always did —
//! unrecognized never means wrong.
//!
//! CONSUMERS are still recognized syntactically (small, stable shapes the
//! match lowering emits over an already-tracked res value):
//!
//!   consumer tag:         Handle H(r) → Load4(H+4)
//!   consumer ok payload:  Load8(H+12)
//!   consumer err payload: LoadHandle(H+12)
//!
//! rewritten to `ResTag` / `ResOkScalar` / `ResErrStr`, which the native
//! renderer maps onto a Rust `Result<i64, String>` local (`NTy::Res`).
//!
//! This pass runs ONLY on the native leg, after lowering and before
//! verification/render. Ownership accounting is preserved: the Err STRING's
//! `Alloc`/`Consume` pair stays (the carrier clones; `Init::ResErrStr`'s move
//! contract keeps the same `i…m` shape on both legs); the semantic Alloc
//! itself becomes the prim, which the verifier and the certificate count as
//! alloc-class (`i`), and the carrier KEEPS its releases (`Drop`/`DropListStr`/
//! `Consume`) — a minted carrier's post-rewrite accounting is the pre-rewrite
//! accounting the wasm leg proves (#4349: dropping it left the carrier with no
//! object, so every borrowing use of it read as a use-after-free); a `CallFn`
//! heap result keeps its `Some(Ptr)` birth and its `DropListStr` release.
//!
//! The wasm leg never sees any of this — zero risk to the proven leg.

use crate::{Init, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

/// Read a host result's layout from its typed implementation or its checked
/// intrinsic declaration. Private OS primitives need not have a self-hosted
/// registry body; their scalar Results still use the length-word tag.
pub(crate) fn host_uses_cap_tag(name: &str) -> bool {
    if !crate::host_ops::host_op_for_call_name(name).is_some_and(|o| o.returns_result) {
        return false;
    }
    if let Some(sig) = crate::lower::registry_sig::registry_signature(name) {
        return crate::lower::result_family(&sig.ret) == crate::lower::ResultFamily::HeapOk;
    }
    !matches!(crate::native_floor::declared(name).map(|f| f.ret),
        Some(crate::native_floor::FloorRet::Res(Some(_))))
}

/// Rewrite every recognized Result window in `f`. `result_fns` names the
/// functions whose (declared) return is a native-carrier Result — their
/// `CallFn` dsts seed the consumer-side value tracking.
///
/// `carriers` are the values whose declared type is a generated Option/Result
/// carrier (`render_native_carrier`, e.g. `Result[Int, Int]`): their semantic
/// Ok is that carrier's, rendered from the unrewritten MIR.
pub fn rewrite_result_ops(
    f: &mut MirFunction,
    result_fns: &BTreeSet<String>,
    res_params: &[ValueId],
    carriers: &BTreeSet<ValueId>,
) {
    rewrite_result_ops_with_host_values(f, result_fns, res_params, carriers, &BTreeSet::new());
}

/// Values recorded at source host call sites before self-host linking renames
/// their callees. Only tracked scalar Result consumers consult this layout.
pub(crate) fn rewrite_result_ops_with_host_values(
    f: &mut MirFunction, result_fns: &BTreeSet<String>, res_params: &[ValueId],
    carriers: &BTreeSet<ValueId>, host_values: &BTreeSet<ValueId>,
) {
    let ops = std::mem::take(&mut f.ops);
    let stored: BTreeSet<_> = ops.iter().filter_map(|op| match op {
        Op::Prim { kind: PrimKind::Store { width: 8 }, args, .. } if args.len() == 2 => Some(args[1]),
        _ => None,
    }).collect();
    let transferred: BTreeSet<_> = ops.iter().filter_map(|op| match op {
        Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if stored.contains(d) && args.len() == 1 => Some(args[0]),
        _ => None,
    }).collect();
    let mut out: Vec<Op> = Vec::with_capacity(ops.len());
    let mut t = ResultWindowTracker::default();
    t.cap_tag.extend(host_values.iter().copied());
    // Unit Results use the shared heap-family tag offset even though native
    // represents their Ok payload as the scalar zero. This also covers a
    // branch join, which is not a host-call result.
    let unit_result = almide_lang::types::Ty::result(almide_lang::types::Ty::Unit, almide_lang::types::Ty::String);
    let unit_key = crate::render_native_rec::block_key(&unit_result);
    t.unit_results.extend(f.aggregate_blocks.iter().filter_map(|(v, key)| (key == &unit_key).then_some(*v)));
    // A param declared as a carrier Result (#4006 family C) is one.
    t.res_vals.extend(res_params.iter().copied());

    for op in ops {
        match &op {
            Op::ConstInt { dst, value } => {
                t.const_vals.insert(*dst, *value);
                out.push(op);
            }
            // The SEMANTIC Result inits (result-family-from-type, "desugar once"):
            // a total single-op match — no window, no speculation, nothing to
            // abandon. `Alloc{ResOkScalar}` IS `ResMakeOk`, `Alloc{ResErrStr}` IS
            // `ResMakeErrStr` (whose native semantics were always borrow-contract:
            // the piece's own accounting untouched — the carrier clones). This is
            // what retires the producer-window recognition below for every
            // materializer that emits the semantic form.
            Op::Alloc { dst, init: Init::ResOkScalar { payload }, .. } if !carriers.contains(dst) => {
                let (dst, payload) = (*dst, *payload);
                out.push(Op::Prim {
                    kind: PrimKind::ResMakeOk,
                    dst: Some(dst),
                    args: vec![payload],
                });
                t.res_vals.insert(dst);
                t.minted.insert(dst);
            }
            Op::Alloc { dst, init: Init::ResErrStr { piece }, .. } if !carriers.contains(dst) => {
                let (dst, piece) = (*dst, *piece);
                out.push(Op::Prim {
                    kind: PrimKind::ResMakeErrStr,
                    dst: Some(dst),
                    args: vec![piece],
                });
                t.res_vals.insert(dst);
                t.minted.insert(dst);
            }
            Op::Dup { src: v, .. } if t.minted.contains(v) => t.track_minted_copy(op, &mut out),
            Op::Prim {
                kind: PrimKind::Handle,
                dst: Some(d),
                args,
            } if args.len() == 1 => {
                // A Result stored inside another typed value still needs
                // its symbolic handle; only the Result's own access windows
                // disappear in this rewrite.
                if stored.contains(d) && t.res_vals.contains(&args[0]) { out.push(op.clone()); }
                t.track_handle(op, &mut out);
            }
            Op::IntBinOp {
                op: crate::IntOp::Add,
                ..
            } => t.track_addr_add(op, &mut out),
            Op::Prim {
                kind: PrimKind::Load { .. } | PrimKind::LoadHandle,
                dst: Some(_),
                args,
            } if args.len() == 1 && t.res_addrs.contains_key(&args[0]) => {
                t.track_res_load(op, &mut out);
            }
            // A call-result carrier stored into another object transfers its
            // owned credit at this Consume. Other call-result consumes remain
            // covered by the existing rewritten consumer/branch accounting.
            Op::Consume { v } if t.res_vals.contains(v) && !t.minted.contains(v) && !transferred.contains(v) => {}
            Op::CallFn {
                dst: Some(d), name, ..
            } if result_fns.contains(name) || crate::native_floor::declared_result_carrier(name) == Some(false) => {
                if host_uses_cap_tag(name) {
                    t.cap_tag.insert(*d);
                }
                t.res_vals.insert(*d);
                out.push(op);
            }
            // Res-ness propagates through if-value joins.
            Op::IfThen { dst, .. } => {
                t.if_dsts.push(*dst);
                out.push(op);
            }
            Op::Else { .. } | Op::EndIf { .. } => t.track_if_join(op, &mut out),
            _ => out.push(op),
        }
    }

    sweep_dead_window_material(&mut out, f.ret);
    f.ops = out;
}

/// Running knowledge of the window recognizer, all keyed by ValueId.
#[derive(Default)]
struct ResultWindowTracker {
    const_vals: BTreeMap<ValueId, i64>,
    res_vals: BTreeSet<ValueId>,
    /// Handle over a res value → the res value.
    res_handles: BTreeMap<ValueId, ValueId>,
    /// Address value → (res value, byte offset).
    res_addrs: BTreeMap<ValueId, (ValueId, i64)>,
    /// if-value stack: dst of each open IfThen (for res propagation to joins).
    if_dsts: Vec<Option<ValueId>>,
    /// Carriers this rewrite MINTED (`ResMakeOk` / `ResMakeErrStr`, and their
    /// copies): no object to the verifier, unlike a `CallFn` Result.
    minted: BTreeSet<ValueId>,
    /// Results of a host op (`host_ops::HostOp::returns_result`): the host's
    /// cap-as-tag block, whose tag the match lowering reads at +16.
    cap_tag: BTreeSet<ValueId>,
    /// Unit constructors use scalar tags; typed joins may use HeapOk tags.
    /// Both consumers denote the discriminant after conversion to a Rust Result.
    unit_results: BTreeSet<ValueId>,
}

impl ResultWindowTracker {
    /// The `Handle` arm: classify what the handle points at. Pending/res
    /// handles are NOT emitted (pure address material). A str handle IS
    /// emitted — if it feeds a recognized store it dies with the window;
    /// otherwise the sweep keeps it and the render walls honestly as before.
    fn track_handle(&mut self, op: Op, out: &mut Vec<Op>) {
        let Op::Prim {
            kind: PrimKind::Handle,
            dst: Some(d),
            args,
        } = &op
        else {
            unreachable!("caller matched the handle prim")
        };
        let (d, a) = (*d, args[0]);
        if self.res_vals.contains(&a) {
            self.res_handles.insert(d, a);
        } else {
            out.push(op);
        }
    }

    /// The `Add` arm: an offset add over a window/res handle becomes address
    /// knowledge (not emitted); anything else passes through.
    fn track_addr_add(&mut self, op: Op, out: &mut Vec<Op>) {
        let Op::IntBinOp {
            dst,
            op: crate::IntOp::Add,
            a,
            b,
        } = &op
        else {
            unreachable!("caller matched the add")
        };
        let (dst, a) = (*dst, *a);
        let off = self.const_vals.get(b).copied();
        if let (Some(r), Some(o)) = (self.res_handles.get(&a).copied(), off) {
            self.res_addrs.insert(dst, (r, o));
        } else {
            out.push(op);
        }
    }

    /// A load through a rewritten-result address: the tag (Load4 @+4, a host
    /// op's @+16), the ok
    /// payload (Load8 @+12), or the err payload (LoadHandle @+12). Any other
    /// width/offset combination passes through untouched.
    fn track_res_load(&mut self, op: Op, out: &mut Vec<Op>) {
        let Op::Prim {
            kind,
            dst: Some(d),
            args,
        } = &op
        else {
            unreachable!("caller matched the load prims")
        };
        let (r, off) = self.res_addrs[&args[0]];
        // A host op's Result is the cap-as-tag block (tag @+16, err @+12);
        // every other one the scalar carrier (tag @+4).
        let tag_at = if self.cap_tag.contains(&r) { 16 } else { 4 };
        let res_kind = match (kind, off) {
            (PrimKind::Load { width: 4 }, o)
                if o == tag_at || (self.unit_results.contains(&r) && matches!(o, 4 | 16)) => Some(PrimKind::ResTag),
            (PrimKind::Load { width: 8 }, 12) => Some(PrimKind::ResOkScalar),
            (PrimKind::LoadHandle, 12) => Some(PrimKind::ResErrStr),
            _ => None,
        };
        let d = *d;
        match res_kind {
            Some(kind) => out.push(Op::Prim {
                kind,
                dst: Some(d),
                args: vec![r],
            }),
            None => out.push(op),
        }
    }

    /// A `Dup` of a MINTED carrier (#3669). The shared lowering dups a Result
    /// that outlives a statement (a metered region's value across its
    /// `budget_exit`) and releases the original. The native carrier is a Rust
    /// value, so the dup becomes a carrier copy — a fresh alloc-class object to
    /// the verifier — and each release stays on its own carrier (#4349).
    fn track_minted_copy(&mut self, op: Op, out: &mut Vec<Op>) {
        if let Op::Dup { dst, src } = op {
            out.push(Op::Prim { kind: PrimKind::ResCopy, dst: Some(dst), args: vec![src] });
            self.res_vals.insert(dst);
            self.minted.insert(dst);
        }
    }

    /// The `Else`/`EndIf` arm: propagate res-ness from an arm value to the
    /// join dst, and close the if-value scope on `EndIf`.
    fn track_if_join(&mut self, op: Op, out: &mut Vec<Op>) {
        let (Op::Else { val } | Op::EndIf { val }) = &op else {
            unreachable!("caller matched the join ops")
        };
        if let (Some(v), Some(Some(d))) = (val, self.if_dsts.last()) {
            if self.res_vals.contains(v) {
                self.res_vals.insert(*d);
            }
        }
        if matches!(op, Op::EndIf { .. }) {
            self.if_dsts.pop();
        }
        out.push(op);
    }

}

/// Dead-op sweep: the recognized windows orphaned their ConstInt feeders
/// (and any Handle whose only use was a rewritten window). Iterate to a
/// fixpoint so chains (ConstInt → Add → Handle) fully disappear — a live
/// program value is never touched (only PURE ops are candidates, and the
/// read set of [`collect_reads`] is COMPLETE over the Op grammar).
fn sweep_dead_window_material(out: &mut Vec<Op>, ret: Option<ValueId>) {
    loop {
        let mut used: BTreeSet<ValueId> = BTreeSet::new();
        for op in out.iter() {
            collect_reads(op, &mut used);
            if let Op::SetLocal { local, .. } = op {
                used.insert(*local);
            }
        }
        if let Some(r) = ret {
            used.insert(r);
        }
        let before = out.len();
        out.retain(|op| match op {
            Op::ConstInt { dst, .. } => used.contains(dst),
            Op::IntBinOp { dst, op, .. } => used.contains(dst)
                || matches!(op, crate::IntOp::Div | crate::IntOp::Mod | crate::IntOp::DivU | crate::IntOp::ModU),
            Op::Prim {
                kind: PrimKind::Handle,
                dst: Some(d),
                ..
            } => used.contains(d),
            _ => true,
        });
        if out.len() == before {
            break;
        }
    }
}

/// The Alloc-init reads, exhaustive over Init for the same no-wildcard
/// reason — split from `collect_reads` for the complexity budget.
fn alloc_reads(init: &Init, used: &mut BTreeSet<ValueId>) {
    match init {
        Init::DynStr { len } | Init::DynList { len } | Init::DynListStr { len } => {
            used.insert(*len);
        }
        Init::OptSome { payload } | Init::ResOkScalar { payload } => {
            used.insert(*payload);
        }
        Init::ResErrStr { piece } => {
            used.insert(*piece);
        }
        Init::Opaque
        | Init::Empty
        | Init::IntList(_)
        | Init::Bytes(_)
        | Init::Str(_)
        | Init::OptNone => {}
    }
}

/// EVERY ValueId an op reads — exhaustive over the Op grammar (a miss here
/// could sweep a live ConstInt, so no wildcard arm for value-carrying ops).
fn collect_reads(op: &Op, used: &mut BTreeSet<ValueId>) {
    use crate::CallArg;
    fn call_args(args: &[CallArg], used: &mut BTreeSet<ValueId>) {
        for a in args {
            match a {
                CallArg::Handle(v) | CallArg::Scalar(v) => {
                    used.insert(*v);
                }
                _ => {}
            }
        }
    }
    match op {
        Op::Alloc { init, .. } => alloc_reads(init, used),
        Op::Const { .. } | Op::ConstInt { .. } | Op::FuncRef { .. } => {}
        Op::Dup { src, .. } | Op::SetLocal { src, .. } => {
            used.insert(*src);
        }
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
        | Op::DropWrapperRec { v, .. }
        | Op::Consume { v }
        | Op::Borrow { v }
        | Op::MakeUnique { v } => {
            used.insert(*v);
        }
        Op::Pure { uses, .. } => used.extend(uses.iter().copied()),
        Op::Call { args, .. } | Op::CallFn { args, .. } | Op::CallImport { args, .. } => {
            call_args(args, used)
        }
        Op::CallIndirect {
            table_idx, args, ..
        } => {
            used.insert(*table_idx);
            call_args(args, used);
        }
        Op::ListLit { elems, .. } => used.extend(elems.iter().copied()),
        Op::ListGetScalar { list, idx, .. } => {
            used.insert(*list);
            used.insert(*idx);
        }
        Op::ListSetScalar { list, idx, val } => {
            used.insert(*list);
            used.insert(*idx);
            used.insert(*val);
        }
        Op::IntBinOp { a, b, .. } => {
            used.insert(*a);
            used.insert(*b);
        }
        Op::Prim { args, .. } => used.extend(args.iter().copied()),
        Op::IfThen { cond, .. } | Op::LoopBreakUnless { cond } => {
            used.insert(*cond);
        }
        Op::Else { val } | Op::EndIf { val } | Op::Return { val } => {
            used.extend(val.iter().copied())
        }
        Op::LoopStart | Op::LoopEnd | Op::Charge { .. } => {}
        Op::ChargeDyn { src, .. } => {
            used.insert(*src);
        }
    }
}

#[cfg(test)]
mod host_result_layout_tests {
    use super::*;

    #[test]
    fn discarded_division_and_remainder_keep_their_traps() {
        for op in [crate::IntOp::Div, crate::IntOp::Mod, crate::IntOp::DivU, crate::IntOp::ModU] {
            let mut ops = vec![
                Op::ConstInt { dst: ValueId(0), value: 1 },
                Op::ConstInt { dst: ValueId(1), value: 0 },
                Op::IntBinOp { dst: ValueId(2), op, a: ValueId(0), b: ValueId(1) },
                Op::IntBinOp { dst: ValueId(3), op: crate::IntOp::Add, a: ValueId(0), b: ValueId(1) },
            ];
            sweep_dead_window_material(&mut ops, None);
            assert_eq!(ops.len(), 3);
            assert!(matches!(ops[2], Op::IntBinOp { dst: ValueId(2), .. }));
        }
    }

    #[test]
    fn host_tag_layout_follows_the_typed_twin_through_renaming() {
        for (source, expected_tag) in [("fs.fold_lines_i", 4),
            ("fs.__fallible_fold_lines_i", 4), ("fs.for_each_line", 16),
            ("fs.__fallible_for_each_line", 16), ("fs.write_text", 16),
            ("process.__os_poll", 4), ("process.__os_start", 4),
            ("net.__os_tcp_listen", 4), ("net.__os_tcp_write", 16)] {
            assert_eq!(host_uses_cap_tag(source), expected_tag == 16, "{source}");
            for offset in [4, 16] {
                let mut f = MirFunction { name: "test".into(), ops: vec![
                    Op::CallFn { dst: Some(ValueId(0)), name: "renamed".into(), args: vec![],
                        result: Some(crate::Repr::Ptr { layout: crate::LayoutId(0) }) },
                    Op::Prim { kind: PrimKind::Handle, dst: Some(ValueId(1)), args: vec![ValueId(0)] },
                    Op::ConstInt { dst: ValueId(2), value: offset },
                    Op::IntBinOp { dst: ValueId(3), op: crate::IntOp::Add, a: ValueId(1), b: ValueId(2) },
                    Op::Prim { kind: PrimKind::Load { width: 4 }, dst: Some(ValueId(4)), args: vec![ValueId(3)] },
                ], ret: Some(ValueId(4)), ..Default::default() };
                let cap = if host_uses_cap_tag(source) { [ValueId(0)].into_iter().collect() } else { BTreeSet::new() };
                rewrite_result_ops_with_host_values(&mut f, &["renamed".into()].into_iter().collect(),
                    &[], &BTreeSet::new(), &cap);
                let tag = f.ops.iter().any(|op| matches!(op,
                    Op::Prim { kind: PrimKind::ResTag, dst: Some(ValueId(4)), .. }));
                assert_eq!(tag, offset == expected_tag, "{source}, offset {offset}");
                if !tag {
                    assert!(f.ops.iter().any(|op| matches!(op,
                        Op::Prim { kind: PrimKind::Load { width: 4 }, dst: Some(ValueId(4)), .. })),
                        "an unrecognized load must remain refused");
                }
            }
        }
    }
}
