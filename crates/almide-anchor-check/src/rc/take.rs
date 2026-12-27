use std::collections::HashSet;

use wasmparser::Operator as Op;

use super::{Frame, RcFns, RcReport};
use crate::decode::branch_targets;
use crate::operands::{pl, T, FUEL};

const RC_OFF: u64 = 0;
const PAYLOAD: u64 = 12;

struct Probe {
    source: u32,
    at: usize,
    flag: u32,
    set: usize,
}

struct Take {
    load: usize,
    store: usize,
    end: usize,
}

impl Frame<'_, '_> {
    fn line_end(&self, flat: u32) -> Option<u32> {
        let at = usize::try_from(flat.checked_sub(self.imports)?).ok()?;
        match self.bodies.get(at)?.ops.as_slice() {
            [Op::LocalGet { local_index: 0 }, Op::GlobalGet { global_index }, Op::I32LtU, ..] => Some(*global_index),
            _ => None,
        }
    }

    fn probe(&self, source: u32, (a, b): (usize, usize), line_end: u32) -> Result<Probe, String> {
        match self.b.ops.get(a..=b) {
            Some(
                [
                    Op::LocalGet { local_index: x },
                    Op::GlobalGet { global_index: g },
                    Op::I32GeU,
                    Op::LocalGet { local_index: y },
                    Op::I32Load { memarg },
                    Op::I32Const { value: 1 },
                    Op::I32Eq,
                    Op::I32And,
                    Op::LocalSet { local_index: flag },
                ],
            ) if *x == source && *y == source && *g == line_end && memarg.offset == RC_OFF => Ok(Probe { source, at: a, flag: *flag, set: b }),
            _ => Err(format!("rc: function {}: u{source}@{a}-{b} is not the uniqueness probe of local {source}", self.pos)),
        }
    }

    fn operands(&self, at: usize, out: &mut HashSet<usize>) {
        for q in self.b.args.get(at).into_iter().flatten().flatten() {
            if out.insert(*q) {
                self.operands(*q, out);
            }
        }
    }

    fn take(&self, e: usize, probe: &Probe, param: u32, inc: u32) -> Result<Take, String> {
        let pos = self.pos;
        let bad = |why: &str| format!("rc: function {pos}: k{param} {why}");
        let (a, b) = self.ev.evwin[e].ok_or_else(|| bad("has no window"))?;
        let test = a.checked_sub(1).ok_or_else(|| bad("opens no arm"))?;
        let (Some(Op::LocalGet { local_index: flag }), Some(Op::If { .. })) = (test.checked_sub(1).and_then(|t| self.b.ops.get(t)), self.b.ops.get(test)) else {
            return Err(bad("is not in the arm of a tested flag"));
        };
        let (_, els, end) = self.fl.arm_region(test).ok_or_else(|| bad("tests no `if`"))?;
        if self.regions[e].last() != Some(&Some((test, els, end))) {
            return Err(bad("is recorded in another arm than the one it stores in"));
        }
        if els != b + 1 || !matches!(self.b.ops.get(els), Some(Op::Else)) {
            return Err(bad("has more in its arm than the store"));
        }
        match self.b.ops.get(els + 1..=end) {
            Some([Op::LocalGet { local_index }, Op::Call { function_index }, Op::End]) if *local_index == param && *function_index == inc => {}
            _ => return Err(bad("does not retain the element on the shared arm")),
        }
        let flag_now = self.fl.local_value(*flag, test, FUEL);
        if *flag != probe.flag || !self.fl.dominates(probe.set, test) || !self.fl.same(&flag_now, &self.fl.local_value(probe.flag, probe.set + 1, FUEL)) {
            return Err(bad("tests a flag its probe did not set"));
        }
        let Some(Op::I32Store { memarg }) = self.b.ops.get(b) else {
            return Err(bad("ends in no store"));
        };
        if !self.b.ops[a..b].iter().all(|o| matches!(o, Op::LocalGet { .. } | Op::I32Const { .. } | Op::I32Mul | Op::I32Add)) {
            return Err(bad("does more than address one slot"));
        }
        if !matches!(pl(&self.fl.arg(b, 1, FUEL)), T::Const(0)) {
            return Err(bad("stores something else than an empty slot"));
        }
        let held = self.fl.local_value(param, a, FUEL);
        let T::Load { name: "i32.load", off, addr, site } = pl(&held) else {
            return Err(bad("holds no loaded element"));
        };
        let slot = self.fl.arg(b, 0, FUEL);
        if *off != memarg.offset || *off < PAYLOAD || !self.fl.same(addr, &slot) {
            return Err(bad("empties another slot than the one its element was loaded from"));
        }
        let source = self.fl.local_value(probe.source, probe.at, FUEL);
        let based = |t: &T| matches!(pl(t), T::Op("i32.add", xs) if xs.first().is_some_and(|x| self.fl.same(x, &source)));
        if !based(addr) || !based(&slot) {
            return Err(bad("takes from another block than the probed one"));
        }
        Ok(Take { load: *site, store: b, end })
    }

