use super::{is_move, Frame, RcReport, EXPLAIN};
use crate::operands::{pl, T, FUEL};

const SELECT_DEPTH: u32 = 8;

struct Matching {
    order: Vec<usize>,
    by_pref: Vec<usize>,
    move_fits: Vec<bool>,
    owner: Vec<Option<usize>>,
}

impl Frame<'_, '_> {
    pub(super) fn verdict(&self, rep: &mut RcReport) -> Result<(), String> {
        let mut m = self.preference();
        self.match_events(&mut m);
        self.absorb(&mut m);
        let shared = self.loop_backs(&mut m.owner);
        let mut got = vec![false; self.ev.evs.len()];
        for o in m.owner.iter().flatten() {
            got[*o] = true;
        }
        for e in shared {
            got[e] = true;
        }
        let mut co: Vec<Vec<usize>> = vec![Vec::new(); self.nc];
        self.share(&mut m.owner, &m.by_pref, &mut got, &mut co);
        self.pair_arms(&mut m.owner, &mut got, &mut co);
        self.report(&m.owner, &got, rep)
    }

    fn fallback(&self, i: usize) -> bool {
        i >= self.live
    }

    fn preference(&self) -> Matching {
        let (evs, nc) = (&self.ev.evs, self.nc);
        let order: Vec<usize> = (0..evs.len())
            .filter(|&e| evs[e].0 == 'o')
            .chain((0..evs.len()).filter(|&e| evs[e].0 != 'o' && evs[e].0 != 'D' && !is_move(evs[e].0)))
            .chain((0..evs.len()).filter(|&e| is_move(evs[e].0)))
            .collect();
        let move_fits: Vec<bool> = (0..nc).map(|i| (0..evs.len()).any(|e| is_move(evs[e].0) && self.fits(e, i))).collect();
        let mut by_pref: Vec<usize> = (0..nc).collect();
        by_pref.sort_by_key(|&i| (i >= self.live, move_fits[i], self.fallback(i), self.in_window(self.calls[i].0), self.calls[i].0));
        by_pref.extend(nc..nc + self.takers.len());
        let owner = vec![None; nc + self.takers.len()];
        Matching { order, by_pref, move_fits, owner }
    }

    fn match_events(&self, m: &mut Matching) {
        let (evs, nc) = (&self.ev.evs, self.nc);
        let fits = |e: usize, i: usize| self.fits(e, i);
        let calls_only: Vec<usize> = m.by_pref.iter().copied().filter(|&i| i < nc).collect();
        for &e in &m.order {
            let mut seen = vec![false; m.owner.len()];
            augment(e, &calls_only, &fits, &mut seen, &mut m.owner);
        }
        for &e in &m.order {
            if m.owner.contains(&Some(e)) || is_move(evs[e].0) {
                continue;
            }
            let mut seen = vec![false; m.owner.len()];
            augment(e, &m.by_pref, &fits, &mut seen, &mut m.owner);
        }
        let fallback_call = |i: usize| i >= nc || self.fallback(i);
        for c in 0..nc {
            if m.owner[c].is_none() && !self.fallback(c) {
                let mut seen = vec![false; evs.len()];
                rehome(c, evs.len(), &fits, &fallback_call, &mut seen, &mut m.owner);
            }
        }
    }

    fn absorb(&self, m: &mut Matching) {
        let (evs, nc) = (&self.ev.evs, self.nc);
        let fits = |e: usize, i: usize| self.fits(e, i);
        let (move_fits, by_pref, owner) = (&m.move_fits, &m.by_pref, &mut m.owner);
        let or_move = |i: usize| i >= nc || self.fallback(i) || move_fits[i];
        for round in 0..2 {
            self.absorb_moves(owner, by_pref);
            self.absorb_once(owner, by_pref);
            if round == 1 {
                break;
            }
            for c in 0..nc {
                if owner[c].is_none() && !self.fallback(c) {
                    let mut seen = vec![false; evs.len()];
                    rehome(c, evs.len(), &fits, &or_move, &mut seen, owner);
                }
            }
        }
        while self.regroup_moves(owner) {
            self.absorb_moves(owner, by_pref);
        }
    }

