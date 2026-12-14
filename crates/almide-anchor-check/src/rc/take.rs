use wasmparser::Operator as Op;

use super::{Frame, RcFns, RcReport};
use crate::operands::{pl, T, FUEL};

const RC_OFF: u64 = 0;
const PAYLOAD: u64 = 12;

struct Probe {
    carrier: u32,
    at: usize,
    flag: u32,
    set: usize,
}

struct Take {
    carrier: T,
    payload: T,
}

impl Frame<'_, '_> {
    fn line_end(&self, flat: u32) -> Option<u32> {
        let at = usize::try_from(flat.checked_sub(self.imports)?).ok()?;
        match self.bodies.get(at)?.ops.as_slice() {
            [Op::LocalGet { local_index: 0 }, Op::GlobalGet { global_index }, Op::I32LtU, ..] => Some(*global_index),
            _ => None,
        }
    }

    fn probe(&self, carrier: u32, a: usize, b: usize, line_end: u32) -> Result<Probe, String> {
        let ops = self.b.ops.get(a..=b).ok_or_else(|| format!("rc: function {}: probe window {a}-{b} lies outside the body", self.pos))?;
        let flag = match ops {
            [
                Op::LocalGet { local_index: x },
                Op::GlobalGet { global_index: g },
                Op::I32GeU,
                Op::LocalGet { local_index: y },
                Op::I32Load { memarg },
                Op::I32Const { value: 1 },
                Op::I32Eq,
                Op::I32And,
                Op::LocalSet { local_index: f },
            ] if *x == carrier && *y == carrier && *g == line_end && memarg.offset == RC_OFF => *f,
            _ => return Err(format!("rc: function {}: u{carrier}@{a}-{b} is not the uniqueness probe of local {carrier}", self.pos)),
        };
        Ok(Probe { carrier, at: a, flag, set: b })
    }

    fn take(&self, probes: &[Probe], payload: u32, a: usize, b: usize, rc_fns: RcFns<'_>) -> Result<(usize, Take), String> {
        let pos = self.pos;
        let bad = |why: &str| format!("rc: function {pos}: k{payload}@{a}-{b} {why}");
        let (Some(Op::LocalGet { local_index: flag }), Some(Op::If { .. }), true) = (self.b.ops.get(a), self.b.ops.get(b), b == a + 1) else {
            return Err(bad("is not a test of a probe flag"));
        };
        let (_, els, end) = self.fl.arm_region(b).ok_or_else(|| bad("tests no `if`"))?;
        if els != b + 1 || !matches!(self.b.ops.get(els), Some(Op::Else)) {
            return Err(bad("takes in an arm that is not empty"));
        }
        let inc = rc_fns.inc.ok_or_else(|| bad("has no rc_inc routine to retain with"))?;
        match self.b.ops.get(els + 1..=end) {
            Some([Op::LocalGet { local_index: p }, Op::Call { function_index }, Op::End]) if *p == payload && *function_index == inc => {}
            _ => return Err(bad("does not retain the payload on the shared arm")),
        }
        let i = probes
            .iter()
            .position(|p| p.flag == *flag && self.fl.dominates(p.set, a) && self.fl.same(&self.fl.local_value(*flag, a, FUEL), &self.fl.local_value(*flag, p.set + 1, FUEL)))
            .ok_or_else(|| bad("tests a flag no probe set"))?;
        let probe = &probes[i];
        let carrier = self.fl.local_value(probe.carrier, probe.at, FUEL);
        let held = self.fl.local_value(payload, a, FUEL);
        let loaded = match pl(&held) {
            T::Load { name: "i32.load", off, addr, .. } if *off >= PAYLOAD && self.fl.same(addr, &carrier) => true,
            _ => false,
        };
        if !loaded {
            return Err(bad("holds no payload slot of the probed block"));
        }
        let flat = rc_fns.flat.ok_or_else(|| bad("has no flat release"))?;
        match self.b.ops.get(end + 1..=end + 2) {
            Some([Op::LocalGet { local_index }, Op::Call { function_index }]) if *local_index == probe.carrier && *function_index == flat => {}
            _ => return Err(bad("is not followed by the flat release of the probed block")),
        }
        if !self.fl.same(&self.fl.local_value(probe.carrier, end + 1, FUEL), &carrier) {
            return Err(bad("releases another value than the probed block"));
        }
        for k in probe.set + 1..=end {
            if matches!(self.b.ops[k], Op::LocalGet { local_index } | Op::LocalSet { local_index } | Op::LocalTee { local_index } if local_index == probe.carrier) {
                return Err(bad("reads or writes the probed block between its probe and its release"));
            }
        }
        Ok((i, Take { carrier, payload: held }))
    }

