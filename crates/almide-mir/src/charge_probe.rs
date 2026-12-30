use crate::{MirFunction, Op};

fn site_id(fn_name: &str, idx: u32) -> u32 {
    let mut h: u32 = 0x811c_9dc5;
    for b in fn_name.bytes() {
        h ^= b as u32;
        h = h.wrapping_mul(0x0100_0193);
    }
    (h & 0x00ff_ffff).wrapping_mul(251).wrapping_add(idx)
}

/// True when the probe is requested for this process.
pub fn probe_enabled() -> bool {
    almide_base::env::flag("ALMIDE_FUEL_PROBE")
}

/// Insert deterministic charges. Two modes:
///  - PROBE (`ALMIDE_FUEL_PROBE`): every function of the program is metered,
///    not only what a region reaches.
///  - BUDGET-ONLY: metered-clone specialization (T1-2) — only the outlined
///    region fns and `__fuel__` CLONES of their transitive callees carry
///    charges, so a program's non-region paths pay ZERO metering cost.
///    Region spends are unchanged (every in-region callee IS a metered
///    clone), and out-of-region spend is unobservable (verdicts read only
///    the enter/exit delta), so no fixture flip point moves.
///
/// Returns every metered clone as `(clone, base)`: the pass that made the
/// clones is the one that knows them, so a consumer never recovers the base
/// by parsing a clone's name (#3491).
///
/// `exempt` is the meter plan's entry-exempt set (`almide_ir::meter_plan`, the
/// one definition the wasm emitter and the codegen meter read): a loop-free,
/// non-recursive user fn whose entry the shared inliner folds away charges no
/// entry here either (#3778). The lowering has already placed a `ChargeDyn`
/// behind every bulk concat the writer spelled; this pass numbers those sites
/// in metered fns and strips them everywhere else.
///
/// `library` names the functions linked from the self-host sources: they are
/// the standard library's and never charge, in either mode (C-204).
pub fn insert_probe_charges(
    functions: &mut Vec<MirFunction>,
    exempt: &std::collections::HashSet<String>,
    library: &std::collections::BTreeSet<String>,
) -> Vec<(String, String)> {
    if probe_enabled() {
        for f in functions.iter_mut() {
            if library.contains(&f.name) {
                strip_dyn_charges(f);
            } else {
                charge_fn(f, exempt);
            }
        }
        return Vec::new();
    }
    if budget_used() || timeout_used() {
        return specialize_metered_clones(functions, exempt, library);
    }
    for f in functions.iter_mut() {
        strip_dyn_charges(f);
    }
    Vec::new()
}

/// The meter plan's entry-exempt set for `ir` (ALS-DT2, C-294): the same
/// `almide_ir::meter_plan` the wasm emitter and the codegen meter read, keyed
/// on the self-host registry's impl names so pool bodies never charge.
pub fn entry_exempt_set(ir: &almide_ir::IrProgram) -> std::collections::HashSet<String> {
    let registry: std::collections::HashSet<&str> = almide_lang::self_host_registry::self_host_runtime()
        .iter()
        .flat_map(|(_, maps)| maps.iter())
        .map(|(impl_fn, _)| *impl_fn)
        .collect();
    almide_ir::meter_plan::meter_plan(ir, &registry).exempt
}

/// True when this program's MIR carries charges at all: the probe, or the
/// program brackets a region (`meter_plan::program_has_regions`, noted by the
/// pipeline BEFORE lowering — `budget_used` is only known once the region's
/// own fn has lowered, and a concat lowered before it must charge too). The
/// lowering asks before placing a concat charge.
pub fn charges_wanted() -> bool {
    probe_enabled() || budget_used() || timeout_used() || PROGRAM_HAS_REGIONS.with(|b| b.get())
}

