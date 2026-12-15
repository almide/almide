use crate::{MirFunction, Op, ValueId};
use std::cell::RefCell;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) struct Slot {
    pub base: ValueId,
    pub idx: Option<ValueId>,
    pub k: i64,
}

#[derive(Default)]
struct Rec {
    op: usize,
    exits: Vec<(usize, Slot, usize)>,
    slots: Vec<Slot>,
    events: Vec<(usize, char, usize)>,
    done: Vec<(String, String)>,
}

thread_local! {
    static REC: RefCell<Rec> = RefCell::new(Rec::default());
}

pub(crate) fn begin(func: &MirFunction) {
    let exits = exit_tests(func);
    REC.with(|r| {
        let mut r = r.borrow_mut();
        r.op = 0;
        r.slots.clear();
        r.events.clear();
        r.exits = exits;
    });
}

pub(crate) fn exit_covered(s: Slot) -> bool {
    REC.with(|r| {
        let r = r.borrow();
        r.exits.iter().any(|(t, x, last)| *x == s && *t < r.op && r.op <= *last)
    })
}

fn exit_tests(func: &MirFunction) -> Vec<(usize, Slot, usize)> {
    let ops = &func.ops;
    let facts = ExitFacts::of(ops);
    let mut out = Vec::new();
    let mut depth = 0i32;
    let mut loops: Vec<usize> = Vec::new();
    for (t, op) in ops.iter().enumerate() {
        match op {
            Op::LoopStart => {
                depth += 1;
                loops.push(t);
            }
            Op::IfThen { .. } => depth += 1,
            Op::EndIf { .. } => depth -= 1,
            Op::LoopEnd => {
                depth -= 1;
                loops.pop();
            }
            Op::LoopBreakUnless { cond } => {
                let Some(&start) = loops.last() else { continue };
                facts.exit_test_at(ops, (start, t), cond, &mut out);
            }
            _ => {}
        }
    }
    let _ = depth;
    out
}

#[derive(Default)]
struct ExitFacts {
    consts: std::collections::BTreeMap<ValueId, i64>,
    handle: std::collections::BTreeMap<ValueId, ValueId>,
    len_addr: std::collections::BTreeMap<ValueId, ValueId>,
    len_of: std::collections::BTreeMap<ValueId, ValueId>,
    lt: std::collections::BTreeMap<ValueId, (ValueId, ValueId)>,
    add_one: std::collections::BTreeMap<ValueId, ValueId>,
    zero: std::collections::BTreeSet<ValueId>,
    rebound: std::collections::BTreeMap<ValueId, Vec<ValueId>>,
    sized: std::collections::BTreeMap<ValueId, Vec<ValueId>>,
    resized: std::collections::BTreeSet<ValueId>,
}

impl ExitFacts {
    fn of(ops: &[Op]) -> ExitFacts {
        let mut f = ExitFacts::default();
        for op in ops {
            f.note_def(op);
        }
        for op in ops {
            f.note_arith(op);
        }
        for op in ops {
            f.note_len(op);
            if let Op::Prim { kind: crate::PrimKind::Store { width: 4 }, args, .. } = op {
                if let Some(base) = args.first().and_then(|a| f.len_addr.get(a)) {
                    f.resized.insert(*base);
                }
            }
        }
        f
    }

    fn note_def(&mut self, op: &Op) {
        use crate::PrimKind;
        match op {
            Op::ConstInt { dst, value } => {
                self.consts.insert(*dst, *value);
                if *value == 0 {
                    self.zero.insert(*dst);
                }
            }
            Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 => {
                self.handle.insert(*d, args[0]);
            }
            Op::SetLocal { local, src } => self.rebound.entry(*local).or_default().push(*src),
            Op::Alloc { dst, init: crate::Init::DynList { len } | crate::Init::DynListStr { len }, .. } => {
                self.sized.entry(*len).or_default().push(*dst);
            }
            _ => {}
        }
    }

    fn note_arith(&mut self, op: &Op) {
        use crate::IntOp;
        let off = i64::from(crate::lower::layout::BLOCK_LEN_OFFSET);
        match op {
            Op::IntBinOp { dst, op: IntOp::Add, a, b } => {
                for (h, c) in [(a, b), (b, a)] {
                    if let (Some(base), Some(&k)) = (self.handle.get(h), self.consts.get(c)) {
                        if k == off {
                            self.len_addr.insert(*dst, *base);
                        }
                    }
                    if self.consts.get(c) == Some(&1) {
                        self.add_one.insert(*dst, *h);
                    }
                }
            }
            Op::IntBinOp { dst, op: IntOp::Lt, a, b } => {
                self.lt.insert(*dst, (*a, *b));
            }
            _ => {}
        }
    }

    fn note_len(&mut self, op: &Op) {
        use crate::PrimKind;
        if let Op::Prim { kind: PrimKind::Load { width: 4 }, dst: Some(d), args } = op {
            if let Some(base) = args.first().and_then(|a| self.len_addr.get(a)) {
                self.len_of.insert(*d, *base);
            }
        }
    }

    fn counter(&self, i: ValueId) -> bool {
        self.zero.contains(&i) && self.rebound.get(&i).is_some_and(|srcs| srcs.iter().all(|s| self.add_one.get(s) == Some(&i)))
    }

