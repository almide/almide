use std::collections::{BTreeMap, BTreeSet};

use super::lines::{flat_exits, flat_runs, hoist, items, net, record};

#[path = "witness_carry.rs"]
mod carry;
use carry::carry;

#[path = "witness_paths_skip.rs"]
mod skip;

#[path = "witness_paths_line.rs"]
mod line_form;

#[path = "witness_paths_join.rs"]
mod join;
use line_form::{flat_item, line};
use skip::{Index, LoopRef, SeqIndex};

pub(crate) const FRAME_HELD: u32 = u32::MAX;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Ev {
    Birth(u32),
    Op(u32, char),
    Bind { local: u32, obj: u32, owner: bool },
    Alias { local: u32, src: u32, owner: bool },
    LOp(u32, char),
    DecOld(u32),
    Open,
    Arm,
    Close,
    LoopOpen,
    LoopClose,
    Jump,
    Exit,
    Abort,
    Carry { local: u32, depth: u32 },
}

#[derive(Default)]
struct Site {
    logged: bool,
    started: bool,
    arms: u32,
    exited: u32,
    cur_exited: bool,
}

#[derive(Default)]
pub(crate) struct Branches {
    stack: Vec<Site>,
    frame_dead: bool,
}

impl Branches {
    pub(crate) fn dead(&self) -> bool {
        self.frame_dead || self.stack.iter().any(|s| s.cur_exited)
    }

    fn push(&mut self, log: &mut Vec<Ev>, ev: Ev) {
        let logged = !self.dead();
        if logged {
            log.push(ev);
        }
        self.stack.push(Site { logged, ..Site::default() });
    }

    pub(crate) fn open(&mut self, log: &mut Vec<Ev>) {
        self.open_at(log, None);
    }

    pub(crate) fn open_at(&mut self, log: &mut Vec<Ev>, anchor: Option<u64>) {
        if !self.dead() {
            crate::witness::rc::mark_at('(', anchor);
        }
        self.push(log, Ev::Open);
    }

    pub(crate) fn arm(&mut self, log: &mut Vec<Ev>) {
        self.arm_at(log, None);
    }

    pub(crate) fn arm_at(&mut self, log: &mut Vec<Ev>, anchor: Option<u64>) {
        let Some(s) = self.stack.last_mut() else { return };
        if s.started {
            s.exited += u32::from(s.cur_exited);
            s.cur_exited = false;
            s.arms += 1;
            if s.logged {
                log.push(Ev::Arm);
                crate::witness::rc::mark_at('|', anchor);
            }
        } else {
            s.started = true;
            s.arms = 1;
        }
    }

    pub(crate) fn anchor(&mut self, anchor: u64) {
        if self.stack.last().is_some_and(|s| s.logged) {
            crate::witness::rc::mark_at('^', Some(anchor));
        }
    }

    pub(crate) fn close(&mut self, log: &mut Vec<Ev>) {
        let Some(mut s) = self.stack.pop() else { return };
        s.exited += u32::from(s.cur_exited);
        if s.logged {
            log.push(Ev::Close);
            crate::witness::rc::mark(')');
        }
        if s.started && s.exited == s.arms {
            self.left();
        }
    }

    pub(crate) fn loop_open(&mut self, log: &mut Vec<Ev>) {
        self.push(log, Ev::LoopOpen);
    }

    pub(crate) fn loop_close(&mut self, log: &mut Vec<Ev>) {
        let Some(s) = self.stack.pop() else { return };
        if s.logged {
            log.push(Ev::LoopClose);
        }
    }

    pub(crate) fn jump(&mut self, log: &mut Vec<Ev>) {
        if !self.dead() {
            log.push(Ev::Jump);
        }
        self.left();
    }

    pub(crate) fn abort(&mut self, log: &mut Vec<Ev>) {
        if !self.dead() {
            log.push(Ev::Abort);
        }
        self.left();
    }

    pub(crate) fn exit(&mut self, log: &mut Vec<Ev>) {
        if !self.dead() {
            log.push(Ev::Exit);
        }
        self.left();
    }

    fn left(&mut self) {
        match self.stack.last_mut() {
            Some(s) => s.cur_exited = true,
            None => self.frame_dead = true,
        }
    }

    pub(crate) fn settled(&self) -> bool {
        self.stack.is_empty()
    }
}

#[derive(Clone, Debug)]
enum Node {
    Ev(Ev),
    Branch(Vec<Vec<Node>>),
    Loop(Vec<Node>, Vec<u32>),
}

fn parse(log: &[Ev]) -> Option<Vec<Node>> {
    let mut pos = 0;
    let seq = parse_seq(log, &mut pos)?;
    (pos == log.len()).then_some(seq)
}

