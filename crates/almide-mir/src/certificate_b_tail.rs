pub(crate) fn merge_dsts_holding_a_reference(func: &MirFunction) -> std::collections::HashSet<crate::ValueId> {
    let mut held = ownership_certificate_released_merge_dsts(func);
    let (feeder_to_slot, _, _) = loop_carried_slots(func);
    for op in &func.ops {
        if let Op::IfThen { dst: Some(d), .. } = op {
            if feeder_to_slot.contains_key(d) {
                held.insert(*d);
            }
        }
    }
    held
}

fn ownership_certificate_released_merge_dsts(
    func: &MirFunction,
) -> std::collections::HashSet<crate::ValueId> {
    let mut released_merge_dsts: std::collections::HashSet<crate::ValueId> =
        std::collections::HashSet::new();
    let mut merge_dsts: std::collections::HashSet<crate::ValueId> = std::collections::HashSet::new();
    for op in &func.ops {
        match op {
            Op::IfThen { dst: Some(d), .. } => {
                merge_dsts.insert(*d);
            }
            Op::Else { val: Some(v) } | Op::EndIf { val: Some(v) } if merge_dsts.contains(v) => {
                released_merge_dsts.insert(*v);
            }
            _ => released_merge_dsts.extend(merge_release_value(op).filter(|v| merge_dsts.contains(v))),
        }
    }
    if let Some(r) = func.ret {
        if merge_dsts.contains(&r) {
            released_merge_dsts.insert(r);
        }
    }
    let heap_objs = loop_carried_slots_heap_objs(func);
    released_merge_dsts.retain(|d| heap_objs.contains(d));
    released_merge_dsts
}

fn ownership_certificate_consumed_values(func: &MirFunction) -> std::collections::HashSet<crate::ValueId> {
    func.ops
        .iter()
        .filter_map(|op| match op {
            Op::Consume { v } => Some(*v),
            _ => None,
        })
        .collect()
}

pub fn ownership_certificate(func: &MirFunction) -> String {
    ownership_certificate_with_poison(func).0
}

/// [`ownership_certificate`] plus whether ANY region flush emitted the
/// always-rejecting POISON `{i|}` (a nested-region arm that cannot be
/// represented flat). The poison REPLACES real arm events, so event COUNTS
/// read off a poisoned certificate are meaningless — the backing gate skips
/// them (#1146); the kernel-proven checker still rejects the poisoned cert,
/// which is the poison's whole job.
pub fn ownership_certificate_with_poison(func: &MirFunction) -> (String, bool) {
    let (cert, poisoned, _) = certificate_scan(func);
    (cert, poisoned)
}

fn certificate_scan(func: &MirFunction) -> (String, bool, usize) {
    let (lines, poisoned, cow_opened, _) = certificate_lines(func);
    let mut out = String::new();
    for (_, line) in &lines {
        out.push_str(line);
        out.push('\n');
    }
    crate::trace::trace_for("ALMIDE_DBG_CERT", &func.name, || {
        let numbered: Vec<String> = lines.iter().map(|(v, l)| format!("  v{} {l}", v.0)).collect();
        format!("[cert] {} poisoned={poisoned}\n{}", func.name, numbered.join("\n"))
    });
    (out, poisoned, cow_opened)
}

