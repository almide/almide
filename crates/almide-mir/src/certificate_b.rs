
/// The flat-concat gate (MC/DC ledger, #566): every operand of the old
/// four-way && is its own single-condition decision, same short-circuit
/// One frame's arm buffers hold a +1 for `o` — the || split into early
/// returns (MC/DC ledger, #566).
fn frame_owns(fr: &BranchFrame, o: ValueId) -> bool {
    if fr.then_ev.get(&o).is_some_and(|l| l.contains(['i', 'a'])) {
        return true;
    }
    fr.else_ev.get(&o).is_some_and(|l| l.contains(['i', 'a']))
}

/// Has either arm buffer of this frame already seen `o`? The || split into
/// early returns (MC/DC ledger, #566).
fn frame_has(fr: &BranchFrame, o: ValueId) -> bool {
    if fr.then_ev.contains_key(&o) {
        return true;
    }
    fr.else_ev.contains_key(&o)
}

/// order. Net-zero, divergence-marker-free arms flatten. The net is the
/// arm's STRUCTURAL one ([`structured_net`]): an arm that holds an
/// already-flushed inner region (an inner branch, a loop) counts that region
/// once, as the checker executes it, never both of its arms (#4930).
fn flat_concat_ok(t: &str, e: &str) -> bool {
    if structured_net(t) != Some(0) {
        return false;
    }
    if structured_net(e) != Some(0) {
        return false;
    }
    // A marker inside an already-flushed inner branch is that branch's own
    // (its bracket names the exiting side); only an arm's own top-level
    // marker keeps the bracket.
    !exits_at_top(t) && !exits_at_top(e)
}

/// `seg` holds a divergence marker `x` / `t` outside every bracket: the arm
/// itself exits or aborts.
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

/// Either arm still carries a structural delimiter — the poisoned-flush
/// gate, split from its || for the same ledger.
fn either_has_delimiter(t: &str, e: &str) -> bool {
    if t.contains(['(', ')', '{', '}', '[', ']']) {
        return true;
    }
    e.contains(['(', ')', '{', '}', '[', ']'])
}

/// The branch `{t|e}` written with its leaving arm alone, the other arm's
/// events after it: `{At|E}` as `{At|}E`, `{E|At}` as `{|At}E` (and the same
/// for an `x` arm). `None` unless exactly one arm leaves and that arm is flat.
///
/// An arm that exits or aborts leaves the line, and the line continues from
/// the other arm alone, at the count the branch was entered with. So both
/// spellings name the same two paths: the entry then `A`, ending there, and
/// the entry then `E`. Only the second one puts `E` at the line's own level,
/// where it may hold regions of its own: a `panic` arm beside an arm with a
/// `panic` arm in it (#5252).
fn leaving_arm_alone(t: &str, e: &str) -> Option<String> {
    match (exits_at_top(t), exits_at_top(e)) {
        (true, false) if !either_has_delimiter(t, "") => Some(format!("{{{t}|}}{e}")),
        (false, true) if !either_has_delimiter(e, "") => Some(format!("{{|{e}}}{t}")),
        _ => None,
    }
}

/// Per-object refcount-event accumulator, preserving object creation order.
struct Streams {
    of: BTreeMap<ValueId, ValueId>, // handle → object representative
    order: Vec<ValueId>,            // objects in first-seen order
    stream: BTreeMap<ValueId, String>,
    frames: Vec<BranchFrame>, // open IfThen regions, innermost last
    /// A region flush emitted the always-rejecting POISON `{i|}` (an arm
    /// containing a nested region delimiter cannot be represented flat).
    /// The poison REPLACES the arm's real events, so any COUNT read off a
    /// poisoned certificate is meaningless — `plus_one_events_backed` must
    /// skip its equality (#1146; the kernel-proven checker still rejects the
    /// poisoned cert itself, which is the poison's whole job).
    poisoned: bool,
    /// Inside a top-level loop group (`CertScan::depth > 0`).
    in_loop: bool,
}

fn seg_net(seg: &str) -> i64 {
    seg.chars()
        .map(|c| match c {
            'i' | 'a' => 1,
            // `M` is a call-site move-out (#4006 class P): a `m` the native
            // call binding (proofs/NativeCalls.v) ties to its site.
            'd' | 'm' | 'M' => -1,
            _ => 0, // b (+0), loop/branch delimiters
        })
        .sum()
}

/// The count change of `seg` on the path still running: an arm of a closed
/// branch that exited (`x`) or aborted (`t`) is not on it, and two arms that
/// carry on agree on one net, which counts once. [`seg_net`] counted the
/// releases of an arm that had already returned, so a block the frame still
/// held read as released (#5184).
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

