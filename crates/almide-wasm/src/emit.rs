use std::collections::{HashMap, HashSet};

use almide_ir::IrProgram;

use crate::decline_site::DeclineSite;
use crate::types_table::TypeTable;
use crate::*;

#[path = "emit_decls.rs"]
mod decls_rec;

/// #2865: package modules keyed like a compiler namespace (a pre-pass of the
/// leg's front; its display half is read by [`fn_site`] below).
#[path = "package_keys.rs"]
pub mod package_keys;

#[path = "eta.rs"]
mod eta;
#[path = "front_desugar.rs"]
pub(crate) mod front_desugar;
/// #1315: source lines of the emitted code, and their DWARF form.
#[path = "debug_lines.rs"]
pub mod debug_lines;
/// #5509 stage 0: `--explain-copies`, the places a block may be copied.
#[path = "copy_sites.rs"]
pub mod copy_sites;

/// Emit a core wasm module for `ir`, or say precisely why not yet.
/// Two passes: the first loads the WHOLE linked registry graph (so
/// resolution and the refusal BFS see everything) and reports which
/// program fns main actually reaches; when dead fns exist, a second
/// pass re-emits with ONLY the reachable set in the table — real
/// dead-code elimination (the type/decl/stub bookkeeping of a dead
/// registry graph once quadrupled a small module).
pub fn emit_program(ir: &IrProgram) -> Result<Vec<u8>, EmitError> {
    emit_program_with_ops(ir).map(|(b, _)| b)
}

/// [`emit_program`] plus the set of `almide.fs_call` HOST OP numbers the
/// emitted module spells (#1423/#1710): the build path audits it against
/// the stock p1 shim's served set BEFORE shipping — an op the shim cannot
/// serve refuses at build time with its name, never as a runtime refusal
/// on a runtime the developer never ran (the env.set lesson, 2026-08-31).
pub fn emit_program_with_ops(
    ir: &IrProgram,
) -> Result<(Vec<u8>, std::collections::BTreeSet<i32>), EmitError> {
    emit_with_ops(ir, false)
}

/// Library ABI: `_start` initializes globals; every public function must
/// export successfully. Ordinary program emission still requires `main`.
pub fn emit_library_with_ops(
    ir: &IrProgram,
) -> Result<(Vec<u8>, std::collections::BTreeSet<i32>), EmitError> {
    emit_with_ops(ir, true)
}

fn advance(cur: &mut std::borrow::Cow<'_, IrProgram>, pass: impl FnOnce(&IrProgram) -> Option<IrProgram>) {
    if let Some(p) = pass(cur) {
        *cur = std::borrow::Cow::Owned(p);
    }
}