pub(crate) fn certificate_lines(func: &MirFunction) -> (Vec<(ValueId, String)>, bool, usize, Vec<ValueId>) {
    let (feeder_to_slot, slots, line_slots) = loop_carried_slots(func);
    let moved_slots: BTreeSet<ValueId> = func
        .call_moves
        .iter()
        .filter_map(|&i| match func.ops.get(i) {
            Some(Op::Consume { v }) if slots.contains(v) || line_slots.contains(v) => Some(*v),
            _ => None,
        })
        .collect();
    let slot_chain = merge_slot_chain(func, &feeder_to_slot, &moved_slots);
    let depth: u32 = 0;
    let mut s = Streams::new();

    let released_merge_dsts = ownership_certificate_released_merge_dsts(func);
    let consumed_values = ownership_certificate_consumed_values(func);

    for p in &func.params {
        if p.repr.is_heap() {
            s.of.insert(p.value, p.value);
            if func.owned_params.contains(&p.value) || func.inout_params.contains(&p.value) {
                s.event(p.value, 'i');
            }
        }
    }

    let mut scan = CertScan {
        depth,
        s,
        released_merge_dsts,
        consumed_values,
        feeder_to_slot,
        slots,
        line_slots,
        addr_of: BTreeMap::new(),
        child_of: BTreeMap::new(),
        paths: PathScopes { cow_dups: cow_dup_dsts(func), ..PathScopes::default() },
        call_move: false,
        call_move_objs: Vec::new(),
        slot_chain,
        moved_slots,
        merge_credit: Vec::new(),
        merge_pending: Vec::new(),
        borrowed_params: func
            .params
            .iter()
            .filter(|p| p.repr.is_heap() && !func.owned_params.contains(&p.value) && !func.inout_params.contains(&p.value))
            .map(|p| p.value)
            .collect(),
        unfolded: BTreeSet::new(),
        loop_streams: Vec::new(),
    };
    for (i, op) in func.ops.iter().enumerate() {
        scan.call_move = func.call_moves.contains(&i);
        scan.step(op);
        if crate::mir_wellformed::aborts_before_arm_end(&func.ops, i) {
            let mut objects: BTreeSet<_> = scan.s.of.values().copied().collect();
            objects.extend(scan.paths.retired.iter().copied());
            for object in objects { scan.s.event(object, 't'); }
        }
    }

    while !scan.s.frames.is_empty() {
        scan.s.flush_branch();
    }

    if let Some(r) = func.ret {
        if scan.s.of.contains_key(&r) {
            let o = scan.s.object_of(r);
            scan.s.event(o, 'm');
        }
    }

    let lines = scan.s.order.iter().map(|o| (*o, scan.s.stream[o].clone())).collect();
    (lines, scan.s.poisoned, scan.paths.cow_opened, scan.call_move_objs)
}

/// The NON-RECURRING soundness gate for the borrow-by-default calling
/// convention, shared by the corpus classifier AND the lowering exit (#1146):
/// EVERY `+1` event in the ownership certificate must be BACKED by a real
/// runtime op — an `i` by an `Alloc`/`ListLit`, a heap-result call, or a
/// credited branch merge; an `a` by a `Dup` — and every such op must have its
/// cert line. A strict EQUALITY, so an unbacked synthetic `+1` (the
/// gate-blind use-after-free class) AND a backed-but-uncertified op (the
/// fs.fold_lines_chunked loop shape: one more real op than cert lines) both
/// refuse.
pub fn plus_one_events_backed(func: &MirFunction) -> bool {
    let (cert, poisoned, cow_opened) = certificate_scan(func);
    if poisoned {
        return true;
    }
    let i = cert.chars().filter(|c| *c == 'i').count();
    let a = cert.chars().filter(|c| *c == 'a').count();
    let allocs = func
        .ops
        .iter()
        .filter(|o| matches!(o, crate::Op::Alloc { .. } | crate::Op::ListLit { .. }))
        .count();
    let heap_results = func
        .ops
        .iter()
        .filter(|o| match o {
            crate::Op::Call { dst: Some(_), result: Some(r), .. }
            | crate::Op::CallFn { dst: Some(_), result: Some(r), .. }
            | crate::Op::CallIndirect { dst: Some(_), result: Some(r), .. }
            | crate::Op::CallImport { dst: Some(_), result: Some(r), .. } => r.is_heap(),
            _ => false,
        })
        .count();
    let dups = func.ops.iter().filter(|o| matches!(o, crate::Op::Dup { .. })).count();
    let merge_credits = merge_dst_i_credits(func);
    let lent = func.params.iter().filter(|p| p.repr.is_heap() && func.inout_params.contains(&p.value)).count();
    if i != allocs + heap_results + merge_credits + cow_opened + lent {
        return false;
    }
    a + cow_opened == dups
}

impl CertScan {
    fn read_probes(&mut self, op: &Op) {
        match op {
            Op::Call { args, .. }
            | Op::CallFn { args, .. }
            | Op::CallImport { args, .. }
            | Op::CallIndirect { args, .. } => self.call_arg_probes(args),
            Op::Prim { kind, dst, args } => self.prim_read_probe(kind, *dst, args),
            Op::IntBinOp { dst, op: crate::IntOp::Add, a, b } => self.address_alias(*dst, *a, *b),
            Op::ListGetScalar { list, .. } | Op::ListSetScalar { list, .. } => self.probe_handle(*list),
            Op::ChargeDyn { src, .. } => self.probe_handle(*src),
            Op::Pure { uses, .. } => uses.iter().for_each(|v| self.probe_handle(*v)),
            Op::Borrow { v } | Op::MakeUnique { v } => self.probe_raw_child(*v),
            Op::Dup { src, .. } => self.probe_raw_child(*src),
            Op::SetLocal { local, src } => self.rebind_ends_children(*local, *src),
            _ => {}
        }
    }

