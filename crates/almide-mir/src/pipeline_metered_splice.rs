fn metered_region_roots(ir: &almide_ir::IrProgram) -> Result<Vec<String>, LowerError> {
    let in_modules = ir.modules.iter().flat_map(|m| &m.functions);
    if let Some(f) = in_modules.into_iter().find(|f| almide_ir::runtime_use::is_metered_region(f.name.as_str())) {
        return Err(LowerError::at(f.body.span, format!(
            "native: metered region `{}` inside a module — outside the region splice",
            f.name
        )));
    }
    let mut roots = Vec::new();
    for f in ir.functions.iter().filter(|f| almide_ir::runtime_use::is_metered_region(f.name.as_str())) {
        if !almide_ir::runtime_use::metered_region_crosses(f) {
            return Err(LowerError::at(f.body.span, format!(
                "native: metered region `{}` carries a value the standard codegen and the region render spell differently (params {:?}, return {:?})",
                f.name,
                f.params.iter().map(|p| &p.ty).collect::<Vec<_>>(),
                f.ret_ty
            )));
        }
        roots.push(f.name.as_str().to_string());
    }
    Ok(roots)
}

fn lower_region_closure(
    ir: &almide_ir::IrProgram,
    roots: &[String],
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Result<Vec<crate::MirFunction>, LowerError> {
    let globals = HashMap::new();
    let global_inits = HashMap::new();
    let mut seen: std::collections::BTreeSet<String> = roots.iter().cloned().collect();
    let mut queue: std::collections::VecDeque<String> = roots.iter().cloned().collect();
    let mut functions = Vec::new();
    while let Some(name) = queue.pop_front() {
        let Some(func) = ir.functions.iter().find(|f| !f.is_test && f.name.as_str() == name) else { continue };
        native_sig_subset_check(func, record_layouts, variant_layouts)?;
        let all = crate::lower::lower_function_all_with_globals(func, &globals, &global_inits, record_layouts, variant_layouts)
            .map_err(|e| LowerError::at(func.body.span, format!("native: fn `{}`: {e:?}", func.name)))?;
        for callee in all.iter().flat_map(|f| f.ops.iter()).filter_map(|op| match op {
            crate::Op::CallFn { name, .. } => Some(name.as_str().to_string()),
            _ => None,
        }) {
            if seen.insert(callee.clone()) {
                queue.push_back(callee);
            }
        }
        functions.extend(all);
    }
    Ok(functions)
}

fn meter_prim_exports(body: &str) -> Vec<(String, String)> {
    let families: Vec<&str> = almide_ir::runtime_use::METERED_PRIM_PREFIXES
        .iter()
        .filter_map(|p| p.strip_prefix("almide_rt_prim_"))
        .collect();
    body.lines()
        .filter_map(|l| l.strip_prefix("fn __almd_"))
        .filter(|rest| families.iter().any(|f| rest.starts_with(f)))
        .filter_map(|rest| {
            let (name, tail) = rest.split_once('(')?;
            let (params, after) = tail.split_once(')')?;
            after.trim_start().starts_with("-> i64").then(|| {
                let args: Vec<&str> = params.split(',').filter_map(|p| p.split(':').next()).map(str::trim).filter(|p| !p.is_empty()).collect();
                (format!("almide_rt_prim_{name}"), format!("({params}) -> i64 {{ __almd_{name}({}) }}", args.join(", ")))
            })
        })
        .collect()
}

const SPLICE_STD: &str = "mod std {
    pub use ::std::*;
    pub mod process {
        pub use ::std::process::*;
        pub fn exit(code: i32) -> ! { super::super::super::almide_stdout_flush(); ::std::process::exit(code) }
    }
}
";

