fn frame_owns(fr: &BranchFrame, o: ValueId) -> bool {
    if fr.then_ev.get(&o).is_some_and(|l| l.contains(['i', 'a'])) {
        return true;
    }
    fr.else_ev.get(&o).is_some_and(|l| l.contains(['i', 'a']))
}

fn frame_has(fr: &BranchFrame, o: ValueId) -> bool {
    if fr.then_ev.contains_key(&o) {
        return true;
    }
    fr.else_ev.contains_key(&o)
}

fn flat_concat_ok(t: &str, e: &str) -> bool {
    if structured_net(t) != Some(0) {
        return false;
    }
    if structured_net(e) != Some(0) {
        return false;
    }
    !exits_at_top(t) && !exits_at_top(e)
}

fn exits_at_top(seg: &str) -> bool {
    let mut depth = 0i32;
    for c in seg.chars() {
        match c {
            '(' | '{' | '[' => depth += 1,
            ')' | '}' | ']' => depth -= 1,
            'x' | 't' if depth == 0 => return true,
            _ => {}
        }
    }
    false
}

fn either_has_delimiter(t: &str, e: &str) -> bool {
    if t.contains(['(', ')', '{', '}', '[', ']']) {
        return true;
    }
    e.contains(['(', ')', '{', '}', '[', ']'])
}

fn leaving_arm_alone(t: &str, e: &str) -> Option<String> {
    match (exits_at_top(t), exits_at_top(e)) {
        (true, false) if !either_has_delimiter(t, "") => Some(format!("{{{t}|}}{e}")),
        (false, true) if !either_has_delimiter(e, "") => Some(format!("{{|{e}}}{t}")),
        _ => None,
    }
}

struct Streams {
    of: BTreeMap<ValueId, ValueId>,
    order: Vec<ValueId>,
    stream: BTreeMap<ValueId, String>,
    frames: Vec<BranchFrame>,
    poisoned: bool,
    in_loop: bool,
}

fn seg_net(seg: &str) -> i64 {
    seg.chars()
        .map(|c| match c {
            'i' | 'a' => 1,
            'd' | 'm' | 'M' => -1,
            _ => 0,
        })
        .sum()
}

fn path_net(seg: &str) -> i64 {
    let (mut net, mut rest) = (0, seg);
    while let Some(open) = rest.find('{') {
        net += seg_net(&rest[..open]);
        let body = &rest[open + 1..];
        let Some(close) = body.find('}') else { return net + seg_net(body) };
        let (t, e) = body[..close].split_once('|').unwrap_or((&body[..close], ""));
        net += if exits_at_top(t) { seg_net(e) } else { seg_net(t) };
        rest = &body[close + 1..];
    }
    net + seg_net(rest)
}

fn without_empty_regions(seg: &str) -> String {
    let mut s = seg.to_string();
    loop {
        let next = s.replace("()", "").replace("[|]", "");
        if next == s {
            return s;
        }
        s = next;
    }
}

fn structured_net(seg: &str) -> Option<i64> {
    let mut net = 0i64;
    let mut chars = seg.chars();
    while let Some(c) = chars.next() {
        let close = match c {
            '(' => ')',
            '{' => '}',
            '[' => ']',
            ')' | '}' | ']' | '|' => return None,
            c => {
                net += seg_net(c.encode_utf8(&mut [0u8; 4]));
                continue;
            }
        };
        let mut arms: Vec<String> = vec![String::new()];
        loop {
            match chars.next()? {
                x if x == close => break,
                '|' if close != ')' && arms.len() == 1 => arms.push(String::new()),
                '{' if close == ')' => {
                    let mut inner = String::from("{");
                    loop {
                        match chars.next()? {
                            '}' => break,
                            '(' | ')' | '{' | '[' | ']' => return None,
                            x => inner.push(x),
                        }
                    }
                    inner.push('}');
                    net += structured_net(&inner)?;
                }
                '(' | ')' | '{' | '}' | '[' | ']' | '|' => return None,
                x => arms.last_mut()?.push(x),
            }
        }
        let nets: Vec<i64> = arms.iter().map(|a| seg_net(a)).collect();
        let marked: Vec<bool> = arms.iter().map(|a| a.contains(['x', 't'])).collect();
        match close {
            ')' if nets == [0] && marked == [false] => {}
            ']' if nets == [0, 0] && marked == [false, false] => {}
            '}' if marked == [true, false] => net += nets[1],
            '}' if marked == [false, true] => net += nets[0],
            '}' if nets.len() == 2 && marked == [false, false] && nets[0] == nets[1] => net += nets[0],
            _ => return None,
        }
    }
    Some(net)
}

