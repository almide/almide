use std::collections::BTreeSet;

use wasmparser::Operator as Op;

use super::{after, Frame, RcFns, RcReport};
use crate::decode::{is_load, Body};
use crate::operands::{case_guarded, pl, T, FUEL};

const RC_OFF: u64 = 0;
const PAYLOAD: u64 = 12;
const PROBE_LEN: usize = 8;

type Slots = BTreeSet<u64>;

struct Released {
    always: Slots,
    cases: Vec<(u64, Slots)>,
    free: u32,
}

struct Cursor<'b, 'a> {
    ops: &'b [Op<'a>],
    at: usize,
}

impl<'b, 'a> Cursor<'b, 'a> {
    fn eat(&mut self, want: impl Fn(&Op<'a>) -> bool) -> Option<&'b Op<'a>> {
        let op = self.ops.get(self.at).filter(|o| want(o))?;
        self.at += 1;
        Some(op)
    }

    fn run(&mut self, wants: &[fn(&Op<'_>) -> bool]) -> Option<()> {
        wants.iter().try_for_each(|w| self.eat(w).map(|_| ()))
    }

    fn slot(&mut self, releases: &std::collections::HashSet<u32>) -> Option<u64> {
        let Some([Op::LocalGet { local_index: 0 }, Op::I32Load { memarg }, Op::Call { function_index }]) = self.ops.get(self.at..self.at + 3) else {
            return None;
        };
        if memarg.offset < PAYLOAD || !releases.contains(function_index) {
            return None;
        }
        self.at += 3;
        Some(memarg.offset)
    }

    fn slots(&mut self, releases: &std::collections::HashSet<u32>) -> Option<Slots> {
        let mut out = Slots::new();
        while let Some(off) = self.slot(releases) {
            if !out.insert(off) {
                return None;
            }
        }
        Some(out)
    }

    fn case(&mut self, releases: &std::collections::HashSet<u32>) -> Option<(u64, Slots)> {
        let Some([Op::LocalGet { local_index: 0 }, Op::I32Load { memarg }, Op::I32Const { value }, Op::I32Eq, Op::If { .. }]) = self.ops.get(self.at..self.at + 5) else {
            return None;
        };
        if memarg.offset != PAYLOAD {
            return None;
        }
        self.at += 5;
        let slots = self.slots(releases)?;
        self.eat(|o| matches!(o, Op::End))?;
        Some((u64::try_from(*value).ok()?, slots))
    }
}

fn released(b: &Body<'_>, releases: &std::collections::HashSet<u32>) -> Option<Released> {
    let mut c = Cursor { ops: &b.ops, at: 0 };
    c.run(&[
        |o| matches!(o, Op::LocalGet { local_index: 0 }),
        |o| matches!(o, Op::GlobalGet { .. }),
        |o| matches!(o, Op::I32LtU),
        |o| matches!(o, Op::If { .. }),
        |o| matches!(o, Op::Return),
        |o| matches!(o, Op::End),
        |o| matches!(o, Op::LocalGet { local_index: 0 }),
        |o| matches!(o, Op::I32Load { memarg } if memarg.offset == RC_OFF),
        |o| matches!(o, Op::I32Const { value: 1 }),
        |o| matches!(o, Op::I32Sub),
        |o| matches!(o, Op::LocalSet { local_index: 1 }),
        |o| matches!(o, Op::LocalGet { local_index: 1 }),
        |o| matches!(o, Op::I32Const { value: -1 }),
        |o| matches!(o, Op::I32Eq),
        |o| matches!(o, Op::If { .. }),
    ])?;
    if c.eat(|o| matches!(o, Op::I32Const { value: 1 })).is_some() {
        c.eat(|o| matches!(o, Op::Call { .. }))?;
    }
    c.run(&[
        |o| matches!(o, Op::Unreachable),
        |o| matches!(o, Op::End),
        |o| matches!(o, Op::LocalGet { local_index: 0 }),
        |o| matches!(o, Op::LocalGet { local_index: 1 }),
        |o| matches!(o, Op::I32Store { memarg } if memarg.offset == RC_OFF),
        |o| matches!(o, Op::LocalGet { local_index: 1 }),
        |o| matches!(o, Op::I32Eqz),
        |o| matches!(o, Op::If { .. }),
    ])?;
    let always = c.slots(releases)?;
    let mut cases = Vec::new();
    while let Some(case) = c.case(releases) {
        cases.push(case);
    }
    c.eat(|o| matches!(o, Op::LocalGet { local_index: 0 }))?;
    let Op::Call { function_index: free } = c.eat(|o| matches!(o, Op::Call { .. }))? else { return None };
    c.run(&[|o| matches!(o, Op::End), |o| matches!(o, Op::End)])?;
    (c.at == b.ops.len()).then_some(Released { always, cases, free: *free })
}

struct Shell {
    source: u32,
    at: usize,
    free: usize,
    release: usize,
    routine: u32,
}

impl Frame<'_, '_> {
    pub(super) fn frees_a_shell(&self, k: usize, free: Option<u32>) -> bool {
        matches!(&self.b.ops[k], Op::Call { function_index } if Some(*function_index) == free)
            && (0..self.ev.evs.len()).any(|e| self.ev.evs[e].0 == 'k' && self.ev.evwin[e].is_some_and(|(_, z)| z == k))
    }

    pub(super) fn is_shell(&self, e: usize) -> bool {
        self.ev.evwin[e].is_some_and(|(_, z)| match self.ev.evs[e].0 {
            'k' => matches!(self.b.ops.get(z), Some(Op::Call { .. })),
            'u' => matches!(self.b.ops.get(z), Some(Op::I32And)),
            _ => false,
        })
    }

    fn shell_probe(&self, source: u32, (a, z): (usize, usize), line_end: u32) -> Result<(), String> {
        match self.b.ops.get(a..=z) {
            Some(
                [Op::LocalGet { local_index: x }, Op::GlobalGet { global_index: g }, Op::I32GeU, Op::LocalGet { local_index: y }, Op::I32Load { memarg }, Op::I32Const { value: 1 }, Op::I32Eq, Op::I32And],
            ) if *x == source && *y == source && *g == line_end && memarg.offset == RC_OFF => Ok(()),
            _ => Err(format!("rc: function {}: u{source}@{a}-{z} is not the uniqueness probe of local {source}", self.pos)),
        }
    }

    fn shell_shape(&self, source: u32, at: usize, params: &[u32], fns: RcFns<'_>) -> Result<Shell, String> {
        let bad = |why: &str| format!("rc: function {}: the shell of local {source} {why}", self.pos);
        let test = at + PROBE_LEN;
        let ops = &self.b.ops;
        let Some([Op::If { .. }, Op::LocalGet { local_index: x }, Op::Call { function_index: f }, Op::Else]) = ops.get(test..test + 4) else {
            return Err(bad("is not freed alone under its probe"));
        };
        if *x != source || Some(*f) != fns.free {
            return Err(bad("does not hand the probed block to the free routine"));
        }
        let shared = test + 4;
        let mut retained = Vec::new();
        for k in 0..params.len() {
            match ops.get(shared + 2 * k..shared + 2 * k + 2) {
                Some([Op::LocalGet { local_index }, Op::Call { function_index }]) if Some(*function_index) == fns.inc => retained.push(*local_index),
                _ => return Err(bad("does not retain every taken slot on the shared arm")),
            }
        }
        if !retained.iter().all(|p| params.contains(p)) || !params.iter().all(|p| retained.contains(p)) {
            return Err(bad("retains other locals than it takes"));
        }
        let rest = shared + 2 * params.len();
        match ops.get(rest..rest + 5) {
            Some([Op::LocalGet { local_index: y }, Op::Call { function_index: routine }, Op::End, Op::I32Const { value: 0 }, Op::LocalSet { local_index: z }])
                if *y == source && *z == source && fns.releases.contains(routine) =>
            {
                Ok(Shell { source, at, free: test + 2, release: rest + 1, routine: *routine })
            }
            _ => Err(bad("does not release the block on the shared arm and empty its local")),
        }
    }

    fn shell_slots(&self, s: &Shell, params: &[u32]) -> Result<(), String> {
        let bad = |why: String| format!("rc: function {}: the shell of local {} {why}", self.pos, s.source);
        let source = self.fl.local_value(s.source, s.at, FUEL);
        let mut taken = Slots::new();
        let mut loads = Vec::new();
        for &p in params {
            let held = self.fl.local_value(p, s.at, FUEL);
            let T::Load { name: "i32.load", off, addr, site } = pl(&held) else {
                return Err(bad(format!("takes local {p}, which holds no loaded slot")));
            };
            if !self.fl.same(addr, &source) {
                return Err(bad(format!("takes local {p}, loaded from another block")));
            }
            if !taken.insert(*off) {
                return Err(bad(format!("takes its slot at {off} twice")));
            }
            loads.push(*site);
        }
        let first = loads.iter().copied().min().ok_or_else(|| bad("takes nothing".into()))?;
        if !self.b.ops[first..s.at].iter().all(|o| matches!(o, Op::LocalGet { .. } | Op::LocalSet { .. } | Op::LocalTee { .. }) || is_load(o)) {
            return Err(bad("does more than read slots between its first load and its probe".into()));
        }
        let routine = s
            .routine
            .checked_sub(self.imports)
            .and_then(|i| self.bodies.get(i as usize))
            .and_then(|b| released(b, self.releases))
            .ok_or_else(|| bad(format!("is released by function {}, whose slots are not read off its body", s.routine)))?;
        if !matches!(self.b.ops[s.free], Op::Call { function_index } if function_index == routine.free) {
            return Err(bad("is freed by another routine than its release frees with".into()));
        }
        let mut owed = routine.always;
        if !routine.cases.is_empty() {
            let case = routine.cases.iter().find(|(c, _)| case_guarded(&self.fl, first, *c).is_ok());
            let (_, slots) = case.ok_or_else(|| bad("is taken under no test of its case".into()))?;
            owed.extend(slots);
        }
        if owed != taken {
            return Err(bad(format!("takes the slots {taken:?} and its release hands on {owed:?}")));
        }
        Ok(())
    }

    fn shell_is_left(&self, s: &Shell) -> Result<(), String> {
        let source = self.fl.local_value(s.source, s.at, FUEL);
        let cfg = after::Cfg::new(self.b);
        let written: BTreeSet<u32> = self.b.ops[..s.at]
            .iter()
            .filter_map(|o| match o {
                Op::LocalSet { local_index } | Op::LocalTee { local_index } => Some(*local_index),
                _ => None,
            })
            .collect();
        for l in written {
            if l == s.source || !self.fl.same(&self.fl.local_value(l, s.at, FUEL), &source) {
                continue;
            }
            if let Some(j) = after::read_after(self.b, &cfg, None, s.release, l).or_else(|| after::read_after(self.b, &cfg, None, s.free, l)) {
                return Err(format!("rc: function {}: the shell of local {} is read at @{j} through local {l} after it is freed", self.pos, s.source));
            }
        }
        Ok(())
    }

    pub(super) fn shells(&self, fns: RcFns<'_>, line_end: Option<u32>, rep: &mut RcReport) -> Result<(), String> {
        let evs = &self.ev.evs;
        let of = |kind: char| (0..evs.len()).filter(move |&e| evs[e].0 == kind && self.is_shell(e));
        let mut placed: BTreeSet<usize> = BTreeSet::new();
        for e in of('u') {
            let (Some(source), Some(window), Some(g)) = (evs[e].1, self.ev.evwin[e], line_end) else {
                return Err(format!("rc: function {}: a probe with no local, window or line-end global", self.pos));
            };
            self.shell_probe(source, window, g)?;
            let at = window.0;
            let free = at + PROBE_LEN + 2;
            let takes: Vec<usize> = of('k').filter(|&k| self.ev.evwin[k] == Some((free - 1, free))).collect();
            let params: Vec<u32> = takes.iter().filter_map(|&k| evs[k].1).collect();
            let distinct: BTreeSet<u32> = params.iter().copied().collect();
            if params.is_empty() || params.len() != takes.len() || distinct.len() != params.len() {
                return Err(format!("rc: function {}: the probe of local {source} guards no take, or one local twice", self.pos));
            }
            let shell = self.shell_shape(source, at, &params, fns)?;
            for &k in &takes {
                if self.regions[k].last().copied().flatten().map(|r| r.0) != Some(at + PROBE_LEN) {
                    return Err(format!("rc: function {}: a shell take is recorded in another arm than the one that frees", self.pos));
                }
            }
            self.shell_slots(&shell, &params)?;
            self.shell_is_left(&shell)?;
            placed.extend(&takes);
            rep.takes += takes.len();
        }
        match of('k').find(|k| !placed.contains(k)) {
            Some(k) => Err(format!("rc: function {}: k{} follows no probe", self.pos, evs[k].1.unwrap_or(u32::MAX))),
            None => Ok(()),
        }
    }
}
