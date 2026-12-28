type NativeCert = (String, String, String);

type NativeRenderParts = (String, Vec<NativeCert>, Vec<crate::MirFunction>);

fn dump_native_mir_if_requested(source: &str) {
    use std::io::Write;
    if !almide_base::env::flag("ALMIDE_DUMP_MIR") {
        return;
    }
    if let Ok(dump) = debug_dump_mir(source) {
        let _ = writeln!(std::io::stderr(), "{dump}");
    }
}

fn native_struct_tuples(
    ir: &almide_ir::IrProgram,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Vec<almide_lang::types::Ty> {
    let mut ts = Vec::new();
    let abi = almide_ir::effect_abi::effect_abi_facts(ir);
    for f in &ir.functions {
        f.params.iter().for_each(|p| crate::render_native_rec::collect_tuples(&p.ty, &mut ts));
        crate::render_native_rec::collect_tuples(&f.ret_ty, &mut ts);
        if abi.auto_wrap.contains(f.name.as_str()) {
            crate::render_native_rec::collect_tuples(&almide_lang::types::Ty::result(f.ret_ty.clone(), almide_lang::types::Ty::String), &mut ts);
        }
    }
    for (_, fs) in record_layouts.values() {
        fs.iter().for_each(|(_, t)| crate::render_native_rec::collect_tuples(t, &mut ts));
    }
    for l in variant_layouts.by_type.values() {
        l.cases.iter().flat_map(|c| c.fields.iter()).for_each(|(_, t)| crate::render_native_rec::collect_tuples(t, &mut ts));
    }
    collect_local_native_types(ir, &mut ts);
    ts
}

fn collect_local_native_types(ir: &almide_ir::IrProgram, ts: &mut Vec<almide_lang::types::Ty>) {
    let empty = std::collections::HashSet::new();
    let mut live: std::collections::HashSet<_> = ir.functions.iter()
        .flat_map(|f| f.params.iter().map(|p| p.var))
        .chain(ir.top_lets.iter().map(|t| t.var)).collect();
    for body in ir.functions.iter().map(|f| &f.body).chain(ir.top_lets.iter().map(|t| &t.value)) {
        live.extend(almide_ir::free_vars::bound_vars(body));
        live.extend(almide_ir::free_vars::free_vars(body, &empty));
    }
    for (id, info) in ir.var_table.entries.iter().enumerate() {
        if !live.contains(&almide_ir::VarId(id as u32)) { continue; }
        let mut found = Vec::new();
        crate::render_native_rec::collect_tuples(&info.ty, &mut found);
        for t in found {
            if !ts.contains(&t) {
                ts.push(t);
            }
        }
    }
    for f in &ir.functions { collect_expr_native_types(&f.body, ts); }
    for t in &ir.top_lets { collect_expr_native_types(&t.value, ts); }
}

fn collect_expr_native_types(expr: &almide_ir::IrExpr, ts: &mut Vec<almide_lang::types::Ty>) {
    use almide_ir::IrVisitor;
    struct Types<'a>(&'a mut Vec<almide_lang::types::Ty>);
    impl IrVisitor for Types<'_> {
        fn visit_expr(&mut self, expr: &almide_ir::IrExpr) {
            crate::render_native_rec::collect_tuples(&expr.ty, self.0);
            if matches!(expr.kind, almide_ir::IrExprKind::MapLiteral { .. }) {
                if let almide_lang::types::Ty::Applied(almide_lang::types::constructor::TypeConstructorId::Map, args) = &expr.ty {
                    if args.len() == 2 {
                        crate::render_native_rec::collect_tuples(
                            &almide_lang::types::Ty::list(almide_lang::types::Ty::Tuple(args.clone())), self.0);
                    }
                }
            }
            almide_ir::walk_expr(self, expr);
        }
    }
    Types(ts).visit_expr(expr);
}

