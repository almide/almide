use crate::{CallArg, MirFunction, Op, ValueId};
use std::collections::HashSet;

const TRUSTED_FRESH_ALLOCATORS: &[&str] = &["__list_concat", "__list_concat_rc", "__list_append1"];

fn taint_handle_args(args: &[CallArg], escaped: &mut HashSet<ValueId>) {
    for a in args {
        if let CallArg::Handle(id) = a {
            escaped.insert(*id);
        }
    }
}

fn taint_opt(dst: Option<ValueId>, escaped: &mut HashSet<ValueId>) {
    if let Some(d) = dst {
        escaped.insert(d);
    }
}

fn step(op: &Op, escaped: &mut HashSet<ValueId>) {
    match op {
        Op::Charge { .. } | Op::ChargeDyn { .. } => {}
        Op::Dup { dst, src } => {
            escaped.insert(*src);
            escaped.insert(*dst);
        }
        Op::CallFn { dst, name, args, .. } => {
            taint_handle_args(args, escaped);
            if !TRUSTED_FRESH_ALLOCATORS.contains(&name.as_str()) {
                taint_opt(*dst, escaped);
            }
        }
        Op::Call { dst, args, .. }
        | Op::CallImport { dst, args, .. }
        | Op::CallIndirect { dst, args, .. } => {
            taint_handle_args(args, escaped);
            taint_opt(*dst, escaped);
        }
        Op::ListLit { elems, .. } => {
            escaped.extend(elems.iter().copied());
        }
        Op::Else { val: Some(v) } | Op::EndIf { val: Some(v) } => {
            escaped.insert(*v);
        }
        Op::SetLocal { local, src } => {
            let src_escaped = escaped.contains(src);
            escaped.remove(local);
            if src_escaped {
                escaped.insert(*local);
            }
        }
        Op::Alloc { .. } | Op::Const { .. } | Op::ConstInt { .. } | Op::FuncRef { .. } => {}
        Op::Drop { .. }
        | Op::DropListStr { .. }
        | Op::DropValue { .. }
        | Op::DropListValue { .. }
        | Op::DropListStrValue { .. }
        | Op::DropListStrStr { .. }
        | Op::DropListIntStr { .. }
        | Op::DropListStrInt { .. }
        | Op::DropResultListValue { .. }
        | Op::DropResultValue { .. }
        | Op::DropResultStrInt { .. }
        | Op::DropResultValueInt { .. }
        | Op::DropResultListValueInt { .. }
        | Op::DropResultListStrInt { .. }
        | Op::DropResultListStr { .. }
        | Op::DropListListStr { .. }
        | Op::DropVariant { .. }
        | Op::DropWrapperRec { .. }
        | Op::Consume { .. }
        | Op::Return { .. } => {}
        Op::Prim {
            kind: crate::PrimKind::LoadHandle,
            dst: Some(d),
            ..
        } => {
            escaped.insert(*d);
        }
        Op::Borrow { .. }
        | Op::MakeUnique { .. }
        | Op::Pure { .. }
        | Op::ListGetScalar { .. }
        | Op::ListSetScalar { .. }
        | Op::Prim { .. } => {}
        Op::IntBinOp { .. }
        | Op::IfThen { .. }
        | Op::Else { val: None }
        | Op::EndIf { val: None }
        | Op::LoopStart
        | Op::LoopBreakUnless { .. }
        | Op::LoopEnd => {}
    }
}

fn pass(ops: &[Op], escaped: &mut HashSet<ValueId>) {
    for op in ops {
        step(op, escaped);
    }
}

fn compute_fixpoint(ops: &[Op]) -> HashSet<ValueId> {
    let cap = ops.len().saturating_add(1);
    let mut escaped: HashSet<ValueId> = HashSet::new();
    for _ in 0..cap {
        let mut next = escaped.clone();
        pass(ops, &mut next);
        if next == escaped {
            return escaped;
        }
        escaped = next;
    }
    HashSet::new()
}

