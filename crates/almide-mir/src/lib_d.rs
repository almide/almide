impl OwnershipScan {
    /// In order, so a lookup is a binary search.
    fn defined_keys(&self) -> Vec<ValueId> {
        self.object_of.beside(&self.addr_of).map(|(k, _, _)| k).collect()
    }

    fn retire_arm_keys(&mut self, entry: &[ValueId]) {
        let mut known = entry.iter().peekable();
        let arm = self.object_of.beside(&self.addr_of).map(|(k, _, _)| k).filter(|k| {
            while known.next_if(|e| *e < k).is_some() {}
            known.peek() != Some(&k)
        });
        self.out_of_path.extend(arm);
    }

    fn check_defined_uses(&mut self, i: usize, op: &Op) {
        for v in crate::certificate::handle_uses(op) {
            if self.out_of_path.contains(&v) {
                self.violations.push(violation(i, v, ViolationKind::UseAfterFree));
            }
        }
    }
}

impl OwnershipScan {
    fn end_rebound_children(&mut self, local: ValueId) {
        let Some(&slot) = self.object_of.get(&local) else { return };
        let caller_keeps_old = self.borrowed.contains(&slot);
        let viewed_from_slot = |c: ValueId| {
            if caller_keeps_old {
                return false;
            }
            let mut o = c;
            while let Some(&p) = self.child_parent.get(&o) {
                if p == slot {
                    return true;
                }
                if self.rc.get(&p).copied().unwrap_or(0) >= 1 {
                    return false;
                }
                o = p;
            }
            o == slot
        };
        let mut ended: Vec<ValueId> = self.child_parent.keys().copied().filter(|&c| viewed_from_slot(c)).collect();
        ended.extend(self.addr_of.iter().filter(|(_, &o)| o == slot).map(|(&a, _)| a));
        ended.extend(self.carriers.iter().copied().filter(|&c| c != local && self.object_of.get(&c) == Some(&slot)));
        self.rebound.extend(ended);
    }

    fn ended_view(&self, v: ValueId) -> bool {
        self.rebound.contains(&v) && !self.child_parent.contains_key(&v)
    }

    fn enter_rebound_frame(&mut self) {
        self.rebound_frames.push((self.rebound.clone(), BTreeSet::new()));
    }

    fn leave_rebound_arm(&mut self, is_end: bool) {
        if is_end {
            let Some((_, then_left)) = self.rebound_frames.pop() else { return };
            self.rebound.extend(then_left);
        } else if let Some((entry, then_left)) = self.rebound_frames.last_mut() {
            *then_left = std::mem::replace(&mut self.rebound, entry.clone());
        }
    }
}

impl OwnershipScan {
    fn record_const(&mut self, dst: ValueId, value: i64) {
        self.consts.insert(dst, value);
    }

    fn load_slot_root(&mut self, dst: ValueId, addr: ValueId) {
        let Some(&slot) = self.consts.get(&addr) else { return };
        let base = i64::from(MG_SLOT_BASE);
        if slot < base || (slot - base) % 8 != 0 {
            return;
        }
        self.object_of.insert(dst, dst);
        self.dead.insert(dst, false);
        self.borrowed.insert(dst);
        self.slot_roots.insert(dst, slot);
    }

    fn end_slot_roots(&mut self, op: &Op) {
        if self.slot_roots.is_empty() {
            return;
        }
        let ended: Vec<ValueId> = match op {
            Op::Call { .. } | Op::CallFn { .. } | Op::CallImport { .. } | Op::CallIndirect { .. } => {
                self.slot_roots.keys().copied().collect()
            }
            Op::Prim { kind: PrimKind::Store { .. }, args, .. } => {
                let (Some(slot), Some(val)) = (args.first().and_then(|a| self.consts.get(a)), args.get(1)) else {
                    return;
                };
                let kept = self.carried.get(val).copied();
                self.slot_roots.iter().filter(|(r, s)| *s == slot && Some(**r) != kept).map(|(r, _)| *r).collect()
            }
            _ => return,
        };
        for r in ended {
            self.slot_roots.remove(&r);
            self.borrowed.remove(&r);
            self.dead.insert(r, true);
        }
    }

    fn record_carrier(&mut self, dst: Option<ValueId>, args: &[ValueId]) {
        if let (Some(d), Some(&src)) = (dst, args.first()) {
            if self.slot_roots.contains_key(&src) {
                self.carried.insert(d, src);
            }
        }
    }
}

impl OwnershipScan {
    fn own_merge(&mut self, dst: ValueId) {
        if self.owning_merges.contains(&dst) {
            self.own_fresh_object(dst);
        }
    }
}

impl OwnershipScan {
    fn move_slot_reference(
        &mut self,
        slot: ValueId,
        (then_object, else_object): (ValueId, ValueId),
        then_rc: &mut FlatMap<i64>,
        then_obj: &mut FlatMap<ValueId>,
    ) {
        let held_then = then_rc.get(&then_object).copied().unwrap_or(0);
        let held_else = self.rc.get(&else_object).copied().unwrap_or(0);
        if held_then < 1 || held_else < 1 {
            return;
        }
        self.slot_objects += 1;
        let own = ValueId(u32::MAX - self.slot_objects);
        then_rc.insert(then_object, held_then - 1);
        then_rc.insert(own, 1);
        then_obj.insert(slot, own);
        self.rc.insert(else_object, held_else - 1);
        self.rc.insert(own, 1);
        self.object_of.insert(slot, own);
    }
}

impl OwnershipScan {
    fn cow_copy(&mut self, dst: ValueId, o: ValueId) -> bool {
        let shared = self.borrowed.contains(&o) || self.child_parent.contains_key(&o);
        if !shared || !self.cow_dups.contains(&dst) {
            return false;
        }
        self.own_fresh_object(dst);
        true
    }
}