    fn exit_test_at(&self, ops: &[Op], (start, t): (usize, usize), cond: &ValueId, out: &mut Vec<(usize, Slot, usize)>) {
        let direct = ops[start + 1..t].iter().fold(0i32, |d, o| match o {
            Op::IfThen { .. } | Op::LoopStart => d + 1,
            Op::EndIf { .. } | Op::LoopEnd => d - 1,
            _ => d,
        }) == 0;
        let Some(&(i, n)) = self.lt.get(cond) else { return };
        let Some(&base) = self.len_of.get(&n) else { return };
        if !direct || !self.counter(i) || self.rebound.contains_key(&base) || self.resized.contains(&base) {
            return;
        }
        let last = covered_until(ops, t, i);
        out.push((t, Slot { base, idx: Some(i), k: 0 }, last));
        for d in self.sized.get(&n).into_iter().flatten() {
            if !self.rebound.contains_key(d) && !self.resized.contains(d) {
                out.push((t, Slot { base: *d, idx: Some(i), k: 0 }, last));
            }
        }
    }
}

fn covered_until(ops: &[Op], t: usize, i: ValueId) -> usize {
    let mut d = 0i32;
    let mut last = ops.len() - 1;
    for (j, o) in ops.iter().enumerate().skip(t + 1) {
        match o {
            Op::LoopStart | Op::IfThen { .. } => d += 1,
            Op::EndIf { .. } => d -= 1,
            Op::LoopEnd if d == 0 => {
                last = j;
                break;
            }
            Op::LoopEnd => d -= 1,
            Op::SetLocal { local, .. } if *local == i => {
                last = j;
                break;
            }
            _ => {}
        }
    }
    last
}

pub(crate) fn at(op: usize) {
    REC.with(|r| r.borrow_mut().op = op);
}

fn slot_number(slots: &mut Vec<Slot>, s: Slot) -> usize {
    match slots.iter().position(|x| *x == s) {
        Some(n) => n,
        None => {
            slots.push(s);
            slots.len() - 1
        }
    }
}

fn event(c: char, s: Slot) {
    REC.with(|r| {
        let mut r = r.borrow_mut();
        let n = slot_number(&mut r.slots, s);
        let op = r.op;
        r.events.push((op, c, n));
    });
}

pub(crate) fn check(s: Slot) {
    event('c', s);
}

pub(crate) fn access(s: Slot) {
    event('a', s);
}

pub(crate) fn store(s: Slot) {
    event('w', s);
}

pub(crate) fn invalidate(base: ValueId) {
    REC.with(|r| {
        let mut r = r.borrow_mut();
        let op = r.op;
        let slots: Vec<_> = r.slots.iter().enumerate()
            .filter_map(|(n, s)| (s.base == base).then_some(n)).collect();
        r.events.extend(slots.into_iter().map(|n| (op, 's', n)));
    });
}

pub(crate) fn finish(func: &MirFunction) {
    REC.with(|r| finish_rec(&mut r.borrow_mut(), func));
}

fn finish_rec(r: &mut Rec, func: &MirFunction) {
    let mut text = String::new();
    let mut ifs: Vec<bool> = Vec::new();
    let mut next = 0usize;
    let mut events = std::mem::take(&mut r.events);
    let exits = std::mem::take(&mut r.exits);
    for (t, x, _) in exits {
        let n = slot_number(&mut r.slots, x);
        events.push((t, 'e', n));
    }
    events.sort_by_key(|e| e.0);
    for (i, op) in func.ops.iter().enumerate() {
        open_structure(op, &mut text, &mut ifs);
        while next < events.len() && events[next].0 <= i {
            let (_, c, n) = events[next];
            text.push_str(&format!("{c}{n} "));
            next += 1;
        }
        close_structure(op, &mut text, &mut ifs, &r.slots);
    }
    for &(_, c, n) in &events[next..] {
        text.push_str(&format!("{c}{n} "));
    }
    let text = text.trim_end().to_string();
    r.done.push((func.name.clone(), text));
}

fn open_structure(op: &Op, text: &mut String, ifs: &mut Vec<bool>) {
    match op {
        Op::LoopStart => text.push_str("L{ "),
        Op::IfThen { .. } => {
            text.push_str("B{ ");
            ifs.push(false);
        }
        Op::Else { .. } => {
            text.push_str("| ");
            if let Some(e) = ifs.last_mut() {
                *e = true;
            }
        }
        _ => {}
    }
}

fn close_structure(op: &Op, text: &mut String, ifs: &mut Vec<bool>, slots: &[Slot]) {
    match op {
        Op::LoopEnd => text.push_str("} "),
        Op::EndIf { .. } => {
            if ifs.pop() == Some(false) {
                text.push_str("| ");
            }
            text.push_str("} ");
        }
        Op::SetLocal { local, .. } => {
            for (n, s) in slots.iter().enumerate() {
                if s.base == *local || s.idx == Some(*local) {
                    text.push_str(&format!("s{n} "));
                }
            }
        }
        _ => {}
    }
}

pub(crate) fn take() -> Vec<(String, String)> {
    REC.with(|r| std::mem::take(&mut r.borrow_mut().done))
}

pub(crate) fn reset() {
    REC.with(|r| *r.borrow_mut() = Rec::default());
}