impl Streams {
    fn new() -> Self {
        Streams {
            of: BTreeMap::new(),
            order: Vec::new(),
            stream: BTreeMap::new(),
            frames: Vec::new(),
            poisoned: false,
            in_loop: false,
        }
    }
    fn append_seg(&mut self, o: ValueId, seg: &str) {
        if let Some(fr) = self.frames.last_mut() {
            if !frame_has(fr, o) {
                fr.order.push(o);
            }
            let map = if fr.in_else { &mut fr.else_ev } else { &mut fr.then_ev };
            map.entry(o).or_default().push_str(seg);
            return;
        }
        match self.stream.entry(o) {
            std::collections::btree_map::Entry::Vacant(slot) => {
                slot.insert(String::new()).push_str(seg);
                self.order.push(o);
            }
            std::collections::btree_map::Entry::Occupied(mut line) => line.get_mut().push_str(seg),
        }
    }
    fn event(&mut self, o: ValueId, c: char) {
        let mut buf = [0u8; 4];
        self.append_seg(o, c.encode_utf8(&mut buf));
    }
    fn open_branch(&mut self) {
        self.frames.push(BranchFrame::default());
    }
    fn else_branch(&mut self) {
        if let Some(fr) = self.frames.last_mut() {
            fr.in_else = true;
        }
    }
    fn flush_branch(&mut self) {
        let fr = match self.frames.pop() {
            Some(fr) => fr,
            None => return,
        };
        for o in fr.order {
            let t = without_empty_regions(&fr.then_ev.get(&o).cloned().unwrap_or_default());
            let e = without_empty_regions(&fr.else_ev.get(&o).cloned().unwrap_or_default());
            let seg = if flat_concat_ok(&t, &e) {
                format!("{t}{e}")
            } else if self.in_loop && t == e && !either_has_delimiter(&t, &e) && !t.contains(['x', 'X', 't', 'T']) {
                t
            } else if either_has_delimiter(&t, &e) {
                let split = if self.in_loop { None } else { leaving_arm_alone(&t, &e) };
                split.unwrap_or_else(|| {
                    self.poisoned = true;
                    "{i|}".to_string()
                })
            } else {
                format!("{{{t}|{e}}}")
            };
            self.append_seg(o, &seg);
        }
    }
    fn balance(&self, o: ValueId) -> i64 {
        let mut b = self.stream.get(&o).map(|line| path_net(line)).unwrap_or(0);
        for fr in &self.frames {
            let active = if fr.in_else { &fr.else_ev } else { &fr.then_ev };
            if let Some(events) = active.get(&o) { b += path_net(events); }
        }
        b
    }
    fn object_of(&self, handle: ValueId) -> ValueId {
        self.of.get(&handle).copied().unwrap_or(handle)
    }
}

fn loop_carried_slots(
    func: &MirFunction,
) -> (BTreeMap<ValueId, ValueId>, BTreeSet<ValueId>, BTreeSet<ValueId>) {
    let heap_objs = loop_carried_slots_heap_objs(func);
    loop_carried_slots_feeder_slots(func, &heap_objs)
}

fn loop_carried_slots_heap_objs(func: &MirFunction) -> BTreeSet<ValueId> {
    let mut heap_objs: BTreeSet<ValueId> = BTreeSet::new();
    for p in &func.params {
        if p.repr.is_heap() {
            heap_objs.insert(p.value);
        }
    }
    let mut if_stack: Vec<(Option<ValueId>, bool)> = Vec::new();
    for op in &func.ops {
        heap_objs_step(op, &mut heap_objs, &mut if_stack);
    }
    heap_objs
}

fn heap_objs_step(
    op: &Op,
    heap_objs: &mut BTreeSet<ValueId>,
    if_stack: &mut Vec<(Option<ValueId>, bool)>,
) {
    if let Some(d) = heap_call_dst(op).or_else(|| alloc_class_prim_dst(op)) {
        heap_objs.insert(d);
        return;
    }
    match op {
        Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => {
            heap_objs.insert(*dst);
        }
        Op::Dup { dst, .. } => {
            heap_objs.insert(*dst);
        }
        Op::IfThen { dst, .. } => {
            if_stack.push((*dst, false));
        }
        Op::Else { val } => {
            if let (Some(frame), Some(v)) = (if_stack.last_mut(), val) {
                if heap_objs.contains(v) {
                    frame.1 = true;
                }
            }
        }
        Op::EndIf { val } => endif_merge_heap(*val, heap_objs, if_stack),
        _ => {}
    }
}