fn emit_with_ops(ir: &IrProgram, library: bool) -> Result<(Vec<u8>, std::collections::BTreeSet<i32>), EmitError> {
    let mut cur: std::borrow::Cow<'_, IrProgram> = std::borrow::Cow::Borrowed(ir);
    advance(&mut cur, crate::extern_region::lend_region_params);
    advance(&mut cur, crate::extern_region::wrap_region_exports);
    advance(&mut cur, crate::extern_region::split_region_params);
    advance(&mut cur, crate::newtype::erase_transparent_aliases);
    if let Some(p) = crate::placed_bufs::inline_placed(&cur)? {
        cur = std::borrow::Cow::Owned(p);
    }
    advance(&mut cur, front_desugar::desugar);
    advance(&mut cur, crate::inline_calls::inline_checked_readers);
    advance(&mut cur, crate::guard_callback::keep_guards_in_their_lambda);
    advance(&mut cur, eta::eta_expand_callbacks);
    advance(&mut cur, crate::mut_inline::inline_mut_loop_sites);
    advance(&mut cur, crate::scalar_answer::answer_scalars_by_register);
    advance(&mut cur, crate::equal_run::prefix_equal_runs);
    advance(&mut cur, crate::cut_points::check_after_calls);
    cur = std::borrow::Cow::Owned(crate::arg_temps::bind_native_temporaries(cur.into_owned()));
    advance(&mut cur, accumulate_binary_recursion);
    advance(&mut cur, crate::inline_calls::inline_small_scalar_calls);
    advance(&mut cur, crate::fan_par::route);
    let ir: &IrProgram = &cur;
    crate::placed_bufs::audit(ir)?;
    use crate::witness::{mark_pass as mark, mark_shipped as ship};
    crate::decline_site::set(None);
    mark(1);
    let first = emit_program_pass(ir, None, library, true, None)?;
    let keep = (first.visited.len() < first.total).then_some(&first.visited);
    let (bounded, bounded_pass) = match keep {
        Some(k) => {
            mark(2);
            (emit_program_pass(ir, Some(k), library, true, Some(&first.trusted))?, 2)
        }
        None => (first.clone(), 1),
    };
    if !bounded.bounded_fired {
        ship(bounded_pass);
        debug_lines::publish(&bounded.lines, ir);
        crate::copy_sites::publish(ir);
        return Ok((bounded.bytes, bounded.ops));
    }
    mark(crate::witness::CHECKED_PASS);
    let checked = emit_program_pass(ir, keep, library, false, Some(&first.trusted))?;
    let best = if bounded.bytes.len() < checked.bytes.len() {
        ship(bounded_pass);
        bounded
    } else {
        ship(crate::witness::CHECKED_PASS);
        checked
    };
    debug_lines::publish(&best.lines, ir);
    crate::copy_sites::publish(ir);
    Ok((best.bytes, best.ops))
}

fn accumulate_binary_recursion(ir: &IrProgram) -> Option<IrProgram> {
    use almide_ir::accum_tre;
    let any = ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter()));
    if !any.clone().any(accum_tre::is_candidate) || fuel::program_has_regions(ir) {
        return None;
    }
    let mut out = ir.clone();
    let peel = !almide_base::env::flag("ALMIDE_SELF_PEEL_OFF");
    for f in out.functions.iter_mut() {
        if accum_tre::rewrite(f, &mut out.var_table) && peel {
            almide_ir::self_peel::peel(f, &mut out.var_table);
        }
    }
    for m in out.modules.iter_mut() {
        for f in m.functions.iter_mut() {
            if accum_tre::rewrite(f, &mut m.var_table) && peel {
                almide_ir::self_peel::peel(f, &mut m.var_table);
            }
        }
    }
    Some(out)
}

fn outside_call(body: &almide_ir::IrExpr, module: Option<String>) -> crate::param_take::Caller<'_> {
    crate::param_take::Caller { body, module, params: None }
}

#[derive(Clone)]
struct Pass {
    bytes: Vec<u8>,
    visited: HashSet<usize>,
    total: usize,
    ops: std::collections::BTreeSet<i32>,
    bounded_fired: bool,
    lines: Vec<debug_lines::FnLines>,
    trusted: HashMap<String, Vec<bool>>,
}