fn parse_seq(log: &[Ev], pos: &mut usize) -> Option<Vec<Node>> {
    let mut seq = Vec::new();
    while let Some(ev) = log.get(*pos) {
        match ev {
            Ev::Arm | Ev::Close | Ev::LoopClose => return Some(seq),
            Ev::Open => {
                *pos += 1;
                let mut arms = vec![parse_seq(log, pos)?];
                loop {
                    match log.get(*pos)? {
                        Ev::Arm => {
                            *pos += 1;
                            arms.push(parse_seq(log, pos)?);
                        }
                        Ev::Close => break,
                        _ => return None,
                    }
                }
                seq.push(Node::Branch(arms));
            }
            Ev::LoopOpen => {
                *pos += 1;
                let body = parse_seq(log, pos)?;
                if log.get(*pos)? != &Ev::LoopClose {
                    return None;
                }
                seq.push(Node::Loop(body, Vec::new()));
            }
            other => seq.push(Node::Ev(other.clone())),
        }
        *pos += 1;
    }
    Some(seq)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Holder {
    owner: bool,
    fresh: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
struct Path {
    events: String,
    born: bool,
    holders: BTreeMap<u32, Holder>,
    ended: bool,
    aborted: bool,
    first: Option<char>,
    exited: bool,
}

const PATH_CAP: usize = 64;

static STEPS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

fn bump() {
    STEPS.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
}

pub(crate) fn steps() -> u64 {
    STEPS.load(std::sync::atomic::Ordering::Relaxed)
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope<'t> {
    Frame(&'t [u32]),
    Iteration { carried: &'t [u32], held: &'t [u32], lifted: bool },
}

impl<'t> Scope<'t> {
    fn held(&self) -> &'t [u32] {
        match *self {
            Scope::Frame(held) | Scope::Iteration { held, .. } => held,
        }
    }

    fn lifted(&self) -> bool {
        matches!(self, Scope::Iteration { lifted: true, .. })
    }
}

type LoopEntries<'t> = Vec<(&'t [Node], &'t [u32], Option<Path>)>;

fn queue<'t>(loops: &mut LoopEntries<'t>, body: &'t [Node], carried: &'t [u32], entry: Option<Path>) {
    let state = |p: &Path| (p.born, p.holders.iter().map(|(&l, h)| (l, h.owner)).collect::<Vec<_>>());
    let key = entry.as_ref().map(state);
    let same = |(b, c, e): &(&'t [Node], &'t [u32], Option<Path>)| {
        std::ptr::eq(*b, body) && std::ptr::eq(*c, carried) && e.as_ref().map(state) == key
    };
    if !loops.iter().any(same) {
        loops.push((body, carried, entry));
    }
}

fn step(ev: &Ev, o: u32, p: &mut Path) {
    match ev {
        Ev::Birth(b) if *b == o => p.born = true,
        Ev::Op(b, c) if *b == o && p.born => record(&mut p.events, &mut p.first, *c),
        Ev::Bind { local, obj, owner } => {
            if *obj == o {
                p.holders.insert(*local, Holder { owner: *owner, fresh: true });
            } else {
                p.holders.remove(local);
            }
        }
        Ev::Alias { local, src, owner } => {
            if p.holders.contains_key(src) {
                p.holders.insert(*local, Holder { owner: *owner, fresh: true });
            } else {
                p.holders.remove(local);
            }
        }
        Ev::LOp(l, c) if p.holders.contains_key(l) => record(&mut p.events, &mut p.first, *c),
        Ev::DecOld(l) => {
            if p.holders.get(l).is_some_and(|h| h.owner && h.fresh) {
                record(&mut p.events, &mut p.first, 'd');
            }
            p.holders.remove(l);
        }
        Ev::Exit => p.ended = true,
        Ev::Abort => {
            p.ended = true;
            p.aborted = true;
        }
        _ => {}
    }
}

fn end_iteration(p: &mut Path, carried: &[u32]) {
    for (l, h) in &p.holders {
        if h.owner && h.fresh {
            p.events.push(if carried.contains(l) { 'm' } else { 'd' });
        }
    }
    p.ended = true;
}

fn hand_back(p: &mut Path, held: &[u32]) {
    for (l, h) in &p.holders {
        if h.owner && held.contains(l) {
            p.events.push('m');
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Exits {
    Paths,
    Fold,
    Join,
}

#[derive(Clone, Copy)]
struct At<'t> {
    o: u32,
    scope: Scope<'t>,
    exits: Exits,
}

struct Cx<'t, 'l> {
    loops: LoopEntries<'t>,
    ix: &'l Index<'t>,
}

fn walk<'t>(seq: &'t [Node], at: At<'t>, paths: Vec<Path>, cx: &mut Cx<'t, '_>) -> Result<Vec<Path>, String> {
    let mut paths = paths;
    let ix = cx.ix;
    let Some(si) = ix.get(seq) else { return Ok(paths) };
    let mut from = 0;
    while let Some(i) = next_touch(si, seq.len(), from, at.o, &paths, &mut cx.loops) {
        from = i + 1;
        let mut next = Vec::with_capacity(paths.len());
        for p in paths {
            step_node(&seq[i], at, p, cx, &mut next)?;
        }
        next.sort();
        next.dedup();
        if at.exits == Exits::Join {
            next = join::merge(next);
        }
        if next.len() > PATH_CAP {
            return Err("branch-paths:cap".into());
        }
        paths = next;
    }
    Ok(paths)
}

fn next_touch<'t>(si: &SeqIndex<'t>, len: usize, from: usize, o: u32, paths: &[Path], loops: &mut LoopEntries<'t>) -> Option<usize> {
    let live = paths.iter().filter(|p| !p.ended).count();
    if live == 0 {
        return None;
    }
    let held: BTreeSet<u32> = paths.iter().filter(|p| !p.ended).flat_map(|p| p.holders.keys().copied()).collect();
    let at = si.next(from, o, &held);
    let refs: Vec<LoopRef<'t>> = si.loops_between(from, at.unwrap_or(len)).copied().collect();
    for _ in 0..live {
        for &(body, carried) in &refs {
            bump();
            queue(loops, body, carried, None);
        }
    }
    at
}

fn step_node<'t>(node: &'t Node, at: At<'t>, mut p: Path, cx: &mut Cx<'t, '_>, next: &mut Vec<Path>) -> Result<(), String> {
    if p.ended {
        next.push(p);
        return Ok(());
    }
    bump();
    match node {
        Node::Ev(Ev::Jump) => match at.scope {
            Scope::Iteration { carried, .. } => end_iteration(&mut p, carried),
            Scope::Frame(_) => return Err("loop-jump-outside-loop".into()),
        },
        Node::Ev(Ev::Exit) => {
            hand_back(&mut p, at.scope.held());
            step(&Ev::Exit, at.o, &mut p);
            p.exited = matches!(at.scope, Scope::Iteration { .. });
        }
        Node::Ev(ev) => step(ev, at.o, &mut p),
        Node::Branch(arms) if at.exits != Exits::Paths => {
            next.extend(fold_branch(arms, at, p, cx)?);
            return Ok(());
        }
        Node::Branch(arms) => {
            for arm in arms {
                next.extend(walk(arm, at, vec![p.clone()], cx)?);
            }
            return Ok(());
        }
        Node::Loop(body, carried) => enter_loop(body, carried, at, &mut p, cx, next)?,
    }
    next.push(p);
    Ok(())
}

