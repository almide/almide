use super::*;

fn same_state(p: &Path, q: &Path) -> bool {
    p.born == q.born && p.holders == q.holders && p.first == q.first && p.aborted == q.aborted && p.exited == q.exited && p.ended == q.ended
}

fn joinable(ops: &str) -> bool {
    !ops.contains(['(', ')', '[', ']', 'u', 'x', 't'])
}

pub(super) fn join(survivors: Vec<Path>) -> Vec<Path> {
    let mut groups: Vec<Vec<Path>> = Vec::new();
    for r in survivors {
        match groups.iter_mut().find(|g| same_state(&g[0], &r)) {
            Some(g) => g.push(r),
            None => groups.push(vec![r]),
        }
    }
    groups.into_iter().flat_map(join_group).collect()
}

fn join_group(group: Vec<Path>) -> Vec<Path> {
    if group.len() < 2 {
        return group;
    }
    let mut hoisted: BTreeSet<String> = BTreeSet::new();
    let mut flats: BTreeSet<String> = BTreeSet::new();
    for r in &group {
        let (h, f) = hoist(&r.events);
        hoisted.extend(h);
        flats.insert(f);
    }
    let arms: Vec<&String> = flats.iter().collect();
    let item = match arms.as_slice() {
        [one] => (*one).clone(),
        [a, b] if joinable(a) && joinable(b) && net(a) == net(b) => format!("{{{a}|{b}}}"),
        _ => return group,
    };
    let head: String = hoisted.into_iter().collect();
    let mut joined = group.into_iter().next().unwrap_or_default();
    joined.events = format!("{head}{item}");
    vec![joined]
}

pub(super) fn merge(paths: Vec<Path>) -> Vec<Path> {
    let mut groups: Vec<Vec<Path>> = Vec::new();
    for p in paths {
        let mergeable = !p.ended && joinable(&p.events);
        match groups.iter_mut().find(|g| mergeable && !g[0].ended && joinable(&g[0].events) && same_state(&g[0], &p)) {
            Some(g) => g.push(p),
            None => groups.push(vec![p]),
        }
    }
    groups.into_iter().flat_map(merge_group).collect()
}

fn merge_group(group: Vec<Path>) -> Vec<Path> {
    let mut out: Vec<Path> = Vec::new();
    'paths: for p in group {
        for q in out.iter_mut() {
            if let Some(events) = merge2(&q.events, &p.events) {
                q.events = events;
                continue 'paths;
            }
        }
        out.push(p);
    }
    out
}

fn merge2(a: &str, b: &str) -> Option<String> {
    if a == b {
        return Some(a.to_string());
    }
    if net(a) != net(b) {
        return None;
    }
    let (ia, ib) = (items(a), items(b));
    let k = ia.iter().zip(&ib).take_while(|(x, y)| x == y).count();
    let common: String = ia[..k].concat();
    let (u, v) = (ia[k..].concat(), ib[k..].concat());
    let (lo, hi) = if u <= v { (u, v) } else { (v, u) };
    Some(format!("{common}{{{lo}|{hi}}}"))
}

pub(super) fn markers_flat(line: &str) -> bool {
    items(line).into_iter().all(|it| !(it.starts_with('{') && it.contains(['x', 't'])) || it[1..].find('{').is_none())
}