fn wrap_metered_splice(items: &str, roots: &[String]) -> String {
    let module = almide_ir::runtime_use::METERED_SPLICE_MODULE;
    let mut body = items.replacen(
        &crate::render_native_str::almide_string_alias(),
        &format!("use super::{{AlmideStr, AlmideString, AlmideList, AlmideToList}};\n{}", crate::render_native_str::almide_list_macro()),
        1,
    );
    for r in roots {
        let m = crate::render_native::mangle(r);
        body = body.replace(&format!("\nfn {m}("), &format!("\npub(super) fn {m}("));
    }
    let mut out = format!("\n// The metered regions, rendered by the v1 trust spine (#3669).\nmod {module} {{\n{body}\n");
    out.push_str(SPLICE_STD);
    for r in roots {
        out.push_str(&format!("pub(super) use self::{} as {r};\n", crate::render_native::mangle(r)));
    }
    let prims = meter_prim_exports(&body);
    for (prim, sig_and_body) in &prims {
        out.push_str(&format!("pub(super) fn {prim}{sig_and_body}\n"));
    }
    out.push_str("}\n");
    if !prims.is_empty() {
        let names: Vec<&str> = prims.iter().map(|(p, _)| p.as_str()).collect();
        out.push_str(&format!("use self::{module}::{{{}}};\n", names.join(", ")));
    }
    out
}

const METER_ENTRY_POINTS: &str = "fn __almd_meter_judge() {
    if __almd_fuel_lt0() {
        __almd_cut_leave();
    }
    __almd_wait_check();
}
pub(super) fn __almd_wait_before() {
    __almd_wait_check();
}
pub(super) fn __almd_meter_tick(cost: i64) {
    __almd_charge(0, cost, false);
    __almd_meter_judge();
}
pub(super) fn __almd_meter_tick_len(len: usize) {
    __almd_charge_dyn(0, len as i64, false);
    __almd_meter_judge();
}
pub(super) fn __almd_meter_region<T>(timed: bool, body: impl FnOnce() -> T) -> Option<T> {
    let saved = __ALMD_T_DEADLINE.with(|d| d.get());
    let ran = std::panic::catch_unwind(std::panic::AssertUnwindSafe(body));
    if timed { __almd_wall_landed(saved, ran) } else { __almd_wall_passed(ran, __almd_budget_exhausted) }
}
pub(super) struct __AlmdMeterIter<I>(I);
impl<I: Iterator> Iterator for __AlmdMeterIter<I> {
    type Item = I::Item;
    fn next(&mut self) -> Option<I::Item> {
        __almd_meter_tick(1);
        self.0.next()
    }
}
pub(super) fn __almd_meter_iter<I: IntoIterator>(it: I) -> __AlmdMeterIter<I::IntoIter> {
    __AlmdMeterIter(it.into_iter())
}
";

/// The deterministic meter the standard codegen's own charges call (#3673):
/// the v1 render's meter shims — the same fuel, budget and deadline
/// arithmetic its regions run — and the charge-site entry points, in a module
/// the CLI appends to the codegen's output. The meter prims the region
/// desugars call are exported under their runtime names.
pub fn native_meter_runtime() -> String {
    use crate::render_native_shims::{BUDGET_SHIM, CHARGE_DYN_SHIM, CHARGE_SHIM, COUNTER_SHIM, CUT_SHIM, FUEL_LT0_SHIM, RACE_SHIM, TIMEOUT_SHIM};
    let shims = [COUNTER_SHIM, CHARGE_SHIM, CHARGE_DYN_SHIM, CUT_SHIM, FUEL_LT0_SHIM, BUDGET_SHIM.as_str(), TIMEOUT_SHIM.as_str(), RACE_SHIM].join("\n\n");
    let module = "__almd_meter";
    let mut out = format!(
        "\n// The deterministic meter of the standard codegen's own charges (#3673).\nmod {module} {{\n#![allow(unused_variables, unused_mut, dead_code, non_snake_case, non_upper_case_globals)]\nuse super::{{almide_race_abandon, almide_race_at, almide_race_claim, almide_race_close, almide_race_hold, almide_race_open, almide_race_outer, almide_race_over, almide_race_release, almide_wait_lost, almide_wait_race, almide_wait_set, AlmideRace, AlmideWait}};\n{shims}\n{METER_ENTRY_POINTS}"
    );
    let prims = meter_prim_exports(&shims);
    for (prim, sig_and_body) in &prims {
        out.push_str(&format!("pub(super) fn {prim}{sig_and_body}\n"));
    }
    out.push_str("}\n");
    let entry_points = [
        "__almd_meter_tick",
        "__almd_wait_after",
        "__almd_wait_before",
        "__almd_meter_tick_len",
        "__almd_meter_iter",
        "__almd_meter_region",
        "__almd_race_region",
    ];
    let names: Vec<&str> = prims.iter().map(|(p, _)| p.as_str()).chain(entry_points).collect();
    out.push_str(&format!("use self::{module}::{{{}}};\n", names.join(", ")));
    out
}

