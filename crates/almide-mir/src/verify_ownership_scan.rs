pub fn verify_ownership(func: &MirFunction) -> Result<(), Vec<Violation>> {
    let mut object_of: BTreeMap<ValueId, ValueId> = BTreeMap::new();
    let rc: BTreeMap<ValueId, i64> = BTreeMap::new();
    let mut dead: BTreeMap<ValueId, bool> = BTreeMap::new();
    let violations: Vec<Violation> = Vec::new();

    let mut borrowed: BTreeSet<ValueId> = BTreeSet::new();
    init_borrowed_params(func, &mut object_of, &mut dead, &mut borrowed);
    let mut rc = rc;
    for p in func.owned_params.iter().chain(&func.inout_params) {
        if borrowed.remove(p) {
            rc.insert(*p, 1);
        }
    }

    let mut scan = OwnershipScan {
        object_of,
        rc,
        dead,
        borrowed,
        branches: Vec::new(),
        violations,
        diverged: false,
        addr_of: BTreeMap::new(),
        child_parent: BTreeMap::new(),
        out_of_path: BTreeSet::new(),
        rebound: BTreeSet::new(),
        rebound_frames: Vec::new(),
        carriers: BTreeSet::new(),
        consts: BTreeMap::new(),
        slot_roots: BTreeMap::new(),
        carried: BTreeMap::new(),
        owning_merges: crate::certificate::merge_dsts_holding_a_reference(func),
        slot_objects: 0,
        cow_dups: crate::certificate::cow_dup_dsts(func),
    };
    for (i, op) in func.ops.iter().enumerate() {
        scan.step(i, op);
        if crate::mir_wellformed::aborts_before_arm_end(&func.ops, i) {
            scan.diverged = true;
        }
    }
    let OwnershipScan { object_of, mut rc, mut dead, borrowed, mut violations, diverged, .. } =
        scan;

    if !diverged {
        check_return_release(func, &object_of, &mut rc, &mut dead, &borrowed, &mut violations);
        check_leaks(func, &rc, &mut violations);
    }

    if violations.is_empty() {
        Ok(())
    } else {
        Err(violations)
    }
}

