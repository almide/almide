//! Effect categories ride fn values — ADR-0026 D1, stage 1.
//!
//! The category set of a function value is solved from the program, never
//! written: a lambda's set is what its body performs, a named fn's is what
//! its body performs, and the set *moves with the value*. A function that
//! calls a value it is handed performs that value's set, at the call site
//! that hands it over (a bare fn-type parameter is transparent, as the effect
//! bit already is under ADR-0009 D2). A value stored or returned keeps the
//! set of the value stored: a `let`/`var` local, a record field, a return
//! value, a top-level `let`. Creating a closure performs nothing.
//!
//! Where the sets live: in this analysis, keyed by those positions, not in
//! `Ty::Fn`. They are computed after type checking and dropped with the
//! `EffectMap`, so they are erased by construction and monomorphisation never
//! sees them. Internally a set may name "whatever arg i of f does" (an
//! effect variable, one per fn-typed parameter); it is solved away at every
//! call site and is only ever printed as the parameter, by name and
//! position (D1, D4).
//!
//! Soundness of the report: a fn value that leaves the tracked positions (a
//! list, an option payload, a variant, an argument of a call whose callee is
//! not a scanned fn) joins the pool of its fn type, and every call of a value
//! read back from such a position is charged with each pool its type may
//! share (#4522). A stdlib or runtime
//! call is assumed to run every fn argument it is given.

mod callee;
mod graph;
mod index;
mod paths;
mod scan;
mod typeslots;

use std::collections::{BTreeSet, HashMap, HashSet};
use almide_ir::effect::{Effect, EffectMap, FunctionEffects};
use almide_ir::*;
use almide_lang::types::Ty;
use graph::{cats_of, Edge, FnIx, Graph};
use index::{Index, Pools};
use scan::{may_hold_fn, Scan, Shared};

pub(crate) use crate::pass_effect_inference::{foreign_code, module_to_effect, runtime_name_to_effect, ForeignCode};

/// The solved graph of a program.
struct Solved<'a> {
    g: Graph,
    ix: Index<'a>,
    paths: paths::Paths,
    reached: Reach,
    lambdas: Vec<Vec<usize>>,
}

fn solve_program(program: &IrProgram) -> Solved<'_> {
    let _aliases = scan::aliases::Scope::new(program);
    let mut g = Graph::default();
    let ix = Index::build(program, &mut g);
    let pools = Pools::new(&mut g);
    let callees = callee::Callees::build(program, &ix);
    let mut sh = Shared::default();
    for f in 0..ix.fns.len() {
        scan_function(program, &ix, &pools, &callees, &mut sh, &mut g, f);
    }
    sh.types.resolve(&mut g);
    wire_taken(&ix, &pools, &sh.taken, &mut g);
    pools.finish(&mut g);
    g.solve();
    let paths = paths::Paths::compute(&g);
    let reached = reached_from_the_entries(program, &ix, &sh);
    let mut lambdas: Vec<Vec<usize>> = vec![Vec::new(); ix.fns.len()];
    for &(f, l) in &sh.lambdas {
        lambdas[f].push(l);
    }
    Solved { g, ix, paths, reached, lambdas }
}

pub(crate) fn package_key(module: &IrModule) -> String {
    module.package.map_or_else(String::new, |p| p.to_string())
}

fn package_of(program: &IrProgram, table: usize) -> String {
    table.checked_sub(1).map_or_else(String::new, |m| package_key(&program.modules[m]))
}

fn is_own_table(program: &IrProgram, ix: &Index<'_>, f: FnIx) -> bool {
    !ix.is_stdlib_fn(f) && package_of(program, ix.fns[f].table).is_empty()
}

struct Reach {
    program: Vec<bool>,
    unentered: Vec<bool>,
    tests: Vec<bool>,
}

fn closure_of(roots: Vec<FnIx>, next: &[Vec<FnIx>], unknown: &[bool]) -> Vec<bool> {
    let mut reached = vec![false; next.len()];
    let mut work = roots;
    while let Some(f) = work.pop() {
        if std::mem::replace(&mut reached[f], true) {
            continue;
        }
        if unknown[f] {
            return vec![true; next.len()];
        }
        work.extend(next[f].iter().copied().filter(|&t| !reached[t]));
    }
    reached
}