fn wall_race() -> LowerError {
    LowerError::at(None, "native: `fan.min` over a duration runs its arms on threads a splice of its regions does not start")
}

/// Render the metered regions of `source` as a module the standard codegen's
/// output links (#3669). Refuses — a wall the caller reports — when a region,
/// or a fn a region reaches, is outside the native render's subset.
pub fn try_render_metered_splice(source: &str) -> Result<String, LowerError> {
    crate::charge_probe::reset_budget_used();
    let _strict = crate::lower::StrictValuesGuard::set(true);
    let _owned_tco = crate::lower::OwnedTcoSlotsGuard::set(true);
    let ir = source_to_ir_with(source, &[])?;
    crate::charge_probe::note_program_regions(almide_ir::meter_plan::program_has_regions(&ir));
    let record_layouts = crate::lower::build_record_layouts(&ir.type_decls);
    let variant_layouts = crate::lower::build_variant_layouts(&ir.type_decls);
    if almide_ir::runtime_use::uses_a_race(&ir) {
        return Err(wall_race());
    }
    let roots = metered_region_roots(&ir)?;
    if let Some(f) = ir.functions.iter().find(|f| f.is_effect && f.name.as_str().starts_with(almide_ir::runtime_use::REGION_BODY_PREFIX)) {
        return Err(LowerError::at(f.body.span, format!(
            "native: the region body `{}` does I/O, whose state the splice module does not share",
            f.name
        )));
    }
    if let Some(f) = crate::charge_probe::region_reaching_callback(&ir) {
        let span = ir.functions.iter().find(|g| g.name.as_str() == f).and_then(|g| g.body.span);
        return Err(LowerError::at(span, format!(
            "native: metered region fn `{f}` hands a callback on, which the v1 meter does not charge as the meter plan does"
        )));
    }
    let mut functions = lower_region_closure(&ir, &roots, &record_layouts, &variant_layouts)?;
    if let Some(f) = functions.iter().find(|f| recurses_on_a_heap_arg(f)) {
        return Err(LowerError::at(None, format!(
            "native: fn `{}` passes a heap value to its own tail call — no loop conversion on this render (#3550)",
            f.name
        )));
    }
    rewrite_native_result_windows(&ir, &mut functions);
    rewrite_native_result_str_windows(&ir, &mut functions);
    rewrite_native_option_windows(&ir, &[], &mut functions);
    let mut sigs = build_native_sig_table(&ir, &functions, &record_layouts, &variant_layouts, &|_| true)?;
    let exempt = crate::charge_probe::entry_exempt_set(&ir);
    for (clone, base) in crate::charge_probe::insert_probe_charges(&mut functions, &exempt, &Default::default()) {
        if let Some(sig) = sigs.get(base.as_str()).cloned() {
            sigs.insert(clone, sig);
        }
    }
    crate::alias_safety::elide_unaliased_make_unique(&mut functions);
    let program = MirProgram { functions, exports: Vec::new(), mutable_global_count: 0 };
    crate::native_closure_decl::set(std::iter::empty(), Default::default());
    let items = crate::render_native::render_native_items(&program, &sigs)?;
    Ok(wrap_metered_splice(&items, &roots))
}

#[cfg(test)]
mod race_shim_tests {
    #[test]
    fn the_meter_answers_every_step_of_a_race() {
        let meter = super::native_meter_runtime();
        for shim in ["__almd_race_open", "__almd_race_go", "__almd_race_enter", "__almd_race_exit", "__almd_race_claim", "__almd_race_close"] {
            let step = shim.strip_prefix("__almd_race_").expect("a step");
            assert!(meter.contains(&format!("pub(super) fn {}(", almide_ir::runtime_use::race_prim(step))), "{step}");
            assert!(meter.contains(&format!("{{ {shim}(")), "{step}");
        }
    }
}
