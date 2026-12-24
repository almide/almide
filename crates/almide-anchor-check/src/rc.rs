use std::cell::RefCell;
use std::collections::{HashMap, HashSet};

use wasmparser::Operator as Op;

use crate::decode::{store_width, Body};
use crate::operands::{chain, global_sets, Flow, GlobalSets, Src, T, FUEL};

mod after;
mod events;
mod matching;
mod shell;
mod take;

use events::Events;

/// `--explain`: a refusal lists every RC call of the frame and the event
/// (or counted class) that took it. Diagnosis output only; the verdict is
/// the same.
pub static EXPLAIN: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

fn is_move(c: char) -> bool {
    matches!(c, 'm' | 'h')
}

/// The anchor file's `rcfns` line — the rc_inc routine's function index, if
/// the module has one, and every release routine's — the signed helpers, and
/// the copy-on-write judge sites its `judges` line locates.
#[derive(Clone, Copy)]
pub struct RcFns<'r> {
    pub inc: Option<u32>,
    pub releases: &'r HashSet<u32>,
    /// Per signed runtime helper (function index), whether it consumes each
    /// heap parameter (#4278 B1, the checked `rc-sig` records).
    pub sigs: &'r HashMap<u32, Vec<bool>>,
    /// The located copy-on-write judge calls (the anchor file's `judges`).
    pub judges: &'r [crate::At],
    /// `$alloc` (the anchor file's `alloc`): a local just set from it holds
    /// a live block, never 0 — the last-read walk (after.rs) takes only the
    /// arm a test of that local selects.
    pub alloc: Option<u32>,
    pub flat: Option<u32>,
    pub free: Option<u32>,
}

/// What the RC check saw.
#[derive(Default, Debug)]
pub struct RcReport {
    pub frames: usize,
    pub events: usize,
    pub calls: usize,
    pub rebind_unmatched: usize,
    pub judges_unmatched: usize,
    /// Releases (or +1s) a callee's checked signature consumes (#4278 B1).
    pub signed: usize,
    /// Live release calls on a local held to no later read of it (after.rs).
    pub last_reads: usize,
    pub takes: usize,
}

struct Construct {
    dead: bool,
    then_dead: Option<bool>,
    targeted: bool,
    is_loop: bool,
    is_if: bool,
}

struct DeadWalk {
    stack: Vec<Construct>,
}

impl DeadWalk {
    fn target(&mut self, depth: u32) {
        let n = self.stack.len();
        if let Some(f) = (depth as usize).checked_add(1).and_then(|d| n.checked_sub(d)).and_then(|i| self.stack.get_mut(i)) {
            f.targeted = true;
        }
    }

    fn kill(&mut self) {
        if let Some(t) = self.stack.last_mut() {
            t.dead = true;
        }
    }

    fn else_arm(&mut self) {
        let outer = self.stack.len() >= 2 && self.stack[self.stack.len() - 2].dead;
        if let Some(f) = self.stack.last_mut() {
            f.then_dead = Some(f.dead);
            f.dead = outer;
        }
    }

    fn end(&mut self) {
        let Some(f) = self.stack.pop() else { return };
        let falls_through = match (f.is_if, f.then_dead) {
            (true, Some(t)) => !(t && f.dead),
            (true, None) => true,
            _ => !f.dead,
        };
        let reached = falls_through || (f.targeted && !f.is_loop);
        if let Some(p) = self.stack.last_mut() {
            if !reached {
                p.dead = true;
            }
        }
    }

    fn step(&mut self, op: &Op<'_>, d: bool) {
        match op {
            Op::Block { .. } | Op::Loop { .. } | Op::If { .. } | Op::TryTable { .. } => self.stack.push(Construct {
                dead: d,
                then_dead: None,
                targeted: false,
                is_loop: matches!(op, Op::Loop { .. }),
                is_if: matches!(op, Op::If { .. }),
            }),
            Op::Else => self.else_arm(),
            Op::End => self.end(),
            Op::Br { relative_depth } => {
                if !d {
                    self.target(*relative_depth);
                }
                self.kill();
            }
            Op::BrIf { relative_depth } => {
                if !d {
                    self.target(*relative_depth);
                }
            }
            Op::BrTable { targets } => {
                if !d {
                    for t in targets.targets().flatten().chain(std::iter::once(targets.default())) {
                        self.target(t);
                    }
                }
                self.kill();
            }
            Op::Return | Op::Unreachable | Op::ReturnCall { .. } | Op::ReturnCallIndirect { .. } => self.kill(),
            _ => {}
        }
    }
}