fn endif_merge_heap(
    val: Option<ValueId>,
    heap_objs: &mut BTreeSet<ValueId>,
    if_stack: &mut Vec<(Option<ValueId>, bool)>,
) {
    if let Some((dst, then_heap)) = if_stack.pop() {
        let heap = if then_heap {
            true
        } else {
            val.is_some_and(|v| heap_objs.contains(&v))
        };
        if heap {
            if let Some(d) = dst {
                heap_objs.insert(d);
            }
        }
    }
}

fn loop_carried_slots_feeder_slots(
    func: &MirFunction,
    heap_objs: &BTreeSet<ValueId>,
) -> (BTreeMap<ValueId, ValueId>, BTreeSet<ValueId>, BTreeSet<ValueId>) {
    let mut feeder_to_slot: BTreeMap<ValueId, ValueId> = BTreeMap::new();
    let mut slots: BTreeSet<ValueId> = BTreeSet::new();
    let mut line_slots: BTreeSet<ValueId> = BTreeSet::new();
    let mut depth: u32 = 0;
    let borrowed = borrowed_roots(func);
    for op in &func.ops {
        match op {
            Op::LoopStart => depth += 1,
            Op::LoopEnd => depth = depth.saturating_sub(1),
            Op::SetLocal { local, src } if heap_objs.contains(src) && !borrowed.contains(local) => {
                feeder_to_slot.insert(*src, *local);
                if depth > 0 {
                    slots.insert(*local);
                } else {
                    line_slots.insert(*local);
                }
            }
            _ => {}
        }
    }
    (feeder_to_slot, slots, line_slots)
}

struct CertScan {
    depth: u32,
    s: Streams,
    released_merge_dsts: std::collections::HashSet<crate::ValueId>,
    consumed_values: std::collections::HashSet<crate::ValueId>,
    feeder_to_slot: BTreeMap<ValueId, ValueId>,
    slots: BTreeSet<ValueId>,
    line_slots: BTreeSet<ValueId>,
    addr_of: BTreeMap<ValueId, ValueId>,
    child_of: BTreeMap<ValueId, ValueId>,
    paths: PathScopes,
    call_move: bool,
    call_move_objs: Vec<ValueId>,
    moved_slots: BTreeSet<ValueId>,
    slot_chain: BTreeMap<ValueId, ValueId>,
    merge_credit: Vec<Option<ValueId>>,
    merge_pending: Vec<Option<ValueId>>,
    borrowed_params: BTreeSet<ValueId>,
    unfolded: BTreeSet<ValueId>,
    loop_streams: Vec<ValueId>,
}

impl CertScan {
    fn step(&mut self, op: &Op) {
        self.cross_path_probes(op);
        self.read_probes(op);
        if let Some(v) = drop_family_value(op) {
            let o = self.s.object_of(v);
            self.s.event(o, 'd');
            return;
        }
        if let Some(d) = alloc_class_prim_dst(op) {
            self.feed_or_own(d, 'i');
            return;
        }
        if let Some(d) = heap_call_dst(op) {
            self.feed_or_own(d, 'i');
            return;
        }
        match op {
            Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => self.feed_or_own(*dst, 'i'),
            Op::Dup { dst, src } => self.dup_step(*dst, *src),
            Op::Consume { v } => {
                let o = self.s.object_of(*v);
                if self.call_move {
                    self.call_move_objs.push(o);
                    self.s.event(o, 'M');
                } else {
                    self.s.event(o, 'm');
                }
            }
            Op::SetLocal { local, .. } => self.line_slot_close(*local),
            Op::IfThen { dst, .. } => self.open_merge(*dst),
            Op::Else { val } => self.close_arm(val, false),
            Op::EndIf { val } => self.close_arm(val, true),
            Op::Return { val } => self.return_step(*val),
            Op::Borrow { v } | Op::MakeUnique { v } => self.live_use_step(*v),
            Op::LoopStart => self.enter_loop(),
            Op::LoopEnd => self.exit_loop(),
            _ => self.rc_prim_step(op),
        }
    }

