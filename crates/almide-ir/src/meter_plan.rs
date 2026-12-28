use std::collections::{HashMap, HashSet};

use crate::visit::{walk_expr, IrVisitor};
use crate::{CallTarget, IrExpr, IrExprKind, IrProgram};

/// The stdlib modules whose higher-order fns take a callback the metered
/// legs run INLINE: a lambda literal written as such a call's argument is
/// the loop body of the call, not a closure, so calling it is no hop and
/// charges nothing. A fn VALUE handed to the same call is a closure, and
/// each call through it is a hop. The wasm leg's eta expansion
/// (`almide-wasm/src/eta.rs`) and the native codegen's meter
/// (`pass_meter_charge.rs`) both read this one list.
pub const INLINED_CALLBACK_MODULES: &[&str] = &["list", "map", "set", "option", "result", "fan", "fs", "matrix"];

pub struct MeterPlan {
    /// SIMPLE names of user fns (entry program + user modules).
    pub user: HashSet<String>,
    /// SIMPLE names whose ENTRY charge is exempt.
    pub exempt: HashSet<String>,
    /// SIMPLE names a region whose body does I/O may run: its effect fns
    /// charge too, so a loop in one is cut at the deadline.
    pub inside_io: HashSet<String>,
    /// SIMPLE names of the library fns written beside the registry's: they
    /// charge nothing, but one that runs a callback is where a cut lands.
    pub library: HashSet<String>,
}

struct Scan {
    has_loop: bool,
    calls: HashSet<String>,
}

impl IrVisitor for Scan {
    fn visit_expr(&mut self, e: &IrExpr) {
        match &e.kind {
            IrExprKind::While { .. } | IrExprKind::ForIn { .. } => self.has_loop = true,
            IrExprKind::Call { target, .. } => match target {
                CallTarget::Named { name } => {
                    self.calls.insert(name.as_str().to_string());
                }
                CallTarget::Module { func, .. } => {
                    self.calls.insert(func.as_str().to_string());
                }
                _ => {}
            },
            _ => {}
        }
        walk_expr(self, e);
    }
}

/// True iff the program brackets ANY region (budget/timeout prims in
/// the IR). Without one, charges are UNOBSERVABLE — verdict/spend are
/// only read through region desugars — so the whole meter elides,
/// reclaiming the per-iteration loop-head cost for ordinary programs.
pub fn program_has_regions(ir: &IrProgram) -> bool {
    struct Scan {
        found: bool,
    }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::RuntimeCall { symbol, .. } = &e.kind
                && crate::runtime_use::METERED_PRIM_PREFIXES.iter().any(|p| symbol.as_str().starts_with(p))
            {
                self.found = true;
            }
            if !self.found {
                walk_expr(self, e);
            }
        }
    }
    let mut s = Scan { found: false };
    for f in &ir.functions {
        s.visit_expr(&f.body);
    }
    for m in &ir.modules {
        for f in &m.functions {
            s.visit_expr(&f.body);
        }
    }
    s.found
}

/// Whether a module is the standard library's: a bundled module, or a
/// self-host source the wasm route links as `__selfhost_<n>`. Nothing in one
/// charges, a helper beside a registry body included: `list.range`'s own
/// loop runs in `__range_fill`, which is no registry name (#5648).
pub fn is_library_module(name: &str) -> bool {
    name.starts_with("__selfhost_") || almide_lang::stdlib_info::is_bundled_module(name)
}

/// Who charges and whose entry is exempt. `registry_names` are the
/// self-host registry's implementation symbols: a pool body never charges.
pub fn meter_plan(ir: &IrProgram, registry_names: &HashSet<&str>) -> MeterPlan {
    if !program_has_regions(ir) {
        return MeterPlan { user: HashSet::new(), exempt: HashSet::new(), inside_io: HashSet::new(), library: HashSet::new() };
    }
    let mut user: HashSet<String> = ir
        .functions
        .iter()
        .filter(|f| !f.is_test)
        .map(|f| f.name.as_str().to_string())
        .collect();
    let mut bodies: Vec<(&str, &IrExpr)> = ir
        .functions
        .iter()
        .filter(|f| !f.is_test && f.name.as_str() != "main")
        .map(|f| (f.name.as_str(), &f.body))
        .collect();
    for m in ir.modules.iter().filter(|m| !is_library_module(m.name.as_str())) {
        for f in &m.functions {
            if registry_names.contains(f.name.as_str()) {
                continue;
            }
            user.insert(f.name.as_str().to_string());
            bodies.push((f.name.as_str(), &f.body));
        }
    }
    let mut loopy: HashSet<String> = HashSet::new();
    let mut edges: HashMap<String, HashSet<String>> = HashMap::new();
    for (name, body) in &bodies {
        let mut s = Scan { has_loop: false, calls: HashSet::new() };
        s.visit_expr(body);
        if s.has_loop {
            loopy.insert((*name).to_string());
        }
        s.calls.retain(|c| user.contains(c));
        edges.entry((*name).to_string()).or_default().extend(s.calls);
    }
    let exempt = bodies
        .iter()
        .filter(|(name, _)| name.contains(crate::runtime_use::REGION_BODY_PREFIX) || !loopy.contains(*name) && !reaches_self(&edges, name))
        .map(|(name, _)| (*name).to_string())
        .collect();
    let inside_io = inside_io_regions(ir, &edges);
    let library = ir
        .modules
        .iter()
        .filter(|m| is_library_module(m.name.as_str()))
        .flat_map(|m| &m.functions)
        .map(|f| f.name.as_str())
        .filter(|n| !registry_names.contains(n) && !user.contains(*n))
        .map(str::to_string)
        .collect();
    MeterPlan { user, exempt, inside_io, library }
}

fn inside_io_regions(ir: &IrProgram, edges: &HashMap<String, HashSet<String>>) -> HashSet<String> {
    struct Values(HashSet<String>);
    impl IrVisitor for Values {
        fn visit_expr(&mut self, e: &IrExpr) {
            if let IrExprKind::FnRef { name } = &e.kind {
                self.0.insert(name.as_str().to_string());
            }
            walk_expr(self, e);
        }
    }
    let all = || ir.functions.iter().chain(ir.modules.iter().flat_map(|m| &m.functions));
    let bodies: Vec<String> = all()
        .filter(|f| f.is_effect && f.name.as_str().contains(crate::runtime_use::REGION_BODY_PREFIX))
        .map(|f| f.name.as_str().to_string())
        .collect();
    let mut inside = HashSet::new();
    if bodies.is_empty() {
        return inside;
    }
    let mut values = Values(HashSet::new());
    all().for_each(|f| values.visit_expr(&f.body));
    let mut todo: Vec<String> = bodies.into_iter().chain(values.0).collect();
    while let Some(name) = todo.pop() {
        if inside.insert(name.clone()) {
            todo.extend(edges.get(&name).into_iter().flatten().cloned());
        }
    }
    inside
}

fn reaches_self(edges: &HashMap<String, HashSet<String>>, start: &str) -> bool {
    let mut seen: HashSet<&str> = HashSet::new();
    let mut stack: Vec<&str> = edges.get(start).into_iter().flatten().map(String::as_str).collect();
    while let Some(n) = stack.pop() {
        if n == start {
            return true;
        }
        if seen.insert(n) {
            stack.extend(edges.get(n).into_iter().flatten().map(String::as_str));
        }
    }
    false
}