fn enter_loop<'t>(
    body: &'t [Node],
    carried: &'t [u32],
    at: At<'t>,
    p: &mut Path,
    cx: &mut Cx<'t, '_>,
    next: &mut Vec<Path>,
) -> Result<(), String> {
    bump();
    queue(&mut cx.loops, body, carried, Some(p.clone()));
    if !p.born || at.scope.lifted() || !has_exit(body) {
        return Ok(());
    }
    let out = loop_exits(body, carried, at, p, cx.ix)?;
    match at.exits {
        Exits::Paths => next.extend(out.into_iter().map(|r| Path { events: format!("{}{}", p.events, r.events), ..r })),
        Exits::Fold | Exits::Join => {
            let items: BTreeSet<String> = out.iter().map(|r| format!("{{{}x|}}", r.events)).collect();
            p.events.extend(items);
        }
    }
    Ok(())
}

fn has_exit(body: &[Node]) -> bool {
    body.iter().any(|n| match n {
        Node::Ev(e) => *e == Ev::Exit,
        Node::Branch(arms) => arms.iter().any(|a| has_exit(a)),
        Node::Loop(b, _) => has_exit(b),
    })
}

fn loop_exits<'t>(body: &'t [Node], carried: &'t [u32], at: At<'t>, p: &Path, ix: &Index<'t>) -> Result<Vec<Path>, String> {
    let start = Path {
        events: String::new(),
        holders: p.holders.iter().map(|(&l, h)| (l, Holder { fresh: false, ..*h })).collect(),
        ended: false,
        aborted: false,
        exited: false,
        ..p.clone()
    };
    let scope = Scope::Iteration { carried, held: at.scope.held(), lifted: false };
    let mut scratch = Cx { loops: Vec::new(), ix };
    let iteration = At { o: at.o, scope, exits: Exits::Paths };
    Ok(walk(body, iteration, vec![start], &mut scratch)?.into_iter().filter(|r| r.exited).collect())
}