fn dead(b: &Body<'_>) -> Vec<bool> {
    let mut out = vec![false; b.ops.len()];
    let mut walk = DeadWalk { stack: vec![Construct { dead: false, then_dead: None, targeted: false, is_loop: false, is_if: false }] };
    for (k, op) in b.ops.iter().enumerate() {
        let d = walk.stack.last().is_some_and(|f| f.dead);
        out[k] = d && !matches!(op, Op::End | Op::Else);
        walk.step(op, d);
    }
    out
}

const GLOBAL_HOLDER: u32 = 0xC000_0000;
const CELL_HOLDER: u32 = 0xA000_0000;

fn names(arg: &crate::operands::T) -> Vec<u32> {
    let mut v: Vec<u32> = chain(arg)
        .into_iter()
        .map(|(s, _)| match s {
            Src::Local(l) => l,
            Src::Global(g) => GLOBAL_HOLDER | g,
        })
        .collect();
    if let Some(addr) = crate::operands::loaded_from(arg) {
        v.extend(chain(addr).into_iter().filter_map(|(s, _)| match s {
            Src::Local(l) => Some(CELL_HOLDER | l),
            Src::Global(_) => None,
        }));
    }
    v
}

fn returns_param(bodies: &[Body<'_>], imports: u32, f: u32, j: u32) -> bool {
    let Some(b) = f.checked_sub(imports).and_then(|p| bodies.get(p as usize)) else { return false };
    let fl = Flow::new(b, HashSet::new());
    let dead = dead(b);
    let last = b.ops.len().saturating_sub(1);
    b.ops.iter().enumerate().any(|(k, op)| {
        !dead[k]
            && (matches!(op, Op::Return) || (matches!(op, Op::End) && k == last))
            && (0..b.args[k].len()).any(|a| names(&fl.arg(k, a, FUEL)).contains(&j))
    })
}

fn names_through(bodies: &[Body<'_>], imports: u32, b: &Body<'_>, judged: &HashSet<usize>, arg: &crate::operands::T, depth: u32) -> Vec<u32> {
    let mut v = names(arg);
    if depth == 0 {
        return v;
    }
    let crate::operands::T::Call { site, args } = crate::operands::pl(arg) else { return v };
    if let Some(Op::Call { function_index: g }) = b.ops.get(*site) {
        for (j, a) in args.iter().enumerate() {
            if returns_param(bodies, imports, *g, j as u32) || (j == 0 && judged.contains(site)) {
                for n in names_through(bodies, imports, b, judged, a, depth - 1) {
                    if !v.contains(&n) {
                        v.push(n);
                    }
                }
            }
        }
    }
    v
}

fn replaces(fl: &Flow<'_, '_>, b: &Body<'_>, k: usize) -> bool {
    let arg = fl.arg(k, 0, FUEL);
    let Some((addr, off)) = crate::operands::load_parts(&arg) else { return false };
    let (base, at) = crate::operands::effective(addr, off);
    (k + 1..b.ops.len()).any(|k2| match store_width(&b.ops[k2]) {
        Some((_, o)) => {
            let st = fl.arg(k2, 0, FUEL);
            let (sbase, sat) = crate::operands::effective(&st, o);
            sat == at && fl.same(base, sbase)
        }
        None => false,
    })
}

/// Check the `rc` lines (`frames` as `(position, events)`) over `bodies`
/// (`imports`: the function imports before them in the index space).
pub fn check_rc(
    bodies: &[Body<'_>],
    imports: u32,
    rc_fns: RcFns<'_>,
    frames: &[(usize, String)],
    windows: &[Vec<(usize, usize, usize)>; 2],
    rep: &mut RcReport,
) -> Result<(), String> {
    let sets = global_sets(bodies, imports);
    for (pos, events) in frames {
        let fr = Frame::new(bodies, imports, rc_fns, *pos, events, windows, &sets)?;
        rep.calls += fr.calls[..fr.live].iter().filter(|c| c.1 != 'j').count();
        rep.events += fr.ev.evs.len();
        fr.verdict(rep)?;
        fr.takes(rc_fns, rep)?;
        fr.last_reads(rc_fns.alloc, rep)?;
        rep.frames += 1;
    }
    Ok(())
}

type Call = (usize, char, Vec<u32>);

struct Frame<'x, 'a> {
    bodies: &'x [Body<'a>],
    imports: u32,
    b: &'x Body<'a>,
    pos: usize,
    judged: HashSet<usize>,
    fl: Flow<'x, 'a>,
    windows: &'x [Vec<(usize, usize, usize)>; 2],
    sigs: &'x HashMap<u32, Vec<bool>>,
    releases: &'x HashSet<u32>,
    calls: Vec<Call>,
    live: usize,
    nc: usize,
    elements: HashSet<usize>,
    ev: Events,
    takers: Vec<(usize, usize, u32)>,
    args: Vec<T>,
    holding: RefCell<HashMap<u32, Vec<bool>>>,
    temp_arg: Vec<bool>,
    hold_claimed: Vec<bool>,
    regions: Vec<Vec<Option<(usize, usize, usize)>>>,
}

impl<'x, 'a> Frame<'x, 'a> {
    fn new(
        bodies: &'x [Body<'a>],
        imports: u32,
        rc_fns: RcFns<'x>,
        pos: usize,
        events: &str,
        windows: &'x [Vec<(usize, usize, usize)>; 2],
        sets: &GlobalSets,
    ) -> Result<Self, String> {
        let judged: HashSet<usize> = rc_fns.judges.iter().filter(|j| j.func == pos).map(|j| j.op).collect();
        let b = bodies.get(pos).ok_or_else(|| format!("rc: no defined function at position {pos}"))?;
        let mut fr = Frame {
            bodies,
            imports,
            b,
            pos,
            judged,
            fl: Flow::new(b, HashSet::new()).with_global_sets(sets.clone()),
            windows,
            sigs: rc_fns.sigs,
            releases: rc_fns.releases,
            calls: Vec::new(),
            live: 0,
            nc: 0,
            elements: HashSet::new(),
            ev: events::parse(events),
            takers: Vec::new(),
            args: Vec::new(),
            holding: RefCell::default(),
            temp_arg: Vec::new(),
            hold_claimed: Vec::new(),
            regions: Vec::new(),
        };
        fr.regions = fr.arm_regions()?;
        let dead = dead(b);
        fr.collect_calls(&dead, rc_fns);
        fr.collect_takers(&dead);
        Ok(fr)
    }

    fn last_reads(&self, alloc: Option<u32>, rep: &mut RcReport) -> Result<(), String> {
        let cfg = after::Cfg::new(self.b);
        for &(k, kind, _) in &self.calls[..self.live] {
            if kind != 'd' {
                continue;
            }
            let Some(l) = after::released_local(self.b, k) else { continue };
            if let Some(j) = after::read_after(self.b, &cfg, alloc, k, l) {
                return Err(format!("rc: function {}: local {l} read at @{j} after its release at @{k}", self.pos));
            }
            rep.last_reads += 1;
        }
        Ok(())
    }

    fn names_of(&self, arg: &T) -> Vec<u32> {
        names_through(self.bodies, self.imports, self.b, &self.judged, arg, 2)
    }

    fn collect_calls(&mut self, dead: &[bool], rc_fns: RcFns<'_>) {
        let RcFns { inc, releases, free, .. } = rc_fns;
        let b = self.b;
        let mut dead_calls: Vec<Call> = Vec::new();
        for (k, op) in b.ops.iter().enumerate() {
            let Op::Call { function_index } = op else { continue };
            let kind = if Some(*function_index) == inc {
                'a'
            } else if releases.contains(function_index) || self.frees_a_shell(k, free) {
                'd'
            } else if self.judged.contains(&k) {
                'j'
            } else {
                continue;
            };
            if dead[k] {
                dead_calls.push((k, kind, names(&self.fl.arg(k, 0, FUEL))));
                continue;
            }
            let arg = self.fl.arg(k, 0, FUEL);
            if crate::operands::is_loaded(&arg) {
                self.elements.insert(k);
            }
            let named = self.names_of(&arg);
            self.calls.push((k, kind, named));
        }
        self.live = self.calls.len();
        self.calls.extend(dead_calls);
        self.nc = self.calls.len();
    }

    fn collect_takers(&mut self, dead: &[bool]) {
        let (b, pos, windows) = (self.b, self.pos, self.windows);
        let (evs, evwin) = (&self.ev.evs, &self.ev.evwin);
        let witnessed: HashSet<u32> = evs.iter().filter(|e| !matches!(e.0, 'h' | 'r')).filter_map(|e| e.1).collect();
        let held_at: Vec<(u32, usize, usize)> = (0..evs.len())
            .filter(|&e| evs[e].0 == 'h')
            .filter_map(|e| Some((evs[e].1?, evwin[e]?.0, evwin[e]?.1)))
            .collect();
        let owned_at = |names: &[u32], k: usize| {
            names.iter().any(|n| witnessed.contains(n) || held_at.iter().any(|&(l, a, z)| l == *n && a <= k && k <= z))
        };
        let inside = |w: &[(usize, usize, usize)], k: usize| w.iter().any(|&(p, a, b)| p == pos && a <= k && k <= b);
        let rc_call: HashSet<usize> = self.calls.iter().map(|c| c.0).collect();
        let mut takers: Vec<(usize, usize, u32)> = Vec::new();
        for (k, op) in b.ops.iter().enumerate() {
            let Op::Call { function_index: g } = op else { continue };
            if dead[k] || rc_call.contains(&k) || !(inside(&windows[0], k) || inside(&windows[1], k)) {
                continue;
            }
            for j in 0..b.args[k].len() {
                takers.push((k, j, *g));
            }
        }
        let args: Vec<T> = takers.iter().map(|&(k, j, _)| self.fl.arg(k, j, FUEL)).collect();
        let temp_arg: Vec<bool> = (0..takers.len()).map(|t| !owned_at(&self.names_of(&args[t]), takers[t].0)).collect();
        let hold_claimed: Vec<bool> = self
            .calls
            .iter()
            .map(|(k, kind, names)| *kind == 'd' && held_at.iter().any(|&(l, a, z)| a <= *k && *k <= z && names.first() == Some(&l)))
            .collect();
        (self.takers, self.args, self.temp_arg, self.hold_claimed) = (takers, args, temp_arg, hold_claimed);
    }

    fn consumes(&self, g: u32, j: usize) -> bool {
        self.sigs.get(&g).is_some_and(|m| m.get(j) == Some(&true))
    }

    fn holds(&self, l: u32, t: usize) -> bool {
        self.holding.borrow_mut().entry(l).or_insert_with(|| {
            (0..self.takers.len())
                .map(|t| {
                    self.names_of(&self.args[t]).contains(&l)
                        || self.fl.same(&self.args[t], &self.fl.local_value(l, self.takers[t].0, FUEL))
                })
                .collect()
        })[t]
    }

    fn reclaim_holds(&self, e: usize) -> bool {
        let Some((a, z)) = self.ev.evwin[e] else { return false };
        let ops = &self.b.ops;
        let Some(z) = ops.len().checked_sub(1).map(|last| z.min(last)).filter(|&z| a <= z) else { return false };
        let rc_call = |k: usize| self.calls.iter().any(|c| c.0 == k);
        let copies = (a..=z).any(|k| matches!(ops[k], Op::MemoryCopy { .. }));
        let rewinds: Vec<(usize, u32)> = (a + 2..=z)
            .filter_map(|k| match (&ops[k - 2], &ops[k - 1], &ops[k]) {
                (Op::LocalGet { local_index }, Op::I32Load { .. }, Op::GlobalSet { .. }) => Some((k, *local_index)),
                _ => None,
            })
            .collect();
        copies
            && rewinds.iter().any(|&(k, l)| {
                (k + 2..=z).any(|j| {
                    matches!((&ops[j - 1], &ops[j]), (Op::LocalGet { local_index }, Op::Call { .. }) if *local_index == l)
                        && !rc_call(j)
                })
            })
    }

    fn in_own_window(&self, e: usize, k: usize) -> bool {
        self.ev.evwin[e].is_some_and(|(a, z)| a <= k && k <= z)
    }

    fn arm_regions(&self) -> Result<Vec<Vec<Option<(usize, usize, usize)>>>, String> {
        if self.ev.unlocated_arms > 0 {
            return Err(format!("rc: function {}: {} arm anchor(s) name no instruction of the shipped body", self.pos, self.ev.unlocated_arms));
        }
        let mut region: HashMap<(usize, usize), (usize, usize, usize)> = HashMap::new();
        for (&arm, &x) in &self.ev.arm_op {
            let r = self.fl.arm_region(x).ok_or_else(|| format!("rc: function {}: an arm anchored to instruction {x}, which opens no arm of an `if`", self.pos))?;
            region.insert(arm, r);
        }
        Ok(self.ev.evpath.iter().map(|path| path.iter().map(|a| region.get(a).copied()).collect()).collect())
    }

    fn in_arms(&self, e: usize, k: usize) -> bool {
        self.regions[e].iter().flatten().all(|&(lo, hi, join)| (lo < k && k < hi) || join < k)
    }

    fn in_window(&self, k: usize) -> bool {
        self.windows.iter().flatten().any(|&(p, a, b)| p == self.pos && a <= k && k <= b)
    }

    fn fits(&self, e: usize, i: usize) -> bool {
        if i >= self.nc {
            self.in_arms(e, self.takers[i - self.nc].0) && self.fits_taker(e, i - self.nc)
        } else {
            self.in_arms(e, self.calls[i].0) && self.fits_call(e, i)
        }
    }
    fn fits_taker(&self, e: usize, t: usize) -> bool {
        let (k, j, g) = self.takers[t];
        match self.ev.evs[e] {
            ('a' | 'd', Some(l)) => self.holds(l, t) && self.consumes(g, j),
            ('a' | 'd', None) => self.in_own_window(e, k) && self.temp_arg[t] && self.consumes(g, j),
            _ => false,
        }
    }

    fn fits_call(&self, e: usize, i: usize) -> bool {
        let (at, k, names_of) = (self.calls[i].0, self.calls[i].1, &self.calls[i].2);
        match self.ev.evs[e] {
            ('o', Some(l)) => matches!(k, 'd' | 'j') && names_of.contains(&l),
            ('D', _) => false,
            (c, Some(l)) if is_move(c) => k == 'd' && self.move_takes(e, c, l, i),
            (c, None) if is_move(c) => false,
            ('s', l) => k == 'a' && self.in_own_window(e, at) && l.is_none_or(|l| through(names_of, l)),
            ('r', _) => k == 'd' && self.in_own_window(e, at) && self.elements.contains(&at) && replaces(&self.fl, self.b, at),
            (kind, Some(l)) => (k == kind || (kind == 'd' && k == 'j')) && through(names_of, l),
            (kind, None) => k == kind && !self.hold_claimed[i] && self.ev.evwin[e].is_none_or(|(a, z)| a <= at && at <= z),
        }
    }

    fn move_takes(&self, e: usize, c: char, l: u32, i: usize) -> bool {
        let (at, names_of) = (self.calls[i].0, &self.calls[i].2);
        (if c == 'h' { names_of.first() == Some(&l) } else { names_of.contains(&l) })
            && self.ev.evwin[e].is_some_and(|(a, z)| {
                self.windows.iter().flatten().any(|&(p, x, y)| p == self.pos && x <= a && z <= y && x <= at && at <= y)
                    || (a <= at && at <= z)
            })
    }
}

pub(super) fn through(names_of: &[u32], l: u32) -> bool {
    names_of.contains(&l) || (l < GLOBAL_HOLDER.min(CELL_HOLDER) && names_of.contains(&(CELL_HOLDER | l)))
}
