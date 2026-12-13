#[cfg(test)]
mod tests {
    use super::*;

    fn v(n: u32) -> ValueId {
        ValueId(n)
    }
    fn heap() -> Repr {
        Repr::Ptr { layout: PLACEHOLDER_LAYOUT }
    }
    fn func(ops: Vec<Op>) -> MirFunction {
        MirFunction { name: "shape".into(), ops, ..Default::default() }
    }

    fn shape_643() -> MirFunction {
        let (nx, t) = (v(0), v(1));
        func(vec![
            Op::Alloc { dst: nx, repr: heap(), init: Init::Opaque },
            Op::Alloc { dst: t, repr: heap(), init: Init::Opaque },
            Op::Consume { v: t },
            Op::Borrow { v: nx },
            Op::Drop { v: nx },
        ])
    }

    fn shape_alias_return() -> MirFunction {
        let (payload, shell) = (v(0), v(1));
        func(vec![
            Op::Alloc { dst: payload, repr: heap(), init: Init::Opaque },
            Op::Alloc { dst: shell, repr: heap(), init: Init::Opaque },
            Op::Consume { v: payload },
            Op::Drop { v: shell },
        ])
    }

    fn shape_boxed_pattern() -> MirFunction {
        let (node, a) = (v(0), v(1));
        func(vec![
            Op::Alloc { dst: node, repr: heap(), init: Init::Opaque },
            Op::Const { dst: a },
            Op::Borrow { v: node },
            Op::Pure { dst: v(2), uses: vec![a, node] },
            Op::Drop { v: node },
        ])
    }

