use std::collections::HashSet;

use wasmparser::Operator as Op;

use crate::decode::{arm_branches_out, branch_target, is_load, store_width, Body};

mod arms;
mod covers;
mod globals;
mod tags;

pub(crate) use covers::{covers, loop_exit};
pub(crate) use globals::{global_sets, GlobalSets};
pub(crate) use tags::{case_guarded, readonly_calls};

const LEN_OFF: u64 = 4;
const PAYLOAD: i64 = 12;
pub(crate) const FUEL: u32 = 64;

#[derive(Clone, Debug)]
pub(crate) enum T {
    Const(i64),
    Local(u32, usize),
    Global(u32, usize),
    Op(&'static str, Vec<T>),
    Load {
        name: &'static str,
        off: u64,
        addr: Box<T>,
        site: usize,
    },
    Call {
        site: usize,
        args: Vec<T>,
    },
    Def(u32, usize, Box<T>),
    Opaque(usize),
    Unknown,
}

pub(crate) fn pl(t: &T) -> &T {
    match t {
        T::Def(_, _, v) => pl(v),
        _ => t,
    }
}

fn op<'t>(t: &'t T, n: &str) -> Option<&'t [T]> {
    match pl(t) {
        T::Op(m, xs) if *m == n => Some(xs),
        _ => None,
    }
}

fn cst(t: &T) -> Option<i64> {
    match pl(t) {
        T::Const(c) => Some(*c),
        _ => None,
    }
}

pub(crate) fn chain(t: &T) -> Vec<(Src, usize)> {
    let mut v = Vec::new();
    let mut c = t;
    loop {
        match c {
            T::Def(l, u, x) => {
                v.push((Src::Local(*l), *u));
                c = x;
            }
            T::Local(l, u) => {
                v.push((Src::Local(*l), *u));
                break;
            }
            T::Global(g, u) => {
                v.push((Src::Global(*g), *u));
                break;
            }
            _ => break,
        }
    }
    v
}

pub(crate) fn is_loaded(t: &T) -> bool {
    matches!(pl(t), T::Load { .. })
}

pub(crate) fn load_parts(t: &T) -> Option<(&T, u64)> {
    match pl(t) {
        T::Load { addr, off, .. } => Some((addr, *off)),
        _ => None,
    }
}

pub(crate) fn effective(addr: &T, off: u64) -> (&T, i64) {
    match op(addr, "i32.add") {
        Some([b, c]) => match cst(c) {
            Some(c) => (b, c + off as i64),
            None => (addr, off as i64),
        },
        _ => (addr, off as i64),
    }
}

pub(crate) fn loaded_from(t: &T) -> Option<&T> {
    match pl(t) {
        T::Load { addr, .. } => Some(addr),
        _ => None,
    }
}

fn site_id(t: &T) -> Option<usize> {
    match pl(t) {
        T::Load { site, .. } | T::Call { site, .. } | T::Opaque(site) => Some(*site),
        _ => None,
    }
}

