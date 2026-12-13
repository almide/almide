use super::*;

fn graph_edges(m: &Module, b: &Body, attributed: &BTreeSet<usize>) -> BTreeSet<usize> {
    let n_imports = m.imports.len() as u32;
    let mut out: BTreeSet<usize> = b.funcs.iter().filter_map(|&f| f.checked_sub(n_imports)).map(|j| j as usize).collect();
    let ty_of = |t: u32| m.types.get(t as usize).cloned().flatten();
    for &t in &b.indirect {
        let want = ty_of(t);
        for &f in &m.elem_funcs {
            let Some(j) = f.checked_sub(n_imports) else { continue };
            if attributed.contains(&(j as usize)) {
                continue;
            }
            let ft = m.func_types.get(j as usize).and_then(|&ti| ty_of(ti));
            if ft.is_some() && ft == want {
                out.insert(j as usize);
            }
        }
    }
    out
}

pub(super) fn call_graph(m: &Module, ix: &DeclIndex<'_>, decls: &PassDecls, declared: &BTreeMap<usize, (String, Declared)>) -> Vec<BTreeSet<usize>> {
    let mut creates: Vec<BTreeSet<usize>> = vec![BTreeSet::new(); m.bodies.len()];
    let mut attributed: BTreeSet<usize> = BTreeSet::new();
    let mut handed_on: Vec<(usize, usize)> = Vec::new();
    for &(owner, closure) in &decls.creations {
        let (Some(o), Some(c)) = (ix.defined(owner), ix.defined(closure)) else { continue };
        attributed.insert(c);
        if is_declared(declared, o, Declared::Pure) && decls.carrier_closures.contains(&closure) {
            handed_on.push((o, c));
        } else {
            creates[o].insert(c);
        }
    }
    let edges = |creates: &[BTreeSet<usize>], attributed: &BTreeSet<usize>| -> Vec<BTreeSet<usize>> {
        m.bodies.iter().zip(creates).map(|(b, made)| &graph_edges(m, b, attributed) | made).collect()
    };
    if handed_on.is_empty() {
        return edges(&creates, &attributed);
    }
    let called = edges(&creates, &attributed);
    for (o, c) in handed_on {
        match hand_on(&called, declared, o, &|j| calls_value_of(m, &m.bodies[j], c)) {
            Some(charged) => charged.into_iter().for_each(|j| {
                creates[j].insert(c);
            }),
            None => {
                attributed.remove(&c);
            }
        }
    }
    edges(&creates, &attributed)
}

fn is_declared(declared: &BTreeMap<usize, (String, Declared)>, j: usize, as_: Declared) -> bool {
    declared.get(&j).is_some_and(|(_, d)| *d == as_)
}

fn hand_on(callees: &[BTreeSet<usize>], declared: &BTreeMap<usize, (String, Declared)>, maker: usize, calls: &dyn Fn(usize) -> bool) -> Option<BTreeSet<usize>> {
    let mut way = BTreeSet::from([maker]);
    let mut up = vec![maker];
    let mut charged = BTreeSet::new();
    while let Some(j) = up.pop() {
        for (k, _) in callees.iter().enumerate().filter(|(_, cs)| cs.contains(&j)) {
            if is_declared(declared, k, Declared::Effect) {
                charged.insert(k);
            } else if way.insert(k) {
                up.push(k);
            }
        }
    }
    if charged.is_empty() {
        return None;
    }
    let mut down: Vec<usize> = way.iter().copied().collect();
    while let Some(j) = down.pop() {
        if calls(j) {
            charged.insert(j);
        }
        down.extend(callees[j].iter().copied().filter(|&k| way.insert(k)));
    }
    Some(charged)
}

fn calls_value_of(m: &Module, b: &Body, f: usize) -> bool {
    let ty_of = |t: u32| m.types.get(t as usize).cloned().flatten();
    let own = m.func_types.get(f).and_then(|&t| ty_of(t));
    own.is_some() && b.indirect.iter().any(|&t| ty_of(t) == own)
}

type Node = (Option<BTreeSet<u32>>, BTreeSet<u32>, BTreeSet<usize>);

pub(super) fn condensed_graph(direct: &[BTreeSet<u32>], callees: &[BTreeSet<usize>], bound: &[BTreeSet<u32>]) -> String {
    let comp = components(callees);
    let n = comp.iter().copied().max().map_or(0, |c| c + 1);
    let mut nodes: Vec<Node> = vec![(None, BTreeSet::new(), BTreeSet::new()); n];
    for (j, &c) in comp.iter().enumerate() {
        let node = &mut nodes[c];
        node.0 = Some(match node.0.take() {
            None => bound[j].clone(),
            Some(b) => b.intersection(&bound[j]).copied().collect(),
        });
        node.1.extend(direct[j].iter().copied());
        node.2.extend(callees[j].iter().map(|&k| comp[k]).filter(|&k| k != c));
    }
    nodes
        .iter()
        .map(|(b, d, cs)| {
            let b = b.as_ref().map(|b| ids(b.iter().copied())).unwrap_or_default();
            format!("{b}|{}|{}", ids(d.iter().copied()), ids(cs.iter().map(|&c| c as u32)))
        })
        .collect::<Vec<_>>()
        .join(";")
}

pub(super) fn components(callees: &[BTreeSet<usize>]) -> Vec<usize> {
    let n = callees.len();
    let (mut index, mut low, mut comp) = (vec![usize::MAX; n], vec![0usize; n], vec![usize::MAX; n]);
    let (mut on_stack, mut stack, mut next, mut count) = (vec![false; n], Vec::new(), 0usize, 0usize);
    for root in 0..n {
        if index[root] != usize::MAX {
            continue;
        }
        let mut work: Vec<(usize, Vec<usize>)> = vec![(root, callees[root].iter().copied().collect())];
        index[root] = next;
        low[root] = next;
        next += 1;
        stack.push(root);
        on_stack[root] = true;
        while let Some((v, pending)) = work.last_mut() {
            let v = *v;
            if let Some(w) = pending.pop() {
                if index[w] == usize::MAX {
                    index[w] = next;
                    low[w] = next;
                    next += 1;
                    stack.push(w);
                    on_stack[w] = true;
                    work.push((w, callees[w].iter().copied().collect()));
                } else if on_stack[w] {
                    low[v] = low[v].min(index[w]);
                }
                continue;
            }
            work.pop();
            if let Some((parent, _)) = work.last() {
                low[*parent] = low[*parent].min(low[v]);
            }
            if low[v] == index[v] {
                while let Some(w) = stack.pop() {
                    on_stack[w] = false;
                    comp[w] = count;
                    if w == v {
                        break;
                    }
                }
                count += 1;
            }
        }
    }
    comp
}

