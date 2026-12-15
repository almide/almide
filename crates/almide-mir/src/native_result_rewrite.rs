use crate::{Init, MirFunction, Op, PrimKind, ValueId};
use std::collections::{BTreeMap, BTreeSet};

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
    let unit_result = almide_lang::types::Ty::result(almide_lang::types::Ty::Unit, almide_lang::types::Ty::String);
    let unit_key = crate::render_native_rec::block_key(&unit_result);
    t.unit_results.extend(f.aggregate_blocks.iter().filter_map(|(v, key)| (key == &unit_key).then_some(*v)));
    t.res_vals.extend(res_params.iter().copied());

    for op in ops {
        match &op {
            Op::ConstInt { dst, value } => {
                t.const_vals.insert(*dst, *value);
                out.push(op);
            }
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

#[derive(Default)]
struct ResultWindowTracker {
    const_vals: BTreeMap<ValueId, i64>,
    res_vals: BTreeSet<ValueId>,
    res_handles: BTreeMap<ValueId, ValueId>,
    res_addrs: BTreeMap<ValueId, (ValueId, i64)>,
    if_dsts: Vec<Option<ValueId>>,
    minted: BTreeSet<ValueId>,
    cap_tag: BTreeSet<ValueId>,
    unit_results: BTreeSet<ValueId>,
}

impl ResultWindowTracker {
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

    fn track_minted_copy(&mut self, op: Op, out: &mut Vec<Op>) {
        if let Op::Dup { dst, src } = op {
            out.push(Op::Prim { kind: PrimKind::ResCopy, dst: Some(dst), args: vec![src] });
            self.res_vals.insert(dst);
            self.minted.insert(dst);
        }
    }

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