    fn regroup_moves(&self, owner: &mut Vec<Option<usize>>) -> bool {
        let moves: Vec<usize> = (0..self.ev.evs.len()).filter(|&e| is_move(self.ev.evs[e].0)).collect();
        for c in (0..self.nc).filter(|&c| owner[c].is_none() && !self.fallback(c)) {
            for &e in moves.iter().filter(|&&e| self.fits(e, c)) {
                let mut plan = owner.clone();
                plan[c] = Some(e);
                let freed = (0..owner.len()).filter(|&i| owner[i] == Some(e)).all(|i| {
                    let joins = |&o: &usize| {
                        o != e && self.fits(o, i) && (0..self.nc).filter(|&h| plan[h] == Some(o)).all(|h| self.fl.exclusive(self.calls[h].0, self.calls[i].0))
                    };
                    plan[i] = moves.iter().copied().find(joins);
                    plan[i].is_some()
                });
                if freed {
                    *owner = plan;
                    return true;
                }
            }
        }
        false
    }

    fn loop_backs(&self, owner: &mut [Option<usize>]) -> Vec<usize> {
        let evs = &self.ev.evs;
        let exclusive = |a: usize, b: usize| {
            self.ev.evpath[a].iter().any(|(s, x)| self.ev.evpath[b].iter().any(|(t, y)| s == t && x != y))
        };
        let mut groups: Vec<(usize, Vec<usize>)> = Vec::new();
        let mut shared = Vec::new();
        for (e, &(kind, local)) in evs.iter().enumerate() {
            let ('D', Some(l)) = (kind, local) else { continue };
            if let Some(g) = groups
                .iter_mut()
                .find(|(i, members)| evs[members[0]].1 == Some(l) && owner[*i] == Some(members[0]) && members.iter().all(|&m| exclusive(m, e)))
            {
                g.1.push(e);
                shared.push(e);
                continue;
            }
            let rebind_held = |i: usize| {
                matches!(self.calls[i].1, 'd' | 'j')
                    && super::through(&self.calls[i].2, l)
                    && owner[i].is_some_and(|o| evs[o] == ('o', Some(l)))
            };
            if let Some(i) = (0..self.live).find(|&i| rebind_held(i)) {
                owner[i] = Some(e);
                groups.push((i, vec![e]));
            }
        }
        shared
    }

    fn absorb_moves(&self, owner: &mut [Option<usize>], by_pref: &[usize]) {
        let (evs, nc) = (&self.ev.evs, self.nc);
        for e in (0..evs.len()).filter(|&e| is_move(evs[e].0)) {
            let mut held: Vec<usize> = (0..nc).filter(|&i| owner[i] == Some(e)).collect();
            for &i in by_pref.iter().filter(|&&i| i < nc) {
                if owner[i].is_none() && self.fits(e, i) && held.iter().all(|&h| self.fl.exclusive(self.calls[h].0, self.calls[i].0)) {
                    owner[i] = Some(e);
                    held.push(i);
                }
            }
        }
    }

    fn absorb_once(&self, owner: &mut [Option<usize>], by_pref: &[usize]) {
        let (evs, nc, calls) = (&self.ev.evs, self.nc, &self.calls);
        for e in (0..evs.len()).filter(|&e| matches!(evs[e].0, 'a' | 'd') && self.ev.evdepth[e] == 0) {
            let mut held: Vec<usize> = (0..nc).filter(|&i| owner[i] == Some(e)).collect();
            let Some(&first) = held.first() else { continue };
            for &i in by_pref.iter().filter(|&&i| i < nc) {
                if owner[i].is_none()
                    && calls[i].1 == calls[first].1
                    && !calls[i].2.is_empty()
                    && calls[i].2 == calls[first].2
                    && held.iter().all(|&h| self.fl.exclusive(calls[h].0, calls[i].0))
                {
                    owner[i] = Some(e);
                    held.push(i);
                }
            }
        }
    }

    fn exclusive_events(&self, x: usize, y: usize) -> bool {
        for (p, q) in self.ev.evpath[x].iter().zip(self.ev.evpath[y].iter()) {
            if p.0 != q.0 {
                return false;
            }
            if p.1 != q.1 {
                return true;
            }
        }
        false
    }

    fn share(&self, owner: &mut [Option<usize>], by_pref: &[usize], got: &mut [bool], co: &mut [Vec<usize>]) {
        let (evs, nc) = (&self.ev.evs, self.nc);
        let fits = |e: usize, i: usize| self.fits(e, i);
        let twin = |x: usize, y: usize| self.exclusive_events(x, y);
        let movable = |e: usize| matches!(evs[e].0, 'a' | 'd' | 'o');
        let prefs: Vec<usize> = by_pref.iter().copied().filter(|&c| c < nc).collect();
        for (e, g) in got.iter_mut().enumerate() {
            if *g || !movable(e) {
                continue;
            }
            let mut seen = vec![false; nc];
            if share_path(e, &prefs, (&fits, &twin, &movable), &mut seen, owner, co) {
                *g = true;
            }
        }
    }