    fn shape_closure_capture() -> MirFunction {
        let (x, env) = (v(0), v(1));
        func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: env, src: x },
            Op::Borrow { v: env },
            Op::Borrow { v: env },
            Op::Drop { v: env },
            Op::Drop { v: x },
        ])
    }

    fn shape_alias_cow() -> MirFunction {
        let (a, b) = (v(0), v(1));
        func(vec![
            Op::Alloc { dst: a, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: b, src: a },
            Op::MakeUnique { v: a },
            Op::Drop { v: a },
            Op::Drop { v: b },
        ])
    }

    #[test]
    fn all_five_gate_shapes_verify_balanced() {
        for f in [
            shape_643(),
            shape_alias_return(),
            shape_boxed_pattern(),
            shape_closure_capture(),
            shape_alias_cow(),
        ] {
            assert_eq!(verify_ownership(&f), Ok(()), "shape `{}` must verify clean", f.name);
        }
    }

    #[test]
    fn dropped_drop_is_caught_as_leak() {
        let mut f = shape_643();
        f.ops.retain(|op| !matches!(op, Op::Drop { .. }));
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::Leak && e.value == ValueId(0)));
    }

    #[test]
    fn deep_free_of_a_moved_payload_is_caught() {
        let mut f = shape_alias_return();
        f.ops.push(Op::Drop { v: ValueId(0) });
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::DoubleFree && e.value == ValueId(0)));
    }

    #[test]
    fn capture_consumed_on_call_over_releases() {
        let (x, env) = (ValueId(0), ValueId(1));
        let f = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: env, src: x },
            Op::Consume { v: env },
            Op::Consume { v: env },
            Op::Drop { v: x },
        ]);
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs
            .iter()
            .any(|e| matches!(e.kind, ViolationKind::UseAfterMove | ViolationKind::DoubleFree)));
    }

    #[test]
    fn use_after_free_is_caught() {
        let x = ValueId(0);
        let f = func(vec![
            Op::Alloc { dst: x, repr: heap(), init: Init::Opaque },
            Op::Drop { v: x },
            Op::Borrow { v: x },
        ]);
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::UseAfterFree));
    }

    #[test]
    fn scalars_need_no_ownership() {
        let f = func(vec![
            Op::Const { dst: ValueId(0) },
            Op::Pure { dst: ValueId(1), uses: vec![ValueId(0)] },
        ]);
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn repr_heap_predicate() {
        assert!(heap().is_heap());
        assert!(Repr::Boxed { layout: PLACEHOLDER_LAYOUT }.is_heap());
        assert!(!Repr::Scalar { width: ScalarWidth::Double }.is_heap());
    }

    fn shape_payload_borrow() -> MirFunction {
        let (opt, addr_h, off, addr, payload, owned) = (v(0), v(1), v(2), v(3), v(4), v(5));
        func(vec![
            Op::Alloc { dst: opt, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(addr_h), args: vec![opt] },
            Op::ConstInt { dst: off, value: 12 },
            Op::IntBinOp { dst: addr, op: IntOp::Add, a: addr_h, b: off },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(payload), args: vec![addr] },
            Op::Dup { dst: owned, src: payload },
            Op::ListGetScalar { dst: v(6), list: owned, idx: off },
            Op::Drop { v: owned },
            Op::Drop { v: opt },
        ])
    }

    #[test]
    fn payload_borrow_chain_verifies_balanced() {
        assert_eq!(verify_ownership(&shape_payload_borrow()), Ok(()));
    }

    #[test]
    fn payload_borrow_after_parent_free_is_caught() {
        let (opt, addr_h, off, addr, payload, owned) = (v(0), v(1), v(2), v(3), v(4), v(5));
        let f = func(vec![
            Op::Alloc { dst: opt, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(addr_h), args: vec![opt] },
            Op::ConstInt { dst: off, value: 12 },
            Op::IntBinOp { dst: addr, op: IntOp::Add, a: addr_h, b: off },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(payload), args: vec![addr] },
            Op::Drop { v: opt },
            Op::Dup { dst: owned, src: payload },
            Op::Drop { v: owned },
        ]);
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::UseAfterFree));
    }

    #[test]
    fn untracked_load_handle_stays_off_the_model() {
        let (raw, payload, owned) = (v(0), v(1), v(2));
        let f = func(vec![
            Op::ConstInt { dst: raw, value: 4096 },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(payload), args: vec![raw] },
            Op::Dup { dst: owned, src: payload },
            Op::Drop { v: owned },
        ]);
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::UseAfterFree));
    }

    fn shape_heap_branch_result() -> MirFunction {
        let (opt, cond, res, payload, owned, lit) = (v(0), v(1), v(2), v(3), v(4), v(5));
        func(vec![
            Op::Alloc { dst: opt, repr: heap(), init: Init::Opaque },
            Op::Prim { kind: PrimKind::Handle, dst: Some(v(6)), args: vec![opt] },
            Op::Prim { kind: PrimKind::LoadHandle, dst: Some(payload), args: vec![v(6)] },
            Op::Const { dst: cond },
            Op::IfThen { cond, dst: Some(res) },
            Op::Dup { dst: owned, src: payload },
            Op::Consume { v: owned },
            Op::Else { val: Some(owned) },
            Op::ListLit { dst: lit, elems: vec![] },
            Op::Consume { v: lit },
            Op::EndIf { val: Some(lit) },
            Op::Drop { v: opt },
            Op::Consume { v: res },
        ])
    }

    #[test]
    fn heap_branch_result_verifies_balanced() {
        assert_eq!(verify_ownership(&shape_heap_branch_result()), Ok(()));
    }

    #[test]
    fn double_release_of_a_branch_result_is_caught() {
        let mut f = shape_heap_branch_result();
        f.ops.push(Op::Drop { v: v(2) });
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::DoubleFree && e.value == v(2)));
    }

    #[test]
    fn scalar_branch_result_stays_unmodeled() {
        let (cond, res) = (v(0), v(1));
        let f = func(vec![
            Op::Const { dst: cond },
            Op::IfThen { cond, dst: Some(res) },
            Op::ConstInt { dst: v(2), value: 1 },
            Op::Else { val: Some(v(2)) },
            Op::ConstInt { dst: v(3), value: 2 },
            Op::EndIf { val: Some(v(3)) },
        ]);
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    #[test]
    fn nested_branch_result_merged_live_is_a_move() {
        let (c1, outer, s1, c2, inner, s2, s3) = (v(0), v(1), v(2), v(3), v(4), v(5), v(6));
        let mut f = func(vec![
            Op::Const { dst: c1 },
            Op::IfThen { cond: c1, dst: Some(outer) },
            Op::Alloc { dst: s1, repr: heap(), init: Init::Str("zero".into()) },
            Op::Consume { v: s1 },
            Op::Else { val: Some(s1) },
            Op::Const { dst: c2 },
            Op::IfThen { cond: c2, dst: Some(inner) },
            Op::Alloc { dst: s2, repr: heap(), init: Init::Str("one".into()) },
            Op::Consume { v: s2 },
            Op::Else { val: Some(s2) },
            Op::Alloc { dst: s3, repr: heap(), init: Init::Str("two".into()) },
            Op::Consume { v: s3 },
            Op::EndIf { val: Some(s3) },
            Op::EndIf { val: Some(inner) },
        ]);
        f.ret = Some(outer);
        assert_eq!(verify_ownership(&f), Ok(()));
    }

    fn shape_slot_rebind(rebind_then: bool, rebind_else: bool) -> MirFunction {
        let (slot, c, t_new, e_new) = (v(0), v(1), v(2), v(3));
        let mut ops = vec![
            Op::Alloc { dst: slot, repr: heap(), init: Init::Opaque },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
        ];
        if rebind_then {
            ops.extend([
                Op::Drop { v: slot },
                Op::Alloc { dst: t_new, repr: heap(), init: Init::Opaque },
                Op::SetLocal { local: slot, src: t_new },
            ]);
        }
        ops.extend([Op::Else { val: None }, Op::Borrow { v: slot }]);
        if rebind_else {
            ops.extend([
                Op::Alloc { dst: e_new, repr: heap(), init: Init::Opaque },
                Op::Drop { v: slot },
                Op::SetLocal { local: slot, src: e_new },
            ]);
        }
        ops.extend([Op::EndIf { val: None }, Op::Borrow { v: slot }, Op::Drop { v: slot }]);
        func(ops)
    }

    #[test]
    fn slot_rebound_in_either_or_both_arms_verifies_clean() {
        for (t, e) in [(true, true), (true, false), (false, true)] {
            assert_eq!(
                verify_ownership(&shape_slot_rebind(t, e)),
                Ok(()),
                "rebind then={t} else={e}: the arms run on disjoint paths"
            );
        }
    }

    #[test]
    fn slot_freed_in_one_arm_and_read_there_is_still_a_use_after_free() {
        let mut f = shape_slot_rebind(true, false);
        let at = f.ops.iter().position(|op| matches!(op, Op::Else { .. })).unwrap() + 1;
        f.ops.insert(at, Op::Drop { v: ValueId(0) });
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::UseAfterFree && e.value == ValueId(0)));
    }

    #[test]
    fn slot_rebound_on_one_path_and_freed_on_the_other_is_still_caught() {
        let mut f = shape_slot_rebind(true, false);
        let at = f.ops.iter().position(|op| matches!(op, Op::EndIf { .. })).unwrap();
        f.ops.insert(at, Op::Drop { v: ValueId(0) });
        let errs = verify_ownership(&f).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::BranchDisagreement));
        assert!(errs.iter().any(|e| e.kind == ViolationKind::UseAfterFree && e.value == ValueId(0)));
    }

    fn shape_aliased_slot_rebind(share: bool) -> MirFunction {
        let (a, b, s1, s2, c, f, d) = (v(0), v(1), v(2), v(3), v(4), v(5), v(6));
        let mut ops = vec![
            Op::Alloc { dst: a, repr: heap(), init: Init::Opaque },
            Op::Alloc { dst: b, repr: heap(), init: Init::Opaque },
            Op::Dup { dst: s1, src: a },
            Op::Dup { dst: s2, src: b },
            Op::Const { dst: c },
            Op::IfThen { cond: c, dst: None },
            Op::Drop { v: s1 },
            Op::Alloc { dst: f, repr: heap(), init: Init::Opaque },
            Op::SetLocal { local: s1, src: f },
            Op::Drop { v: s2 },
        ];
        if share {
            ops.extend([Op::Dup { dst: d, src: s1 }, Op::SetLocal { local: s2, src: d }]);
        } else {
            ops.push(Op::SetLocal { local: s2, src: s1 });
        }
        ops.extend([
            Op::Else { val: None },
            Op::EndIf { val: None },
            Op::Borrow { v: s1 },
            Op::Borrow { v: s2 },
            Op::Drop { v: s2 },
            Op::Drop { v: s1 },
            Op::Drop { v: a },
            Op::Drop { v: b },
        ]);
        func(ops)
    }

    #[test]
    fn one_fresh_object_aliased_into_two_rebound_slots_verifies_clean() {
        assert_eq!(verify_ownership(&shape_aliased_slot_rebind(true)), Ok(()));
    }

    #[test]
    fn two_slots_sharing_one_reference_after_a_rebind_are_still_caught() {
        let errs = verify_ownership(&shape_aliased_slot_rebind(false)).unwrap_err();
        assert!(errs.iter().any(|e| e.kind == ViolationKind::BranchDisagreement), "{errs:?}");
    }
}