    fn rc_prim_step(&mut self, op: &Op) {
        match op {
            Op::Prim { kind: PrimKind::Handle | PrimKind::ResErrStr, dst: Some(d), args } => {
                if let Some(&o) = args.first().and_then(|a| self.s.of.get(a)) {
                    self.s.of.insert(*d, o);
                }
            }
            Op::Prim { kind: PrimKind::RcInc, args, .. } => {
                if let Some(&o) = args.first().and_then(|a| self.s.of.get(a)) {
                    self.s.event(o, 'a');
                }
            }
            Op::Prim { kind: PrimKind::RcDec, args, .. } => {
                if let Some(&o) = args.first().and_then(|a| self.s.of.get(a)) {
                    self.s.event(o, 'd');
                }
            }
            _ => {}
        }
    }

    fn close_arm(&mut self, val: &Option<ValueId>, is_end: bool) {
        if let Some(v) = val {
            if self.arm_val_moves(*v) {
                let o = self.s.object_of(*v);
                self.s.event(o, 'm');
            }
        }
        let credit = self.merge_credit.last().copied().flatten();
        if let (Some(slot), Some(v)) = (credit, val) {
            if !self.slot_chain.contains_key(v) {
                let so = self.s.object_of(slot);
                self.s.event(so, 'i');
            }
        }
        if is_end {
            self.merge_credit.pop();
        }
        if is_end {
            self.s.flush_branch();
        } else {
            self.s.else_branch();
        }
        self.leave_arm(is_end);
        if is_end {
            if let Some(d) = self.merge_pending.pop().flatten() {
                self.s.of.insert(d, d);
                self.s.event(d, 'i');
            }
        }
    }

    fn try_feed(&mut self, dst: ValueId, ev: char) -> bool {
        let Some(&slot) = self.feeder_to_slot.get(&dst) else { return false };
        let so = self.s.object_of(slot);
        self.s.of.insert(dst, so);
        if self.straight_line_slot(slot) {
            self.s.event(so, '(');
        }
        self.s.event(so, ev);
        true
    }

    fn straight_line_slot(&self, slot: ValueId) -> bool {
        if !self.line_slots.contains(&slot) {
            return false;
        }
        self.s.frames.is_empty() && self.depth == 0
    }

    fn feed_or_own(&mut self, dst: ValueId, ev: char) {
        if !self.try_feed(dst, ev) {
            self.s.of.insert(dst, dst);
            self.s.event(dst, ev);
        }
    }

    fn arm_val_moves(&self, v: crate::ValueId) -> bool {
        if !self.s.of.contains_key(&v) {
            return false;
        }
        if self.s.balance(self.s.object_of(v)) <= 0 {
            return false;
        }
        if self.consumed_values.contains(&v) {
            return false;
        }
        if self.slots.contains(&self.s.object_of(v)) {
            return false;
        }
        if self.feeder_to_slot.contains_key(&v) {
            return false;
        }
        !self.line_slots.contains(&self.s.object_of(v))
    }

    fn stream_owns(&self, o: ValueId) -> bool {
        if self.s.stream.get(&o).is_some_and(|l| l.contains(['i', 'a'])) {
            return true;
        }
        self.s.frames.iter().any(|fr| frame_owns(fr, o))
    }

    fn line_slot_close(&mut self, local: ValueId) {
        if self.unfolded.remove(&local) {
            return;
        }
        if self.straight_line_slot(local) {
            let so = self.s.object_of(local);
            self.s.event(so, ')');
        }
    }

    fn slot_delimiters_open(&mut self) {
        let mut opened: Vec<ValueId> = self.slots.iter().map(|slot| self.s.object_of(*slot)).collect();
        let mut seen = BTreeSet::new();
        opened.retain(|o| seen.insert(*o));
        opened.retain(|o| {
            let born = |seg: &str| seg.chars().any(|c| !matches!(c, '(' | ')' | '{' | '}' | '[' | ']' | '|'));
            self.s.stream.get(o).is_some_and(|l| born(l))
                || self.s.frames.iter().any(|f| (if f.in_else { &f.else_ev } else { &f.then_ev }).get(o).is_some_and(|l| born(l)))
        });
        for &so in &opened {
            self.s.event(so, '(');
        }
        self.loop_streams = opened;
    }

    fn slot_delimiters_close(&mut self) {
        for so in std::mem::take(&mut self.loop_streams) {
            self.s.event(so, ')');
        }
    }

    fn dup_step(&mut self, dst: ValueId, src: ValueId) {
        if self.cow_copy(dst, src) {
            return;
        }
        let slot = self.feeder_to_slot.get(&dst).copied();
        if let Some(slot) = slot.filter(|s| self.moved_slots.contains(s)) {
            let o = self.s.object_of(src);
            let so = self.s.object_of(slot);
            if o != so {
                self.s.event(o, 's');
                self.s.of.insert(dst, so);
                self.s.event(so, 'i');
                if self.straight_line_slot(slot) {
                    self.unfolded.insert(slot);
                }
                return;
            }
        }
        if !self.try_feed(dst, 'a') {
            let o = self.s.object_of(src);
            self.s.of.insert(dst, o);
            self.s.event(o, 'a');
        }
    }