fn reached_from_the_entries(program: &IrProgram, ix: &Index<'_>, sh: &Shared) -> Reach {
    let n = ix.fns.len();
    let mut next: Vec<Vec<FnIx>> = vec![Vec::new(); n];
    for &(from, to) in &sh.calls {
        next[from].push(to);
    }
    let mut unknown = vec![false; n];
    for &f in &sh.unknown {
        unknown[f] = true;
    }
    let named_main = |f: &IrFunction| f.name.as_str() == "main";
    let has_main = ix.fns.iter().any(|i| i.table == 0 && i.func.is_some_and(named_main));
    let program_roots: Vec<FnIx> = (0..n)
        .filter(|&f| {
            let info = &ix.fns[f];
            match info.func {
                None => true,
                Some(func) if func.is_test => false,
                Some(func) => (info.table == 0 && named_main(func)) || !func.export_attrs.is_empty(),
            }
        })
        .collect();
    let unentered_roots: Vec<FnIx> = (0..n)
        .filter(|&f| !has_main && ix.fns[f].func.is_some_and(|func| !func.is_test) && is_own_table(program, ix, f))
        .collect();
    let test_roots: Vec<FnIx> = (0..n)
        .filter(|&f| ix.fns[f].func.is_some_and(|func| func.is_test || func.name.as_str() == almide_ir::ABORT_DISPATCH_FN))
        .collect();
    Reach {
        program: closure_of(program_roots, &next, &unknown),
        unentered: closure_of(unentered_roots, &next, &unknown),
        tests: closure_of(test_roots, &next, &unknown),
    }
}

/// A pure function (or a top-level `let`) that runs an `effect fn` reached
/// through a function VALUE (#4151): a callback it was handed, a record
/// field, an element, or a parameter's argument at one of its call sites
/// that carries the bit through. E006 judges direct calls and the names
/// that hold an effect fn; this judges every value the flow can follow.
#[derive(Debug, Clone)]
pub struct EffectValueViolation {
    /// `name`, or `module.name` in a module; `<top-level>` for a `let`.
    pub function: String,
    /// The module the function is declared in (`None`: the entry program).
    pub module: Option<String>,
    /// `f → field `read` → fs.read_text (line 5:26)` — ADR-0026 D4's shape.
    pub path: String,
    /// Where in the function the effect enters (the first edge of the path).
    pub site: Option<Span>,
}

/// Every pure function of `program` whose solved set carries the effect bit
/// concretely — not through a parameter of its own (that is a transparent
/// callback, charged at its call sites: ADR-0009 D2), but from a value it
/// reads, so no call site can be blamed instead.
pub fn effect_value_violations(program: &IrProgram) -> Vec<EffectValueViolation> {
    let Solved { g, ix, paths, .. } = solve_program(program);
    let mut out = Vec::new();
    for info in &ix.fns {
        let pure = info.func.is_none_or(|f| !f.is_effect);
        if !pure || g.nodes[info.own].value.cats & graph::EFFECT_FN == 0 {
            continue;
        }
        let path = paths.render_bit(&g, info.own, graph::EFFECT_FN).unwrap_or_else(|| info.name.clone());
        let module = info.table.checked_sub(1).map(|m| program.modules[m].name.to_string());
        out.push(EffectValueViolation {
            function: info.name.clone(),
            module,
            path,
            site: paths.first_site(&g, info.own, graph::EFFECT_FN),
        });
    }
    out
}

/// Solves the category sets of every function of `program`.
pub fn infer(program: &IrProgram) -> EffectMap {
    let Solved { g, ix, paths, reached, lambdas } = solve_program(program);
    let mut direct: HashMap<usize, u64> = HashMap::new();
    for e in &g.edges {
        if let Edge::Const { to, cats, .. } = e {
            *direct.entry(*to).or_default() |= cats;
        }
    }
    let mut map = EffectMap::default();
    for (f, info) in ix.fns.iter().enumerate() {
        let mut fe = summarize(&g, &paths, &direct, f, info);
        fe.package = package_of(program, info.table);
        fe.library = ix.is_stdlib_fn(f);
        fe.reached = reached.program[f];
        fe.unentered_reached = reached.unentered[f];
        fe.test_reached = reached.tests[f];
        for &l in &lambdas[f] {
            let cats = g.nodes[l].value.cats;
            for c in cats_of(cats) {
                fe.closures.entry(c).or_insert_with(|| paths.render(&g, l, c).unwrap_or_default());
            }
            for slot in graph::natives_of(cats) {
                let path = paths.render_bit(&g, l, graph::native_bit(slot)).unwrap_or_default();
                for key in g.native_keys_of(graph::native_bit(slot)) {
                    fe.closure_native.entry(key).or_insert_with(|| path.clone());
                }
            }
        }
        match info.func {
            Some(_) => map.functions.insert(info.name.clone(), fe),
            None => map.top_levels.insert(info.name.clone(), fe),
        };
    }
    map
}