fn prepare_native_top_lets(ir: &mut almide_ir::IrProgram) {
    if !almide_ir::meter_plan::program_has_regions(ir) {
        let self_inline = !almide_base::env::flag("ALMIDE_SELF_INLINE_OFF");
        for f in ir.functions.iter_mut() {
            if !(self_inline && almide_ir::self_inline::rewrite(f, &mut ir.var_table)) {
                almide_ir::accum_tre::rewrite(f, &mut ir.var_table);
            }
        }
    }
    let mut top_vars: std::collections::HashSet<_> = ir.top_lets.iter()
        .filter(|tl| !tl.mutable).map(|tl| tl.var).collect();
    loop {
        let remove: Vec<_> = ir.top_lets.iter()
            .filter(|tl| top_vars.contains(&tl.var) && !total_const_init(&tl.value, &top_vars))
            .map(|tl| tl.var).collect();
        if remove.is_empty() { break; }
        for id in remove { top_vars.remove(&id); }
    }
    let mut eager = false;
    for tl in ir.top_lets.iter_mut() {
        if !tl.mutable && !top_vars.contains(&tl.var) {
            tl.mutable = true;
            eager = true;
        }
    }
    if eager {
        crate::lower::install_effect_abi_facts(ir);
    }
    let order = almide_ir::top_let_storage::dependency_init_order(ir, &std::collections::HashMap::new());
    let positions: std::collections::HashMap<_, _> = order.into_iter().enumerate()
        .map(|(i, id)| (id, i)).collect();
    ir.top_lets.sort_by_key(|tl| positions.get(&tl.var).copied().unwrap_or(usize::MAX));
    if let Some(init) = synthesize_slot_init(ir) {
        ir.functions.push(init);
    }
}

