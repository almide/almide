use std::collections::{HashMap, VecDeque};
use almide_ir::effect::Effect;
use super::graph::{bit, Edge, Graph, NodeId, EFFECT_FN};

struct Hop {
    next: Option<NodeId>,
    label: Option<String>,
    edge: usize,
}

#[derive(Clone, Copy)]
enum Role {
    Plain,
    InstArg(usize),
    ConcParam(usize),
}

pub(super) struct Paths {
    per_cat: Vec<HashMap<NodeId, Hop>>,
}

fn searched_bits(g: &Graph) -> impl Iterator<Item = u64> {
    let natives = g.native_keys.len().min(super::graph::NATIVE_SLOTS);
    Effect::ALL.iter().map(|&c| bit(c)).chain(std::iter::once(EFFECT_FN)).chain((0..natives).map(super::graph::native_bit))
}

const MAX_STEPS: usize = 48;

impl Paths {
    pub fn compute(g: &Graph) -> Paths {
        let mut out: Vec<Vec<(usize, Role)>> = vec![Vec::new(); g.nodes.len()];
        for (ei, e) in g.edges.iter().enumerate() {
            match e {
                Edge::Const { .. } => {}
                Edge::Copy { from, .. } => out[*from].push((ei, Role::Plain)),
                Edge::Inst { src, args, .. } => {
                    out[*src].push((ei, Role::Plain));
                    for (i, a) in args.iter().enumerate() {
                        if let Some(a) = a {
                            out[*a].push((ei, Role::InstArg(i)));
                        }
                    }
                }
                Edge::Concretize { from, scope, .. } => {
                    out[*from].push((ei, Role::Plain));
                    for &i in &g.nodes[*from].value.syms {
                        if let Some(&p) = g.param_in[*scope].get(i) {
                            out[p].push((ei, Role::ConcParam(i)));
                        }
                    }
                }
            }
        }
        let per_cat = searched_bits(g).map(|b| search(g, &out, b)).collect();
        Paths { per_cat }
    }

    /// `main → use_it → f (arg 1 of use_it) → closure (line 4:42 in make) → fs.read_text (line 4:51)`.
    pub fn render(&self, g: &Graph, start: NodeId, c: Effect) -> Option<String> {
        self.render_bit(g, start, bit(c))
    }

    pub(crate) fn first_site(&self, g: &Graph, start: NodeId, b: u64) -> Option<almide_base::span::Span> {
        let parents = &self.per_cat[searched_bits(g).position(|x| x == b)?];
        let hop = parents.get(&start)?;
        g.sites.get(hop.edge).copied().flatten()
    }

    /// [`Paths::render`] for one bit of the mask (a category or the effect bit).
    pub fn render_bit(&self, g: &Graph, start: NodeId, b: u64) -> Option<String> {
        let parents = &self.per_cat[searched_bits(g).position(|x| x == b)?];
        let mut steps = Steps::default();
        steps.push(g.nodes[start].label.as_deref());
        let mut n = start;
        for _ in 0..MAX_STEPS {
            let hop = parents.get(&n)?;
            if g.nodes[n].may {
                steps.example = true;
            }
            steps.push(hop.label.as_deref());
            match hop.next {
                None => return Some(steps.parts.join(" → ")),
                Some(m) => {
                    steps.push(g.nodes[m].label.as_deref());
                    n = m;
                }
            }
        }
        steps.parts.push("…".to_string());
        Some(steps.parts.join(" → "))
    }
}

#[derive(Default)]
struct Steps {
    parts: Vec<String>,
    example: bool,
}

impl Steps {
    fn push(&mut self, label: Option<&str>) {
        let Some(label) = label.filter(|l| !names_an_outlined_fn(l)) else { return };
        if self.parts.last().is_some_and(|l| l == label || l.strip_prefix("e.g. ") == Some(label)) {
            return;
        }
        let text = if std::mem::take(&mut self.example) { format!("e.g. {label}") } else { label.to_string() };
        self.parts.push(text);
    }
}

pub(super) fn names_an_outlined_fn(label: &str) -> bool {
    label.rsplit('.').next().is_some_and(|n| n.starts_with("__almd_"))
}

fn search(g: &Graph, out: &[Vec<(usize, Role)>], c: u64) -> HashMap<NodeId, Hop> {
    let mut parent: HashMap<NodeId, Hop> = HashMap::new();
    let mut queue = VecDeque::new();
    for (ei, e) in g.edges.iter().enumerate() {
        if let Edge::Const { to, cats, label, .. } = e
            && cats & c != 0
            && !parent.contains_key(to)
        {
            parent.insert(*to, Hop { next: None, label: label.clone(), edge: ei });
            queue.push_back(*to);
        }
    }
    while let Some(n) = queue.pop_front() {
        for &(ei, role) in &out[n] {
            let to = g.edges[ei].to();
            if parent.contains_key(&to) || g.nodes[to].value.cats & c == 0 {
                continue;
            }
            let Some(label) = hop_label(g, &g.edges[ei], role) else { continue };
            parent.insert(to, Hop { next: Some(n), label, edge: ei });
            queue.push_back(to);
        }
    }
    parent
}

fn hop_label(g: &Graph, edge: &Edge, role: Role) -> Option<Option<String>> {
    match (edge, role) {
        (_, Role::Plain) => Some(None),
        (Edge::Inst { src, callee, .. }, Role::InstArg(i)) => g.nodes[*src].value.syms.contains(&i).then(|| {
            Some(format!("{} → {}", g.fn_names[*callee], g.param_names[*callee].get(i).map_or("?", String::as_str)))
        }),
        (Edge::Concretize { scope, .. }, Role::ConcParam(i)) => {
            Some(g.param_names[*scope].get(i).cloned())
        }
        _ => None,
    }
}