fn fold_branch<'t>(arms: &'t [Vec<Node>], at: At<'t>, p: Path, cx: &mut Cx<'t, '_>) -> Result<Vec<Path>, String> {
    let mut exited: BTreeSet<(String, bool)> = BTreeSet::new();
    let mut ended: Vec<Path> = Vec::new();
    let mut survivors: Vec<Path> = Vec::new();
    for arm in arms {
        let start = Path { events: String::new(), ..p.clone() };
        for r in walk(arm, at, vec![start], cx)? {
            if !r.ended {
                survivors.push(r);
                continue;
            }
            if !(r.exited && at.scope.lifted()) && (r.born || !r.events.is_empty()) {
                for (flat, aborted) in flat_exits(&r.events, r.aborted) {
                    if flat.contains('{') {
                        return Err("branch-paths:join-in-exit".into());
                    }
                    exited.insert((flat, aborted));
                }
            }
            ended.push(r);
        }
    }
    if at.exits == Exits::Join {
        survivors = join::join(survivors);
    }
    if survivors.is_empty() {
        return Ok(ended.into_iter().map(|r| Path { events: format!("{}{}", p.events, r.events), ..r }).collect());
    }
    let items: String = exited
        .iter()
        .map(|(e, aborted)| format!("{{{e}{}|}}", if *aborted { 't' } else { 'x' }))
        .collect();
    Ok(survivors
        .into_iter()
        .map(|r| Path { events: format!("{}{items}{}", p.events, r.events), ..r })
        .collect())
}

fn render_object<'t>(tree: &'t [Node], o: u32, exits: Exits, held: &'t [u32], out: &mut String, ix: &Index<'t>) -> Result<(), String> {
    let mut cx = Cx { loops: Vec::new(), ix };
    let mut frame = walk(tree, At { o, scope: Scope::Frame(held), exits }, vec![Path::default()], &mut cx)?;
    frame.iter_mut().filter(|p| !p.ended).for_each(|p| hand_back(p, held));
    out.push_str(&line(&frame, exits)?);
    out.push('\n');
    let mut k = 0;
    let mut by_loop: Vec<(&[Node], Vec<Path>)> = Vec::new();
    while k < cx.loops.len() {
        let (body, carried, entry) = cx.loops[k].clone();
        k += 1;
        let Some(entry) = entry else {
            if let Some(si) = ix.get(body) {
                for &(b, c) in si.loops_between(0, body.len()) {
                    bump();
                    queue(&mut cx.loops, b, c, None);
                }
            }
            let untouched = Path { ended: true, ..Path::default() };
            match by_loop.iter_mut().find(|(b, _)| std::ptr::eq(*b, body)) {
                Some((_, ps)) => ps.push(untouched),
                None => by_loop.push((body, vec![untouched])),
            }
            if cx.loops.len() > PATH_CAP {
                return Err("branch-paths:cap".into());
            }
            continue;
        };
        let start = Path {
            events: String::new(),
            born: entry.born,
            holders: entry.holders.iter().map(|(&l, h)| (l, Holder { fresh: false, ..*h })).collect(),
            ended: false,
            aborted: false,
            first: None,
            exited: false,
        };
        let lifted = entry.born;
        let scope = Scope::Iteration { carried, held, lifted };
        let mut iter = walk(body, At { o, scope, exits }, vec![start], &mut cx)?;
        iter.retain(|p| !(lifted && p.exited));
        iter.iter_mut().filter(|p| !p.ended).for_each(|p| end_iteration(p, carried));
        match by_loop.iter_mut().find(|(b, _)| std::ptr::eq(*b, body)) {
            Some((_, ps)) => ps.extend(iter),
            None => by_loop.push((body, iter)),
        }
        if cx.loops.len() > PATH_CAP {
            return Err("branch-paths:cap".into());
        }
    }
    for (_, iter) in by_loop {
        if iter.iter().any(|p| !p.events.is_empty()) {
            out.push_str(&line(&iter, exits)?);
            out.push('\n');
        }
    }
    Ok(())
}

pub(crate) fn render(log: &[Ev], objects: u32) -> Result<String, String> {
    let Some(mut tree) = parse(log) else {
        return Err("branch-log:unbalanced".into());
    };
    let mut objects = objects;
    carry(&mut tree, 0, &mut objects);
    let held = carry::frame_carry(&mut tree, &mut objects);
    let ix = Index::new(&tree);
    let mut s = String::new();
    for o in 0..objects {
        let mut line = String::new();
        if let Err(e) = render_object(&tree, o, Exits::Paths, &held, &mut line, &ix) {
            if !e.starts_with("branch-paths") {
                return Err(e);
            }
            line.clear();
            if let Err(e) = render_object(&tree, o, Exits::Fold, &held, &mut line, &ix) {
                if !e.starts_with("branch-paths") {
                    return Err(e);
                }
                line.clear();
                render_object(&tree, o, Exits::Join, &held, &mut line, &ix)?;
            }
        }
        s.push_str(&line);
    }
    Ok(s)
}

#[cfg(test)]
#[path = "witness_paths_tests.rs"]
mod tests;