fn scan_function(program: &IrProgram, ix: &Index<'_>, pools: &Pools, callees: &callee::Callees, sh: &mut Shared, g: &mut Graph, f: FnIx) {
    let info = &ix.fns[f];
    let mut scan = Scan {
        g,
        ix,
        pools,
        callees,
        sh,
        table: info.table,
        scope: f,
        params: HashMap::new(),
        locals: HashMap::new(),
        syms: HashMap::new(),
        performer: info.own,
        ret_target: Some(info.ret),
    };
    match info.func {
        Some(func) => {
            let in_stdlib = info.table > 0 && crate::pass_effect_inference::is_stdlib_module(&program.modules[info.table - 1]);
            let declared = declared_by_foreign_code(scan.g, program, info.table, foreign_code(func, in_stdlib));
            if declared != 0 {
                let kind = if func.extern_attrs.is_empty() { "@inline_rust" } else { "@extern" };
                let label = format!("{kind} {}", func.name);
                // Categories only: a plain-`fn` `@extern` is the JS / native
                // host's synchronous import, callable from a pure fn (#4159
                // leaves its effect bit to a ruling; see ADR-0026's note).
                scan.g.push(Edge::Const { to: info.own, cats: declared, sym: None, label: Some(label) });
            }
            // The effect bit (#4151): an `effect fn` runs effects by its
            // declaration, so calling it — or calling a value that holds it —
            // carries the bit.
            // An `effect fn` whose foreign body only ends the program
            // (`process.exit: -> Never`) is ADR-0022's abort, which a plain
            // fn may do — the lowered `assert` arm calls it.
            let only_aborts = is_foreign_bodied(func) && matches!(func.ret_ty, Ty::Never);
            if func.is_effect && !only_aborts {
                scan.g.push(Edge::Const { to: info.own, cats: graph::EFFECT_FN, sym: None, label: None });
            }
            scan.params = func.params.iter().enumerate().filter(|(_, p)| may_hold_fn(&p.ty)).map(|(i, p)| (p.var, i)).collect();
            let report_only = in_stdlib && func.attrs.iter().any(|a| a.name.as_str() == "halts");
            if is_foreign_bodied(func) || report_only {
                foreign_summary(&mut scan, func);
            }
            if !report_only {
                scan.bind_locals(&func.body);
                let tail = scan.flow(&func.body);
                if let Some(t) = tail {
                    scan.g.copy(info.ret, t);
                }
            }
        }
        None => scan_top_lets(&mut scan, program, ix, info.table),
    }
}

fn declared_by_foreign_code(g: &mut Graph, program: &IrProgram, table: usize, code: ForeignCode) -> u64 {
    match code {
        ForeignCode::None => 0,
        ForeignCode::Unbounded => Effect::ALL.into_iter().fold(0, |m, c| m | graph::bit(c)),
        ForeignCode::OfPackage => graph::native_bit(g.native_slot(&package_of(program, table))),
    }
}

// A variable table's top-level `let`s.
fn scan_top_lets(scan: &mut Scan<'_, '_>, program: &IrProgram, ix: &Index<'_>, table: usize) {
    let lets = match table {
        0 => &program.top_lets,
        t => &program.modules[t - 1].top_lets,
    };
    for l in lets {
        let v = scan.flow(&l.value);
        match (v, ix.toplets[table].get(&l.var)) {
            (Some(v), Some(&n)) => scan.g.copy(n, v),
            (v, _) => scan.escape(v, &l.ty),
        }
    }
}