/// `seg` without its event-free loop groups `()` and `[|]`. The checker
/// executes an empty loop body as the identity (`exec_line`: a loop must
/// preserve the count, and no event changes it or faults), so dropping one
/// changes no verdict. A slot stream opens `(` on every top-level loop, so a
/// loop in one arm of a branch left an empty group on the line of a slot the
/// loop never touches, and that arm, holding a delimiter, could only be
/// written as the rejecting poison (the `!` early exit's error slot, read by
/// a fold in the ok arm).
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

/// The net count change of an event segment as the checker executes it
/// (`exec_line`, crates/almide-verify/src/ownership.rs): a loop `(...)` or a
/// conditional loop `[...|...]` preserves the count, so it adds 0 when its
/// bodies are net 0; a one-shot branch `{t|e}` adds its arms' common net.
/// `None` when the segment is not of that shape (a loop body that does not
/// preserve the count, branch arms that disagree, a nested or unbalanced
/// delimiter): such a segment never flattens. Without delimiters it equals
/// [`seg_net`].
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
        // The checker's grouped items hold flat events only — except a
        // one-shot branch inside a loop group (#4934): the checker closes it
        // as its own item while the loop body stays open (`step_plain`), so
        // it counts as a branch at this level and the body keeps its ops.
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
        // An exiting (`x`) or aborting (`t`) arm leaves the line; the line
        // continues from the other arm alone (`BranchRet` / `BranchAbort`).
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
    /// Append an event segment to `o` — into the innermost open branch arm when
    /// one exists (buffered until the region's flush), else onto the stream.
    fn append_seg(&mut self, o: ValueId, seg: &str) {
        if let Some(fr) = self.frames.last_mut() {
            // Single-condition decisions (MC/DC ledger, #566): the &&
            // short-circuit is `frame_has`'s early return, verbatim.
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
    /// Record a +1/−1/+0 event (`'i'`/`'d'`/`'b'`…) on object `o`.
    fn event(&mut self, o: ValueId, c: char) {
        let mut buf = [0u8; 4];
        self.append_seg(o, c.encode_utf8(&mut buf));
    }
    /// Open an `IfThen` region: subsequent events buffer into its then arm.
    fn open_branch(&mut self) {
        self.frames.push(BranchFrame::default());
    }
    /// `Else` marker: subsequent events buffer into the else arm.
    fn else_branch(&mut self) {
        if let Some(fr) = self.frames.last_mut() {
            fr.in_else = true;
        }
    }
    /// Close the innermost region (`EndIf`): per object, flush FLAT when both
    /// arms self-balance (net 0 — byte-identical to the ungrouped emission),
    /// else grouped `{then|else}` (the proven CBranch agreement rule). An arm
    /// that itself contains a region delimiter (a nested grouped branch or a
    /// loop) cannot be represented in a FLAT v4 arm body: beside an arm that
    /// leaves it goes after the region ([`leaving_arm_alone`]), otherwise emit
    /// the always-rejecting poison `{i|}` (conservative: never a silent accept).
    fn flush_branch(&mut self) {
        let fr = match self.frames.pop() {
            Some(fr) => fr,
            None => return, // EndIf without IfThen — malformed MIR, nothing buffered
        };
        for o in fr.order {
            let t = without_empty_regions(&fr.then_ev.get(&o).cloned().unwrap_or_default());
            let e = without_empty_regions(&fr.else_ev.get(&o).cloned().unwrap_or_default());
            // An arm carrying a divergence marker `x` or `t` NEVER flattens (even at
            // net 0): the bracket is what tells the checker WHICH side exited
            // the frame, so the flat concat would erase the exit obligation.
            let seg = if flat_concat_ok(&t, &e) {
                format!("{t}{e}")
            } else if self.in_loop && t == e && !either_has_delimiter(&t, &e) && !t.contains(['x', 'X', 't', 'T']) {
                // #4934: inside a loop group, two identical arms are written
                // as the one path they both are (`{i|i}` is `i`): the checker
                // reads a region there as an item ahead of the loop.
                t
            } else if either_has_delimiter(&t, &e) {
                // Not inside a loop group: the checker reads a region there as
                // an item ahead of the loop, not at its place in the body.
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
    /// The current rc balance of `o`'s line (i/a = +1, d/m = −1), INCLUDING the
    /// events buffered in open branch arms — used to decide whether a
    /// branch-merge val still HOLDS its reference (an un-consumed arm value
    /// flowing through `EndIf {{ val }}` is a real move the stream must see).
    fn balance(&self, o: ValueId) -> i64 {
        let mut b = self.stream.get(&o).map(|line| path_net(line)).unwrap_or(0);
        for fr in &self.frames {
            // Only the active arm has executed. Counting the completed then
            // arm here hides the else arm's still-owned merge reference.
            let active = if fr.in_else { &fr.else_ev } else { &fr.then_ev };
            if let Some(events) = active.get(&o) { b += path_net(events); }
        }
        b
    }
    fn object_of(&self, handle: ValueId) -> ValueId {
        // Well-formed MIR always has the handle mapped; fall back to identity so a
        // malformed input yields an unbalanced (rejected) certificate rather than
        // a panic.
        self.of.get(&handle).copied().unwrap_or(handle)
    }
}

/// Pre-scan for HEAP loop-carried SLOTS (option C). A `SetLocal { local, src }`
/// inside a `LoopStart`…`LoopEnd` region, whose `src` is a heap object (an
/// `Alloc`/heap-call-result allocated in the loop body — the `acc + [x]` feeder),
/// makes `local` a loop-carried accumulator slot: across iterations the slot drops
/// its old object and acquires `src` as the new one. The certificate folds the
/// slot's per-iteration drop-old + acquire-new into ONE stream wrapped in loop
/// delimiters `(`…`)`, so it reads `i(id)m` (acquire once; loop body acquire-new +
/// drop-old = rc-preserving; move out the final) — accepted by the proven
/// `check_cert_lc`. Returns `feeder -> slot` (route the feeder's `i` to the slot
/// stream) and the set of slot locals (open/close `(`/`)` around the loop body).
fn loop_carried_slots(
    func: &MirFunction,
) -> (BTreeMap<ValueId, ValueId>, BTreeSet<ValueId>, BTreeSet<ValueId>) {
    // Sequential-phase split (codopsy8 complexity sweep): phase 1 computes the heap-object
    // set (its own internal if/else/endif branch-stack state-threading, UNCHANGED — only the
    // phase BOUNDARY is named, the risky stack algorithm inside is untouched); phase 2 reads
    // that finished set (read-only) to find the loop-carried feeder slots. Pure text-move, no
    // logic change.
    let heap_objs = loop_carried_slots_heap_objs(func);
    loop_carried_slots_feeder_slots(func, &heap_objs)
}

/// Extracted from `loop_carried_slots` (codopsy8 complexity sweep, phase 1 of 2): heap
/// object dsts — Alloc/ListLit, calls with a heap result, Dup (always a heap handle), and a
/// branch-MERGE dst whose arm value is heap. Verbatim (the `if_stack` branch-stack algorithm
/// is UNCHANGED — this only names the phase boundary, not the algorithm itself).
fn loop_carried_slots_heap_objs(func: &MirFunction) -> BTreeSet<ValueId> {
    let mut heap_objs: BTreeSet<ValueId> = BTreeSet::new();
    for p in &func.params {
        if p.repr.is_heap() {
            heap_objs.insert(p.value);
        }
    }
    // Open-branch stack for the merge-dst scan below: (IfThen dst, then-arm val was heap).
    let mut if_stack: Vec<(Option<ValueId>, bool)> = Vec::new();
    for op in &func.ops {
        heap_objs_step(op, &mut heap_objs, &mut if_stack);
    }
    heap_objs
}

/// One op of the heap-object scan (the `if_stack` branch-stack algorithm is
/// UNCHANGED — this names the per-op step, not the algorithm).
fn heap_objs_step(
    op: &Op,
    heap_objs: &mut BTreeSet<ValueId>,
    if_stack: &mut Vec<(Option<ValueId>, bool)>,
) {
    // Calls and allocator-class prims introduce owned heap objects, like
    // Alloc. Native carrier rewrites must retain the same branch-merge credit.
    if let Some(d) = heap_call_dst(op).or_else(|| alloc_class_prim_dst(op)) {
        heap_objs.insert(d);
        return;
    }
    match op {
        // ListLit joins Alloc as an alloc-class introducer (rung 4/5: scalar
        // list AND record literals) — without it a record reassign's SetLocal
        // feeder goes unrecognized and the slot reads flat `idd` + `i` (the
        // exact false double-free/leak the kernel checker rejected when the
        // records slab first landed).
        Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => {
            heap_objs.insert(*dst);
        }
        // A Dup is ALWAYS a heap handle (an alias acquire on an existing heap
        // object — scalars are never Dup'd): the SWAP-CARRY rebind (`cur =
        // merged` lowered as `Dup tmp = merged; Drop cur; SetLocal cur = tmp`
        // since the whole-var alias-edge elision) feeds its slot through the
        // Dup's dst. Without this the slot goes unrecognized and the in-loop
        // drop-old + scope-end drop read flat (`idd`) — the loop_buffer_churn
        // false double-free the Trust Spine gate caught. NO src gate: the
        // C-132 write-back rebind (`t = __mp_buf` in a loop) Dups a BORROWED
        // tuple-slot LoadHandle — not itself in `heap_objs` — and the src-gated
        // form left that slot unrecognized (`idm` + a flat `a`, both rejected).
        Op::Dup { dst, .. } => {
            heap_objs.insert(*dst);
        }
        // A branch-MERGE dst whose arm value is heap (`acc = if c then acc + [x]
        // else acc` — the arm's Else/EndIf val moves the arm's heap object into
        // the merge) IS a heap object: the following `SetLocal { local, src: dst }`
        // is the loop-carried rebind, and the slot goes unrecognized without this
        // (the accumulator then reads flat `iamdm` — a false imbalance the kernel
        // checker rejects while the strict render runs correctly). The stack pairs
        // each EndIf with its IfThen so nesting resolves inner-first; `Else { val }`
        // carries the then-arm value, `EndIf { val }` the else-arm value.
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

/// Close one branch frame: the merge dst is a heap object iff either arm's
/// val was (then recorded at `Else`, else read here).
fn endif_merge_heap(
    val: Option<ValueId>,
    heap_objs: &mut BTreeSet<ValueId>,
    if_stack: &mut Vec<(Option<ValueId>, bool)>,
) {
    if let Some((dst, then_heap)) = if_stack.pop() {
        // Single-condition decisions (MC/DC ledger): || as if/else, verbatim.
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

/// Extracted from `loop_carried_slots` (codopsy8 complexity sweep, phase 2 of 2): the
/// feeder-to-slot map, keyed off the (already-finished, read-only) `heap_objs` set from
/// phase 1. STRAIGHT-LINE (non-loop) heap slots: a `SetLocal { local, src }` with a heap
/// `src` OUTSIDE any loop region (the unrolled identity-else shadow-rebind
/// append-accumulator — porta serialize_opts). Each such reassign is folded into its OWN
/// `(id)` CLoop body (`(` at the feeder's `i`, `)` at the SetLocal), so a body with k
/// reassigns reads `i(id)…(id)m` — the SAME rc-preserving unit the loop slot proves,
/// accepted by check_cert_lc. A SCALAR `src` (a loop counter `i+1`) is not a heap_obj, so it
/// is never a slot here (no spurious fold). Verbatim.
fn loop_carried_slots_feeder_slots(
    func: &MirFunction,
    heap_objs: &BTreeSet<ValueId>,
) -> (BTreeMap<ValueId, ValueId>, BTreeSet<ValueId>, BTreeSet<ValueId>) {
    let mut feeder_to_slot: BTreeMap<ValueId, ValueId> = BTreeMap::new();
    let mut slots: BTreeSet<ValueId> = BTreeSet::new();
    let mut line_slots: BTreeSet<ValueId> = BTreeSet::new();
    let mut depth: u32 = 0;
    let borrowed = borrowed_roots(func); // never a slot (#3298, certificate_b_tail.rs)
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

/// Emit the per-object ownership certificate (format v2) for a function. Heap
/// loop-carried accumulator slots are folded into a single `i(id)m` stream with
/// loop delimiters (option C); everything else is the flat per-object format.
/// The mutable emission state of [`ownership_certificate`] — one step per op
/// (#781: the cog-123 loop body became [`CertScan::step`]).
struct CertScan {
    depth: u32,
    s: Streams,
    released_merge_dsts: std::collections::HashSet<crate::ValueId>,
    consumed_values: std::collections::HashSet<crate::ValueId>,
    feeder_to_slot: BTreeMap<ValueId, ValueId>,
    slots: BTreeSet<ValueId>,
    line_slots: BTreeSet<ValueId>,
    addr_of: BTreeMap<ValueId, ValueId>, // address → the object it points into (#3233)
    child_of: BTreeMap<ValueId, ValueId>, // raw LoadHandle child → the object it was loaded from (#3261)
    paths: PathScopes, // the handle maps scoped to the control-flow path (#3267, certificate_b_tail.rs)
    /// The op being stepped is a call-site move (`MirFunction::call_moves`):
    /// its `Consume` is written `M` (#4006 class P).
    call_move: bool,
    /// The object of every call-site move, in op order (the native-calls marks).
    call_move_objs: Vec<ValueId>,
    /// The slots a call-site move hands over (#4006 class P): a copy that
    /// feeds one is written as a share-out of its source (see `dup_step`).
    moved_slots: BTreeSet<ValueId>,
    /// The merges whose value ends in a moved slot, directly or through the
    /// arm value of an enclosing such merge: merge dst → slot.
    slot_chain: BTreeMap<ValueId, ValueId>,
    /// Per open region: the slot its merge credits, when it is in `slot_chain`.
    merge_credit: Vec<Option<ValueId>>,
    /// #4934: the released merge destination of each open `IfThen`, credited
    /// at its `EndIf` — where the arms' values have joined — not at the
    /// `IfThen`: an arm that leaves the fn (`!`, a guard) never forms the
    /// merge, so a credit before the region left that exit holding it.
    merge_pending: Vec<Option<ValueId>>,
    /// #4934: the heap params the CALLER owns (neither owned nor in-out). Their
    /// blocks outlive the call, so rebinding a slot that aliased one (`var out
    /// = raw; out = f(out)`) ends no view of that block.
    borrowed_params: BTreeSet<ValueId>,
    /// Straight-line slots whose pending rebind is a bare credit (no `(`
    /// opened): their `SetLocal` closes nothing.
    unfolded: BTreeSet<ValueId>,
    /// The streams the open top-level loop's `(` was written on (#4631).
    loop_streams: Vec<ValueId>,
}

impl CertScan {
    /// One op's certificate emission. Verbatim text move of the emission loop
    /// body (locals renamed to fields); the op families are classified by
    /// [`drop_family_value`] / [`alloc_class_prim_dst`] / [`heap_call_dst`] and
    /// the loop-slot feeder routing is [`Self::feed_or_own`].
    fn step(&mut self, op: &Op) {
        self.cross_path_probes(op); // a handle the current path never defined (#3267)
        self.read_probes(op); // every handle READ is a `b` probe (#3233, certificate_b_tail.rs)
        // Plain release (−1). A `DropListStr`/`DropListValue` is the SAME single `d` on the LIST
        // object — its elements were already accounted as `m` (consumed) when stored into it, so
        // the recursive runtime free (per-String, or per-Value via `$__drop_value`) adds no extra
        // cert event.
        if let Some(v) = drop_family_value(op) {
            let o = self.s.object_of(v);
            self.s.event(o, 'd');
            return;
        }
        // Allocator-class prims own a fresh reference, just like Alloc. Route
        // a loop feeder's credit to its slot before the old value is dropped.
        if let Some(d) = alloc_class_prim_dst(op) {
            self.feed_or_own(d, 'i');
            return;
        }
        // A call that returns a FRESH OWNED heap value (the callee allocated
        // it and moved it out to us — the return-mode signature read at the
        // call site, callee not opened) is a +1, like Alloc. A `CallIndirect`
        // (a closure invocation) returning heap is the SAME: a closure moves its
        // result out, so a heap-returning closure call (`let o = f(x)` where
        // `f: (Int) -> Option[Int]`) owns a fresh value, dropped at scope end —
        // the foundation for `list.filter_map` / `flat_map`. A non-capturing
        // lifted lambda materializes its result (`Some(x)` allocs), and a closure
        // param points to one — so the result is always owned, never borrowed.
        //
        // A heap loop-carried FEEDER (`new = acc + [x]`): its `i` belongs to
        // the SLOT stream (the slot absorbs `new` via the following SetLocal),
        // folded inside the loop delimiters → `i(id)m`. Otherwise it is a
        // fresh owned object with its own stream (`i`).
        if let Some(d) = heap_call_dst(op) {
            self.feed_or_own(d, 'i');
            return;
        }
        match op {
            // A rung-4 scalar-list LITERAL is alloc-class — the IDENTICAL `i` (and
            // loop-slot feeder routing) the `Alloc{DynList}` it replaced emitted.
            // The element load/store ops are ownership-NEUTRAL (a borrowed handle
            // read/write), so they need no event arm — the catch-all below skips them.
            Op::Alloc { dst, .. } | Op::ListLit { dst, .. } => self.feed_or_own(*dst, 'i'),
            Op::Dup { dst, src } => self.dup_step(*dst, *src),
            // MOVE-OUT (−1): the reference is transferred out (into a container /
            // a consuming callee). `m` distinguishes move from a plain drop.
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
            // Open the branch region (format v4, brick 5a): arm events buffer per
            // arm so the flush can group non-self-balancing arms as `{then|else}`.
            // The released merge dst's `i` (the arm's moved-in reference, +1) is a
            // PRE-REGION event — the merge object is acquired at the merge point,
            // outside either arm — so it is emitted before the region opens.
            //
            // A merge dst that FEEDS a heap slot (`acc = if c then acc + [x]
            // else acc`): the arms move their value into the merge (+1
            // received), and the following SetLocal absorbs it into the
            // slot — route the merge's `i` into the SLOT stream exactly as
            // the Alloc/heap-call feeders route theirs, so the per-iteration
            // body folds rc-preserving (`i(iamd)m`) instead of the flat
            // `iamdm` false imbalance the kernel checker rejects.
            Op::IfThen { dst, .. } => self.open_merge(*dst),
            Op::Else { val } => self.close_arm(val, false),
            Op::EndIf { val } => self.close_arm(val, true),
            // Frame-targeted early exit (law 6): the returned value MOVES out
            // HERE — the same boundary `m` the tail emits for `func.ret`, at
            // the exit op — then EVERY object tracked so far takes the
            // divergence marker `x` (+0; `r` is taken by Reuse) into the
            // current arm buffer, so each object's `{then|else}` bracket
            // carries its own per-object exit obligation: the side ending in
            // `x` must be at count 0 there (the lowering's pre-return drops
            // are its real `d`s), and the join continues from the surviving
            // side alone. An object created later (in the surviving
            // continuation) correctly gets no `x`; a borrowed param's lone
            // `x` sits at count 0 and passes trivially.
            Op::Return { val } => self.return_step(*val),
            // A LIVE USE — a read-only borrow or an in-place unique use (`xs[i] = v`
            // via MakeUnique) — on an object whose stream HOLDS ownership (it has a
            // +1 event) is witnessed as `b` (+0, liveness-guarded, brick 5b): a use
            // after the last release makes the proven checker FAULT — owned-object
            // use-after-free is now witnessable, not invisible. An object with no
            // +1 on its stream (a borrowed param used directly) stays event-free:
            // its liveness is the CALLER's obligation, discharged by the call-mode
            // agreement (CallModes.v), not by this stream's count.
            Op::Borrow { v } | Op::MakeUnique { v } => self.live_use_step(*v),
            // Loop delimiters for a heap loop-carried slot: open `(` on each slot
            // stream when entering a top-level loop, close `)` on leaving — so the
            // slot's per-iteration acquire-new + drop-old reads `(id)`, certifying a
            // rc-preserving body (option C, proved in check_line_unroll_sound).
            Op::LoopStart => self.enter_loop(),
            Op::LoopEnd => self.exit_loop(),
            // No refcount change: Const/Pure/IntBinOp/scalar SetLocal, and a call
            // with a void/scalar result (its heap-handle args are borrowed).
            _ => self.rc_prim_step(op),
        }
    }

    /// VALUE-RC (柱C extension) — MIRROR verify_ownership's carrier model so the cert and the
    /// executable verifier AGREE on the prim.handle-fed rc case. prim.handle(v) registers the
    /// handle as a CARRIER of v's object (no event); rc_inc/rc_dec on a carrier emit `a`/`d`
    /// (the proven checker, already rc-aware, verifies the balance). A load64-fed handle has no
    /// `of` entry → no event, exactly as before (the differential-test floor). Any other op
    /// is refcount-neutral (the former catch-all).
    fn rc_prim_step(&mut self, op: &Op) {
        match op {
            // `ResErrStr` is the carrier's borrowed Err view: it aliases the
            // carrier's object exactly as `Handle` does (the mirror's rule, #4349).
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

    /// An arm value that still HOLDS its reference when it flows into the merge
    /// (`Else/EndIf { val }` with no prior `Consume` — the declared-Result tail-if
    /// style, effect_tco::checked) MOVES it there: emit the `m` the explicit-Consume
    /// style already has. A val already consumed (balance 0) or never tracked
    /// (a scalar) is untouched. The `m` lands in the CLOSING arm's buffer (then
    /// at `Else`, else at `EndIf`); then the region switches arm / flushes.
    fn close_arm(&mut self, val: &Option<ValueId>, is_end: bool) {
        if let Some(v) = val {
            if self.arm_val_moves(*v) {
                let o = self.s.object_of(*v);
                self.s.event(o, 'm');
            }
        }
        // A merge into a moved slot is credited at the end of each arm (a
        // nested merge in the chain has credited its own arms already).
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

    /// Route `dst`'s event into its loop-carried SLOT stream when it FEEDS one.
    /// Resolve the slot through `of`: a Dup-INITIALIZED slot (`var iv =
    /// state.iv`) aliases the Dup's source object — its 'a'/'d'/'m' land
    /// there, so the loop `(i…)`/feeder events must land on the SAME
    /// stream (they split across two unbalanced lines otherwise — the
    /// bytes_set_value_semantics::rotate REJECT, F8 residue). A STRAIGHT-LINE
    /// slot opens its `(id)` CLoop body before the feeder's event.
    /// `false` = not a feeder (nothing emitted).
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

    /// A line slot outside every branch frame — the && split into early
    /// returns (MC/DC ledger, #566).
    fn straight_line_slot(&self, slot: ValueId) -> bool {
        if !self.line_slots.contains(&slot) {
            return false;
        }
        // #4934: inside a loop the slot's line is already one loop group
        // (`slot_delimiters_open`); a second `(` would nest groups, which the
        // format has no reading for.
        self.s.frames.is_empty() && self.depth == 0
    }

    /// A feeder's event routes to its slot stream; anything else opens its OWN
    /// stream with the same event.
    fn feed_or_own(&mut self, dst: ValueId, ev: char) {
        if !self.try_feed(dst, ev) {
            self.s.of.insert(dst, dst);
            self.s.event(dst, ev);
        }
    }

    /// Does this arm value MOVE into the merge? An EXPLICITLY-Consumed arm value
    /// already emitted its move `m` — the val-move would double-count it (the
    /// `else base` Var-arm `iammd` REJECT: the Dup'd value's Consume + this rule
    /// both fired on the shared base object); only the never-Consumed style
    /// (effect-TCO tail-if) qualifies. Loop-carried machinery keeps its own
    /// `(id)` accounting — a slot or feeder flowing through a branch inside the
    /// loop is NOT a move-out (heap_result_if_append's accumulator would
    /// double-`m`).
    fn arm_val_moves(&self, v: crate::ValueId) -> bool {
        // Single-condition decisions (MC/DC ledger): each guard is its own
        // early return — the && chain's short-circuit order, verbatim.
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

    /// Does object `o`'s stream (or an open arm buffer) hold a +1 event?
    fn stream_owns(&self, o: ValueId) -> bool {
        // Single-condition decisions (MC/DC ledger): the || arms become
        // early returns; the per-frame check is its own predicate.
        if self.s.stream.get(&o).is_some_and(|l| l.contains(['i', 'a'])) {
            return true;
        }
        self.s.frames.iter().any(|fr| frame_owns(fr, o))
    }

    /// Close a STRAIGHT-LINE slot's `(id)` CLoop body: the feeder's `i` + the drop-old's `d`
    /// were already emitted; `)` here makes the per-reassign stream read `(id)` (rc-preserving).
    /// A loop slot's SetLocal carries no cert event (its parens are the LoopStart/LoopEnd
    /// delimiters); a scalar SetLocal is cert-neutral. So this fires ONLY for a line slot.
    /// (Inside a BRANCH frame the line-slot rebind emits NO parens — the arm's
    /// flat `i…d` nets 0 and a delimiter in an arm buffer poisons the flush
    /// (`{i|}`); the fold is only needed for straight-line REPEATED reassigns.)
    fn line_slot_close(&mut self, local: ValueId) {
        if self.unfolded.remove(&local) {
            return;
        }
        if self.straight_line_slot(local) {
            let so = self.s.object_of(local);
            self.s.event(so, ')');
        }
    }

    /// Open `(` on every slot stream, remembering which streams were opened.
    fn slot_delimiters_open(&mut self) {
        // One group per OBJECT (#4934): two slots that share one object (two
        // folds seeded by the same `init`) would otherwise nest `((…))`.
        let mut opened: Vec<ValueId> = self.slots.iter().map(|slot| self.s.object_of(*slot)).collect();
        let mut seen = BTreeSet::new();
        opened.retain(|o| seen.insert(*o));
        // A slot not yet born at the loop's entry (its value is made inside
        // the loop: a `var` declared in an outer loop's body) is fresh every
        // round, so its events are one round's, flat — a group would read an
        // exit branch inside it ahead of the birth (#4934, the checker closes
        // a branch as its own item while the loop body stays open).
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

    /// Close `)` on the streams the loop entry opened (#4631). A slot rebound
    /// to another object inside the loop resolves to a different stream at
    /// the exit; closing there left a dangling `(` on one line and a stray
    /// `)` on the other, which the checker's parser used to read leniently.
    fn slot_delimiters_close(&mut self) {
        for so in std::mem::take(&mut self.loop_streams) {
            self.s.event(so, ')');
        }
    }

    /// ALIAS acquire (+1): a new handle on an existing shared object.
    /// `a` (not `i`) records the share-vs-move ground fact (format v1).
    /// A Dup that FEEDS a loop-carried slot (`cur = merged` swap-carry:
    /// `Dup tmp = merged; Drop cur; SetLocal cur = tmp`) routes its `a`
    /// into the SLOT stream, exactly as the Alloc/heap-call feeders route
    /// their `i`: the slot's per-iteration acquire-new + drop-old then
    /// reads `(ad)` (rc-preserving), instead of the drop-old landing flat
    /// next to the scope-end drop (`idd` — a false double-free).
    fn dup_step(&mut self, dst: ValueId, src: ValueId) {
        if self.cow_copy(dst, src) {
            return;
        }
        // A copy that feeds a slot the body hands over at a call (#4006
        // class P: `out = emit(out)` — the slot moved into the call, then
        // rebound to a copy of its result). The slot's line may sit at 0
        // after the move-out, so its new value cannot arrive as an `a` there
        // (the owned-line guard reads that as a resurrection, rightly: the
        // line cannot tell a new object from the dead one). The copy is the
        // share-out it is: `s` on the SOURCE's line — liveness-probed there,
        // where the object actually lives — and the credit, born as `i`, on
        // the slot's line (OwnershipChecker.v `share_handover_sound`).
        let slot = self.feeder_to_slot.get(&dst).copied();
        if let Some(slot) = slot.filter(|s| self.moved_slots.contains(s)) {
            let o = self.s.object_of(src);
            let so = self.s.object_of(slot);
            if o != so {
                self.s.event(o, 's');
                // No `(…)` fold: the slot's old value already left at the
                // call (`M`), so the rebind is the bare credit.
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

    /// Open the branch region (format v4, brick 5a) after crediting the merge
    /// dst: a slot FEEDER routes its `i` into the slot stream; a RELEASED merge
    /// opens its own stream. Both are PRE-REGION events — the merge object is
    /// acquired at the merge point, outside either arm.
    fn open_merge(&mut self, dst: Option<ValueId>) {
        // A merge whose value a moved slot receives (#4006 class P: `out =
        // match b { 38 => emit_str(out, ..), _ => bytes.push(out, b) }`, the
        // join's release sunk into the arms): the slot's line moves out at an
        // arm's call, so the merge's credit cannot precede the region — each
        // arm would then leave the slot one short and group as `{…|…}`,
        // which a loop body or an enclosing arm cannot hold. It is credited
        // where the arm value moves into the merge, at the end of each arm:
        // every arm balances on the slot's line and flushes flat.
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
        // A slot-fed merge keeps its credit at the region (`try_feed`); a
        // released merge destination is credited at the join (`close_arm`).
        let pending = dst.filter(|d| !self.try_feed(*d, 'i') && self.released_merge_dsts.contains(d));
        self.merge_pending.push(pending);
        self.s.open_branch();
        self.enter_branch_scope();
    }

    /// A LIVE USE (Borrow / MakeUnique) on an object whose stream HOLDS
    /// ownership is witnessed as `b` (+0, liveness-guarded, brick 5b); an
    /// object with no +1 on its stream (a borrowed param used directly) stays
    /// event-free — its liveness is the CALLER's obligation (CallModes.v).
    fn live_use_step(&mut self, v: ValueId) {
        if self.s.of.contains_key(&v) {
            let o = self.s.object_of(v);
            if self.stream_owns(o) {
                self.s.event(o, 'b');
            }
        }
    }

    /// Top-level loop entry: open `(` on every slot stream (option C).
    fn enter_loop(&mut self) {
        if self.depth == 0 {
            self.slot_delimiters_open();
        }
        self.depth += 1;
        self.s.in_loop = true;
    }

    /// Top-level loop exit: close `)` on every slot stream.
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

    /// #4930: an arm holding a flushed loop and inner branch counts each
    /// once, as the checker executes it. `onebrc.almd`'s `generate` (its
    /// error slot, born in the else arm of the first `!`) was poisoned to
    /// `{i|}` because both arms of `{m|d}` were summed.
    #[test]
    fn an_inner_region_counts_once() {
        assert_eq!(structured_net("i(id){m|d}"), Some(0));
        assert!(flat_concat_ok("", "i(id){m|d}"));
        assert_eq!(structured_net("ii{d|d}"), Some(1));
        assert_eq!(structured_net("i[id|b]d"), Some(0));
        assert_eq!(structured_net("ibd"), Some(0));
    }

    /// A shape the checker would not execute as written never flattens.
    #[test]
    fn a_malformed_or_disagreeing_region_never_flattens() {
        assert_eq!(structured_net("i{d|}"), None); // arms disagree
        assert_eq!(structured_net("(i)"), None); // a loop that grows
        assert_eq!(structured_net("i{(d)|d}"), None); // nested
        assert_eq!(structured_net("i{d|d"), None); // unclosed
        assert_eq!(structured_net("d}"), None); // stray close
        assert!(!flat_concat_ok("", "i{d|}"));
    }

    /// An inner branch one arm of which exits (`x`) or aborts (`t`) counts
    /// its surviving arm; the outer arm holding it flattens when that is net
    /// 0, its marker staying inside the inner bracket. A marker an arm holds
    /// at its own top level, or one inside a loop, never flattens.
    #[test]
    fn an_inner_exit_branch_counts_its_surviving_arm() {
        assert_eq!(structured_net("b{dx|}"), Some(0));
        assert_eq!(structured_net("{m|dt}"), Some(-1));
        assert!(flat_concat_ok("b{dx|}", ""));
        assert!(!flat_concat_ok("dx", ""));
        assert_eq!(structured_net("{dx|dx}"), None);
        assert_eq!(structured_net("(dx)"), None);
    }

    /// #5252: an arm that leaves goes alone, with the other arm after it, so
    /// that arm may hold a region of its own. Exactly one arm leaves, and it
    /// is flat; the written line counts what the surviving path counts.
    #[test]
    fn a_leaving_arm_stands_beside_the_arm_that_continues() {
        use super::leaving_arm_alone;
        assert_eq!(leaving_arm_alone("t", "bb{bt|}").as_deref(), Some("{t|}bb{bt|}"));
        assert_eq!(leaving_arm_alone("{|dx}m", "dx").as_deref(), Some("{|dx}{|dx}m"));
        assert_eq!(structured_net("i{t|}bb{bt|}d"), Some(0));
        assert_eq!(structured_net("i{t|}bb{bt|}"), Some(1)); // a release missing on the surviving path
        assert_eq!(leaving_arm_alone("d", "b{t|}d"), None); // neither leaves
        assert_eq!(leaving_arm_alone("t", "{t|}t"), None); // both leave
        assert_eq!(leaving_arm_alone("b{t|}t", "d"), None); // the leaving arm is not flat
    }

    /// An event-free loop group is the identity the checker executes, so it
    /// is dropped from an arm; a group holding an event stays.
    #[test]
    fn an_empty_loop_group_leaves_the_arm() {
        use super::without_empty_regions;
        assert_eq!(without_empty_regions("()d"), "d");
        assert_eq!(without_empty_regions("(())[|]m"), "m");
        assert_eq!(without_empty_regions("(b)d"), "(b)d");
        assert_eq!(without_empty_regions("[b|]"), "[b|]");
    }
}