fn emit_program_pass(
    ir: &IrProgram,
    keep: Option<&HashSet<usize>>,
    library: bool,
    bounded_lines: bool,
    trusted: Option<&HashMap<String, Vec<bool>>>,
) -> Result<Pass, EmitError> {
    let main = ir.functions.iter().find(|f| f.name.as_str() == "main");
    if main.is_none() && !library {
        return unsup("no main function");
    }
    let empty_main = almide_ir::IrExpr::default();
    let main_body = main.map_or(&empty_main, |f| &f.body);
    let program_fns = collect_program_fns(ir);
    let program_fns: Vec<_> = match keep {
        Some(k) => program_fns
            .into_iter()
            .enumerate()
            .filter(|(i, _)| k.contains(i))
            .map(|(_, f)| f)
            .collect(),
        None => program_fns,
    };
    let types = TypeTable::build(ir);
    let meter = fuel::meter_plan(ir, registry_impl_names());
    let charging = crate::cut_points::fns_inside_regions(ir, &meter);

    let mut table =
        FnTable { by_name: HashMap::new(), impl_index: HashMap::new(), infos: Vec::new() };
    for (i, (f, qual, _space)) in program_fns.iter().enumerate() {
        let (params, ret, refuse) = match fn_signature(f, &types) {
            Ok((p, r)) => (p, r, None),
            Err(reason) => (Vec::new(), None, Some(reason)),
        };
        let (import, refuse) = match imports::extern_import(f, &params, ret, &types) {
            Ok(import) => (import, refuse),
            Err(reason) => (None, refuse.or(Some(reason))),
        };
        if let Some((m, n)) = &import {
            crate::host_exports::note_import(m, n, crate::host_exports::export_ret(ret, &types), crate::fan::js_async::returns_promise(f));
        }
        let key = qual.clone().unwrap_or_else(|| f.name.as_str().to_string());
        if qual.is_some() && registry_impl_names().contains(f.name.as_str()) {
            table.impl_index.insert(f.name.as_str().to_string(), i);
        }
        table.by_name.insert(key, i);
        let param_mut: Vec<bool> = f.params.iter().map(|p| p.is_mut && !f.is_effect).collect();
        table.infos.push(FnInfo {
            wasm_index: F_FN_BASE + i as u32,
            params,
            ret,
            refuse,
            param_owned: Vec::new(),
            yields_address: false,
            param_mut,
            param_mut_decl: f.params.iter().map(|p| p.is_mut).collect(),
            import,
            scoped_entry: f.is_scoped_block_entry(),
            diverges: false,
        });
    }
    let mut callers = vec![outside_call(main_body, None)];
    callers.extend(ir.top_lets.iter().map(|t| outside_call(&t.value, None)));
    callers.extend(ir.modules.iter().flat_map(|m| m.top_lets.iter().map(|t| outside_call(&t.value, Some(m.name.to_string())))));
    for (i, owned) in crate::param_borrow::infer(&program_fns, &table, &types, &callers).into_iter().enumerate() {
        table.infos[i].param_owned = owned;
    }
    for (i, y) in crate::exit_plan::address_yielders(&program_fns, &table).into_iter().enumerate() {
        table.infos[i].yields_address = y;
    }
    for (i, d) in crate::emitter::diverge::diverging_fns(&program_fns, &table).into_iter().enumerate() {
        table.infos[i].diverges = d;
    }
    let main_index = F_FN_BASE + program_fns.len() as u32;
    let region_pure = region::region_pure_fns(ir, &program_fns, &table);

    let mut pool = Pool::new();

    let (global_map, global_decls, init_lets) = build_globals(ir, &types);
    let global_constants = crate::global_constants::literal_divisors(ir);

    let reach = crate::global_reach::global_reach(&program_fns, &table, &global_map);
    let runs_kept_closures = crate::global_reach::runs_kept_closures(ir, &reach, &global_map, &types);
    let outside: Vec<&almide_ir::IrExpr> = std::iter::once(main_body)
        .chain(ir.top_lets.iter().map(|t| &t.value))
        .chain(ir.modules.iter().flat_map(|m| m.top_lets.iter().map(|t| &t.value)))
        .collect();
    let fn_key = |f: &almide_ir::IrFunction, qual: &Option<String>| qual.clone().unwrap_or_else(|| f.name.as_str().to_string());
    let private_mut: Vec<Vec<bool>> = match trusted {
        Some(t) => program_fns.iter().map(|(f, qual, _)| t.get(&fn_key(f, qual)).cloned().unwrap_or_else(|| vec![false; f.params.len()])).collect(),
        None => crate::mut_private::private_mut_params(&program_fns, &table, &outside),
    };
    let trusted_now: HashMap<String, Vec<bool>> =
        program_fns.iter().zip(&private_mut).map(|((f, qual, _), p)| (fn_key(f, qual), p.clone())).collect();
    let placed = crate::placed_bufs::placed_of(ir);
    let work = FnWork {
        region_pure: std::cell::RefCell::new(region_pure),
        global_reach: reach.into(),
        runs_kept_closures,
        private_mut,
        frozen_globals: crate::program_tables::frozen_globals(ir),
        unique_vars: std::iter::once(&ir.var_table)
            .chain(ir.modules.iter().map(|m| &m.var_table))
            .enumerate()
            .flat_map(|(space, vt)| {
                vt.entries.iter().enumerate().filter(|(_, v)| v.unique).map(move |(i, _)| (space as u32, VarId(i as u32)))
            })
            .collect(),
        placed: placed
            .iter()
            .enumerate()
            .flat_map(|(k, p)| p.sites.iter().map(move |(s, v)| ((s.map_or(0, |m| m as u32 + 1), *v), k as u32 + 1)))
            .collect(),
        placed_names: placed.iter().map(|p| p.name.clone()).collect(),
        placed_wide: crate::placed_bufs::wide(),
        placed_len_base: crate::deep_walk::global_base(global_decls.len()),
        ..FnWork::default()
    };
    work.deep_global_base.set(work.placed_len_base + if work.placed_wide { work.placed_names.len() as u32 } else { 0 });
    work.bounded_lines.set(bounded_lines);
    work.split_search_linked.set(crate::string_ext::needs_split_search(
        std::iter::once(main_body)
            .chain(program_fns.iter().map(|f| &f.0.body))
            .chain(ir.top_lets.iter().map(|t| &t.value)),
    ));
    let mut display_helper_calls: std::collections::HashSet<usize> = HashSet::new();
    work.itype_base.set(T_FN_BASE + table.infos.len() as u32);
    work.helper_base.set(F_FN_BASE + table.infos.len() as u32 + 1);

    let mut lowered: Vec<Result<(Function, HashSet<usize>), String>> = Vec::new();
    let var_name = |space: u32, id: VarId| -> Option<String> {
        let vt = if space == 0 { &ir.var_table } else { &ir.modules.get(space as usize - 1)?.var_table };
        vt.entries.get(id.0 as usize).map(|v| v.name.as_str().to_string())
    };
    let mut fn_lambdas: Vec<std::ops::Range<usize>> = Vec::new();
    let mut fail_lines: HashMap<usize, usize> = HashMap::new();
    let mut dbg = debug_lines::PassLines::default();
    for (i, (f, qual, space)) in program_fns.iter().enumerate() {
        let lifted_before = work.lifted.borrow().len();
        'one_fn: {
            if let Some(r) = &table.infos[i].refuse {
                let vars: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
                crate::prim_shape::log_fn(f.name.as_str(), fn_module(qual.as_deref(), f), &vars, &f.body, Some(r));
                lowered.push(Err(r.clone()));
                break 'one_fn;
            }
            if table.infos[i].import.is_some() {
                let mut stub = Function::new([]);
                stub.instructions().unreachable().end();
                if crate::witness::collecting() {
                    let modes = table.infos[i].params.iter().filter(|&&t| crate::rc_ownership::rc_droppable_ty(&types, t));
                    crate::witness::modes::signature(table.infos[i].wasm_index, modes.map(|_| 0).collect());
                }
                lowered.push(Ok((stub, HashSet::new())));
                break 'one_fn;
            }
            let params: Vec<(VarId, SliceTy)> =
                f.params.iter().zip(&table.infos[i].params).map(|(p, &t)| (p.var, t)).collect();
            let ctx = Ctx { table: &table, types: &types, work: &work, globals: &global_map, global_constants: &global_constants, var_name: &var_name };
            let cur_module = fn_module(qual.as_deref(), f);
            let effect_raw = if f.is_effect {
                match slice_ty_of(&f.ret_ty, &types) {
                    Some(SliceTy::Unit) => Some(SliceTy::Unit),
                    Some(SliceTy::Result(..)) => None,
                    other => other,
                }
            } else {
                None
            };
            let metered = charging.contains(f.name.as_str());
            let charges = metered && !cur_module.is_some_and(almide_ir::meter_plan::is_library_module);
            let plan = FnPlan {
                ret: table.infos[i].ret,
                cur_module: cur_module.map(str::to_string),
                effect_raw,
                in_main: false,
                env_captures: None,
                metered,
                charges,
                charge_entry: charges
                    && !meter.exempt.contains(f.name.as_str())
                    && !crate::cut_callbacks::is_outlined_callback(f.name.as_str()),
                var_space: *space,
                name: qual.clone().unwrap_or_else(|| f.name.as_str().to_string()),
                witness_name: Some(
                    qual.clone().unwrap_or_else(|| f.name.as_str().to_string()),
                ),
                self_index: Some(table.infos[i].wasm_index),
                param_owned: Some(table.infos[i].param_owned.clone()),
            };
            crate::decline_site::reset_pending();
            let copy_name = qual.clone().unwrap_or_else(|| f.name.as_str().to_string());
            let (lowered_fn, frame) = crate::copy_sites::framed(&copy_name, |r: &(Result<_, _>, _)| r.0.is_ok(), || {
                debug_lines::framed(|| lower_fn(&params, plan, &f.body, &[], &ctx, &mut pool))
            });
            match lowered_fn {
                Ok(ok) => {
                    let name = qual.clone().unwrap_or_else(|| f.name.as_str().to_string());
                    dbg.record(debug_lines::Body::Program(i), name, *space, &ok.0, frame);
                    match display::build_display_helpers(&table, &types, &work, &mut pool) {
                        Ok(calls) => {
                            display_helper_calls.extend(calls);
                            let (body, fcalls) = ok;
                            let body = used_locals::declare_used(body, params.len() as u32);
                            let body = if fcalls.contains(&i) {
                                let info = &table.infos[i];
                                let pvts: Vec<ValType> =
                                    info.params.iter().map(|t| t.val_type()).collect();
                                let rvt = info.ret.map(SliceTy::val_type);
                                let mut origin = Vec::new();
                                tco::loop_convert(&body, &pvts, rvt, info.wasm_index, &mut origin)
                                    .inspect(|new| {
                                        dbg.remap(debug_lines::Body::Program(i), &origin);
                                        crate::witness::anchor::retarget(&body, new, &origin, None);
                                    })
                                    .unwrap_or(body)
                            } else {
                                body
                            };
                            lowered.push(Ok((body, fcalls)));
                        }
                        Err(EmitError::Unsupported(r)) => lowered.push(Err(r)),
                Err(e @ EmitError::OwnershipLowering(_)) => return Err(e),
                    }
                }
                Err(EmitError::Unsupported(r)) => {
                    if let Some(sp) = crate::decline_site::take_pending() {
                        fail_lines.insert(i, sp.line);
                    }
                    let vars: Vec<VarId> = params.iter().map(|(v, _)| *v).collect();
                    crate::prim_shape::log_fn(f.name.as_str(), cur_module, &vars, &f.body, Some(&r));
                    lowered.push(Err(r))
                }
                Err(e @ EmitError::OwnershipLowering(_)) => return Err(e),
            }
        }
        fn_lambdas.push(lifted_before..work.lifted.borrow().len());
    }

    let ctx = Ctx { table: &table, types: &types, work: &work, globals: &global_map, global_constants: &global_constants, var_name: &var_name };
    let main_plan = FnPlan {
        ret: None,
        cur_module: None,
        var_space: 0,
        name: "main".to_string(),
        witness_name: Some("main".to_string()),
        effect_raw: None,
        in_main: true,
        env_captures: None,
        metered: charging.contains("main"),
        charges: true,
        charge_entry: false,
        self_index: None,
        param_owned: None,
    };
    let main_plan_for_init = main_plan.clone();
    let main_lambdas_from = work.lifted.borrow().len();
    crate::decline_site::reset_pending();
    let (main_lowered, frame) = crate::copy_sites::framed("main", |r: &(Result<_, _>, _)| r.0.is_ok(), || {
        debug_lines::framed(|| lower_fn(&[], main_plan, main_body, &init_lets, &ctx, &mut pool))
    });
    let (main_fn, mut main_calls) =
        main_lowered.inspect_err(|_| crate::decline_site::set(Some(crate::decline_site::take_main_site())))?;
    dbg.record(debug_lines::Body::Main, "main".into(), 0, &main_fn, frame);
    let main_fn = used_locals::declare_used(main_fn, 0);
    let init_fn = crate::emit_top_lets_init::lower(main_plan_for_init, &init_lets, &ctx, &mut pool, &mut main_calls)?;
    let main_lambdas = main_lambdas_from..work.lifted.borrow().len();
    display_helper_calls.extend(display::build_display_helpers(&table, &types, &work, &mut pool)?);

    let mut lifted_fns: Vec<LoweredLifted> = Vec::new();
    let mut lambda_children: Vec<std::ops::Range<usize>> = Vec::new();
    let mut lambda_errs: Vec<Option<String>> = Vec::new();
    let mut lambda_sites: Vec<Option<DeclineSite>> = Vec::new();
    loop {
        let pending: Vec<LiftedLambda> = {
            let all = work.lifted.borrow();
            all[lifted_fns.len()..].to_vec()
        };
        if pending.is_empty() {
            break;
        }
        for ll in pending {
            let charges = !meter.user.is_empty() && !ll.cur_module.as_deref().is_some_and(almide_ir::meter_plan::is_library_module);
            let lambda_name = format!("<lambda#{}>", lifted_fns.len());
            let plan = FnPlan {
                ret: ll.ret,
                cur_module: ll.cur_module.clone(),
                var_space: ll.var_space,
                name: "<lambda>".to_string(),
                witness_name: Some(lambda_name.clone()),
                effect_raw: ll.effect_raw,
                in_main: false,
                env_captures: Some(ll.captures.clone()),
                metered: !meter.user.is_empty(),
                charges,
                charge_entry: charges && ll.charge_hop,
                self_index: None,
        param_owned: None,
            };
            let children_from = work.lifted.borrow().len();
            crate::decline_site::reset_pending();
            let copy_name = ll.site_name.clone().map_or(lambda_name.clone(), |s| format!("{s}::{lambda_name}"));
            let (lowered_lambda, frame) = crate::copy_sites::framed(&copy_name, |r: &(Result<_, _>, _)| r.0.is_ok(), || {
                debug_lines::framed(|| lower_fn(&ll.params, plan, &ll.body, &[], &ctx, &mut pool))
            });
            let (f, calls, err) = match lowered_lambda {
                Ok((f, calls)) => {
                    let name = ll.site_name.clone().map_or(lambda_name.clone(), |s| format!("{s}::{lambda_name}"));
                    dbg.record(debug_lines::Body::Lambda(lifted_fns.len()), name, ll.var_space, &f, frame);
                    (used_locals::declare_used(f, 1 + ll.params.len() as u32), calls, None)
                }
                Err(EmitError::Unsupported(r)) => {
                    crate::witness::decline_unrecorded(&lambda_name, "lambda:unlowered");
                    let mut stub = Function::new([]);
                    stub.instructions().unreachable().end();
                    (stub, HashSet::new(), Some(r))
                }
                Err(e) => return Err(e),
            };
            lambda_children.push(children_from..work.lifted.borrow().len());
            lambda_sites.push(err.as_ref().map(|_| DeclineSite {
                function: ll.site_name.clone().unwrap_or_else(|| "<lambda>".into()),
                module: ll.cur_module.clone(),
                line: crate::decline_site::take_pending().map(|s| s.line),
                top_let: ll.site_name.is_some(),
            }));
            lambda_errs.push(err);
            display_helper_calls
                .extend(display::build_display_helpers(&table, &types, &work, &mut pool)?);
            let mut ps: Vec<ValType> = vec![ValType::I32];
            ps.extend(ll.params.iter().map(|(_, t)| t.val_type()));
            lifted_fns.push((ps, ll.ret.map(SliceTy::val_type), f, calls));
        }
    }

    let reach = |fn_roots: Vec<usize>, lambda_roots: Vec<usize>| {
        let (mut fq, mut lq) = (fn_roots, lambda_roots);
        let (mut fns, mut lams): (HashSet<usize>, HashSet<usize>) = (HashSet::new(), HashSet::new());
        let (mut fn_err, mut lam_err): (Option<usize>, Option<usize>) = (None, None);
        while !fq.is_empty() || !lq.is_empty() {
            while let Some(k) = lq.pop() {
                if !lams.insert(k) {
                    continue;
                }
                if lambda_errs[k].is_some() {
                    lam_err = Some(lam_err.map_or(k, |p| p.min(k)));
                }
                fq.extend(lifted_fns[k].3.iter().copied());
                lq.extend(lambda_children[k].clone());
            }
            while let Some(i) = fq.pop() {
                if !fns.insert(i) {
                    continue;
                }
                match &lowered[i] {
                    Err(_) => fn_err = Some(fn_err.map_or(i, |p| p.min(i))),
                    Ok((_, calls)) => fq.extend(calls.iter().copied()),
                }
                if let Some(r) = fn_lambdas.get(i) {
                    lq.extend(r.clone());
                }
            }
        }
        let err = fn_err
            .and_then(|i| lowered[i].as_ref().err().cloned())
            .or_else(|| lam_err.and_then(|k| lambda_errs[k].clone()));
        let site = match fn_err {
            Some(i) => Some(crate::decline_site::fn_site(&program_fns[i], fail_lines.get(&i).copied())),
            None => lam_err.and_then(|k| lambda_sites[k].clone()),
        };
        (fns, err, site)
    };
    let mut roots: Vec<usize> = main_calls.iter().copied().collect();
    roots.extend(display_helper_calls.iter().copied());
    for e in work.entries.borrow().iter() {
        match e {
            TableEntry::Fn(i) | TableEntry::Adapter { target: i, .. } => roots.push(*i),
            TableEntry::Lambda(_) | TableEntry::Direct(_) => {}
        }
    }
    let (mut visited, err, site) = reach(roots, main_lambdas.clone().collect());
    if let Some(reason) = err {
        crate::decline_site::set(site);
        return unsup(&reason);
    }

    let mut export_fns: Vec<(String, u32)> = Vec::new();
    let mut export_owners: Vec<String> = Vec::new();
    let mut region_exports = crate::region_export::Claims::default();
    for (i, (f, qual, _space)) in program_fns.iter().enumerate() {
        let name = almide_ir::user_fn_source_name(f.name.as_str());
        let declared = f.export_attrs.iter().find(|a| a.target.as_str() == "wasm").map(|a| a.symbol.to_string());
        let exports = declared.is_some()
            || (qual.is_none()
                && matches!(f.visibility, almide_ir::IrVisibility::Public)
                && !almide_ir::is_synthesized_entry_fn(f.name.as_str())
                && !crate::host_exports::is_reserved_export(name));
        if (qual.is_none() && f.name.as_str() == "main")
            || f.is_test
            || f.generics.as_ref().is_some_and(|g| !g.is_empty())
            || !exports
        {
            continue;
        }
        let owner = qual.as_deref().map_or_else(|| name.to_string(), |q| almide_ir::user_fn_source_qualified(q).into_owned());
        let export_name = declared.clone().unwrap_or_else(|| name.to_string());
        let (sub, err, site) = reach(vec![i], Vec::new());
        if let Some(reason) = &err
            && (library || declared.is_some())
        {
            crate::decline_site::set(site);
            return unsup(&format!("exported function `{owner}` cannot be lowered: {reason}"));
        }
        if err.is_none() {
            let reserved = crate::host_exports::is_reserved_export(&export_name);
            let prior = region_exports.prior(&export_name);
            if reserved || prior.is_some() {
                let claimants = match prior {
                    Some(p) => format!("fns `{}` and `{owner}`", export_owners[p]),
                    None => format!("fn `{owner}` and the module's own export"),
                };
                return unsup(&format!(
                    "duplicate wasm export name `{export_name}` ({claimants}) — two exports claim it, which is an invalid module"
                ));
            }
            visited.extend(sub);
            let claimed = region_exports.claim(f, &table.infos[i], &types, &export_name)?;
            if claimed != crate::region_export::Claimed::Plain {
                let mut params = crate::host_exports::export_params(&table.infos[i].params, &types);
                for k in crate::extern_region::address_params(f) {
                    if let Some(s) = params.get_mut(k as usize) {
                        *s = crate::host_exports::AbiShape::Int;
                    }
                }
                let ret = match claimed {
                    crate::region_export::Claimed::Region => crate::host_exports::ExportRet::Region,
                    crate::region_export::Claimed::RegionAddress => crate::host_exports::ExportRet::RegionAddress,
                    crate::region_export::Claimed::OkValue => crate::host_exports::export_ok_value(table.infos[i].ret, &types),
                    _ => crate::host_exports::export_ret(table.infos[i].ret, &types),
                };
                crate::host_exports::note_export(&export_name, table.infos[i].param_owned.clone(), params, ret);
                export_owners.push(owner);
                continue;
            }
            crate::host_exports::note_export(
                &export_name,
                table.infos[i].param_owned.clone(),
                crate::host_exports::export_params(&table.infos[i].params, &types),
                crate::host_exports::export_ret(table.infos[i].ret, &types),
            );
            export_fns.push((export_name, table.infos[i].wasm_index));
            export_owners.push(owner);
        }
    }

    export_fns.extend(crate::fan_par::site_exports(&program_fns, &visited, &table));
    if crate::fan_par::needs_alloc_export(&program_fns, &visited) {
        export_fns.push((crate::fan_shape::RELEASE_EXPORT.to_string(), F_DEC_FLAT));
        if !crate::host_exports::string_abi() {
            export_fns.push((crate::host_exports::ALLOC_EXPORT.to_string(), F_ALLOC));
        }
    }

    let (mut extra_fns, entry_fn_indices) = resolve_extras(&table, &work, &lifted_fns);
    crate::emit_top_lets_init::place(init_fn, main_index, &work, &mut extra_fns, &mut export_fns);

    let total = lowered.len();
    let bytes = assemble_module(AssembleIn {
        table: &table,
        work: &work,
        pool: &mut pool,
        lowered: &lowered,
        reachable: &visited,
        main_fn: &main_fn,
        entry_fn_indices: &entry_fn_indices,
        extra_fns: &extra_fns,
        global_decls: &global_decls,
        export_fns: &export_fns,
        region_exports: &region_exports.adapters,
        main_index,
    })?;
    let declared: Vec<imports::Declared> = table
        .infos
        .iter()
        .enumerate()
        .filter_map(|(i, info)| {
            let (module, name) = info.import.clone()?;
            let narrow = crate::extern_region::address_params(program_fns[i].0);
            let effect = program_fns[i].0.declares_effect();
            Some(imports::Declared { index: info.wasm_index, module, name, narrow, effect })
        })
        .chain(crate::fan::js_async::declared_protocol(&table, &work, &|hook| program_fns[hook].0.declares_effect()))
        .collect();
    let pre_declare = bytes;
    let bytes = imports::declare(&pre_declare, &declared).map_err(|e| EmitError::Unsupported(format!("extern-import:{e}")))?;
    let lines = dbg.finish(debug_lines::Placement {
        program: &|i| (lowered[i].is_ok() && visited.contains(&i)).then(|| table.infos[i].wasm_index),
        main_index,
        lambdas: work.entries.borrow().iter().zip(&entry_fn_indices).filter_map(|(e, &idx)| match e {
            TableEntry::Lambda(j) => Some((*j as usize, idx)),
            _ => None,
        }).collect(),
        pre_declare: &pre_declare,
        stubs: declared.iter().map(|d| d.index).collect(),
    });
    let creators = decls_rec::Creators { fns: &fn_lambdas, main: main_lambdas.clone(), lambdas: &lambda_children, entry_fn_indices: &entry_fn_indices, types: &types };
    decls_rec::record_decls(&program_fns, (main, main_index), &work, &declared, &creators, (&pre_declare, &bytes));
    let host_ops = work.host_ops.borrow().clone();
Ok(Pass { bytes, visited, total, ops: host_ops, bounded_fired: work.bounded_fired.get(), lines, trusted: trusted_now })
}

pub(crate) fn fn_module<'a>(qual: Option<&'a str>, f: &IrFunction) -> Option<&'a str> {
    qual?.strip_suffix(f.name.as_str())?.strip_suffix('.')
}