/// A function whose body is not Almide the scan can read: an `@intrinsic`
/// (`= _`, the runtime implements it) or any other hole body. Before #4152
/// its empty body was scanned as "performs nothing", so `list.map(xs,
/// fs.read_text)` charged no category and no effect bit to anyone.
pub(super) fn is_foreign_bodied(func: &IrFunction) -> bool {
    matches!(func.body.kind, IrExprKind::Hole) || func.attrs.iter().any(|a| a.name.as_str() == "intrinsic")
}

/// What a foreign body is assumed to do with its parameters (#4152). A
/// parameter of fn type is a callback: the body runs it (the call site is
/// charged with the argument's set — transparent, ADR-0009 D2 / ADR-0026
/// D1) and does not keep it — no stdlib `@intrinsic` stores a callback in
/// what it returns (`http.serve` runs its handler). Any other parameter that
/// may hold a fn (a type variable: `list.push(xs, x)`, `fold`'s `init`) may
/// be stored or handed to a callback: it escapes into the pools at each call
/// site, at the argument's own type, and the result is read back from the
/// pools there at the call's type (`Scan::user_call`). Its declared
/// category is charged where it is used — a call (`Scan::call`) or a
/// reference to it as a value (`Scan::fn_ref`) — not on the declaration,
/// which `[permissions]` would otherwise judge whether or not anything uses
/// it.
fn foreign_summary(scan: &mut Scan<'_, '_>, func: &IrFunction) {
    for (i, p) in func.params.iter().enumerate() {
        if matches!(p.ty, Ty::Fn { .. }) {
            let sym = scan.sym_node(i);
            scan.g.copy(scan.performer, sym);
        }
    }
}

/// A fn taken as a value can be called from anywhere: it is charged with
/// everything it performs once its parameters receive untracked values, and
/// what it returns is untracked.
fn wire_taken(ix: &Index<'_>, pools: &Pools, taken: &BTreeSet<FnIx>, g: &mut Graph) {
    for &f in taken {
        let info = &ix.fns[f];
        g.push(Edge::Concretize { to: info.fn_val, from: info.own, scope: f });
        let Some(func) = info.func else { continue };
        for (i, p) in func.params.iter().enumerate() {
            if may_hold_fn(&p.ty) {
                let r = pools.read(g, &p.ty);
                let to = g.param_in[f][i];
                g.copy(to, r);
            }
        }
        if !index::is_bare_typevar(&func.ret_ty) {
            let to = pools.write(g, &func.ret_ty);
            g.push(Edge::Concretize { to, from: info.ret, scope: f });
        }
    }
}

fn set_of(mask: u64) -> HashSet<Effect> {
    cats_of(mask).collect()
}

fn summarize(g: &Graph, paths: &paths::Paths, direct: &HashMap<usize, u64>, f: usize, info: &index::FnInfo<'_>) -> FunctionEffects {
    let own = &g.nodes[info.own].value;
    let ret = &g.nodes[info.ret].value;
    let direct = direct.get(&info.own).copied().unwrap_or(0);
    let params = info.func.map_or(&[][..], |func| func.params.as_slice());
    let slot = |i: usize| g.param_names[f].get(i).filter(|n| !n.is_empty()).cloned().unwrap_or_else(|| format!("arg {}", i + 1));
    let arg = |i: &usize| params.get(*i).map_or_else(|| slot(*i), |p| format!("{} (arg {})", p.name, i + 1));
    let native = graph::natives_of(own.cats)
        .flat_map(|slot| {
            let path = paths.render_bit(g, info.own, graph::native_bit(slot)).unwrap_or_default();
            g.native_keys_of(graph::native_bit(slot)).into_iter().map(move |key| (key, path.clone()))
        })
        .collect();
    FunctionEffects {
        direct: set_of(direct),
        transitive: set_of(own.cats),
        is_effect: info.func.is_some_and(|func| func.is_effect),
        indirect: own.syms.iter().map(arg).collect(),
        returns: set_of(ret.cats),
        returns_indirect: ret.syms.iter().map(arg).collect(),
        paths: cats_of(own.cats).filter_map(|c| paths.render(g, info.own, c).map(|p| (c, p))).collect(),
        native,
        ..Default::default()
    }
}