    fn call_arg_probes(&mut self, args: &[CallArg]) {
        for a in args {
            if let CallArg::Handle(v) = a {
                self.probe_address(*v);
            }
        }
    }

    fn prim_read_probe(&mut self, kind: &PrimKind, dst: Option<ValueId>, args: &[ValueId]) {
        let Some(&first) = args.first() else { return };
        match kind {
            PrimKind::LoadHandle => {
                self.probe_address(first);
                self.load_child(dst, first);
                self.note_view(dst, first);
            }
            PrimKind::Load { .. } | PrimKind::Store { .. } => self.probe_address(first),
            k if k.reads_native_carrier() => self.probe_address(first),
            PrimKind::Handle => {
                self.child_handle(dst, first);
                self.note_view(dst, first);
                if let (Some(d), true) = (dst, self.s.of.contains_key(&first)) {
                    self.paths.carriers.insert(d);
                }
            }
            PrimKind::ElemAddr => {
                self.probe_address(first);
                if let (Some(d), Some(o)) = (dst, self.address_object(first)) {
                    self.addr_of.insert(d, o);
                }
                self.note_view(dst, first);
            }
            _ => {}
        }
    }

    fn address_alias(&mut self, dst: ValueId, a: ValueId, b: ValueId) {
        match (self.address_object(a), self.address_object(b)) {
            (Some(o), None) => {
                self.addr_of.insert(dst, o);
                self.note_view(Some(dst), a);
            }
            (None, Some(o)) => {
                self.addr_of.insert(dst, o);
                self.note_view(Some(dst), b);
            }
            _ => {}
        }
    }

    fn address_object(&self, v: ValueId) -> Option<ValueId> {
        if let Some(&o) = self.addr_of.get(&v) {
            return Some(o);
        }
        if self.is_raw_child(v) {
            return Some(v);
        }
        self.s.of.get(&v).map(|_| self.s.object_of(v))
    }

    fn probe_address(&mut self, addr: ValueId) {
        if self.paths.rebound.contains(&addr) {
            self.s.event(addr, 'b');
            return;
        }
        if let Some(o) = self.address_object(addr) {
            self.probe_object(o);
        }
    }

    fn probe_handle(&mut self, v: ValueId) {
        if self.paths.rebound.contains(&v) {
            self.s.event(v, 'b');
        } else if self.s.of.contains_key(&v) {
            let o = self.s.object_of(v);
            self.probe_object(o);
        } else {
            self.probe_raw_child(v);
        }
    }

    fn probe_object(&mut self, o: ValueId) {
        if self.child_of.contains_key(&o) {
            self.child_probe(o);
        } else if self.owned_line(o) {
            self.s.event(o, 'b');
        }
    }

    fn owned_line(&self, o: ValueId) -> bool {
        if let Some(line) = self.s.stream.get(&o) {
            return line.starts_with('i');
        }
        for fr in &self.s.frames {
            let t = fr.then_ev.get(&o).map_or("", |s| s.as_str());
            let e = fr.else_ev.get(&o).map_or("", |s| s.as_str());
            if !t.is_empty() {
                return t.starts_with('i');
            }
            if !e.is_empty() {
                return e.starts_with('i');
            }
        }
        false
    }
}

impl CertScan {
    fn is_raw_child(&self, v: ValueId) -> bool {
        self.child_of.contains_key(&v) && !self.s.of.contains_key(&v)
    }

    fn load_child(&mut self, dst: Option<ValueId>, addr: ValueId) {
        if let (Some(d), Some(o)) = (dst, self.address_object(addr)) {
            if !self.s.of.contains_key(&d) {
                self.child_of.insert(d, o);
            }
        }
    }

    fn child_handle(&mut self, dst: Option<ValueId>, src: ValueId) {
        if let (Some(d), true) = (dst, self.is_raw_child(src)) {
            self.addr_of.insert(d, src);
        }
    }