    fn confined(&self, probe: &Probe, take: &Take) -> Result<(), String> {
        let bad = |why: String| format!("rc: function {}: the probed block of local {} {why}", self.pos, probe.source);
        let source = self.fl.local_value(probe.source, probe.at, FUEL);
        let released: Vec<usize> = self.calls[..self.live]
            .iter()
            .filter(|c| c.1 == 'd' && c.0 > take.end && self.fl.same(&self.fl.arg(c.0, 0, FUEL), &source))
            .map(|c| c.0)
            .collect();
        let [release] = released.as_slice() else {
            return Err(bad(format!("is released {} times after its take", released.len())));
        };
        let depth = self.b.depth[probe.set];
        for k in probe.set + 1..*release {
            let leaves = self.b.depth[k] < depth || (self.b.depth[k] == depth && matches!(self.b.ops[k], Op::End | Op::Else));
            if leaves || branch_targets(&self.b.ops[k], self.b.depth[k]).iter().any(|&t| t <= depth) {
                return Err(bad(format!("may not reach its release: @{k} leaves its block")));
            }
        }
        if self.b.depth[*release] != depth {
            return Err(bad("is released on one path only".into()));
        }
        let mut allowed = HashSet::new();
        self.operands(take.load, &mut allowed);
        self.operands(take.store, &mut allowed);
        self.operands(*release, &mut allowed);
        for k in probe.set + 1..self.b.ops.len() {
            let Op::LocalGet { local_index } = self.b.ops[k] else { continue };
            if !allowed.contains(&k) && self.fl.same(&self.fl.local_value(local_index, k, FUEL), &source) {
                return Err(bad(format!("is read at @{k}, outside its element load, its take and its release")));
            }
        }
        Ok(())
    }

    pub(super) fn takes(&self, rc_fns: RcFns<'_>, rep: &mut RcReport) -> Result<(), String> {
        let of = |kind: char| self.ev.evs.iter().enumerate().filter(move |(e, ev)| ev.0 == kind && !self.is_shell(*e)).map(|(e, ev)| (e, ev.1));
        self.shells(rc_fns, rc_fns.flat.and_then(|f| self.line_end(f)), rep)?;
        let mut probes = Vec::new();
        for (e, local) in of('u') {
            let (Some(x), Some(window), Some(g)) = (local, self.ev.evwin[e], rc_fns.flat.and_then(|f| self.line_end(f))) else {
                return Err(format!("rc: function {}: a probe with no local, window or line-end global", self.pos));
            };
            probes.push((self.probe(x, window, g)?, false));
        }
        for (e, local) in of('k') {
            let (Some(p), Some(inc)) = (local, rc_fns.inc) else {
                return Err(format!("rc: function {}: a take with no local or no rc_inc routine", self.pos));
            };
            let mut refusal = format!("rc: function {}: k{p} follows no probe", self.pos);
            let mut taken = None;
            for (i, (probe, _)) in probes.iter().enumerate() {
                match self.take(e, probe, p, inc) {
                    Ok(t) => {
                        taken = Some((i, t));
                        break;
                    }
                    Err(why) => refusal = why,
                }
            }
            let (i, take) = taken.ok_or(refusal)?;
            if std::mem::replace(&mut probes[i].1, true) {
                return Err(format!("rc: function {}: two takes test one probe", self.pos));
            }
            self.confined(&probes[i].0, &take)?;
            rep.takes += 1;
        }
        match probes.iter().find(|(_, used)| !used) {
            Some((p, _)) => Err(format!("rc: function {}: the probe of local {} guards no take", self.pos, p.source)),
            None => Ok(()),
        }
    }
}