    pub(super) fn takes(&self, rc_fns: RcFns<'_>, rep: &mut RcReport) -> Result<(), String> {
        let line_end = rc_fns.flat.and_then(|f| self.line_end(f));
        let mut probes = Vec::new();
        for (e, &(kind, local)) in self.ev.evs.iter().enumerate() {
            if kind != 'u' {
                continue;
            }
            let (Some(x), Some((a, b)), Some(g)) = (local, self.ev.evwin[e], line_end) else {
                return Err(format!("rc: function {}: a probe with no local, window or line-end global", self.pos));
            };
            probes.push(self.probe(x, a, b, g)?);
        }
        let mut used = vec![false; probes.len()];
        let mut takes = Vec::new();
        for (e, &(kind, local)) in self.ev.evs.iter().enumerate() {
            if kind != 'k' {
                continue;
            }
            let (Some(p), Some((a, b))) = (local, self.ev.evwin[e]) else {
                return Err(format!("rc: function {}: a take with no local or window", self.pos));
            };
            let (i, t) = self.take(&probes, p, a, b, rc_fns)?;
            if used[i] {
                return Err(format!("rc: function {}: two takes test one probe", self.pos));
            }
            used[i] = true;
            takes.push(t);
        }
        if let Some(i) = used.iter().position(|u| !u) {
            return Err(format!("rc: function {}: the probe of local {} guards no take", self.pos, probes[i].carrier));
        }
        self.spent(rc_fns, &takes)?;
        rep.takes += takes.len();
        Ok(())
    }

    fn spent(&self, rc_fns: RcFns<'_>, takes: &[Take]) -> Result<(), String> {
        let Some(flat) = rc_fns.flat else { return Ok(()) };
        let freed: Vec<T> = (0..self.live)
            .map(|i| self.calls[i].0)
            .filter(|&k| matches!(self.b.ops[k], Op::Call { function_index } if function_index == flat))
            .map(|k| self.fl.arg(k, 0, FUEL))
            .collect();
        let mut spends: Vec<(usize, T)> = (0..self.live)
            .filter(|&i| self.calls[i].1 == 'd')
            .map(|i| (self.calls[i].0, self.fl.arg(self.calls[i].0, 0, FUEL)))
            .collect();
        for (t, &(k, j, g)) in self.takers.iter().enumerate() {
            if self.sigs.get(&g).is_some_and(|m| m.get(j) == Some(&true)) {
                spends.push((k, self.args[t].clone()));
            }
        }
        for (k, v) in spends {
            let T::Load { name: "i32.load", off, addr, .. } = pl(&v) else { continue };
            if *off < PAYLOAD || !freed.iter().any(|f| self.fl.same(f, addr)) {
                continue;
            }
            if !takes.iter().any(|t| self.fl.same(&t.carrier, addr) && self.fl.same(&t.payload, &v)) {
                return Err(format!(
                    "rc: function {}: the release or consuming call @{k} spends a payload loaded from a block this frame frees flat, with no uniqueness probe of that block",
                    self.pos
                ));
            }
        }
        Ok(())
    }
}