    fn rebind_ends_children(&mut self, local: ValueId, new: ValueId) {
        if !self.s.of.contains_key(&local) {
            return;
        }
        let slot = self.s.object_of(local);
        if self.borrowed_params.contains(&slot) {
            return;
        }
        let mut ended: Vec<ValueId> = self.child_of.keys().copied().filter(|&c| self.viewed_from_slot(c, slot)).collect();
        ended.extend(self.addr_of.iter().filter(|(_, &o)| o == slot).map(|(&a, _)| a));
        ended.extend(self.paths.carriers.iter().copied().filter(|&c| c != local && self.s.of.contains_key(&c) && self.s.object_of(c) == slot));
        ended.retain(|v| self.paths.view_src.get(v) != Some(&new));
        self.paths.rebound.extend(ended);
    }

    fn note_view(&mut self, view: Option<ValueId>, from: ValueId) {
        let Some(v) = view else { return };
        let base = self.paths.view_src.get(&from).copied().unwrap_or(from);
        self.paths.view_src.insert(v, base);
        self.paths.rebound.remove(&v);
        if self.paths.rebound.contains(&from) && !self.is_raw_child(from) {
            self.paths.rebound.insert(v);
        }
    }

    fn viewed_from_slot(&self, c: ValueId, slot: ValueId) -> bool {
        let mut o = c;
        while let Some(&p) = self.child_of.get(&o) {
            if p == slot {
                return true;
            }
            if self.path_balance(p) > 0 {
                return false;
            }
            o = p;
        }
        o == slot
    }

    fn probe_raw_child(&mut self, v: ValueId) {
        if self.is_raw_child(v) {
            self.child_probe(v);
        }
    }

    fn child_probe(&mut self, child: ValueId) {
        let mut c = child;
        loop {
            if self.path_balance(c) > 0 || self.paths.rebound.contains(&c) {
                self.s.event(c, 'b');
                return;
            }
            let Some(&p) = self.child_of.get(&c) else { return };
            if !self.child_of.contains_key(&p) {
                if self.owned_line(p) {
                    self.s.event(p, 'b');
                }
                return;
            }
            c = p;
        }
    }

    fn path_balance(&self, o: ValueId) -> i64 {
        let mut b = self.s.stream.get(&o).map_or(0, |l| path_net(l));
        for fr in &self.s.frames {
            let arm = if fr.in_else { &fr.else_ev } else { &fr.then_ev };
            b += arm.get(&o).map_or(0, |l| path_net(l));
        }
        b
    }
}

impl CertScan {
    fn cow_copy(&mut self, dst: ValueId, src: ValueId) -> bool {
        if !self.paths.cow_dups.contains(&dst) || self.feeder_to_slot.contains_key(&dst) || self.slot_object(dst) {
            return false;
        }
        let src_obj = if self.s.of.contains_key(&src) { Some(self.s.object_of(src)) } else { None };
        let shared = match src_obj {
            Some(o) => !self.owned_line(o),
            None => self.is_raw_child(src),
        };
        if !shared {
            return false;
        }
        self.s.of.insert(dst, dst);
        self.s.event(dst, 'i');
        self.paths.cow_opened += 1;
        true
    }

    fn slot_object(&self, h: ValueId) -> bool {
        self.slots.iter().chain(&self.line_slots).any(|&sl| sl == h || self.s.object_of(sl) == h)
    }
}

pub(crate) fn cow_dup_dsts(func: &MirFunction) -> BTreeSet<ValueId> {
    let uniqued: BTreeSet<ValueId> =
        func.ops.iter().filter_map(|op| if let Op::MakeUnique { v } = op { Some(*v) } else { None }).collect();
    func.ops
        .iter()
        .filter_map(|op| if let Op::Dup { dst, .. } = op { Some(*dst) } else { None })
        .filter(|d| uniqued.contains(d))
        .collect()
}

type PathMaps = (BTreeMap<ValueId, ValueId>, BTreeMap<ValueId, ValueId>, BTreeMap<ValueId, ValueId>);

#[derive(Default)]
struct PathScopes {
    entry: Vec<PathMaps>,
    out: BTreeSet<ValueId>,
    retired: BTreeSet<ValueId>,
    rebound: BTreeSet<ValueId>,
    carriers: BTreeSet<ValueId>,
    cow_dups: BTreeSet<ValueId>,
    cow_opened: usize,
    view_src: BTreeMap<ValueId, ValueId>,
    rebound_entry: Vec<(BTreeSet<ValueId>, BTreeSet<ValueId>)>,
}

impl CertScan {
    fn path_maps(&self) -> PathMaps {
        (self.s.of.clone(), self.addr_of.clone(), self.child_of.clone())
    }