fn pure(op: &Op<'_>) -> Option<&'static str> {
    Some(match op {
        Op::I32Add => "i32.add",
        Op::I32Sub => "i32.sub",
        Op::I32Mul => "i32.mul",
        Op::I32DivU => "i32.div_u",
        Op::I32And => "i32.and",
        Op::I32Eqz => "i32.eqz",
        Op::I32WrapI64 => "i32.wrap_i64",
        Op::I64ExtendI32U => "i64.extend_i32_u",
        Op::I64ExtendI32S => "i64.extend_i32_s",
        Op::I64Add => "i64.add",
        Op::I64Sub => "i64.sub",
        Op::I64Mul => "i64.mul",
        Op::I64DivU => "i64.div_u",
        Op::I64GeS => "i64.ge_s",
        Op::I32GeU => "i32.ge_u",
        Op::I64LeS => "i64.le_s",
        Op::I64GeU => "i64.ge_u",
        Op::I64LtU => "i64.lt_u",
        Op::I64Or => "i64.or",
        Op::I64ShrU => "i64.shr_u",
        Op::I64Eqz => "i64.eqz",
        _ => return None,
    })
}

fn load_name(op: &Op<'_>) -> (&'static str, u64, u64) {
    match op {
        Op::I32Load { memarg } => ("i32.load", memarg.offset, 4),
        Op::I64Load { memarg } => ("i64.load", memarg.offset, 8),
        Op::F32Load { memarg } => ("f32.load", memarg.offset, 4),
        Op::F64Load { memarg } => ("f64.load", memarg.offset, 8),
        Op::I32Load8S { memarg } | Op::I32Load8U { memarg } => ("i32.load8", memarg.offset, 1),
        Op::I64Load8S { memarg } | Op::I64Load8U { memarg } => ("i64.load8", memarg.offset, 1),
        Op::I32Load16S { memarg } | Op::I32Load16U { memarg } => ("i32.load16", memarg.offset, 2),
        Op::I64Load16S { memarg } | Op::I64Load16U { memarg } => ("i64.load16", memarg.offset, 2),
        Op::I64Load32S { memarg } | Op::I64Load32U { memarg } => ("i64.load32", memarg.offset, 4),
        Op::V128Load { memarg } => ("v128.load", memarg.offset, 16),
        _ => ("?", 0, u64::MAX),
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Src {
    Local(u32),
    Global(u32),
}

pub(crate) struct Flow<'b, 'a> {
    b: &'b Body<'a>,
    close: Vec<usize>,
    parent: Vec<Option<usize>>,
    abort_arm: Vec<bool>,
    ret_arm: Vec<bool>,
    judges: HashSet<usize>,
    holds: HashSet<usize>,
    ro_calls: HashSet<u32>,
    global_sets: Option<GlobalSets>,
}

impl<'b, 'a> Flow<'b, 'a> {
    pub(crate) fn new(b: &'b Body<'a>, judges: HashSet<usize>) -> Self {
        let n = b.ops.len();
        let (mut close, mut parent, mut abort_arm) = (vec![usize::MAX; n], vec![None; n], vec![false; n]);
        let mut ret_arm = vec![false; n];
        let mut stack: Vec<usize> = Vec::new();
        let mut has_else = vec![false; n];
        for (i, op) in b.ops.iter().enumerate() {
            parent[i] = stack.last().copied();
            match op {
                Op::Block { .. } | Op::Loop { .. } | Op::If { .. } | Op::TryTable { .. } => stack.push(i),
                Op::Else => {
                    if let Some(&s) = stack.last() {
                        has_else[s] = true;
                    }
                }
                Op::End => {
                    if let Some(s) = stack.pop() {
                        close[s] = i;
                    }
                }
                _ => {}
            }
        }
        for s in 0..n {
            if matches!(b.ops[s], Op::If { .. })
                && !has_else[s]
                && close[s] != usize::MAX
                && close[s] > s + 1
                && matches!(b.ops[close[s] - 1], Op::Unreachable)
                && arm_branches_out(&b.ops, &b.depth, s, close[s]).is_none()
            {
                abort_arm[s + 1..=close[s]].iter_mut().for_each(|x| *x = true);
            }
            if matches!(b.ops[s], Op::If { .. })
                && !has_else[s]
                && close[s] != usize::MAX
                && close[s] > s + 1
                && matches!(b.ops[close[s] - 1], Op::Return)
                && !(s + 1..close[s]).any(|k| matches!(b.ops[k], Op::Br { .. } | Op::BrIf { .. } | Op::BrTable { .. }))
            {
                ret_arm[s + 1..=close[s]].iter_mut().for_each(|x| *x = true);
            }
        }
        Flow { b, close, parent, abort_arm, ret_arm, judges, holds: HashSet::new(), ro_calls: HashSet::new(), global_sets: None }
    }

    pub(crate) fn with_global_sets(mut self, sets: GlobalSets) -> Self {
        self.global_sets = Some(sets);
        self
    }

    pub(crate) fn with_holds(mut self, holds: HashSet<usize>) -> Self {
        self.holds = holds;
        self
    }

    fn held(&self, x: &T, count_at: usize) -> bool {
        self.holds.iter().any(|&h| {
            h < self.b.ops.len()
                && matches!(self.b.ops[h], Op::Call { .. })
                && self.b.args[h].len() == 1
                && self.dominates(h, count_at)
                && self.same(&self.arg(h, 0, FUEL), x)
        })
    }

    pub(crate) fn exclusive(&self, p: usize, q: usize) -> bool {
        let (a, b) = (p.min(q), p.max(q));
        let mut c = self.parent[a];
        while let Some(s) = c {
            if b <= self.close[s] {
                return matches!(self.b.ops[s], Op::If { .. })
                    && (a + 1..b).any(|k| self.parent[k] == Some(s) && matches!(self.b.ops[k], Op::Else));
            }
            c = self.parent[s];
        }
        false
    }

    pub(crate) fn dominates(&self, p: usize, q: usize) -> bool {
        if p > q {
            return false;
        }
        let chain = |mut c: Option<usize>| {
            let mut v = Vec::new();
            while let Some(s) = c {
                v.push(s);
                c = self.parent[s];
            }
            v
        };
        let (cp, cq) = (chain(self.parent[p]), chain(self.parent[q]));
        let exited: Vec<usize> = cp.iter().copied().filter(|s| !cq.contains(s)).collect();
        if exited.iter().any(|&s| !matches!(self.b.ops[s], Op::Block { .. } | Op::Loop { .. })) {
            return false;
        }
        let block_depths: Vec<u32> = exited
            .iter()
            .filter(|&&s| matches!(self.b.ops[s], Op::Block { .. }))
            .map(|&s| self.b.depth[s] + 1)
            .collect();
        if let Some(&outer) = exited.last() {
            for j in outer + 1..p {
                if let Some(t) = branch_target(&self.b.ops[j], self.b.depth[j]) {
                    let all: Vec<u32> = match &self.b.ops[j] {
                        Op::BrTable { targets } => targets
                            .targets()
                            .filter_map(Result::ok)
                            .chain(std::iter::once(targets.default()))
                            .map(|r| self.b.depth[j].saturating_sub(r))
                            .collect(),
                        _ => vec![t],
                    };
                    if all.iter().any(|t| block_depths.contains(t)) {
                        return false;
                    }
                }
            }
        }
        let shared = cq.iter().copied().find(|s| cp.contains(s));
        let d_shared = shared.map_or(0, |s| self.b.depth[s] + 1);
        !(p + 1..=q).any(|k| self.b.depth[k] == d_shared && matches!(self.b.ops[k], Op::Else))
    }

    fn window(&self, from: usize, to: usize) -> Vec<usize> {
        let mut v: Vec<usize> = (from + 1..to).collect();
        let mut c = self.parent[to];
        while let Some(s) = c {
            let holds_from = s < from && from <= self.close[s];
            if holds_from {
                break;
            }
            if matches!(self.b.ops[s], Op::Loop { .. }) {
                v.extend(s + 1..self.close[s].min(self.b.ops.len()));
            }
            c = self.parent[s];
        }
        v.sort_unstable();
        v.dedup();
        v.retain(|&k| !self.abort_arm[k]);
        v
    }

    fn writes(&self, k: usize, src: Src) -> bool {
        match (src, &self.b.ops[k]) {
            (Src::Local(l), Op::LocalSet { local_index } | Op::LocalTee { local_index }) => *local_index == l,
            (Src::Global(g), Op::GlobalSet { global_index }) => *global_index == g,
            (Src::Global(g), op) => self.global_sets.as_ref().is_some_and(|s| s.call_may_set(op, g)),
            _ => false,
        }
    }

    fn reaching_def(&self, l: u32, p: usize) -> Option<usize> {
        let writes = |k: usize| !self.abort_arm[k] && self.writes(k, Src::Local(l));
        let k = (0..p).rev().filter(|&k| writes(k)).find(|&k| self.dominates(k, p))?;
        if self.window(k, p).into_iter().any(|j| writes(j) && !self.other_arm(k, j, p)) {
            return None;
        }
        Some(k)
    }

    fn other_arm(&self, k: usize, j: usize, p: usize) -> bool {
        if !(k < j && j < p) {
            return false;
        }
        let mut c = self.parent[j];
        while let Some(s) = c {
            if s <= k {
                return false;
            }
            if matches!(self.b.ops[s], Op::If { .. })
                && p < self.close[s]
                && (j + 1..=p).any(|x| self.parent[x] == Some(s) && matches!(self.b.ops[x], Op::Else))
            {
                let mut a = self.parent[s];
                while let Some(t) = a {
                    if t <= k {
                        break;
                    }
                    if matches!(self.b.ops[t], Op::Loop { .. }) {
                        return false;
                    }
                    a = self.parent[t];
                }
                return true;
            }
            c = self.parent[s];
        }
        false
    }

    pub(crate) fn local_value(&self, l: u32, p: usize, fuel: u32) -> T {
        match self.reaching_def(l, p) {
            Some(q) => T::Def(l, p, Box::new(self.arg(q, 0, fuel))),
            None => T::Local(l, p),
        }
    }

    pub(crate) fn arg(&self, p: usize, k: usize, fuel: u32) -> T {
        match self.b.args.get(p).and_then(|a| a.get(k)).copied().flatten() {
            Some(q) => self.term(q, fuel),
            None => T::Unknown,
        }
    }

    pub(crate) fn term(&self, p: usize, fuel: u32) -> T {
        if fuel == 0 {
            return T::Unknown;
        }
        let f = fuel - 1;
        let op = &self.b.ops[p];
        match op {
            Op::I32Const { value } => T::Const(i64::from(*value)),
            Op::I64Const { value } => T::Const(*value),
            Op::LocalGet { local_index } => match self.reaching_def(*local_index, p) {
                Some(q) => T::Def(*local_index, p, Box::new(self.arg(q, 0, f))),
                None => T::Local(*local_index, p),
            },
            Op::LocalTee { .. } => self.arg(p, 0, f),
            Op::GlobalGet { global_index } => T::Global(*global_index, p),
            Op::Call { .. } => T::Call {
                site: p,
                args: (0..self.b.args[p].len()).map(|k| self.arg(p, k, f)).collect(),
            },
            Op::End => self.joined(p).map_or(T::Opaque(p), |l| T::Local(l, p)),
            o if is_load(o) => {
                let (name, off, _) = load_name(o);
                T::Load { name, off, addr: Box::new(self.arg(p, 0, f)), site: p }
            }
            o => match pure(o) {
                Some(name) => T::Op(name, (0..self.b.args[p].len()).map(|k| self.arg(p, k, f)).collect()),
                None => T::Opaque(p),
            },
        }
    }

    pub(crate) fn if_arms(&self, end: usize, fuel: u32) -> Option<(usize, usize, [T; 2])> {
        let s = (0..end).rev().find(|&s| self.close[s] == end)?;
        if !matches!(self.b.ops[s], Op::If { .. }) {
            return None;
        }
        let e = (s + 1..end).find(|&k| self.parent[k] == Some(s) && matches!(self.b.ops[k], Op::Else))?;
        let at = |k: usize| self.b.args.get(k)?.first().copied().flatten().map(|q| self.term(q, fuel));
        Some((s, e, [at(e)?, at(end)?]))
    }

    pub(crate) fn arm_region(&self, x: usize) -> Option<(usize, usize, usize)> {
        let else_of = |s: usize| (s + 1..self.close[s]).find(|&k| self.parent[k] == Some(s) && matches!(self.b.ops[k], Op::Else));
        match self.b.ops.get(x)? {
            Op::If { .. } if self.close[x] != usize::MAX => Some((x, else_of(x).unwrap_or(self.close[x]), self.close[x])),
            Op::Else => {
                let s = self.parent[x]?;
                (matches!(self.b.ops[s], Op::If { .. }) && self.close[s] != usize::MAX).then_some((x, self.close[s], self.close[s]))
            }
            Op::End => {
                let s = self.parent[x]?;
                (matches!(self.b.ops[s], Op::If { .. }) && self.close[s] == x && else_of(s).is_none()).then_some((x, x, x))
            }
            _ => None,
        }
    }

    fn joined(&self, end: usize) -> Option<u32> {
        let s = (0..end).rev().find(|&s| self.close[s] == end)?;
        if !matches!(self.b.ops[s], Op::If { .. }) {
            return None;
        }
        let e = (s + 1..end).find(|&k| self.parent[k] == Some(s) && matches!(self.b.ops[k], Op::Else))?;
        let arm = |at: usize| -> Option<u32> {
            let q = self.b.args.get(at)?.first().copied().flatten()?;
            let Op::LocalGet { local_index } = self.b.ops[q] else { return None };
            (!(q + 1..at).any(|k| self.writes(k, Src::Local(local_index)))).then_some(local_index)
        };
        let (a, b) = (arm(e)?, arm(end)?);
        (a == b).then_some(a)
    }

    fn unchanged(&self, src: Src, u: usize, v: usize) -> bool {
        if u == v {
            return true;
        }
        let (a, b) = (u.min(v), u.max(v));
        self.dominates(a, b) && !self.window(a, b).into_iter().any(|k| self.writes(k, src) && !self.other_arm(a, k, b))
    }

    pub(crate) fn same(&self, x: &T, y: &T) -> bool {
        let (cx, cy) = (chain(x), chain(y));
        if cx.iter().any(|&(s1, u)| cy.iter().any(|&(s2, v)| s1 == s2 && self.unchanged(s1, u, v))) {
            return true;
        }
        match (pl(x), pl(y)) {
            (T::Const(a), T::Const(b)) => a == b,
            (T::Op(n, xs), T::Op(m, ys)) => {
                n == m && xs.len() == ys.len() && xs.iter().zip(ys).all(|(a, b)| self.same(a, b))
            }
            (a, b) => matches!((site_id(a), site_id(b)), (Some(s), Some(t)) if s == t),
        }
    }

    fn strip<'t>(&self, t: &'t T) -> &'t T {
        match pl(t) {
            T::Call { site, args } if args.len() == 1 && self.judges.contains(site) => self.strip(&args[0]),
            _ => t,
        }
    }

    fn reused_after(&self, t: &T, blk: &T) -> bool {
        let (ct, cb) = (chain(t), chain(blk));
        let (Some(&(Src::Local(l), u)), Some(&(_, v))) = (ct.last(), cb.last()) else { return false };
        let Some(q) = self.reaching_def(l, u).filter(|_| matches!(pl(t), T::Call { .. } | T::Op(..))) else { return false };
        q > v && !(0..v).any(|s| matches!(self.b.ops[s], Op::Loop { .. }) && q < self.close[s])
    }

    fn mentions(&self, t: &T, blk: &T) -> bool {
        let root = |v: &T| chain(v).last().map(|&(s1, _)| s1);
        let hit = matches!((root(t), root(blk)), (Some(a), Some(b)) if a == b && !self.reused_after(t, blk))
            || matches!((site_id(t), site_id(blk)), (Some(a), Some(b)) if a == b)
            || covers::may_be_its_variable(t, blk);
        hit || match pl(t) {
            T::Op(_, xs) => xs.iter().any(|x| self.mentions(x, blk)),
            T::Call { args, .. } => args.iter().any(|x| self.mentions(x, blk)),
            _ => false,
        }
    }

    fn same_count(&self, cb: &T, ab: &T, count_at: usize, acc: usize) -> Result<(), String> {
        let (x, y) = (self.strip(cb), self.strip(ab));
        if !self.dominates(count_at, acc) {
            return Err("the count's read does not dominate the access".into());
        }
        let (cx, cy) = (chain(x), chain(y));
        let mut cands: Vec<(Option<Src>, usize)> = cx
            .iter()
            .filter_map(|&(s1, u)| cy.iter().find(|&&(s2, _)| s2 == s1).map(|&(_, v)| (Some(s1), u.min(v))))
            .collect();
        if let (Some(a), Some(b)) = (site_id(x), site_id(y)) {
            if a == b {
                cands.push((None, a));
            }
        }
        if let Some(a) = self.same_loaded_block(x, y) {
            cands.push((None, a));
        }
        let mut last = format!("the check counts {x:?}, the access addresses {y:?}");
        for (src, from) in cands {
            match self.count_kept(x, src, from, count_at, acc) {
                Ok(()) => return Ok(()),
                Err(e) => last = e,
            }
        }
        Err(last)
    }

    fn same_loaded_block(&self, x: &T, y: &T) -> Option<usize> {
        let (T::Load { name: n1, off: o1, addr: a1, site: s1 }, T::Load { name: n2, off: o2, addr: a2, site: s2 }) =
            (pl(x), pl(y))
        else {
            return None;
        };
        if n1 != n2 || o1 != o2 || s1 == s2 || !self.same(a1, a2) {
            return None;
        }
        let (a, b) = (*s1.min(s2), *s1.max(s2));
        if !self.dominates(a, b) {
            return None;
        }
        let clobbered = self.window(a, b).into_iter().any(|k| {
            store_width(&self.b.ops[k]).is_some()
                || matches!(
                    self.b.ops[k],
                    Op::Call { .. } | Op::CallIndirect { .. } | Op::MemoryFill { .. } | Op::MemoryCopy { .. } | Op::MemoryInit { .. }
                )
        });
        (!clobbered).then_some(a)
    }

    fn count_kept(&self, x: &T, src: Option<Src>, from: usize, count_at: usize, acc: usize) -> Result<(), String> {
        if !self.dominates(from, acc) {
            return Err("the block's first read does not dominate the access".into());
        }
        let counted: HashSet<usize> = self.window(count_at, acc).into_iter().collect();
        let held = self.held(x, count_at);
        for k in self.window(from, acc) {
            if self.ret_arm[k] {
                continue;
            }
            let ins = &self.b.ops[k];
            if let Some(src) = src {
                self.judged_write(k, src)?;
            }
            if !counted.contains(&k) {
                continue;
            }
            if self.hands_list(k, x) && !held {
                return Err(format!("instruction {k} ({ins:?}) is handed the list between the check and the access"));
            }
            if self.writes_count_word(k, x) {
                return Err(format!("instruction {k} writes the list's count between the check and the access"));
            }
        }
        Ok(())
    }

    fn judged_write(&self, k: usize, src: Src) -> Result<(), String> {
        if !self.writes(k, src) {
            return Ok(());
        }
        let val = self.arg(k, 0, FUEL);
        let judged = matches!(pl(&val), T::Call { site, .. } if self.judges.contains(site));
        let own = chain(self.strip(&val)).iter().any(|&(s1, _)| s1 == src);
        if !(judged && own) {
            let ins = &self.b.ops[k];
            return Err(format!("instruction {k} ({ins:?}) changes the list between the check and the access"));
        }
        Ok(())
    }

    fn hands_list(&self, k: usize, x: &T) -> bool {
        if !matches!(self.b.ops[k], Op::Call { .. } | Op::CallIndirect { .. }) || self.judges.contains(&k) {
            return false;
        }
        let n = self.b.args[k].len();
        (0..n).any(|j| self.mentions(&self.arg(k, j, FUEL), x))
    }

    fn writes_count_word(&self, k: usize, x: &T) -> bool {
        let (off, width) = match (store_width(&self.b.ops[k]), &self.b.ops[k]) {
            (Some((w, off)), _) => (off as i64, Some(i64::from(w))),
            (None, Op::MemoryFill { .. } | Op::MemoryCopy { .. } | Op::MemoryInit { .. }) => (0, None),
            _ => return false,
        };
        let addr = self.arg(k, 0, FUEL);
        let (base, start) = match op(&addr, "i32.add") {
            Some([b, c]) if cst(c).is_some() => (b, off + cst(c).unwrap_or(0)),
            _ => (&addr, off),
        };
        let word = LEN_OFF as i64;
        let reaches = start < word + 4 && width.is_none_or(|w| start + w > word);
        reaches && !matches!(pl(base), T::Op(..)) && self.mentions(base, x)
    }
}

fn affine(t: &T) -> (&T, i64) {
    match op(t, "i64.add") {
        Some([a, b]) => match cst(b) {
            Some(c) => (a, c),
            None => (t, 0),
        },
        _ => (t, 0),
    }
}