    fn open_merge(&mut self, dst: Option<ValueId>) {
        let chained = dst.and_then(|d| self.slot_chain.get(&d).copied());
        self.merge_credit.push(chained);
        if let (Some(d), Some(slot)) = (dst, chained) {
            let so = self.s.object_of(slot);
            self.s.of.insert(d, so);
            if self.feeder_to_slot.contains_key(&d) && self.straight_line_slot(slot) {
                self.s.event(so, '(');
            }
            self.merge_pending.push(None);
            self.s.open_branch();
            self.enter_branch_scope();
            return;
        }
        let pending = dst.filter(|d| !self.try_feed(*d, 'i') && self.released_merge_dsts.contains(d));
        self.merge_pending.push(pending);
        self.s.open_branch();
        self.enter_branch_scope();
    }

    fn live_use_step(&mut self, v: ValueId) {
        if self.s.of.contains_key(&v) {
            let o = self.s.object_of(v);
            if self.stream_owns(o) {
                self.s.event(o, 'b');
            }
        }
    }

    fn enter_loop(&mut self) {
        if self.depth == 0 {
            self.slot_delimiters_open();
        }
        self.depth += 1;
        self.s.in_loop = true;
    }

    fn exit_loop(&mut self) {
        self.depth = self.depth.saturating_sub(1);
        self.s.in_loop = self.depth > 0;
        if self.depth == 0 {
            self.slot_delimiters_close();
        }
    }
}


include!("certificate_b_merge.rs");
include!("certificate_b_tail.rs");

#[cfg(test)]
mod structured_net_tests {
    use super::{flat_concat_ok, structured_net};

    #[test]
    fn an_inner_region_counts_once() {
        assert_eq!(structured_net("i(id){m|d}"), Some(0));
        assert!(flat_concat_ok("", "i(id){m|d}"));
        assert_eq!(structured_net("ii{d|d}"), Some(1));
        assert_eq!(structured_net("i[id|b]d"), Some(0));
        assert_eq!(structured_net("ibd"), Some(0));
    }

    #[test]
    fn a_malformed_or_disagreeing_region_never_flattens() {
        assert_eq!(structured_net("i{d|}"), None);
        assert_eq!(structured_net("(i)"), None);
        assert_eq!(structured_net("i{(d)|d}"), None);
        assert_eq!(structured_net("i{d|d"), None);
        assert_eq!(structured_net("d}"), None);
        assert!(!flat_concat_ok("", "i{d|}"));
    }

    #[test]
    fn an_inner_exit_branch_counts_its_surviving_arm() {
        assert_eq!(structured_net("b{dx|}"), Some(0));
        assert_eq!(structured_net("{m|dt}"), Some(-1));
        assert!(flat_concat_ok("b{dx|}", ""));
        assert!(!flat_concat_ok("dx", ""));
        assert_eq!(structured_net("{dx|dx}"), None);
        assert_eq!(structured_net("(dx)"), None);
    }

    #[test]
    fn a_leaving_arm_stands_beside_the_arm_that_continues() {
        use super::leaving_arm_alone;
        assert_eq!(leaving_arm_alone("t", "bb{bt|}").as_deref(), Some("{t|}bb{bt|}"));
        assert_eq!(leaving_arm_alone("{|dx}m", "dx").as_deref(), Some("{|dx}{|dx}m"));
        assert_eq!(structured_net("i{t|}bb{bt|}d"), Some(0));
        assert_eq!(structured_net("i{t|}bb{bt|}"), Some(1));
        assert_eq!(leaving_arm_alone("d", "b{t|}d"), None);
        assert_eq!(leaving_arm_alone("t", "{t|}t"), None);
        assert_eq!(leaving_arm_alone("b{t|}t", "d"), None);
    }

    #[test]
    fn an_empty_loop_group_leaves_the_arm() {
        use super::without_empty_regions;
        assert_eq!(without_empty_regions("()d"), "d");
        assert_eq!(without_empty_regions("(())[|]m"), "m");
        assert_eq!(without_empty_regions("(b)d"), "(b)d");
        assert_eq!(without_empty_regions("[b|]"), "[b|]");
    }
}
