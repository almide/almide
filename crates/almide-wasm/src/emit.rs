//! The emission entry: the two-pass reachability-pruned pipeline —
//! split from lib.rs for the file budget.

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

/// #2750: fn-value HOF callbacks eta-expanded to literal lambdas (a pre-pass
/// of the leg's front, split out for the file budget).
#[path = "eta.rs"]
mod eta;
/// #2747: surface forms rewritten to ones the arms lower (map-pair
/// loops, `?.`).
#[path = "front_desugar.rs"]
pub(crate) mod front_desugar;
/// #1315: source lines of the emitted code, and their DWARF form.
#[path = "debug_lines.rs"]
pub mod debug_lines;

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

fn emit_with_ops(ir: &IrProgram, library: bool) -> Result<(Vec<u8>, std::collections::BTreeSet<i32>), EmitError> {
    // Transparent newtypes erase FIRST, so both passes read one tree
    // (#1423 stage 4: the html SafeHtml row).
    // ADR-0031 D3: a Region argument of an `@extern(wasm)` import is split
    // into (base, len) before anything reads the program; a Region return of
    // an `@export(wasm)` fn gets its adapter's wrapper (amendment A1).
    // #4354: a Region parameter of an `@export(wasm)` fn is lent from the
    // host's (base, len) first, so a fn that also returns one is wrapped next.
    let lent = crate::extern_region::lend_region_params(ir);
    let ir = lent.as_ref().unwrap_or(ir);
    let wrapped = crate::extern_region::wrap_region_exports(ir);
    let ir = wrapped.as_ref().unwrap_or(ir);
    let split = crate::extern_region::split_region_params(ir);
    let ir = split.as_ref().unwrap_or(ir);
    let erased = crate::newtype::erase_transparent_aliases(ir);
    let ir = erased.as_ref().unwrap_or(ir);
    let desugared = front_desugar::desugar(ir);
    let ir = desugared.as_ref().unwrap_or(ir);
    // #4944: a checked reader's Option taken apart on the spot is read in
    // place (inline_calls/readers.rs), before arg_temps names the Option.
    let read_in_place = crate::inline_calls::inline_checked_readers(ir);
    let ir = read_in_place.as_ref().unwrap_or(ir);
    // #2750: a fn VALUE as a HOF callback becomes the literal lambda the
    // arms inline (eta.rs) — one HOF lowering, never a second call path.
    let expanded = eta::eta_expand_callbacks(ir);
    let ir = expanded.as_ref().unwrap_or(ir);
    // #5013: a `mut` fn called from a loop runs in the loop (mut_inline.rs);
    // elsewhere its scalar answer rides a module-level register, not a heap
    // tuple (scalar_answer.rs) — both before arg_temps names the tuple.
    let spliced = crate::mut_inline::inline_mut_loop_sites(ir);
    let ir = spliced.as_ref().unwrap_or(ir);
    let answered = crate::scalar_answer::answer_scalars_by_register(ir);
    let ir = answered.as_ref().unwrap_or(ir);
    // #5021: a loop over two byte windows while they agree takes 8 steps at once.
    let run = crate::equal_run::prefix_equal_runs(ir);
    let ir = run.as_ref().unwrap_or(ir);
    // #2004: a call result consumed by a module op's argument gets an
    // owner — bound first, released by the frame's exit plan.
    let bound = crate::arg_temps::bind_native_temporaries(ir);
    let ir = bound.as_ref().unwrap_or(ir);
    // #2577: accumulator recursion elimination — the rewrite the native leg
    // gets from TailCallOpt, from the same shared precondition check.
    let accumulated = accumulate_binary_recursion(ir);
    let ir = accumulated.as_ref().unwrap_or(ir);
    // #2980: small scalar fns inline at their call sites, bound rather
    // than substituted (inline_calls.rs) — the stdlib's own kernels too.
    let inlined = crate::inline_calls::inline_small_scalar_calls(ir);
    let ir = inlined.as_ref().unwrap_or(ir);
    // #3003 stage 1 (ADR-0011 §D2a): pure scalar `fan` chunk maps become
    // exported per-chunk fns the host may run on separate instances.
    let routed = crate::fan_par::route(ir);
    let ir = routed.as_ref().unwrap_or(ir);
    // Witness sweeps (#2754) see the pass boundaries and which pass shipped
    // (no-ops unless a sweep collects).
    use crate::witness::{mark_pass as mark, mark_shipped as ship};
    crate::decline_site::set(None);
    mark(1);
    let first = emit_program_pass(ir, None, library, true)?;
    let keep = (first.visited.len() < first.total).then_some(&first.visited);
    let (bounded, bounded_pass) = match keep {
        Some(k) => {
            mark(2);
            (emit_program_pass(ir, Some(k), library, true)?, 2)
        }
        None => (first.clone(), 1),
    };
    if !bounded.bounded_fired {
        ship(bounded_pass);
        debug_lines::publish(&bounded.lines, ir);
        return Ok((bounded.bytes, bounded.ops));
    }
    // #2312: the bounded-line rewrites (line_bounded.rs) usually shrink a
    // module — they can keep the allocator and the line buffer's grow path
    // out of it — but their helpers cost bytes when the checked machinery
    // ships anyway. Emit both and ship the smaller: never larger than the
    // checked emission, and the choice is deterministic.
    mark(crate::witness::CHECKED_PASS);
    let checked = emit_program_pass(ir, keep, library, false)?;
    let best = if bounded.bytes.len() < checked.bytes.len() {
        ship(bounded_pass);
        bounded
    } else {
        ship(crate::witness::CHECKED_PASS);
        checked
    };
    debug_lines::publish(&best.lines, ir);
    Ok((best.bytes, best.ops))
}