    fn pair_arms(&self, owner: &mut [Option<usize>], got: &mut [bool], co: &mut [Vec<usize>]) {
        for c in 0..self.live {
            if !co[c].is_empty() || !matches!(self.calls[c].1, 'a' | 'd') {
                continue;
            }
            if let Some(e) = owner[c] {
                if self.ev.evs[e].1.is_some() || self.arm_pair(c, got).is_none() {
                    continue;
                }
                let Some(free) = (0..self.live).find(|&x| x != c && owner[x].is_none() && co[x].is_empty() && self.fits(e, x)) else { continue };
                owner[free] = Some(e);
                owner[c] = None;
            }
            let Some(leaves) = self.arm_pair(c, got).or_else(|| self.free_leaves(c, owner, got, co)) else { continue };
            let Some((&e0, rest)) = leaves.split_first() else { continue };
            owner[c] = Some(e0);
            co[c].extend_from_slice(rest);
            for &e in &leaves {
                got[e] = true;
            }
        }
    }

    fn free_leaves(&self, c: usize, owner: &mut [Option<usize>], got: &mut [bool], co: &[Vec<usize>]) -> Option<Vec<usize>> {
        let leaves = self.arm_pair(c, &vec![false; got.len()])?;
        let mut plan: Vec<(usize, usize, usize)> = Vec::new();
        for &x in leaves.iter().filter(|&&x| got[x]) {
            let held: Vec<usize> = (0..owner.len()).filter(|&k| owner[k] == Some(x)).collect();
            let [k] = held.as_slice() else { return None };
            if *k >= self.nc || !co[*k].is_empty() || co.iter().any(|v| v.contains(&x)) {
                return None;
            }
            let e = (0..got.len()).find(|&e| !got[e] && !leaves.contains(&e) && !plan.iter().any(|p| p.2 == e) && self.fits(e, *k))?;
            plan.push((x, *k, e));
        }
        for (x, k, e) in plan {
            owner[k] = Some(e);
            got[e] = true;
            got[x] = false;
        }
        self.arm_pair(c, got)
    }

    fn arm_pair(&self, c: usize, got: &[bool]) -> Option<Vec<usize>> {
        let arg = self.fl.arg(self.calls[c].0, 0, FUEL);
        let T::Opaque(p) = pl(&arg) else { return None };
        self.select_leaves(*p, &[], self.calls[c].1, got, SELECT_DEPTH)
    }

    fn select_leaves(&self, end: usize, outer: &[(usize, usize)], kind: char, got: &[bool], depth: u32) -> Option<Vec<usize>> {
        let depth = depth.checked_sub(1)?;
        let evs = &self.ev.evs;
        let (s, e, vals) = self.fl.if_arms(end, FUEL)?;
        let mut sites: Vec<usize> = self.ev.site_at.iter().filter(|(_, &at)| at == (s, e)).map(|(&k, _)| k).collect();
        sites.sort_unstable();
        sites.iter().find_map(|&site| {
            let mut leaves: Vec<usize> = Vec::new();
            for (arm, val) in vals.iter().enumerate() {
                let path: Vec<(usize, usize)> = outer.iter().copied().chain([(site, arm)]).collect();
                let names = self.names_of(val);
                if !names.is_empty() {
                    let x = (0..evs.len()).find(|&x| {
                        !got[x]
                            && !leaves.contains(&x)
                            && evs[x].0 == kind
                            && self.ev.evpath[x].ends_with(&path)
                            && evs[x].1.is_some_and(|l| names.contains(&l))
                    })?;
                    leaves.push(x);
                } else {
                    let T::Opaque(q) = pl(val) else { return None };
                    let inner = self.select_leaves(*q, &path, kind, got, depth)?;
                    if inner.iter().any(|x| leaves.contains(x)) {
                        return None;
                    }
                    leaves.extend(inner);
                }
            }
            Some(leaves)
        })
    }