    fn enter_branch_scope(&mut self) {
        let maps = self.path_maps();
        self.paths.entry.push(maps);
        let rebound = self.paths.rebound.clone();
        self.paths.rebound_entry.push((rebound, BTreeSet::new()));
    }

    fn leave_arm_rebound(&mut self, is_end: bool) {
        if is_end {
            let Some((_, then_left)) = self.paths.rebound_entry.pop() else { return };
            self.paths.rebound.extend(then_left);
        } else if let Some((entry, then_left)) = self.paths.rebound_entry.last_mut() {
            *then_left = std::mem::replace(&mut self.paths.rebound, entry.clone());
        }
    }

    fn leave_arm(&mut self, is_end: bool) {
        self.leave_arm_rebound(is_end);
        let Some(entry) = (if is_end { self.paths.entry.pop() } else { self.paths.entry.last().cloned() }) else {
            return;
        };
        let defined = |m: &BTreeMap<ValueId, ValueId>, e: &BTreeMap<ValueId, ValueId>| {
            m.keys().filter(|k| !e.contains_key(k)).copied().collect::<Vec<_>>()
        };
        let mut gone = defined(&self.s.of, &entry.0);
        gone.extend(defined(&self.addr_of, &entry.1));
        gone.extend(defined(&self.child_of, &entry.2));
        self.paths.retired.extend(self.s.of.values().copied());
        self.paths.out.extend(gone);
        (self.s.of, self.addr_of, self.child_of) = entry;
    }

    fn out_of_path(&self, v: ValueId) -> bool {
        self.paths.out.contains(&v)
            && !self.s.of.contains_key(&v)
            && !self.addr_of.contains_key(&v)
            && !self.child_of.contains_key(&v)
    }

    fn cross_path_probes(&mut self, op: &Op) {
        let uses: Vec<ValueId> = handle_uses(op).into_iter().filter(|v| self.out_of_path(*v)).collect();
        for v in uses {
            self.s.event(v, 'b');
        }
    }

    fn return_step(&mut self, val: Option<ValueId>) {
        if let Some(v) = val {
            if self.s.of.contains_key(&v) {
                let o = self.s.object_of(v);
                self.s.event(o, 'm');
            }
        }
        let mut objs: BTreeSet<ValueId> = self.s.of.values().copied().collect();
        objs.extend(self.paths.retired.iter().copied());
        for o in objs {
            self.s.event(o, 'x');
        }
    }
}

pub(crate) fn handle_uses(op: &Op) -> Vec<ValueId> {
    match op {
        Op::Dup { src, .. } => vec![*src],
        Op::Consume { v } | Op::Borrow { v } | Op::MakeUnique { v } => vec![*v],
        Op::ListGetScalar { list, .. } | Op::ListSetScalar { list, .. } => vec![*list],
        Op::ChargeDyn { src, .. } => vec![*src],
        Op::SetLocal { src, .. } => vec![*src],
        Op::Pure { uses, .. } => uses.clone(),
        Op::Prim { args, .. } => args.clone(),
        Op::IntBinOp { a, b, .. } => vec![*a, *b],
        Op::Else { val } | Op::EndIf { val } | Op::Return { val } => val.iter().copied().collect(),
        Op::Call { args, .. } | Op::CallFn { args, .. } | Op::CallImport { args, .. } | Op::CallIndirect { args, .. } => args
            .iter()
            .filter_map(|a| if let CallArg::Handle(v) = a { Some(*v) } else { None })
            .collect(),
        _ => drop_family_value(op).into_iter().collect(),
    }
}

fn borrowed_roots(func: &MirFunction) -> BTreeSet<ValueId> {
    let mut roots: BTreeSet<ValueId> = func
        .params
        .iter()
        .filter(|p| p.repr.is_heap() && !func.owned_params.contains(&p.value) && !func.inout_params.contains(&p.value))
        .map(|p| p.value)
        .collect();
    for op in &func.ops {
        if let Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), .. } = op {
            roots.insert(*d);
        }
    }
    let mut dropped: BTreeSet<ValueId> = BTreeSet::new();
    let mut refused: BTreeSet<ValueId> = BTreeSet::new();
    for op in &func.ops {
        if let Some(v) = drop_family_value(op) {
            if roots.contains(&v) {
                dropped.insert(v);
            }
        }
        if let Op::SetLocal { local, .. } = op {
            if dropped.contains(local) {
                refused.insert(*local);
            }
        }
    }
    refused
}
