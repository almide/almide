use std::collections::HashMap;

type Event = (char, Option<u32>);

type Window = (usize, usize);

pub(super) struct Events {
    pub(super) evs: Vec<Event>,
    pub(super) evwin: Vec<Option<Window>>,
    pub(super) evdepth: Vec<usize>,
    pub(super) evpath: Vec<Vec<(usize, usize)>>,
    pub(super) site_at: HashMap<usize, (usize, usize)>,
    pub(super) arm_op: HashMap<(usize, usize), usize>,
    pub(super) unlocated_arms: usize,
}

fn anchor(t: &str) -> Option<(usize, usize)> {
    t.get(2..)?.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))
}

fn event(t: &str) -> (Event, Option<Window>) {
    let mut c = t.chars();
    let kind = c.next().unwrap_or('?');
    let rest: String = c.collect();
    let (local, win) = match rest.split_once('@') {
        Some((l, w)) => (l, w.split_once('-').and_then(|(a, b)| Some((a.parse().ok()?, b.parse().ok()?)))),
        None => (rest.as_str(), None),
    };
    ((kind, local.parse().ok()), win)
}

pub(super) fn parse(events: &str) -> Events {
    let (mut evdepth, mut evpath) = (Vec::new(), Vec::new());
    let mut open_sites: Vec<(usize, usize)> = Vec::new();
    let mut next_site = 0usize;
    let mut site_at: HashMap<usize, (usize, usize)> = HashMap::new();
    let mut tokens: Vec<&str> = Vec::new();
    let mut arm_op: HashMap<(usize, usize), usize> = HashMap::new();
    let mut unlocated_arms = 0;
    for t in events.split_whitespace() {
        match t {
            t if t.starts_with('(') => {
                next_site += 1;
                open_sites.push((next_site, 0));
                if let Some(at) = anchor(t) {
                    site_at.insert(next_site, at);
                }
            }
            t if t.starts_with('|') => {
                let Some(s) = open_sites.last_mut() else { continue };
                s.1 += 1;
                if anchor(t) != site_at.get(&s.0).copied() {
                    site_at.remove(&s.0);
                }
            }
            ")" => {
                open_sites.pop();
            }
            t if t.starts_with('^') => {
                if let (Some(&s), Some((x, _))) = (open_sites.last(), anchor(t)) {
                    arm_op.insert(s, x);
                } else {
                    unlocated_arms += 1;
                }
            }
            _ => {
                evdepth.push(open_sites.len());
                evpath.push(open_sites.clone());
                tokens.push(t);
            }
        }
    }
    let (evs, evwin) = tokens.into_iter().map(event).unzip();
    Events { evs, evwin, evdepth, evpath, site_at, arm_op, unlocated_arms }
}