/// Remove every `Op::MakeUnique { v }` in `functions` whose `v` is provably
/// never aliased at that point (per the fixpoint computed by
/// [`compute_fixpoint`]) — the guard can only ever no-op there.
pub fn elide_unaliased_make_unique(functions: &mut [MirFunction]) {
    for func in functions {
        let mut state = compute_fixpoint(&func.ops);
        let keep: Vec<bool> = func
            .ops
            .iter()
            .map(|op| {
                let safe_to_elide = matches!(op, Op::MakeUnique { v } if !state.contains(v));
                step(op, &mut state);
                !safe_to_elide
            })
            .collect();
        let mut it = keep.into_iter();
        func.ops.retain(|_| it.next().expect("keep has exactly func.ops.len() entries: it was built via .map() over the same ops"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Init, Repr, PLACEHOLDER_LAYOUT};

    fn v(n: u32) -> ValueId {
        ValueId(n)
    }

    fn base_func(ops: Vec<Op>) -> MirFunction {
        MirFunction {
            name: "f".to_string(),
            params: vec![],
            ops,
            ..Default::default()
        }
    }

    fn alloc_list(dst: ValueId) -> Op {
        Op::Alloc {
            dst,
            repr: Repr::Ptr {
                layout: PLACEHOLDER_LAYOUT,
            },
            init: Init::Opaque,
        }
    }

    fn make_unique_count(f: &MirFunction) -> usize {
        f.ops
            .iter()
            .filter(|op| matches!(op, Op::MakeUnique { .. }))
            .count()
    }

    #[test]
    fn elides_makeunique_on_a_local_that_never_escapes() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::LoopStart,
            Op::MakeUnique { v: v(1) },
            Op::ListSetScalar {
                list: v(1),
                idx: v(2),
                val: v(3),
            },
            Op::LoopEnd,
            Op::Drop { v: v(1) },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 0);
    }

    #[test]
    fn keeps_makeunique_when_the_value_is_dup_aliased() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::Dup {
                dst: v(4),
                src: v(1),
            },
            Op::MakeUnique { v: v(1) },
            Op::ListSetScalar {
                list: v(1),
                idx: v(2),
                val: v(3),
            },
            Op::Drop { v: v(1) },
            Op::Drop { v: v(4) },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 1);
    }

    #[test]
    fn keeps_makeunique_when_the_value_is_passed_to_a_call() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::CallFn {
                dst: None,
                name: "some_helper".to_string(),
                args: vec![CallArg::Handle(v(1))],
                result: None,
            },
            Op::MakeUnique { v: v(1) },
            Op::ListSetScalar {
                list: v(1),
                idx: v(2),
                val: v(3),
            },
            Op::Drop { v: v(1) },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 1);
    }

    #[test]
    fn keeps_makeunique_when_the_value_flows_out_of_a_branch_merge() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::IfThen {
                cond: v(2),
                dst: Some(v(5)),
            },
            Op::Else { val: Some(v(1)) },
            Op::EndIf { val: Some(v(1)) },
            Op::MakeUnique { v: v(1) },
            Op::ListSetScalar {
                list: v(1),
                idx: v(2),
                val: v(3),
            },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 1);
    }

    #[test]
    fn elides_makeunique_after_a_build_loop_that_rebinds_via_setlocal() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::LoopStart,
            Op::CallFn {
                dst: Some(v(9)),
                name: "__list_concat".to_string(),
                args: vec![CallArg::Handle(v(1)), CallArg::Handle(v(8))],
                result: Some(Repr::Ptr {
                    layout: PLACEHOLDER_LAYOUT,
                }),
            },
            Op::Drop { v: v(1) },
            Op::SetLocal {
                local: v(1),
                src: v(9),
            },
            Op::LoopEnd,
            Op::LoopStart,
            Op::MakeUnique { v: v(1) },
            Op::ListSetScalar {
                list: v(1),
                idx: v(2),
                val: v(3),
            },
            Op::LoopEnd,
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 0);
    }

    #[test]
    fn keeps_makeunique_when_the_rebound_value_itself_later_escapes() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::LoopStart,
            Op::CallFn {
                dst: Some(v(9)),
                name: "__list_concat".to_string(),
                args: vec![CallArg::Handle(v(1)), CallArg::Handle(v(8))],
                result: Some(Repr::Ptr {
                    layout: PLACEHOLDER_LAYOUT,
                }),
            },
            Op::Drop { v: v(1) },
            Op::SetLocal {
                local: v(1),
                src: v(9),
            },
            Op::LoopEnd,
            Op::Dup {
                dst: v(20),
                src: v(1),
            },
            Op::MakeUnique { v: v(1) },
            Op::ListSetScalar {
                list: v(1),
                idx: v(2),
                val: v(3),
            },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 1);
    }

    #[test]
    fn keeps_makeunique_on_a_dup_dst_even_when_the_src_is_never_reused() {
        let mut fs = vec![base_func(vec![
            Op::Prim {
                kind: crate::PrimKind::LoadHandle,
                dst: Some(v(1)),
                args: vec![v(0)],
            },
            Op::Dup {
                dst: v(2),
                src: v(1),
            },
            Op::MakeUnique { v: v(2) },
            Op::ListSetScalar {
                list: v(2),
                idx: v(3),
                val: v(4),
            },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 1);
    }

    #[test]
    fn keeps_makeunique_on_the_result_of_an_untrusted_heap_returning_call() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::CallFn {
                dst: Some(v(9)),
                name: "some_user_fn".to_string(),
                args: vec![CallArg::Handle(v(1))],
                result: Some(Repr::Ptr {
                    layout: PLACEHOLDER_LAYOUT,
                }),
            },
            Op::MakeUnique { v: v(9) },
            Op::ListSetScalar {
                list: v(9),
                idx: v(2),
                val: v(3),
            },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 1);
    }

    #[test]
    fn keeps_makeunique_on_a_field_value_read_back_via_loadhandle() {
        let mut fs = vec![base_func(vec![
            alloc_list(v(1)),
            Op::Dup {
                dst: v(2),
                src: v(1),
            },
            Op::Prim {
                kind: crate::PrimKind::Store { width: 8 },
                dst: None,
                args: vec![v(3) , v(2)],
            },
            Op::Consume { v: v(2) },
            Op::Prim {
                kind: crate::PrimKind::LoadHandle,
                dst: Some(v(10)),
                args: vec![v(3)],
            },
            Op::MakeUnique { v: v(10) },
            Op::ListSetScalar {
                list: v(10),
                idx: v(4),
                val: v(5),
            },
        ])];
        elide_unaliased_make_unique(&mut fs);
        assert_eq!(make_unique_count(&fs[0]), 1);
    }
}