thread_local! {
    static PROGRAM_HAS_REGIONS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Note, before lowering, whether the program brackets any metered region.
pub fn note_program_regions(has: bool) {
    PROGRAM_HAS_REGIONS.with(|b| b.set(has));
}

/// The first fn a metered region reaches (the region itself included) that
/// hands a callback on: a lambda, or a fn value passed as a call argument.
/// The meter plan (`almide_ir::meter_plan`) charges such a callback as the
/// wasm leg and the standard codegen run it — a literal one given to a stdlib
/// higher-order call is that call's loop body and charges nothing, a fn value
/// charges a hop per call — while this pass charges every loop head and lambda
/// entry the lowering leaves. A region that reaches one is metered by the
/// standard codegen instead (C-204 / C-205: the legs charge alike).
pub fn region_reaching_callback(ir: &almide_ir::IrProgram) -> Option<String> {
    use almide_ir::visit::{walk_expr, IrVisitor};
    use almide_ir::{CallTarget, IrExpr, IrExprKind};
    struct Scan {
        callback: bool,
        calls: Vec<String>,
    }
    impl IrVisitor for Scan {
        fn visit_expr(&mut self, e: &IrExpr) {
            match &e.kind {
                IrExprKind::Lambda { .. } => self.callback = true,
                IrExprKind::Call { target, args, .. } => {
                    if args.iter().any(|a| matches!(a.ty, almide_lang::types::Ty::Fn { .. })) {
                        self.callback = true;
                    }
                    if let CallTarget::Named { name } = target {
                        self.calls.push(name.as_str().to_string());
                    }
                }
                _ => {}
            }
            walk_expr(self, e);
        }
    }
    if probe_enabled() {
        return None;
    }
    let by_name: std::collections::HashMap<&str, &IrExpr> =
        ir.functions.iter().map(|f| (f.name.as_str(), &f.body)).collect();
    let mut queue: Vec<String> = ir
        .functions
        .iter()
        .filter(|f| almide_ir::runtime_use::is_metered_region(f.name.as_str()))
        .map(|f| f.name.as_str().to_string())
        .collect();
    let mut seen: std::collections::HashSet<String> = queue.iter().cloned().collect();
    while let Some(n) = queue.pop() {
        let Some(body) = by_name.get(n.as_str()) else { continue };
        let mut scan = Scan { callback: false, calls: Vec::new() };
        scan.visit_expr(body);
        if scan.callback {
            return Some(n);
        }
        for c in scan.calls {
            if seen.insert(c.clone()) {
                queue.push(c);
            }
        }
    }
    None
}

pub(crate) const FREE_LOOP: Op = Op::Charge { site: 0, cost: 0 };

pub(crate) fn region_reaching_function_value(functions: &[MirFunction]) -> Option<String> {
    if !probe_enabled() {
        return None;
    }
    let by_name: std::collections::HashMap<&str, &MirFunction> = functions.iter().map(|f| (f.name.as_str(), f)).collect();
    let mut queue: Vec<&str> = by_name.keys().copied().filter(|n| almide_ir::runtime_use::is_metered_region(n)).collect();
    queue.sort_unstable();
    let mut seen: std::collections::HashSet<&str> = queue.iter().copied().collect();
    while let Some(n) = queue.pop() {
        let Some(f) = by_name.get(n) else { continue };
        for op in &f.ops {
            match op {
                Op::FuncRef { .. } => return Some(n.to_string()),
                Op::CallFn { name, .. } if seen.insert(name.as_str()) => queue.push(name.as_str()),
                _ => {}
            }
        }
    }
    None
}

fn strip_dyn_charges(f: &mut MirFunction) {
    f.ops.retain(|op| !matches!(op, Op::ChargeDyn { .. } | Op::Charge { cost: 0, .. }));
}

pub(crate) fn base_name(name: &str) -> &str {
    name.strip_prefix("__fuel__").unwrap_or(name)
}

fn metered_clone_name(base: &str) -> String {
    format!("__fuel__{base}")
}

fn charge_fn(f: &mut MirFunction, exempt: &std::collections::HashSet<String>) {
    let mut idx: u32 = 0;
    let mut out: Vec<Op> = Vec::with_capacity(f.ops.len() + 4);
    if !exempt.contains(base_name(&f.name)) {
        out.push(Op::Charge {
            site: site_id(&f.name, idx),
            cost: 1,
        });
    }
    idx += 1;
    let mut ops = f.ops.drain(..).peekable();
    while let Some(op) = ops.next() {
        let free = matches!(op, Op::LoopStart) && ops.next_if(|n| matches!(n, Op::Charge { cost: 0, .. })).is_some();
        let is_loop_start = matches!(op, Op::LoopStart) && !free;
        match op {
            Op::ChargeDyn { src, .. } => {
                out.push(Op::ChargeDyn {
                    site: site_id(&f.name, idx),
                    src,
                });
                idx += 1;
            }
            op => out.push(op),
        }
        if is_loop_start {
            out.push(Op::Charge {
                site: site_id(&f.name, idx),
                cost: 1,
            });
            idx += 1;
        }
    }
    drop(ops);
    f.ops = out;
}

fn specialize_metered_clones(
    functions: &mut Vec<MirFunction>,
    exempt: &std::collections::HashSet<String>,
    library: &std::collections::BTreeSet<String>,
) -> Vec<(String, String)> {
    use std::collections::{BTreeMap, BTreeSet, VecDeque};
    let names: BTreeSet<String> = functions
        .iter()
        .map(|f| f.name.as_str().to_string())
        .collect();
    let by_name: BTreeMap<String, usize> = functions
        .iter()
        .enumerate()
        .map(|(i, f)| (f.name.as_str().to_string(), i))
        .collect();
    let is_root = almide_ir::runtime_use::is_metered_region;

    let mut reachable: BTreeSet<String> = BTreeSet::new();
    let mut uses_funcref = false;
    let mut queue: VecDeque<String> = names.iter().filter(|n| is_root(n)).cloned().collect();
    let mut visited: BTreeSet<String> = queue.iter().cloned().collect();
    while let Some(n) = queue.pop_front() {
        let Some(&i) = by_name.get(&n) else { continue };
        for op in &functions[i].ops {
            match op {
                Op::CallFn { name, .. } if names.contains(name.as_str()) => {
                    let callee = name.as_str().to_string();
                    if library.contains(&callee) {
                        continue;
                    }
                    if !is_root(&callee) {
                        reachable.insert(callee.clone());
                    }
                    if visited.insert(callee.clone()) {
                        queue.push_back(callee);
                    }
                }
                Op::FuncRef { .. } => uses_funcref = true,
                _ => {}
            }
        }
    }

    let retarget = |f: &mut MirFunction, reachable: &BTreeSet<String>| {
        for op in f.ops.iter_mut() {
            if let Op::CallFn { name, .. } = op {
                if reachable.contains(name.as_str()) {
                    *name = metered_clone_name(name);
                }
            }
        }
    };
    let mut clones: Vec<MirFunction> = Vec::with_capacity(reachable.len());
    let mut clone_of: Vec<(String, String)> = Vec::with_capacity(reachable.len());
    for n in &reachable {
        let i = by_name[n];
        let mut c = functions[i].clone();
        c.name = metered_clone_name(n);
        retarget(&mut c, &reachable);
        charge_fn(&mut c, exempt);
        clone_of.push((c.name.clone(), n.clone()));
        clones.push(c);
    }
    for f in functions.iter_mut() {
        let name = f.name.as_str().to_string();
        if is_root(&name) {
            retarget(f, &reachable);
            charge_fn(f, exempt);
        } else if uses_funcref && name.starts_with("__lambda_") {
            charge_fn(f, exempt);
        } else {
            strip_dyn_charges(f);
        }
    }
    functions.extend(clones);
    clone_of
}

/// Extract the charge-site sequence from rendered native Rust source, in TEXT
/// order, via the `__almd_charge(site, cost)` shim calls.
pub fn native_charge_sites(rs: &str) -> Vec<u32> {
    const PAT: &str = "__almd_charge(";
    let mut out = Vec::new();
    let mut rest = rs;
    while let Some(i) = rest.find(PAT) {
        rest = &rest[i + PAT.len()..];
        if let Some(end) = rest.find(',') {
            if let Ok(site) = rest[..end].trim().parse::<u32>() {
                out.push(site);
            }
        }
    }
    out
}

/// The order of FIRST occurrences — the render-order claim that survives
/// legitimate body duplication (loop versioning): a dropped site vanishes,
/// a reordered site changes the sequence, a duplicated body does neither.
pub fn first_occurrences(sites: &[u32]) -> Vec<u32> {
    let mut seen = std::collections::HashSet::new();
    sites.iter().copied().filter(|s| seen.insert(*s)).collect()
}

#[cfg(test)]
mod cert_tests {
    use super::*;

    #[test]
    fn native_extraction_orders_and_parses() {
        let rs =
            "fn main() {\n    __almd_charge(42, 1);\n    let x = 5;\n    __almd_charge(7, 1);\n}\n";
        assert_eq!(native_charge_sites(rs), vec![42, 7]);
    }

    #[test]
    fn the_probe_shim_reads_the_channel_the_cli_sets() {
        assert!(crate::render_native_shims::CHARGE_SHIM.contains(&format!("\"{PROBE_OUT_ENV}\"")));
    }

    #[test]
    fn first_occurrences_survives_duplication() {
        assert_eq!(first_occurrences(&[1, 2, 3, 2, 3]), vec![1, 2, 3]);
        assert_eq!(first_occurrences(&[]), Vec::<u32>::new());
    }

    #[test]
    fn insertion_is_noop_without_env() {
        if almide_base::env::flag("ALMIDE_FUEL_PROBE") {
            return;
        }
        let mut fns: Vec<crate::MirFunction> = Vec::new();
        insert_probe_charges(&mut fns, &std::collections::HashSet::new(), &std::collections::BTreeSet::new());
        assert!(fns.is_empty());
    }
}

thread_local! {
    static BUDGET_USED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Record that the current program lowers a budget intrinsic.
pub fn note_budget_used() {
    BUDGET_USED.with(|b| b.set(true));
}

/// True when this thread's program needs the fuel machinery.
pub fn budget_used() -> bool {
    BUDGET_USED.with(|b| b.get())
}

/// Reset at pipeline entry (one pipeline run per thread).
pub fn reset_budget_used() {
    BUDGET_USED.with(|b| b.set(false));
    TIMEOUT_USED.with(|b| b.set(false));
    PROGRAM_HAS_REGIONS.with(|b| b.set(false));
}

thread_local! {
    static TIMEOUT_USED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Record that the current program lowers a wall-deadline intrinsic.
pub fn note_timeout_used() {
    TIMEOUT_USED.with(|b| b.set(true));
}

/// True when this thread's program needs the wall-deadline machinery.
pub fn timeout_used() -> bool {
    TIMEOUT_USED.with(|b| b.get())
}

/// T5-2 replay: the baked ω ordinal (`ALMIDE_OMEGA=<n>` at COMPILE time —
/// the artifact cuts at the n-th wall check without reading the clock).
/// `-1` = live mode (read the clock).
pub fn omega_replay() -> i64 {
    almide_base::env::var("ALMIDE_OMEGA")
        .and_then(|v| v.parse().ok())
        .unwrap_or(-1)
}

/// T5-2 record: `ALMIDE_OMEGA_RECORD=1` at compile time — the NATIVE artifact
/// prints `__ALMD_OMEGA <ord>` on stderr at each region exit whose deadline
/// fired (record on native, replay anywhere — ADR-0001 S8's claim shape).
pub fn omega_record() -> bool {
    almide_base::env::flag("ALMIDE_OMEGA_RECORD")
}

/// The counters start at i64::MAX and count DOWN; consumed = MAX - remaining.
pub const FUEL_START: i64 = i64::MAX;

/// #3489: when set, a probed native binary writes its `__ALMD_PROBE` line to
/// the file this variable names instead of stderr. `--time-report` sets it so
/// the meter reading travels on a channel of its own: reading it back out of
/// the program's stderr took any line the PROGRAM printed in that spelling as
/// the reading, and swallowed it from the program's output. The probe shim
/// (`render_native_shims::CHARGE_SHIM`) spells the same name.
pub const PROBE_OUT_ENV: &str = "ALMIDE_PROBE_OUT";

/// CM-1: the single definition lives beside the unit tables in
/// `almide_types::time_units` (the interp's budget prims read it there);
/// re-exported here for the renderers, the CLI, and the calibration gate.
/// History (v0.2 → v0.3): the v0.2 value of 50 came from a 47µs/1002-unit
/// reference measurement that a millisecond-scale process spawn cannot
/// resolve — the standing D5 gate falsified it at ratio 0.05 the moment it
/// was installed, and the 100M-unit min-of-3 remeasure pinned 3ns/unit.
pub use almide_lang::time_units::CM1_NS_PER_CHARGE;