fn lower_native_functions(
    ir: &almide_ir::IrProgram,
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Result<Vec<crate::MirFunction>, LowerError> {
    let globals: std::collections::HashMap<_, _> = ir.top_lets.iter().map(|tl| (tl.var, tl.ty.clone())).collect();
    let global_inits: std::collections::HashMap<_, _> =
        ir.top_lets.iter().map(|tl| (tl.var, tl.value.clone())).collect();
    let mut functions = Vec::new();
    for func in &ir.functions {
        if func.is_test {
            continue;
        }
        native_sig_subset_check(func, record_layouts, variant_layouts)?;
        let all = crate::lower::lower_function_all_with_globals(
            func,
            &globals,
            &global_inits,
            record_layouts,
            variant_layouts,
        )
        .map_err(|e| {
            LowerError::Unsupported(format!("native: fn `{}`: {e:?}", func.name))
        })?;
        functions.extend(all);
    }
    Ok(functions)
}

fn rewrite_native_linked_mir(
    ir: &almide_ir::IrProgram,
    linked: &[LinkedSelfHost],
    functions: &mut [crate::MirFunction],
    host_results: &NativeHostResults,
    test_harness: bool,
) -> Result<(), LowerError> {
    if let Some(f) = functions.iter().find(|f| recurses_on_a_heap_arg(f)) {
        return Err(LowerError::Unsupported(format!(
            "native: fn `{}` passes a heap value to its own tail call — no loop conversion on this render (#3550)",
            f.name
        )));
    }
    for f in functions.iter_mut() {
        crate::native_unread_closure::elide(f);
    }
    rewrite_native_result_windows_over(
        ir.functions.iter().chain(linked.iter().flat_map(|l| l.ir.functions.iter())),
        functions,
        host_results,
    );
    rewrite_native_result_str_windows_over(ir.functions.iter().chain(linked.iter().flat_map(|l| l.ir.functions.iter())), functions);
    rewrite_native_option_windows(ir, linked, functions);
    crate::native_slot_rewrite::rewrite_slot_ops(functions, crate::lower::mutable_global_slot_count());
    for f in functions.iter_mut() {
        crate::native_narrow_rewrite::rewrite_narrow_ops(f)?;
        crate::render_native_addr::sink_guarded_payload_reads(f);
    }
    call_slot_init_from_main(functions);
    if !test_harness && !functions.iter().any(|f| f.name == "main") {
        return Err(LowerError::Unsupported(
            "native: main is outside the MIR-lowering subset".into(),
        ));
    }
    Ok(())
}

fn native_heap_slots(
    functions: &[crate::MirFunction],
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> std::collections::BTreeMap<u32, crate::render_native::NTy> {
    if crate::fan_native::reaches_global_slots(functions) {
        return Default::default();
    }
    crate::lower::mutable_global_slot_types()
        .into_iter()
        .filter(|(_, t)| crate::lower::is_heap_ty(t))
        .filter_map(|(slot, t)| {
            let k = native_sig_kind(&t, record_layouts, variant_layouts)?;
            let nty = crate::render_native_closure::owned_nty(k);
            Some((slot, nty))
        })
        .collect()
}

fn call_slot_init_from_main(functions: &mut [crate::MirFunction]) {
    if !functions.iter().any(|f| f.name == SLOT_INIT) {
        return;
    }
    if let Some(main) = functions.iter_mut().find(|f| f.name == "main") {
        main.ops.insert(
            0,
            crate::Op::CallFn { dst: None, name: SLOT_INIT.to_string(), args: vec![], result: None },
        );
    }
}

fn native_sigs_with_linked(
    ir: &almide_ir::IrProgram,
    functions: &[crate::MirFunction],
    linked: &[LinkedSelfHost],
    record_layouts: &crate::lower::RecordLayouts,
    variant_layouts: &crate::lower::VariantLayouts,
) -> Result<crate::render_native::NativeSigs, LowerError> {
    crate::render_native_rec::extend_with(&crate::lambda_sigs::declared_types());
    crate::render_native_rec::install_cell_types();
    let mut sigs = build_native_sig_table(ir, functions, record_layouts, variant_layouts, &|_| true)?;
    let rendered = |name: &str| functions.iter().any(|f| f.name == name);
    for l in linked {
        for (name, sig) in build_native_sig_table(&l.ir, &[], &l.record_layouts, &l.variant_layouts, &rendered)? {
            sigs.entry(name).or_insert(sig);
        }
    }
    Ok(sigs)
}

fn insert_native_probe_charges(
    ir: &almide_ir::IrProgram,
    functions: &mut Vec<crate::MirFunction>,
    sigs: &mut crate::render_native::NativeSigs,
    library: &std::collections::BTreeSet<String>,
) -> Result<(), LowerError> {
    if let Some(f) = crate::charge_probe::region_reaching_function_value(functions) {
        return Err(LowerError::at(None, format!(
            "native: metered region fn `{f}` calls a function value, which the charge probe does not charge as the program's own meter does"
        )));
    }
    let exempt = crate::charge_probe::entry_exempt_set(ir);
    for (clone, base) in crate::charge_probe::insert_probe_charges(functions, &exempt, library) {
        if let Some(sig) = sigs.get(base.as_str()).cloned() {
            sigs.insert(clone, sig);
        }
    }
    Ok(())
}

fn native_ownership_certs(
    functions: &[crate::MirFunction],
    runtime_sites: &std::collections::BTreeMap<(String, usize), String>,
) -> Vec<NativeCert> {
    let mut certs: Vec<NativeCert> = functions
        .iter()
        .map(|f| ("ownership".to_string(), f.name.to_string(), crate::certificate::ownership_certificate(f)))
        .collect();
    certs.push((
        "native-calls".to_string(),
        "program".to_string(),
        crate::certificate::native_calls_witness_with(functions, runtime_sites),
    ));
    certs
}

fn render_native_with_runtime_hofs(
    program: &mut MirProgram,
    sigs: &crate::render_native::NativeSigs,
    linked: &std::collections::BTreeSet<String>,
    runtime: &std::collections::BTreeSet<String>,
) -> Result<String, LowerError> {
    let first = render_native_hof_pass(program, sigs, linked, runtime);
    if first.is_ok() { return first; }
    let mut runtime = runtime.clone();
    runtime.extend(linked.iter().filter(|n| !program.functions.iter().any(|f| f.name == **n)).cloned());
    let recs = crate::render_native_rec::snapshot();
    crate::native_hof::reset(runtime.clone(), Default::default());
    let refused = crate::render_native::refused_native_bodies(program, sigs, linked);
    crate::render_native_rec::restore(recs);
    let refused = refused?;
    if refused.is_empty() { return first; }
    let roots = program.functions.iter().filter(|f| !linked.contains(&f.name))
        .map(|f| f.name.clone()).collect();
    let mut routed = crate::native_link_routes::route(&mut program.functions, &roots, &refused)?;
    if routed.is_empty() { return first; }
    routed.extend(runtime.iter().cloned());
    render_native_hof_pass(program, sigs, linked, &routed)
}

fn render_native_hof_pass(
    program: &mut MirProgram,
    sigs: &crate::render_native::NativeSigs,
    linked: &std::collections::BTreeSet<String>,
    runtime: &std::collections::BTreeSet<String>,
) -> Result<String, LowerError> {
    crate::native_hof::reset(runtime.clone(), Default::default());
    let recs = crate::render_native_rec::snapshot();
    let first = crate::render_native::try_render_native_program(program, sigs);
    let sites = crate::native_hof::sites();
    if sites.is_empty() {
        return first;
    }
    let mut dropped = crate::native_hof::prune(&mut program.functions, linked, &sites);
    let elided = crate::native_hof::elidable(&program.functions, &sites);
    if dropped.is_empty() && elided.is_empty() {
        return first;
    }
    crate::render_native_rec::restore(recs);
    dropped.extend(runtime.iter().cloned());
    crate::native_hof::reset(dropped, elided);
    crate::render_native::try_render_native_program(program, sigs)
}

fn render_native_parts(source: &str) -> Result<NativeRenderParts, LowerError> {
    dump_native_mir_if_requested(source);
    render_native_parts_with(|| program_to_ir_mode(parse_or_wall(source)?, &[], true))
}

/// Reuse an entry already parsed without recovery errors. The caller must reject
/// parser diagnostics before calling; native checking and preparation remain shared.
pub fn try_render_rust_program(source: &str, program: almide_lang::ast::Program) -> Result<String, LowerError> {
    dump_native_mir_if_requested(source);
    render_native_parts_with(|| program_to_ir_mode(program, &[], true)).map(|(rust, _, _)| rust)
}

/// Render the CLI's checked, unoptimized IR. The caller must have rejected
/// entry/module diagnostics and enforced its project gates before calling.
/// This consumes the same frontend environment that produced the IR: module
/// identities, convention methods and inferred types must not be reconstructed.
pub fn try_render_rust_checked_certified(
    source: &str,
    ir: almide_ir::IrProgram,
    checker: Checker,
) -> Result<(String, Vec<NativeCert>), LowerError> {
    dump_native_mir_if_requested(source);
    render_native_parts_with(|| prepare_checked_ir(ir, checker, true))
        .map(|(rust, certs, _)| (rust, certs))
}

/// The checked frontend route with the project's filesystem policy. Scope
/// guards and their trusted host support are emitted before artifact binding.
pub fn try_render_rust_checked_scoped_certified(
    source: &str,
    ir: almide_ir::IrProgram,
    checker: Checker,
    fs_roots: Option<Vec<String>>,
) -> Result<(String, Vec<NativeCert>), LowerError> {
    let _scope = crate::native_fs_scope::ScopeGuard::enter(fs_roots);
    try_render_rust_checked_certified(source, ir, checker)
}

fn render_native_parts_with(prepare: impl FnOnce() -> Result<almide_ir::IrProgram, LowerError>) -> Result<NativeRenderParts, LowerError> {
    render_native_parts_for(prepare, false)
}

/// Native test-body preparation, with libtest framing bound into the returned
/// artifact. The CLI switches to this route only after its full harness gates.
pub fn try_render_rust_checked_tests_certified(
    source: &str,
    mut ir: almide_ir::IrProgram,
    checker: Checker,
    fs_roots: Option<Vec<String>>,
) -> Result<(String, Vec<NativeCert>), LowerError> {
    dump_native_mir_if_requested(source);
    let plan = crate::native_test_harness::Plan::prepare(&mut ir);
    let _entries = plan.enter();
    let _assertions = crate::native_test_assert::Scope::enter();
    let _scope = crate::native_fs_scope::ScopeGuard::enter(fs_roots);
    let (mut rust, certs, functions) = render_native_parts_for(|| {
        let mut ir = prepare_checked_ir(ir, checker, true)?;
        plan.promote(&mut ir)?;
        Ok(ir)
    }, true)?;
    rust.push_str(&plan.render(&functions)?);
    Ok((rust, certs))
}

fn render_native_parts_for(prepare: impl FnOnce() -> Result<almide_ir::IrProgram, LowerError>, test_harness: bool) -> Result<NativeRenderParts, LowerError> {
    let _foreign_originals = crate::native_foreign::OriginalScope::enter();
    let _inout = crate::native_inout::ProgramScope::enter();
    let _error_displays = crate::native_display::ErrorDisplayScope::enter();
    crate::charge_probe::reset_budget_used();
    crate::lambda_sigs::clear();
    crate::option_blocks::clear();
    let _strict = crate::lower::StrictValuesGuard::set(true);
    let _declared_routes = crate::lower::registry_sig::DeclaredRouteGuard::set(|name| crate::native_floor::declared(name).is_some() || crate::native_hof::declared_call(name) || crate::native_parallel_maps::declared_call(name));
    let _owned_tco = crate::lower::OwnedTcoSlotsGuard::set(true);
    let ir = {
        let _slots = SlotHeldGlobalsGuard::set(true);
        prepare()?
    };
    crate::charge_probe::note_program_regions(almide_ir::meter_plan::program_has_regions(&ir));
    crate::native_foreign::check_exports(&ir)?;
    let mut ir = native_bundled::lower_list_patterns(ir);
    crate::native_fn_aliases::expand(&mut ir);
    crate::native_never::expand(&mut ir);
    if test_harness {
        crate::native_test_panic::outline(&mut ir);
        crate::native_test_assert::outline(&mut ir);
    }
    crate::native_defaults::expand(&mut ir);
    crate::native_index_source::expand(&mut ir);
    crate::native_nested_places::expand(&mut ir);
    crate::native_mutation_places::expand(&mut ir);
    crate::native_map_upsert::expand(&mut ir);
    crate::native_group_count::expand(&mut ir);
    crate::native_reduce_fusion::expand(&mut ir);
    crate::native_range_loops::expand(&mut ir);
    native_bundled::snapshot_range_bounds(&mut ir);
    crate::native_invariant_eq::expand(&mut ir);
    almide_codegen::pass_region_window_native::native_region_windows(&mut ir);
    let windows = crate::native_region_window::window_fns(&ir);
    let mut ir = crate::fan_native::lift_fan_arms(ir)?;
    if let Some(f) = crate::charge_probe::region_reaching_callback(&ir) {
        let span = ir.functions.iter().find(|g| g.name.as_str() == f).and_then(|g| g.body.span);
        return Err(LowerError::at(span, format!(
            "native: metered region fn `{f}` hands a callback on, which the v1 meter does not charge as the meter plan does"
        )));
    }
    let record_layouts = crate::lower::build_record_layouts(&ir.type_decls);
    let variant_layouts = crate::lower::build_variant_layouts(&ir.type_decls);
    crate::native_display::expand(&mut ir, &record_layouts, &variant_layouts);
    crate::native_patterns::expand(&mut ir, &variant_layouts);
    crate::native_eq_helpers::expand(&mut ir, &record_layouts, &variant_layouts);
    crate::native_map_eq::expand(&mut ir);
    let _order = crate::render_native_rec::install_declared_order(&ir.type_decls);
    let _records = crate::render_native_rec::install_derived(
        &record_layouts,
        &variant_layouts,
        native_struct_tuples(&ir, &record_layouts, &variant_layouts),
        ir.codegen_annotations.region_enums.iter().cloned().collect(),
    );
    if !ir.modules.is_empty() {
        return Err(LowerError::Unsupported(
            "native: multi-module program — outside rung 1".into(),
        ));
    }
    let mut ir = ir;
    let _foreign = crate::native_foreign::Scope::enter(&ir);
    let _callback_types = crate::native_callbacks::HostTypes::enter(&ir);
    prepare_native_top_lets(&mut ir);
    let _fusion = crate::native_fusion::Scope::enter(&ir);
    let _decode_slots = crate::native_decode_hint::Scope::enter(&ir);
    let mut functions = lower_native_functions(&ir, &record_layouts, &variant_layouts)?;
    let own: std::collections::BTreeSet<String> = functions.iter().map(|f| f.name.clone()).collect();
    let (linked, runtime, host_results) = link_native_self_host(&mut functions, &ir)?;
    let linked_names: std::collections::BTreeSet<String> =
        functions.iter().filter(|f| !own.contains(&f.name)).map(|f| f.name.clone()).collect();
    crate::render_native_rec::extend_with(&crate::lambda_sigs::declared_types());
    crate::native_slot_rewrite::set_heap_slots(native_heap_slots(&functions, &record_layouts, &variant_layouts));
    crate::native_slot_takes::set_quiet(&[]);
    crate::native_identity_calls::inline(&mut functions);
    rewrite_native_linked_mir(&ir, &linked, &mut functions, &host_results, test_harness)?;
    let mut sigs = native_sigs_with_linked(&ir, &functions, &linked, &record_layouts, &variant_layouts)?;
    insert_native_probe_charges(&ir, &mut functions, &mut sigs, &linked_names)?;
    crate::alias_safety::elide_unaliased_make_unique(&mut functions);
    crate::native_borrowed_slots::rewrite(&mut functions, &sigs);
    let before_modes = functions.clone();
    crate::native_move_params::rewrite(&mut functions, &own, &sigs);
    crate::native_region_window::bracket_windows(&mut functions, &windows)?;
    crate::native_slot_takes::delay_publications(&mut functions)?;
    crate::native_slot_takes::set_quiet(&functions);
    let mut program = MirProgram {
        functions,
        exports: Vec::new(),
        mutable_global_count: 0,
    };
    crate::native_closure_decl::set(
        ir.functions.iter().chain(linked.iter().flat_map(|l| l.ir.functions.iter())),
        linked_names.clone(),
    );
    let _entry = crate::native_entry::EntryGuard::set(ir.functions.iter().any(|f| f.name.as_str() == "main" && f.is_effect));
    let initial_records = crate::render_native_rec::snapshot();
    crate::native_inout::register_lowered(&program.functions);
    let mut rust = render_native_with_runtime_hofs(&mut program, &sigs, &linked_names, &runtime)?;
    if program.functions.len() < before_modes.len() {
        let retained: std::collections::BTreeSet<_> = program.functions.iter().map(|f| f.name.clone()).collect();
        let mut fresh: Vec<_> = before_modes.into_iter().filter(|f| retained.contains(&f.name)).collect();
        crate::render_native_rec::restore(initial_records);
        crate::native_move_params::rewrite(&mut fresh, &own, &sigs);
        crate::native_region_window::bracket_windows(&mut fresh, &windows)?;
        crate::native_slot_takes::delay_publications(&mut fresh)?;
        crate::native_slot_takes::set_quiet(&fresh);
        program.functions = fresh;
        let mut routed = runtime.clone();
        routed.extend(linked_names.iter().filter(|n| !retained.contains(*n)).cloned());
        rust = render_native_with_runtime_hofs(&mut program, &sigs, &linked_names, &routed)?;
    }
    let callbacks = crate::native_callbacks::render(&ir, &sigs, &rust)?;
    rust.push_str(&callbacks);
    rust.push_str(&crate::native_foreign::render_exports(&ir, &sigs, &program.functions)?);
    let mut certs = native_ownership_certs(&program.functions, &crate::native_hof::sites());
    for (name, w) in crate::render_native_bounds::take() {
        certs.push(("bounds".to_string(), name, w));
    }
    Ok((rust, certs, program.functions))
}

#[cfg(test)]
#[path = "native_callback_host_test.rs"]
mod callback_adapter_tests;

#[cfg(test)]
mod reachable_callback_modes_tests {
    #[test]
    fn a_runtime_fold_takes_its_accumulator_after_unreachable_callers_are_pruned() {
        std::thread::Builder::new().stack_size(512 << 20).spawn(|| {
            let source = r#"import json

fn path_of(d: Int) -> value.Path = list.range(0, d) |> list.fold(
  value.root(),
  (acc, _i) => value.key(acc, "k"),
)

fn nest(d: Int) -> Value = list.range(0, d) |> list.fold(
  value.int(1),
  (acc, _i) => value.array([acc]),
)

fn show(r: Result[Value, String]) -> String = match r {
  ok(v) => "ok ${string.len(json.stringify(v))} ${json.parse(json.stringify(v)) |> result.is_ok}",
  err(e) => "err ${e}",
}

effect fn main() -> Unit = {
  let doc = json.parse("{\"a\": [1, 2]}")!
  println("path 1000: " + show(value.set_path(doc, path_of(1000), value.int(1))))
  println("root + 1000 deep: " + show(value.set_path(doc, value.root(), nest(1000))))
  println("path 500 + 500 deep: " + show(value.set_path(doc, path_of(500), nest(500))))
}
"#;
            let (_, _, functions) = super::render_native_parts(source).expect("the source renders");
            for name in ["__lambda_path_of_0", "__lambda_nest_0"] {
                let f = functions.iter().find(|f| f.name == name).expect("the named fn is rendered");
                assert!(!f.owned_params.contains(&f.params[0].value), "the environment stays borrowed");
                assert!(f.owned_params.contains(&f.params[1].value), "{name} must take the growing accumulator");
            }
        }).expect("spawn the big-stack thread").join().expect("the big-stack thread did not panic");
    }
}
