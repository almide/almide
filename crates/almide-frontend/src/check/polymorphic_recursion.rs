impl Checker {
    fn validate_polymorphic_recursion(&mut self, start: usize) {
        let edges = type_flow(&self.generic_calls);
        if !edges.iter().any(|e| e.2 && e.3 >= start) {
            return;
        }
        let adj = flow_targets(&edges);
        let mut reported: std::collections::HashSet<(usize, usize)> = std::collections::HashSet::new();
        for (from, to, growing, i) in &edges {
            if !*growing || *i < start {
                continue;
            }
            let Some(path) = find_path(&adj, *to, *from) else { continue };
            let call = &self.generic_calls[*i];
            let key = call.call_span.map(|s| (s.line, s.col)).unwrap_or((0, 0));
            if !reported.insert(key) {
                continue;
            }
            let caller = from.0;
            let bare = |s: Sym| s.as_str().rsplit('.').next().unwrap_or(s.as_str()).to_string();
            let grown = call.bindings.get(&to.1).map(|t| t.display()).unwrap_or_default();
            let mut via: Vec<String> = Vec::new();
            if call.callee != caller {
                via.push(bare(call.callee));
            }
            for j in path {
                let c = self.generic_calls[j].callee;
                if c != caller && !via.contains(&bare(c)) {
                    via.push(bare(c));
                }
            }
            let message = if via.is_empty() {
                format!(
                    "`{}` calls itself at a growing type: its `{}` is `{}` at this call",
                    bare(caller), to.1.as_str(), grown,
                )
            } else {
                format!(
                    "`{}` reaches itself through `{}` at a growing type: `{}`'s `{}` is `{}` at this call",
                    bare(caller), via.join("`, `"), bare(call.callee), to.1.as_str(), grown,
                )
            };
            let mut diag = Diagnostic::error(
                message,
                format!(
                    "A generic fn is compiled once for each type it is called at, so a recursion whose \
                     type grows with every call needs an instance for every level and never ends. Recurse at \
                     the type `{}` was called with: collect the values in a `List[{}]`, or count the \
                     levels in an `Int`.",
                    bare(caller), from.1.as_str(),
                ),
                "polymorphic recursion",
            ).with_code("E114");
            diag.file = call.site.file.clone();
            if let Some(s) = call.call_span {
                diag.line = Some(s.line);
                diag.col = Some(s.col);
            }
            self.diagnostics.push(diag);
        }
    }
}

type TypeNode = (Sym, Sym);

fn type_flow(calls: &[GenericCall]) -> Vec<(TypeNode, TypeNode, bool, usize)> {
    let mut edges = Vec::new();
    for (i, call) in calls.iter().enumerate() {
        let Some(caller) = call.caller else { continue };
        for (param, ty) in &call.bindings {
            let mut seen: Vec<Sym> = Vec::new();
            collect_rigid_vars(ty, &mut seen);
            for tv in seen {
                let growing = !matches!(ty, Ty::TypeVar(n) if *n == tv);
                edges.push(((caller, tv), (call.callee, *param), growing, i));
            }
        }
    }
    edges
}

fn flow_targets(edges: &[(TypeNode, TypeNode, bool, usize)]) -> std::collections::HashMap<TypeNode, Vec<(TypeNode, usize)>> {
    let mut adj: std::collections::HashMap<TypeNode, Vec<(TypeNode, usize)>> = std::collections::HashMap::new();
    for (from, to, _, i) in edges {
        adj.entry(*from).or_default().push((*to, *i));
    }
    adj
}

fn endlessly_growing_calls(calls: &[GenericCall]) -> std::collections::HashSet<usize> {
    let edges = type_flow(calls);
    if !edges.iter().any(|e| e.2) {
        return std::collections::HashSet::new();
    }
    let adj = flow_targets(&edges);
    edges
        .iter()
        .filter(|(from, to, growing, _)| *growing && find_path(&adj, *to, *from).is_some())
        .map(|e| e.3)
        .collect()
}

fn collect_rigid_vars(ty: &Ty, out: &mut Vec<Sym>) {
    let found: std::cell::RefCell<Vec<Sym>> = std::cell::RefCell::new(Vec::new());
    ty.any_child_recursive(&|t| {
        if let Ty::TypeVar(n) = t && !n.as_str().starts_with('?') {
            found.borrow_mut().push(*n);
        }
        false
    });
    for n in found.into_inner() {
        if !out.contains(&n) {
            out.push(n);
        }
    }
}

fn find_path(
    adj: &std::collections::HashMap<(Sym, Sym), Vec<((Sym, Sym), usize)>>,
    from: (Sym, Sym),
    to: (Sym, Sym),
) -> Option<Vec<usize>> {
    let mut prev: std::collections::HashMap<(Sym, Sym), ((Sym, Sym), usize)> = std::collections::HashMap::new();
    let mut queue = std::collections::VecDeque::from([from]);
    let mut seen: std::collections::HashSet<(Sym, Sym)> = std::collections::HashSet::from([from]);
    while let Some(n) = queue.pop_front() {
        if n == to {
            let mut path = Vec::new();
            let mut cur = n;
            while let Some((p, i)) = prev.get(&cur) {
                path.push(*i);
                cur = *p;
            }
            path.reverse();
            return Some(path);
        }
        for (m, i) in adj.get(&n).map(|v| v.as_slice()).unwrap_or(&[]) {
            if seen.insert(*m) {
                prev.insert(*m, (n, *i));
                queue.push_back(*m);
            }
        }
    }
    None
}
