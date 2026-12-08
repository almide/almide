use std::collections::{HashMap, HashSet};
use almide_lang::types::Ty;
use super::graph::{Edge, FnIx, Graph, NodeId};

pub(super) struct TypeSlot {
    pub tv: String,
    pub method: String,
    pub pos: usize,
    pub by_type: Vec<(Option<String>, NodeId)>,
}

pub(super) struct GenericCall {
    pub caller: FnIx,
    pub caller_generics: Vec<String>,
    pub callee: FnIx,
    pub edges: Vec<usize>,
    pub args: Vec<Option<NodeId>>,
    pub binds: HashMap<String, Ty>,
}

#[derive(Default)]
pub(super) struct TypeSlots {
    pub slots: HashMap<FnIx, Vec<TypeSlot>>,
    pub calls: Vec<GenericCall>,
    pub base: HashMap<FnIx, usize>,
}

impl TypeSlots {
    pub fn slot(&mut self, f: FnIx, base: usize, tv: &str, method: &str, by_type: Vec<(Option<String>, NodeId)>) -> usize {
        let base = *self.base.entry(f).or_insert(base);
        let list = self.slots.entry(f).or_default();
        if let Some(s) = list.iter_mut().find(|s| s.tv == tv && s.method == method) {
            s.by_type.extend(by_type);
            return s.pos;
        }
        let pos = base + list.len();
        list.push(TypeSlot { tv: tv.to_string(), method: method.to_string(), pos, by_type });
        pos
    }

    pub fn resolve(&mut self, g: &mut Graph) {
        let mut patched: HashSet<(usize, usize)> = HashSet::new();
        let mut made: Vec<(usize, usize)> = Vec::new();
        let mut changed = true;
        while changed {
            changed = false;
            for ci in 0..self.calls.len() {
                let callee = self.calls[ci].callee;
                let count = self.slots.get(&callee).map_or(0, Vec::len);
                for si in 0..count {
                    let slot = &self.slots[&callee][si];
                    let pos = slot.pos;
                    if !patched.insert((ci, pos)) {
                        continue;
                    }
                    changed = true;
                    let (tv, method, by_type) = (slot.tv.clone(), slot.method.clone(), slot.by_type.clone());
                    let a = g.node(Some(label(&method, &tv)));
                    let call = &self.calls[ci];
                    let (caller, bound) = (call.caller, call.binds.get(&tv).cloned());
                    let own = match &bound {
                        Some(Ty::TypeVar(own)) if call.caller_generics.iter().any(|x| x == own.as_str()) => Some(own.to_string()),
                        _ => None,
                    };
                    match own {
                        Some(own) => {
                            let lifted: Vec<(Option<String>, NodeId)> = by_type
                                .iter()
                                .map(|(of, n)| {
                                    let c = g.node(None);
                                    g.push(Edge::Concretize { to: c, from: *n, scope: callee });
                                    (of.clone(), c)
                                })
                                .collect();
                            let base = g.param_in[caller].len();
                            let own_pos = self.slot(caller, base, &own, &method, lifted);
                            g.push(Edge::Const { to: a, cats: 0, sym: Some(own_pos), label: None });
                        }
                        None => {
                            let name = bound.as_ref().and_then(super::callee::ty_name).map(|n| super::callee::last(&n).to_string());
                            let picked: Vec<NodeId> = match &name {
                                Some(n) => by_type.iter().filter(|(of, _)| of.as_deref().is_none_or(|o| o == n)).map(|(_, x)| *x).collect(),
                                None => Vec::new(),
                            };
                            let picked = if picked.is_empty() { by_type.iter().map(|(_, x)| *x).collect() } else { picked };
                            for n in picked {
                                made.push((ci, g.edges.len()));
                                g.push(Edge::Inst { to: a, src: n, callee, args: Vec::new() });
                            }
                        }
                    }
                    for &e in &self.calls[ci].edges {
                        if let Edge::Inst { args, .. } = &mut g.edges[e] {
                            if args.len() <= pos {
                                args.resize(pos + 1, None);
                            }
                            args[pos] = Some(a);
                        }
                    }
                }
            }
        }
        for (ci, e) in made {
            let args = match self.calls[ci].edges.first().map(|&x| &g.edges[x]) {
                Some(Edge::Inst { args, .. }) => args.clone(),
                _ => self.calls[ci].args.clone(),
            };
            if let Edge::Inst { args: slot_args, .. } = &mut g.edges[e] {
                *slot_args = args;
            }
        }
        let mut fns: Vec<FnIx> = self.slots.keys().copied().collect();
        fns.sort_unstable();
        for f in fns {
            let mut list: Vec<&TypeSlot> = self.slots[&f].iter().collect();
            list.sort_by_key(|s| s.pos);
            for s in list {
                while g.param_in[f].len() < s.pos {
                    let filler = g.node(None);
                    g.param_in[f].push(filler);
                    g.param_names[f].push(String::new());
                }
                let p = g.node(Some(label(&s.method, &s.tv)));
                for (_, n) in &s.by_type {
                    g.push(Edge::Concretize { to: p, from: *n, scope: f });
                }
                g.param_in[f].push(p);
                let name = format!("{} ({})", label(&s.method, &s.tv), g.fn_names[f]);
                g.param_names[f].push(name);
            }
        }
    }
}

fn label(method: &str, tv: &str) -> String {
    format!("the {} of {tv}", method.strip_prefix("__self_").unwrap_or(method))
}

pub(super) fn type_vars_of(func: &almide_ir::IrFunction) -> Vec<String> {
    let mut out: Vec<String> = func.generics.iter().flatten().map(|g| g.name.as_str().to_string()).collect();
    fn walk(t: &Ty, out: &mut Vec<String>) {
        if let Ty::TypeVar(tv) = t {
            if !out.iter().any(|o| o == tv.as_str()) {
                out.push(tv.to_string());
            }
        }
        for c in t.children() {
            walk(c, out);
        }
    }
    for p in &func.params {
        walk(&p.ty, &mut out);
    }
    out
}

pub(super) fn bind(param: &Ty, arg: &Ty, out: &mut HashMap<String, Ty>) {
    if let Ty::TypeVar(tv) = param {
        match out.get(tv.as_str()) {
            Some(seen) if seen != arg => {
                out.insert(tv.to_string(), Ty::Unknown);
            }
            Some(_) => {}
            None => {
                out.insert(tv.to_string(), arg.clone());
            }
        }
        return;
    }
    if std::mem::discriminant(param) != std::mem::discriminant(arg) {
        return;
    }
    let (ps, as_) = (param.children(), arg.children());
    if ps.len() == as_.len() {
        for (p, a) in ps.into_iter().zip(as_) {
            bind(p, a, out);
        }
    }
}