/// Rewrite every `almide_ir::accum_tre` candidate into its accumulator loop
/// (`None` when nothing qualifies, so the common program is not cloned).
/// Skipped whole when the program brackets a budget/timeout region: the
/// new loop head would be a charge the deterministic meter (ALS-DT2) sees,
/// and outside a region the meter is elided so no charge is observable.
fn accumulate_binary_recursion(ir: &IrProgram) -> Option<IrProgram> {
    use almide_ir::accum_tre;
    let any = ir.functions.iter().chain(ir.modules.iter().flat_map(|m| m.functions.iter()));
    if !any.clone().any(accum_tre::is_candidate) || fuel::program_has_regions(ir) {
        return None;
    }
    let mut out = ir.clone();
    // Each rewritten loop then takes one level of its own call inline
    // (`self_peel`): half the calls again, for one copy of the body.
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

/// One emission pass's output.
#[derive(Clone)]
struct Pass {
    bytes: Vec<u8>,
    /// The program fns main reaches (pass 2 keeps only these).
    visited: HashSet<usize>,
    total: usize,
    ops: std::collections::BTreeSet<i32>,
    /// A bounded-line rewrite was emitted (`FnWork::bounded_fired`).
    bounded_fired: bool,
    /// #1315: per-instruction source lines (empty unless recording).
    lines: Vec<debug_lines::FnLines>,
}

fn emit_program_pass(
    ir: &IrProgram,
    keep: Option<&HashSet<usize>>,
    library: bool,
    bounded_lines: bool,
) -> Result<Pass, EmitError> {
    let main = ir.functions.iter().find(|f| f.name.as_str() == "main");
    if main.is_none() && !library {
        return unsup("no main function");
    }
    let empty_main = almide_ir::IrExpr::default();
    let main_body = main.map_or(&empty_main, |f| &f.body);
    // Program functions PLUS every linked module's functions — module fns
    // register under their QUALIFIED name ("url.encode_component"), which
    // is exactly the `CallTarget::Module` lookup key. A module carrying
    // top-level lets is excluded whole (its init order is a later slice).
    let program_fns = collect_program_fns(ir);
    // Pass 2: only the fns pass 1 reached (positions are stable —
    // collect_program_fns is deterministic over the same IR).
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
    // Deterministic-meter plan (ALS-DT2): who charges, whose entry is exempt.
    let meter = fuel::meter_plan(ir, registry_impl_names());

    let mut table =
        FnTable { by_name: HashMap::new(), impl_index: HashMap::new(), infos: Vec::new() };
    for (i, (f, qual, _space)) in program_fns.iter().enumerate() {
        let (params, ret, refuse) = match fn_signature(f, &types) {
            Ok((p, r)) => (p, r, None),
            Err(reason) => (Vec::new(), None, Some(reason)),
        };
        // #2275: a body-less `@extern` is a declared import on the wasm
        // target, or a wall — never a hollow body.
        let (import, refuse) = match imports::extern_import(f, &params, ret, &types) {
            Ok(import) => (import, refuse),
            Err(reason) => (None, refuse.or(Some(reason))),
        };
        if let Some((m, n)) = &import {
            crate::host_exports::note_import(m, n, crate::host_exports::export_ret(ret, &types), crate::fan::js_async::returns_promise(f));
        }
        let key = qual.clone().unwrap_or_else(|| f.name.as_str().to_string());
        // impl_index carries ONLY registry implementation symbols — a
        // global simple-name index over ALL module fns collides across
        // modules (two self-host modules both defining __len_loop made
        // cross_module fixtures call the WRONG module's helper).
        if qual.is_some() && registry_impl_names().contains(f.name.as_str()) {
            table.impl_index.insert(f.name.as_str().to_string(), i);
        }
        table.by_name.insert(key, i);
        // #2503: which arguments the call site must make unique first. An
        // EFFECT callee is excluded, and the exclusion is measured, not
        // cautious: an argument's credit at a `!` call site is not released
        // on the ok path, so the buffer's count grows by one per call and
        // the rc-gated copy would fire on EVERY iteration of a loop like
        // `poke(b, i)!` — a 64 KiB buffer in a 20k-call loop ran out of
        // memory, and this corpus's mut_param_call_chain allocated 4.4x.
        // The alias rule therefore still diverges for an effect callee
        // (#2503 keeps that half), and closing it starts with that credit.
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
    // Which params each callee owns (#2028): computed once, over the whole
    // table, before any body lowers — the call sites and the exit plans
    // read the same vector.
    for (i, owned) in crate::param_borrow::infer(&program_fns, &table, &types).into_iter().enumerate() {
        table.infos[i].param_owned = owned;
    }
    // #3420: which fns hand out an address their caller's blocks back.
    for (i, y) in crate::exit_plan::address_yielders(&program_fns, &table).into_iter().enumerate() {
        table.infos[i].yields_address = y;
    }
    for (i, d) in crate::emitter::diverge::diverging_fns(&program_fns, &table).into_iter().enumerate() {
        table.infos[i].diverges = d;
    }
    let main_index = F_FN_BASE + program_fns.len() as u32;
    let region_pure = region::region_pure_fns(ir, &program_fns, &table);

    // The runtime helpers' own literals ("true"/"false" for $append_bool, the
    // OOM and repeat-overflow lines) are interned at assembly, and only for
    // the helpers the module ships (#3114).
    let mut pool = Pool::new();

    let (global_map, global_decls, init_lets) = build_globals(ir, &types);
    let global_constants = crate::global_constants::literal_divisors(ir);

    // Function-VALUE work shared by every lowering below (funcref table,
    // call_indirect types, lifted lambdas).
    let reach = crate::global_reach::global_reach(&program_fns, &table, &global_map);
    let work = FnWork {
        region_pure: std::cell::RefCell::new(region_pure),
        global_reach: reach.into(),
        frozen_globals: crate::program_tables::frozen_globals(ir),
        ..FnWork::default()
    };
    work.deep_global_base.set(crate::deep_walk::global_base(global_decls.len()));
    work.bounded_lines.set(bounded_lines);
    work.split_search_linked.set(crate::string_ext::needs_split_search(
        std::iter::once(main_body)
            .chain(program_fns.iter().map(|f| &f.0.body))
            .chain(ir.top_lets.iter().map(|t| &t.value)),
    ));
    // Calls made from display-helper bodies (BFS roots).
    let mut display_helper_calls: std::collections::HashSet<usize> = HashSet::new();
    work.itype_base.set(T_FN_BASE + table.infos.len() as u32);
    work.helper_base.set(F_FN_BASE + table.infos.len() as u32 + 1);

    // Lower every callable function; a body that doesn't lower yet is
    // recorded (not fatal) — fatal only if `main` can reach it.
    let mut lowered: Vec<Result<(Function, HashSet<usize>), String>> = Vec::new();
    // Source names for the E083 diagnostic, by (var space, VarId): space 0
    // is the entry program, space i + 1 is modules[i] (collect_program_fns).
    let var_name = |space: u32, id: VarId| -> Option<String> {
        let vt = if space == 0 { &ir.var_table } else { &ir.modules.get(space as usize - 1)?.var_table };
        vt.entries.get(id.0 as usize).map(|v| v.name.as_str().to_string())
    };
    // The lifted lambdas each function body created (`fn_lambdas[i]`, a range
    // into `work.lifted`): a lambda is reachable only through its owner.
    let mut fn_lambdas: Vec<std::ops::Range<usize>> = Vec::new();
    // #2807: the source line each failed body refused at (decline_site.rs).
    let mut fail_lines: HashMap<usize, usize> = HashMap::new();
    let mut dbg = debug_lines::PassLines::default();
    for (i, (f, qual, space)) in program_fns.iter().enumerate() {
        let lifted_before = work.lifted.borrow().len();
        // #3296: every iteration records its lambda range, whichever arm it
        // leaves by — `fn_lambdas[i]` must stay aligned with `program_fns[i]`.
        // The import arm used to `continue` without one, so every fn after a
        // declared `@extern(wasm)` import read its NEIGHBOUR's lambdas: a
        // closure's callees went unreached, pass 2 dropped them, and the
        // closure walled with `call:<fn>`.
        'one_fn: {
            if let Some(r) = &table.infos[i].refuse {
                let vars: Vec<VarId> = f.params.iter().map(|p| p.var).collect();
                crate::prim_shape::log_fn(f.name.as_str(), fn_module(qual.as_deref(), f), &vars, &f.body, Some(r));
                lowered.push(Err(r.clone()));
                break 'one_fn;
            }
            if table.infos[i].import.is_some() {
                // A declared import's slot: the loud stub the post-pass removes.
                let mut stub = Function::new([]);
                stub.instructions().unreachable().end();
                // Call modes (#2758): the host releases no argument, so each droppable param is borrowed.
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
                    // A declared-Result effect fn is SINGLE-layer (probe:
                    // `wrap_sum(p)!` strips once to Int): the body yields the
                    // Result value itself via ok()/err() — no wrap. Declared-
                    // Option and raw-T bodies yield the raw value and wrap
                    // (call sites are annotated Result[T?, E] / Result[T, E]).
                    Some(SliceTy::Result(..)) => None,
                    other => other,
                }
            } else {
                None
            };
            let plan = FnPlan {
                ret: table.infos[i].ret,
                cur_module: cur_module.map(str::to_string),
                effect_raw,
                in_main: false,
                env_captures: None,
                metered: meter.user.contains(f.name.as_str()),
                charge_entry: meter.user.contains(f.name.as_str())
                    && !meter.exempt.contains(f.name.as_str()),
                var_space: *space,
                name: qual.clone().unwrap_or_else(|| f.name.as_str().to_string()),
                witness_name: Some(
                    qual.clone().unwrap_or_else(|| f.name.as_str().to_string()),
                ),
                self_index: Some(table.infos[i].wasm_index),
                param_owned: Some(table.infos[i].param_owned.clone()),
            };
            crate::decline_site::reset_pending();
            let (lowered_fn, frame) = debug_lines::framed(|| lower_fn(&params, plan, &f.body, &[], &ctx, &mut pool));
            match lowered_fn {
                Ok(ok) => {
                    let name = qual.clone().unwrap_or_else(|| f.name.as_str().to_string());
                    dbg.record(debug_lines::Body::Program(i), name, *space, &ok.0, frame);
                    // Any display helpers this fn registered build NOW — a
                    // failing body refuses THIS fn, not the program.
                    match display::build_display_helpers(&table, &types, &work, &mut pool) {
                        Ok(calls) => {
                            display_helper_calls.extend(calls);
                            // Self-tail-recursion → loop (tco.rs): only fns
                            // whose call set includes THEMSELVES are scanned.
                            let (body, fcalls) = ok;
                            let body = if fcalls.contains(&i) {
                                let info = &table.infos[i];
                                let pvts: Vec<ValType> =
                                    info.params.iter().map(|t| t.val_type()).collect();
                                let rvt = info.ret.map(SliceTy::val_type);
                                let mut origin = Vec::new();
                                tco::loop_convert(&body, &pvts, rvt, info.wasm_index, &mut origin)
                                    .inspect(|new| {
                                        dbg.remap(debug_lines::Body::Program(i), &origin);
                                        crate::witness::anchor::retarget(&body, new, &origin);
                                    })
                                    .unwrap_or(body)
                            } else {
                                body
                            };
                            lowered.push(Ok((body, fcalls)));
                        }
                        Err(EmitError::Unsupported(r)) => lowered.push(Err(r)),
                // E083: a compiler defect is fatal for the whole program — a
                // reachable-or-not leak is still a defect, never a wall.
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
                // E083: a compiler defect is fatal for the whole program — a
                // reachable-or-not leak is still a defect, never a wall.
                Err(e @ EmitError::OwnershipLowering(_)) => return Err(e),
            }
        }
        fn_lambdas.push(lifted_before..work.lifted.borrow().len());
    }

    // `main`: top-lets as the eager prelude, then the body. Failure here is
    // fatal — main is always reachable.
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
        // main is user code (its loop heads charge) but is never CALLED,
        // so no entry charge — the 1002-unit ledger counts the callee's.
        metered: !meter.user.is_empty(),
        charge_entry: false,
        self_index: None,
        param_owned: None,
    };
    let main_plan_for_init = main_plan.clone();
    let main_lambdas_from = work.lifted.borrow().len();
    crate::decline_site::reset_pending();
    let (main_lowered, frame) = debug_lines::framed(|| lower_fn(&[], main_plan, main_body, &init_lets, &ctx, &mut pool));
    let (main_fn, mut main_calls) =
        main_lowered.inspect_err(|_| crate::decline_site::set(Some(crate::decline_site::take_main_site())))?;
    dbg.record(debug_lines::Body::Main, "main".into(), 0, &main_fn, frame);
    // #5027: on `--host js` an export can be called before `run()`, or in a
    // module with no `main` at all, so the top-level lets get a frame of their
    // own the glue calls from `init()`: `__almide_init`, main's prologue with
    // an empty body. `main` keeps its prologue (wasmtime and `run()` start
    // there), so `run()` initialises them again, as it does on every run.
    // The lambdas the prologue lifts count as main's.
    let init_fn = if crate::host_exports::js_host() && !init_lets.is_empty() {
        let plan = FnPlan {
            name: crate::host_exports::INIT_EXPORT.to_string(),
            witness_name: Some(crate::host_exports::INIT_EXPORT.to_string()),
            charge_entry: false,
            ..main_plan_for_init
        };
        crate::decline_site::reset_pending();
        let (f, calls) = lower_fn(&[], plan, &empty_main, &init_lets, &ctx, &mut pool)
            .inspect_err(|_| crate::decline_site::set(Some(crate::decline_site::take_main_site())))?;
        main_calls.extend(calls);
        Some(f)
    } else {
        None
    };
    let main_lambdas = main_lambdas_from..work.lifted.borrow().len();
    display_helper_calls.extend(display::build_display_helpers(&table, &types, &work, &mut pool)?);

    // Lift lambdas to extra functions (they may register further lambdas
    // or table entries — iterate to the fixed point).
    let mut lifted_fns: Vec<LoweredLifted> = Vec::new();
    // Per lifted lambda: the lambdas ITS body lifted, and — when the body did
    // not lower — why. A failed lambda ships as an `unreachable` stub and
    // refuses the program only if a reachable owner created it (#2588: the
    // router's closures inside `http` must not wall a program that only
    // calls `http.get`).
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
            // #2758: a lambda body is a frame like any other — its params
            // callee-owned (the closure convention), its captures views of
            // the env block the closure holds.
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
                // Closure hops always charge (TailCallee::Clo mirror) —
                // unless the whole meter elided (no regions anywhere).
                // #1627 synthetic initializers never hop-charge (native
                // charges nothing for reaching a top-let's value), but
                // their bodies stay metered like the main prologue whose
                // inline lowering they replace.
                metered: !meter.user.is_empty(),
                charge_entry: !meter.user.is_empty() && ll.charge_hop,
                self_index: None,
        param_owned: None,
            };
            let children_from = work.lifted.borrow().len();
            crate::decline_site::reset_pending();
            let (lowered_lambda, frame) = debug_lines::framed(|| lower_fn(&ll.params, plan, &ll.body, &[], &ctx, &mut pool));
            let (f, calls, err) = match lowered_lambda {
                Ok((f, calls)) => {
                    let name = ll.site_name.clone().map_or(lambda_name.clone(), |s| format!("{s}::{lambda_name}"));
                    dbg.record(debug_lines::Body::Lambda(lifted_fns.len()), name, ll.var_space, &f, frame);
                    (f, calls, None)
                }
                Err(EmitError::Unsupported(r)) => {
                    // The stub ships unrecorded: counted, never certified.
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
            // Uniform convention: env i32 leads every table signature.
            let mut ps: Vec<ValType> = vec![ValType::I32];
            ps.extend(ll.params.iter().map(|(_, t)| t.val_type()));
            lifted_fns.push((ps, ll.ret.map(SliceTy::val_type), f, calls));
        }
    }

    // Reachability: refuse the program iff a call chain from `main` lands
    // on a function — or a lambda — whose body did not lower (its stub would
    // trap). A lambda is reached through the function or lambda that
    // created it; its calls count only then.
    // The walk reports the reachable failure with the SMALLEST index
    // (program order), never whichever the walk happened to step on first
    // (the gauntlet's functional_port refused with three different reasons
    // across twelve runs before this pick was made deterministic).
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
            Some(i) => Some(fn_site(&program_fns[i], fail_lines.get(&i).copied())),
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

    // #457: exported pub fns are DCE ROOTS — the host calls them without
    // main ever reaching them (render_frame, on_pointer_*, any host-called
    // pub fn). An entry-program fn exports when its WHOLE call closure
    // lowers; one that (transitively) hits an unlowered body is simply not
    // exported — main-reachable strictness above is untouched.
    // `@export(wasm, "sym")` (#2752) names the export `sym` instead of the
    // fn's own name, and makes the export an obligation: a declared export
    // that does not lower refuses the module in either form, never ships an
    // artifact silently missing the entry point its host calls.
    // #3281: a fn of a linked module (sibling `import self.x`, dependency
    // package) exports only when it DECLARES `@export(wasm, ..)` — its own
    // pub surface stays internal — under the same obligation and the same
    // one-namespace duplicate wall as an entry fn.
    let mut export_fns: Vec<(String, u32)> = Vec::new();
    let mut export_owners: Vec<String> = Vec::new();
    let mut region_exports = crate::region_export::Claims::default();
    for (i, (f, qual, _space)) in program_fns.iter().enumerate() {
        // The source spelling: an entry fn's IR name may be escaped (#3483).
        let name = almide_ir::user_fn_source_name(f.name.as_str());
        let declared = f.export_attrs.iter().find(|a| a.target.as_str() == "wasm").map(|a| a.symbol.to_string());
        // #3490: decided by what the IR records, never by how the fn is
        // spelled. A declared export is the user's — no synthesized fn carries
        // one — and an obligation whatever the fn is called (a user fn spelled
        // `__x` is legal since #3483). An undeclared one exports from the
        // entry program only, pub, and not compiler-synthesized — and not
        // under a name the toolchain writes itself: an implicit export is no
        // obligation, so a user fn named `__helper` or `_start` simply stays
        // internal, where a DECLARED one of those names is refused below.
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
            // A second export of one name is an invalid module — a wall,
            // never a silent dedup (the name is the host's contract). The
            // names the toolchain writes itself are the module's own.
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
                // The adapter passes the wrapper's parameters through, an
                // address or length among them as a number in the memory's
                // width, so the host marshals each as an `Int` (#4354).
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

    // #3003: every reached instance-parallel chunk is a host-callable export.
    export_fns.extend(crate::fan_par::site_exports(&program_fns, &visited, &table));
    // #3331: a reached chunk site needs the allocator host-callable
    // (the JS host's String ABI exports it already).
    if crate::fan_par::needs_alloc_export(&program_fns, &visited) && !crate::host_exports::string_abi() {
        export_fns.push((crate::host_exports::ALLOC_EXPORT.to_string(), F_ALLOC));
    }

    // Extra functions (ok-wrap adapters + lifted lambdas) resolve BEFORE
    // the type section is built — their call_indirect/type interning must
    // land inside it. Indices start right after main.
    let (mut extra_fns, entry_fn_indices) = resolve_extras(&table, &work, &lifted_fns);
    // #5027: the top-level lets' own frame goes last among the extras, so no
    // index promised during lowering moves.
    if let Some(f) = init_fn {
        export_fns.push((crate::host_exports::INIT_EXPORT.to_string(), main_index + 1 + extra_fns.len() as u32));
        extra_fns.push((work.itype(Vec::new(), None), f));
    }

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
    // #2275: the extern stubs become declared imports of the finished bytes.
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
    let creators = decls_rec::Creators { fns: &fn_lambdas, main: main_lambdas.clone(), lambdas: &lambda_children, entry_fn_indices: &entry_fn_indices };
    decls_rec::record_decls(&program_fns, (main, main_index), &work, &declared, &creators, (&pre_declare, &bytes));
    let host_ops = work.host_ops.borrow().clone();
Ok(Pass { bytes, visited, total, ops: host_ops, bounded_fired: work.bounded_fired.get(), lines })
}

/// The module a program fn belongs to: its qualified key minus `.<fn name>`
/// (`collect_program_fns` keys a module fn `"{module}.{fn}"`). A module name
/// can itself be dotted (`gramide.lex`, a dependency's submodule), and a fn
/// name can be too (`Cfg.get`), so neither the first nor the last dot splits
/// it (#2904: `gramide.lex`'s own calls resolved against `gramide`).
pub(crate) fn fn_module<'a>(qual: Option<&'a str>, f: &IrFunction) -> Option<&'a str> {
    qual?.strip_suffix(f.name.as_str())?.strip_suffix('.')
}

/// Where a program function's wall points (#2807): its qualified name, its
/// module, and the line of the expression that refused — the body's first
/// line when the refusing node carried no span (a signature-level refusal).
fn fn_site(entry: &(&IrFunction, Option<String>, u32), refused_at: Option<usize>) -> DeclineSite {
    let (f, qual, _) = entry;
    // A re-keyed package module (#2865) is shown under the key its source wrote.
    let module = qual
        .as_ref()
        .and_then(|q| q.rsplit_once('.').map(|(m, _)| package_keys::display_key(m).to_string()));
    let function = match &module {
        Some(m) => format!("{m}.{}", f.name.as_str()),
        None => qual.clone().unwrap_or_else(|| f.name.as_str().to_string()),
    };
    DeclineSite { function, module, line: refused_at.or(f.body.span.map(|s| s.line)), top_let: false }
}
