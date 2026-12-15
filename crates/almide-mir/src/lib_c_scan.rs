impl OwnershipScan {
    fn apply_prim_rc_event(&mut self, kind: &PrimKind, dst: &Option<ValueId>, args: &[ValueId]) {
        if let (true, Some(d)) = (kind.births_native_carrier(), dst) {
            self.own_fresh_object(*d);
            return;
        }
        if let (PrimKind::RegionSave, Some(d)) = (kind, dst) {
            self.own_fresh_object(*d);
            return;
        }
        match kind {
            PrimKind::Handle => {
                self.record_carrier(*dst, args);
                if let (Some(d), Some(&o)) =
                    (dst.as_ref(), args.first().and_then(|a| self.object_of.get(a)))
                {
                    self.object_of.insert(*d, o);
                    self.dead.insert(*d, false);
                    self.carriers.insert(*d);
                }
            }
            PrimKind::ResErrStr => {
                if let (Some(d), Some(&o)) =
                    (dst.as_ref(), args.first().and_then(|a| self.object_of.get(a)))
                {
                    self.object_of.insert(*d, o);
                    self.dead.insert(*d, false);
                }
            }
            PrimKind::LoadHandle => {
                if let (Some(d), Some(o)) =
                    (dst.as_ref(), args.first().and_then(|a| self.address_object(*a)))
                {
                    self.object_of.insert(*d, *d);
                    self.child_parent.insert(*d, o);
                    self.dead.insert(*d, false);
                } else if let (Some(d), Some(a)) = (dst, args.first()) {
                    self.load_slot_root(*d, *a);
                }
            }
            PrimKind::RcInc => {
                if let Some(&o) = args.first().and_then(|a| self.object_of.get(a)) {
                    *self.rc.entry(o).or_insert(0) += 1;
                }
            }
            PrimKind::RcDec => {
                if let Some(&o) = args.first().and_then(|a| self.object_of.get(a)) {
                    if self.rc.get(&o).copied().unwrap_or(0) >= 1 {
                        *self.rc.entry(o).or_insert(0) -= 1;
                    }
                }
            }
            _ => {}
        }
    }

    fn check_dereference(&mut self, i: usize, kind: &PrimKind, dst: Option<ValueId>, args: &[ValueId]) {
        let Some(&addr) = args.first() else { return };
        match kind {
            PrimKind::LoadHandle | PrimKind::Load { .. } | PrimKind::Store { .. } => {
                self.check_address_live(i, addr)
            }
            k if k.reads_native_carrier() => self.check_address_live(i, addr),
            PrimKind::ElemAddr => {
                self.check_address_live(i, addr);
                if let (Some(d), Some(o)) = (dst, self.address_object(addr)) {
                    self.addr_of.insert(d, o);
                }
            }
            _ => {}
        }
    }

    fn live(&self, v: ValueId) -> Option<ValueId> {
        if self.dead.get(&v).copied().unwrap_or(true) {
            return None;
        }
        let o = *self.object_of.get(&v)?;
        self.object_alive(o).then_some(o)
    }

    fn object_alive(&self, o: ValueId) -> bool {
        let mut o = o;
        loop {
            if self.borrowed.contains(&o) || self.rc.get(&o).copied().unwrap_or(0) >= 1 {
                return true;
            }
            if self.rebound.contains(&o) {
                return false;
            }
            match self.child_parent.get(&o) {
                Some(&p) => o = p,
                None => return false,
            }
        }
    }

    fn call_arg_live(&self, v: ValueId) -> bool {
        !self.ended_view(v) && self.address_object(v).is_some_and(|o| self.object_alive(o))
    }

    fn address_object(&self, v: ValueId) -> Option<ValueId> {
        self.addr_of.get(&v).or_else(|| self.object_of.get(&v)).copied()
    }

    fn check_address_live(&mut self, i: usize, addr: ValueId) {
        let Some(o) = self.address_object(addr) else { return };
        if self.ended_view(addr) || !self.object_alive(o) {
            self.violations.push(violation(i, addr, ViolationKind::UseAfterFree));
        }
    }

    fn rebind_local_slot(&mut self, local: ValueId, src: ValueId) {
        self.end_rebound_children(local);
        if let Some(o) = self.object_of.get(&src).copied() {
            self.object_of.insert(local, o);
            self.dead.insert(local, false);
        }
    }
}

fn init_borrowed_params(
    func: &MirFunction,
    object_of: &mut BTreeMap<ValueId, ValueId>,
    dead: &mut BTreeMap<ValueId, bool>,
    borrowed: &mut BTreeSet<ValueId>,
) {
    for p in &func.params {
        if p.repr.is_heap() {
            object_of.insert(p.value, p.value);
            dead.insert(p.value, false);
            borrowed.insert(p.value);
        }
    }
}

fn check_return_release(
    func: &MirFunction,
    object_of: &BTreeMap<ValueId, ValueId>,
    rc: &mut BTreeMap<ValueId, i64>,
    dead: &mut BTreeMap<ValueId, bool>,
    borrowed: &BTreeSet<ValueId>,
    violations: &mut Vec<Violation>,
) {
    if let Some(r) = func.ret {
        if object_of.contains_key(&r) && release(object_of, rc, dead, borrowed, r).is_err() {
            violations.push(violation(func.ops.len(), r, ViolationKind::UseAfterMove));
        }
    }
}

fn check_leaks(func: &MirFunction, rc: &BTreeMap<ValueId, i64>, violations: &mut Vec<Violation>) {
    for (o, c) in rc {
        if *c > 0 {
            violations.push(violation(func.ops.len(), *o, ViolationKind::Leak));
        }
    }
}

include!("verify_ownership_scan.rs");

type ArmExit = (BTreeMap<ValueId, i64>, BTreeMap<ValueId, bool>, BTreeMap<ValueId, ValueId>);

fn rename_object(
    object_of: &mut BTreeMap<ValueId, ValueId>,
    rc: &mut BTreeMap<ValueId, i64>,
    from: ValueId,
    to: ValueId,
) {
    for o in object_of.values_mut() {
        if *o == from {
            *o = to;
        }
    }
    if let Some(c) = rc.remove(&from) {
        *rc.entry(to).or_insert(0) += c;
    }
}

fn violation(op_index: usize, value: ValueId, kind: ViolationKind) -> Violation {
    Violation { op_index, value, kind }
}

fn live_object(
    object_of: &BTreeMap<ValueId, ValueId>,
    rc: &BTreeMap<ValueId, i64>,
    dead: &BTreeMap<ValueId, bool>,
    borrowed: &BTreeSet<ValueId>,
    v: ValueId,
) -> Option<ValueId> {
    if dead.get(&v).copied().unwrap_or(true) {
        return None;
    }
    let o = *object_of.get(&v)?;
    if borrowed.contains(&o) || rc.get(&o).copied().unwrap_or(0) >= 1 {
        Some(o)
    } else {
        None
    }
}

fn release(
    object_of: &BTreeMap<ValueId, ValueId>,
    rc: &mut BTreeMap<ValueId, i64>,
    dead: &mut BTreeMap<ValueId, bool>,
    borrowed: &BTreeSet<ValueId>,
    v: ValueId,
) -> Result<(), ()> {
    match live_object(object_of, rc, dead, borrowed, v) {
        Some(o) if rc.get(&o).copied().unwrap_or(0) >= 1 => {
            *rc.get_mut(&o).expect("a held reference has a refcount") -= 1;
            dead.insert(v, true);
            Ok(())
        }
        _ => Err(()),
    }
}