    fn report(&self, owner: &[Option<usize>], got: &[bool], rep: &mut RcReport) -> Result<(), String> {
        let (evs, nc, live, calls) = (&self.ev.evs, self.nc, self.live, &self.calls);
        rep.signed += owner[nc..].iter().filter(|o| o.is_some()).count();
        let mut unmatched: Vec<String> = Vec::new();
        for (e, &(kind, local)) in evs.iter().enumerate() {
            if got[e] {
                continue;
            }
            match (kind, local) {
                ('o', _) => rep.rebind_unmatched += 1,
                (c, _) if is_move(c) || matches!(c, 'k' | 'u') => {}
                ('w', None) if self.reclaim_holds(e) => {}
                (k @ ('a' | 'd'), Some(l)) if (0..self.takers.len()).any(|t| self.holds(l, t)) => {
                    unmatched.push(format!("{k}{l} (no callee in its window declares that it consumes it)"))
                }
                (k, Some(l)) => unmatched.push(format!("{k}{l}")),
                (k, None) => unmatched.push(format!("{k}-")),
            }
        }
        rep.judges_unmatched += (0..live).filter(|&i| owner[i].is_none() && calls[i].1 == 'j').count();
        let extra: Vec<String> = (0..live)
            .filter(|&i| owner[i].is_none() && calls[i].1 != 'j')
            .map(|i| format!("{}@{} on {:?}", calls[i].1, calls[i].0, calls[i].2))
            .collect();
        if unmatched.is_empty() && extra.is_empty() {
            return Ok(());
        }
        let mut msg = format!(
            "rc: function {}: recorded events with no call [{}]; calls with no recorded event [{}]",
            self.pos,
            unmatched.join(" "),
            extra.join(", ")
        );
        if EXPLAIN.load(std::sync::atomic::Ordering::Relaxed) {
            self.explain(owner, &mut msg);
        }
        Err(msg)
    }

    fn explain(&self, owner: &[Option<usize>], msg: &mut String) {
        let (evs, calls) = (&self.ev.evs, &self.calls);
        let ev_txt = |e: usize| format!("{}{}", evs[e].0, evs[e].1.map_or("-".to_string(), |l| l.to_string()));
        for i in 0..self.nc {
            let by = match owner[i] {
                Some(e) => ev_txt(e),
                None => "LEFT".to_string(),
            };
            msg.push_str(&format!("\n  {}@{} {:?} <- {}", calls[i].1, calls[i].0, calls[i].2, by));
        }
    }
}

fn augment(
    e: usize,
    by_pref: &[usize],
    fits: &dyn Fn(usize, usize) -> bool,
    seen: &mut [bool],
    owner: &mut [Option<usize>],
) -> bool {
    for &i in by_pref {
        if seen[i] || !fits(e, i) {
            continue;
        }
        seen[i] = true;
        if owner[i].is_none_or(|o| augment(o, by_pref, fits, seen, owner)) {
            owner[i] = Some(e);
            return true;
        }
    }
    false
}

fn rehome(
    c: usize,
    n_events: usize,
    fits: &dyn Fn(usize, usize) -> bool,
    fallback: &dyn Fn(usize) -> bool,
    seen: &mut [bool],
    owner: &mut [Option<usize>],
) -> bool {
    for e in 0..n_events {
        if seen[e] || !fits(e, c) {
            continue;
        }
        seen[e] = true;
        match owner.iter().position(|&o| o == Some(e)) {
            None => {
                owner[c] = Some(e);
                return true;
            }
            Some(c2) if fallback(c2) || rehome(c2, n_events, fits, fallback, seen, owner) => {
                if owner[c2] == Some(e) {
                    owner[c2] = None;
                }
                owner[c] = Some(e);
                return true;
            }
            Some(_) => {}
        }
    }
    false
}

type Preds<'p> = (&'p dyn Fn(usize, usize) -> bool, &'p dyn Fn(usize, usize) -> bool, &'p dyn Fn(usize) -> bool);

fn share_path(
    e: usize,
    prefs: &[usize],
    (fits, twin, movable): Preds<'_>,
    seen: &mut [bool],
    owner: &mut [Option<usize>],
    co: &mut [Vec<usize>],
) -> bool {
    for &c in prefs {
        if seen[c] || !fits(e, c) {
            continue;
        }
        if owner[c].is_some_and(|o| twin(e, o)) && co[c].iter().all(|&o| twin(e, o)) {
            co[c].push(e);
            return true;
        }
        let Some(o) = owner[c] else { continue };
        if !co[c].is_empty() || !movable(o) || owner.iter().enumerate().any(|(x, h)| x != c && *h == Some(o)) {
            continue;
        }
        seen[c] = true;
        if share_path(o, prefs, (fits, twin, movable), seen, owner, co) {
            owner[c] = Some(e);
            return true;
        }
    }
    false
}
