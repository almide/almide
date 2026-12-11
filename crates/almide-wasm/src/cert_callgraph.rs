//! The call graph the capability witness is judged on (cert_project.rs): who
//! can transfer control to whom, who is charged with a closure, and the
//! graph's condensation for `check_prog_cert`.

use super::*;

/// The defined functions one body can transfer control to (positions in
/// the defined-function list).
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

/// Every body's callees: its direct calls and the `call_indirect` targets no
/// body is recorded creating, plus the closures it creates — a created
/// closure is charged to its creator through that edge, not to its caller.
/// A carrier closure a plain fn creates is charged as [`hand_on`] says.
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

/// Who is charged with a closure the plain fn `maker` makes and performs
/// nothing of: the first effect fns above it, up through the bodies that are
/// not declared effect (they hold the value, and what they do with it is
/// theirs), and each body it passes on the way, or that one of those reaches,
/// that `calls` a value of its type. `None` with no effect fn above: then it
/// is charged to whoever calls its type, as a closure no body creates.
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

/// Does the body call a function value of defined function `f`'s type?
fn calls_value_of(m: &Module, b: &Body, f: usize) -> bool {
    let ty_of = |t: u32| m.types.get(t as usize).cloned().flatten();
    let own = m.func_types.get(f).and_then(|&t| ty_of(t));
    own.is_some() && b.indirect.iter().any(|&t| ty_of(t) == own)
}

/// One condensed node: the members' bound intersection, direct
/// capabilities and callee components.
type Node = (Option<BTreeSet<u32>>, BTreeSet<u32>, BTreeSet<usize>);

/// The call graph for `check_prog_cert`, one node per STRONGLY CONNECTED
/// COMPONENT. The proof computes a node's reach by re-expanding its callees
/// to a depth of the node count, with no memo, so a cycle with a branch in
/// it multiplies the work at every level: the raw graph of one 79-function
/// fixture expands to 5.6 x 10^10 terms, its condensation to 118. Members
/// of a component reach exactly what the component reaches, so a node
/// carries the union of its members' direct capabilities, the components
/// its members call, and the INTERSECTION of their bounds — accepted iff
/// the reach is within every member's bound, the per-function claim.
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

/// Each function's strongly connected component (Tarjan, iterative — a
/// module's call chains are deeper than a comfortable recursion).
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

