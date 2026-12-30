use std::collections::{HashMap, HashSet};

use almide_ir::{IrFunction, VarId};
use almide_types::types::Ty;
use wasm_encoder::{Function, ValType};

use crate::emitter::Emitter;
use crate::types_table::TypeTable;
use crate::*;

#[path = "func_toplets.rs"]
mod toplets;
use toplets::{
    emit_modinit_call, initializer_needs_own_frame, release_runtime_blocks_for_measurement,
    release_top_lets_for_measurement, store_top_let, top_let_site_name, top_lets_gate,
};

pub(crate) struct Pool {
    pub(crate) data: Vec<u8>,
    pub(crate) interned: HashMap<String, u32>,
    pub(crate) blocks: HashMap<Vec<u8>, u32>,
}

impl Pool {
    pub(crate) fn new() -> Self {
        Pool {
            data: vec![0; POOL_START as usize],
            interned: HashMap::new(),
            blocks: HashMap::new(),
        }
    }

    pub(crate) fn intern(&mut self, s: &str) -> u32 {
        if let Some(&base) = self.interned.get(s) {
            return base;
        }
        let base = self.data.len() as u32;
        let bytes = s.as_bytes();
        let len = bytes.len() as u32;
        let mut header = vec![0u8; almide_layout::PAYLOAD as usize];
        header[almide_layout::RC.offset as usize..][..4].copy_from_slice(&1u32.to_le_bytes());
        header[almide_layout::LEN.offset as usize..][..4].copy_from_slice(&len.to_le_bytes());
        header[almide_layout::CAP.offset as usize..][..4].copy_from_slice(&len.to_le_bytes());
        self.data.extend_from_slice(&header);
        self.data.extend_from_slice(bytes);
        self.interned.insert(s.to_string(), base);
        base
    }

    pub(crate) fn intern_block(&mut self, payload: &[u8]) -> u32 {
        if let Some(&base) = self.blocks.get(payload) {
            return base;
        }
        let base = self.data.len() as u32;
        let len = payload.len() as u32;
        let mut header = vec![0u8; almide_layout::PAYLOAD as usize];
        header[almide_layout::RC.offset as usize..][..4].copy_from_slice(&1u32.to_le_bytes());
        header[almide_layout::LEN.offset as usize..][..4].copy_from_slice(&len.to_le_bytes());
        header[almide_layout::CAP.offset as usize..][..4].copy_from_slice(&len.to_le_bytes());
        self.data.extend_from_slice(&header);
        self.data.extend_from_slice(payload);
        self.blocks.insert(payload.to_vec(), base);
        base
    }
}

#[derive(Clone)]
pub(crate) struct FnPlan {
    pub(crate) name: String,
    pub(crate) ret: Option<SliceTy>,
    pub(crate) cur_module: Option<String>,
    pub(crate) effect_raw: Option<SliceTy>,
    pub(crate) metered: bool,
    pub(crate) charges: bool,
    pub(crate) charge_entry: bool,
    pub(crate) in_main: bool,
    pub(crate) env_captures: Option<Vec<(VarId, SliceTy, u32, bool)>>,
    pub(crate) var_space: u32,
    pub(crate) witness_name: Option<String>,
    pub(crate) self_index: Option<u32>,
    pub(crate) param_owned: Option<Vec<bool>>,
}

fn record_heap_params(serial: u64, prims_before: usize, params: &[(VarId, SliceTy)], types: &TypeTable, shift: u32, name: &str) {
    if crate::witness::bounds::prim_count() <= prims_before {
        return;
    }
    let heap: Vec<(u32, Option<u32>)> =
        params.iter().enumerate().filter_map(|(i, (_, ty))| ty.heap_param(types).map(|s| (i as u32 + shift, s))).collect();
    crate::witness::bounds::heap_params(serial, &heap, name);
}

pub(crate) fn lower_fn(
    params: &[(VarId, SliceTy)],
    plan: FnPlan,
    body: &IrExpr,
    top_lets: &[crate::InitLet],
    ctx: &Ctx,
    pool: &mut Pool,
) -> Result<(Function, HashSet<usize>), EmitError> {
    let FnPlan {
        ret,
        effect_raw,
        in_main,
        env_captures,
        cur_module,
        metered,
        charges,
        charge_entry,
        var_space,
        witness_name,
        self_index,
        param_owned,
        name: fn_name,
    } = plan;
    let exit_ledger: Vec<crate::exit_plan::ExitRecord>;
    let drop_fns: Vec<u32>;
    let mut local_names: HashMap<u32, String> = HashMap::new();
    let cur_module = cur_module.as_deref();
    let env_shift: u32 = u32::from(env_captures.is_some());
    let mut locals: HashMap<VarId, (u32, SliceTy)> = HashMap::new();
    let mut seen: HashSet<VarId> = HashSet::new();
    for (i, (var, ty)) in params.iter().enumerate() {
        locals.insert(*var, (i as u32 + env_shift, *ty));
        seen.insert(*var);
    }

    let mut cell_vars = crate::cells::cell_vars_of(body);
    let tomb_vars = crate::map_remove::tomb_vars_of(body);
    let mut binds: Vec<(VarId, SliceTy)> = Vec::new();
    if let Some(caps) = &env_captures {
        for (var, ty, _, is_cell) in caps {
            if *is_cell {
                cell_vars.insert(*var);
            }
            if seen.insert(*var) {
                binds.push((*var, *ty));
            }
        }
    }
    for il in top_lets {
        let tl = &il.tl;
        if slice_ty_of(&tl.ty, ctx.types).is_none() {
            return unsup(&format!("bind-ty:{}", ty_name(&tl.ty)));
        };
        if il.space == 0 {
            seen.insert(tl.var);
            collect_binds(&tl.value, &mut binds, &mut seen, ctx.types)?;
        }
    }
    collect_binds(body, &mut binds, &mut seen, ctx.types)?;

    let region_saved_var = body_region_enter_var(body);

    let deferred = crate::ranges::deferred_ranges_of(body);
    binds.retain(|(v, _)| !deferred.contains_key(v));

    let mut local_decls: Vec<(u32, ValType)> = Vec::new();
    for (i, (var, ty)) in binds.iter().enumerate() {
        locals.insert(*var, (env_shift + (params.len() + i) as u32, *ty));
        local_decls.push((
            1,
            if cell_vars.contains(var) { ValType::I32 } else { ty.val_type() },
        ));
    }
    cell_vars.retain(|v| locals.contains_key(v));
    let base = env_shift + (params.len() + binds.len()) as u32;
    let (cursor_local, tmp_i32_local, scr_i32_local, scr_i64_local, scr_f64_local) =
        (base, base + 1, base + 2, base + 3, base + 4);
    local_decls.push((3, ValType::I32));
    local_decls.push((1, ValType::I64));
    local_decls.push((1, ValType::F64));
    let hold_i32_base = base + 5;
    let hold_i64_base = hold_i32_base + HOLD_I32_POOL;
    let hold_f64_base = hold_i64_base + HOLD_I64_POOL;
    local_decls.push((HOLD_I32_POOL, ValType::I32));
    local_decls.push((HOLD_I64_POOL, ValType::I64));
    local_decls.push((HOLD_F64_POOL, ValType::F64));
    let borrow_base = hold_f64_base + HOLD_F64_POOL;
    let borrow_pool = crate::borrow_need::borrow_pool_of(std::iter::once(body).chain(top_lets.iter().map(|il| &il.tl.value)));
    local_decls.push((borrow_pool, ValType::I32));
    let mut deferred_ranges: HashMap<VarId, (u32, u32, bool)> = HashMap::new();
    let mut next_extra = borrow_base + borrow_pool;
    let region_depth_entry = if matches!(region_saved_var, Some((_, true))) {
        local_decls.push((1, ValType::I32));
        let l = next_extra;
        next_extra += 1;
        Some(l)
    } else {
        None
    };
    {
        let mut next = next_extra;
        let mut vars: Vec<_> = deferred.iter().collect();
        vars.sort_by_key(|(v, _)| **v);
        for (v, inc) in vars {
            deferred_ranges.insert(*v, (next, next + 1, *inc));
            next += 2;
        }
        if !deferred_ranges.is_empty() {
            local_decls.push((2 * deferred_ranges.len() as u32, ValType::I64));
        }
    }

    let no_locals: HashMap<VarId, (u32, SliceTy)> = HashMap::new();
    let no_cells: HashSet<VarId> = HashSet::new();
    let no_ranges: HashMap<VarId, (u32, u32, bool)> = HashMap::new();
    let mut f = Function::new(local_decls);
    let anchor_serial = crate::witness::anchor::begin_fn();
    let prims_before = crate::witness::bounds::prim_count();
    let mut calls: HashSet<usize> = HashSet::new();
    {
        let mut em = Emitter {
            pool,
            locals: &locals,
            rc_param_ceiling: env_shift + params.len() as u32,
            tail_release_allowed: false, rc_frame_params: Vec::new(),
            tail_consumed: Default::default(),
            loop_back_releasable: Default::default(),
            loop_carried: Default::default(), loop_carried_raw: Default::default(),
            self_index,
            rc_owned: std::collections::BTreeSet::new(),
            owned_ty: std::collections::HashMap::new(),
            owned_call_marks: Default::default(),
            if_sites: Default::default(),
            room_proven: None,
            room_held: None,
            display_src: None,
            borrowed_temps: Vec::new(),
            region_site: None,
            region_parked: None,
            exit_ledger: Vec::new(), arm_rests: Default::default(),
            borrow_base,
            borrow_pool,
            table: ctx.table,
            types: ctx.types,
            calls: &mut calls,
            fn_ret: ret,
            cursor_local,
            tmp_i32_local,
            scr_i32_local,
            scr_i64_local,
            hold_i32_base,
            hold_i32_depth: 0,
            hold_i64_base,
            hold_i64_depth: 0,
            hold_f64_base,
            hold_f64_depth: 0,
            scr_f64_local,
            key_eq: false,
            loop_ctl: None,
            hoisted_counts: HashMap::new(), room_limits: HashMap::new(),
            cow_flags: HashMap::new(),
            cow_prejudged: HashSet::new(),
            judged_global: None,
            bounds_facts: None, fixed_facts: Vec::new(), payload_ptrs: HashMap::new(),
            int_ranges: HashMap::new(), len_floors: HashMap::new(), cut_facts: HashMap::new(), loop_entry_ranges: None,
            in_tail: false,
            try_see_through: false,
            branch_depth: 0,
            witness: None,
            cur_module,
            var_space,
            in_main,
            build_depth: 0,
            work: ctx.work,
            globals: ctx.globals,
            global_constants: ctx.global_constants,
            deferred_ranges: &deferred_ranges,
            metered,
            charges,
            cells: &cell_vars,
            tomb_vars: &tomb_vars,
            raw_map_read: false,
            tomb_tail: Default::default(),
            moves: Default::default(),
            shell_source: None,
            matched_params: matched_params(params, self_index, body, ctx),
            spent_params: Default::default(),
            nulled_by_call: Vec::new(),
            known_empty: std::collections::HashSet::new(),
            once_bound: std::collections::HashSet::new(),
            bind_into_null: None,
            owed_empty: Vec::new(),
            null_temps: std::collections::HashSet::new(),
            half_built: 0,
            region_repair: region_saved_var.and_then(|(v, _)| {
                let saved = locals.get(&v)?.0;
                Some(match region_depth_entry {
                    Some(depth) => crate::fuel::RegionRepair::Budget { saved, depth },
                    None if opens_a_race_arm(body) => crate::fuel::RegionRepair::RaceArm { saved },
                    None => crate::fuel::RegionRepair::Deadline { saved },
                })
            }),
            f: &mut f,
        };
        em.owned_call_marks.register_frame(body, top_lets.iter().map(|t| &t.tl.value));
        em.note_dying_rebinds(body);
        em.once_bound = crate::writeback_move::once_bound(body);
        record_signature(&em, params, self_index, &param_owned);
        em.work.meter_reads_pending.set(0);
        if let Some(name) = &witness_name
            && crate::witness::collecting()
        {
            let verdict = top_lets_gate(top_lets, ctx).or_else(|| match effect_raw {
                Some(raw) => crate::witness::effect_subset(body, crate::witness::heapish_ret(raw)),
                None => crate::witness::straightline_subset(body, ret.is_some_and(crate::witness::heapish_ret)),
            });
            match verdict {
                Some(reason) => crate::witness::push_decline(name, &reason),
                None => {
                    arm_witness(&mut em, params, env_shift, &param_owned);
                    for &(var, ty, _, _) in env_captures.iter().flatten() {
                        if em.rc_droppable(ty)
                            && let (Some(w), Some(&(idx, _))) = (em.witness.as_mut(), em.locals.get(&var))
                        {
                            w.param_borrowed(idx);
                        }
                    }
                }
            }
        }
        populate_tail_release_set(&mut em, cur_module, env_shift, params, body, &param_owned);
        em.populate_loop_carried(body);
        if em.tail_release_allowed && effect_raw.is_none() { em.note_dying_frame_tail(body) }
        if let Some(crate::fuel::RegionRepair::Budget { depth, .. }) = em.region_repair {
            em.f.instructions().global_get(G_DET_DEPTH).local_set(depth);
        }
        if let Some(caps) = &env_captures {
            for (var, ty, off, is_cell) in caps {
                let (idx, _) = em.locals[var];
                em.f.instructions().local_get(0);
                if *is_cell {
                    em.f.instructions().i32_load(slot_memarg(*off));
                } else {
                    em.load_ty_slot(*ty, *off);
                }
                em.f.instructions().local_set(idx);
            }
        }
        for il in top_lets {
            let tl = &il.tl;
            let Some(&(gidx, declared)) = ctx.globals.get(&(il.space, tl.var)) else {
                return unsup(&format!("bind-ty:{}", ty_name(&tl.ty)));
            };
            let own_frame = initializer_needs_own_frame(il, ctx)?;
            if own_frame {
                emit_modinit_call(&mut em, il, declared, top_let_site_name(il, ctx));
            } else if il.space == var_space {
                em.lower(&tl.value, Some(declared)).inspect_err(|_| {
                    crate::decline_site::note_top_let(top_let_site_name(il, ctx), il.module.clone());
                })?;
            } else {
                let saved = (em.var_space, em.cur_module, em.locals, em.cells, em.deferred_ranges);
                em.var_space = il.space;
                em.cur_module = il.module.as_deref();
                em.locals = &no_locals;
                em.cells = &no_cells;
                em.deferred_ranges = &no_ranges;
                let lowered = em.lower(&tl.value, Some(declared));
                (em.var_space, em.cur_module, em.locals, em.cells, em.deferred_ranges) = saved;
                lowered.inspect_err(|_| {
                    crate::decline_site::note_top_let(top_let_site_name(il, ctx), il.module.clone());
                })?;
            }
            let owned = own_frame || em.rc_owned_result(&tl.value);
            store_top_let(&mut em, owned, declared, gidx)?;
            if let Some(&mem) = em.work.placed.get(&(il.space, tl.var)) {
                em.emit_placed_init(gidx, mem)?;
            }
        }
        if charge_entry {
            em.emit_det_charge_const(1);
        }
        em.prejudge_frame_stores(body);
        let mut handed: Option<u32> = None;
        match (ret, effect_raw) {
            (None, _) => em.lower_stmt_expr(body)?,
            (Some(want), None) => {
                em.lower_tail(body, Some(want))?;
                let owned_tail =
                    em.rc_owned_result(crate::rc_ownership::rc_tail(body));
                if em.rc_droppable(want) && owned_tail {
                    em.witness_tail_owned();
                }
                if em.rc_droppable(want) && !owned_tail {
                    hand_over_tail(&mut em, body, &mut handed);
                }
            }
            (Some(want), Some(raw)) => {
                if raw == SliceTy::Unit && !matches!(slice_ty_of(&body.ty, ctx.types), Some(SliceTy::Result(..))) {
                    em.lower_stmt_expr(body)?;
                    em.f.instructions().i32_const(0);
                } else {
                    em.lower_tail(body, Some(raw))?;
                    let owned_tail = em.rc_owned_result(crate::rc_ownership::rc_tail(body));
                    if em.rc_droppable(raw) && owned_tail {
                        em.witness_tail_owned();
                    }
                    if em.rc_droppable(raw) && !owned_tail {
                        hand_over_tail(&mut em, body, &mut handed);
                    }
                }
                em.wrap_ok(raw, want)?;
                em.witness_tail_owned();
            }
        }
        release_top_lets_for_measurement(&mut em, in_main, top_lets, ctx);
        let plan = em.exit_plan(crate::exit_plan::Continuation::ReturnSuccess);
        em.emit_exit(&plan);
        if let Some(p) = handed {
            em.tail_consumed.remove(&p);
        }
        release_runtime_blocks_for_measurement(&mut em, in_main);
        em.rc_owned.clear();
        if let (Some(w), Some(name)) = (em.witness.take(), &witness_name) {
            crate::witness::push_recorded(name, w);
            crate::witness::rc::frame(anchor_serial, name);
        }
        record_meter_reads(&em, witness_name.as_deref());
        exit_ledger = std::mem::take(&mut em.exit_ledger);
        drop_fns = {
            let hs = em.work.helpers.borrow();
            hs.iter()
                .enumerate()
                .filter(|(_, h)| {
                matches!(
                    h,
                    crate::work::Helper::DropList { .. }
                        | crate::work::Helper::DropShape { .. }
                        | crate::work::Helper::DropMapSpine { .. }
                        | crate::work::Helper::DropEntries { .. }
                        | crate::work::Helper::DropFn { .. }
                        | crate::work::Helper::DropCell { .. }
                        | crate::work::Helper::DropHttpCall
                )
            })
                .map(|(p, _)| em.work.helper_base.get() + p as u32)
                .collect()
        };
        for (id, &(idx, _)) in em.locals.iter() {
            if let Some(n) = (ctx.var_name)(var_space, *id) {
                local_names.insert(idx, n);
            }
        }
        if em.hold_i32_depth != 0 || em.hold_i64_depth != 0 || em.hold_f64_depth != 0 {
            return unsup(&format!(
                "BUG:hold-imbalance:i32={},i64={},f64={}",
                em.hold_i32_depth, em.hold_i64_depth, em.hold_f64_depth
            ));
        }
    }
    f.instructions().end();
    crate::exit_plan::validate_exits(&f, &exit_ledger, &fn_name, &drop_fns, |idx| {
        local_names.get(&idx).map_or_else(|| format!("local #{idx}"), |n| format!("local `{n}`"))
    })?;
    crate::witness::anchor::seal(anchor_serial, &f);
    if let Some(name) = &witness_name {
        crate::witness::anchor::name(anchor_serial, name);
    }
    record_heap_params(anchor_serial, prims_before, params, ctx.types, env_shift, &fn_name);
    crate::prim_shape::log_fn(&fn_name, cur_module, &params.iter().map(|(v, _)| *v).collect::<Vec<_>>(), body, None);
    Ok((f, calls))
}

pub(crate) fn fn_signature(f: &IrFunction, types: &TypeTable) -> Result<(Vec<SliceTy>, Option<SliceTy>), String> {
    if f.generics.is_some() {
        return Err("generic".into());
    }
    if !f.mutated_params.is_empty() {
        return Err("mut-param".into());
    }
    let mut params = Vec::new();
    for p in &f.params {
        let Some(sty) = slice_ty_of(&p.ty, types) else {
            return Err(format!("param-ty:{}", ty_name(&p.ty)));
        };
        params.push(sty);
    }
    let ret = match &f.ret_ty {
        Ty::Unit | Ty::Never if f.is_effect => {
            Some(SliceTy::Result(types.intern(SliceTy::Unit), types.intern(STR)))
        }
        Ty::Unit | Ty::Never => None,
        other => match slice_ty_of(other, types) {
            Some(sty @ SliceTy::Result(..)) => Some(sty),
            Some(sty) if f.is_effect => {
                Some(SliceTy::Result(types.intern(sty), types.intern(STR)))
            }
            Some(sty) => Some(sty),
            None => return Err(format!("ret-ty:{}", ty_name(other))),
        },
    };
    Ok((params, ret))
}

fn opens_a_race_arm(body: &IrExpr) -> bool {
    let IrExprKind::Block { stmts, .. } = &body.kind else { return false };
    stmts.iter().any(|st| {
        matches!(&st.kind, almide_ir::IrStmtKind::Bind { value, .. }
            if matches!(&value.kind, IrExprKind::RuntimeCall { symbol, .. } if symbol.as_str() == almide_ir::runtime_use::race_prim("enter")))
    })
}

fn body_region_enter_var(body: &IrExpr) -> Option<(VarId, bool)> {
    let IrExprKind::Block { stmts, .. } = &body.kind else {
        return None;
    };
    for st in stmts {
        if let almide_ir::IrStmtKind::Bind { var, value, .. } = &st.kind
            && let IrExprKind::RuntimeCall { symbol, .. } = &value.kind
            && let budget = symbol.as_str() == "almide_rt_prim_budget_enter"
            && (budget || almide_ir::runtime_use::sets_a_deadline(symbol.as_str()))
        {
            return Some((*var, budget));
        }
    }
    None
}

fn populate_tail_release_set(
    em: &mut Emitter<'_>,
    cur_module: Option<&str>,
    env_shift: u32,
    params: &[(VarId, SliceTy)],
    body: &IrExpr,
    param_owned: &Option<Vec<bool>>,
) {
    let _ = cur_module;
    for (k, &(_, pty)) in params.iter().enumerate() {
        if em.rc_droppable(pty) {
            em.owned_ty.insert(env_shift + k as u32, pty);
            if param_is_owned(param_owned, k) {
                em.rc_frame_params.push(env_shift + k as u32);
            }
        }
    }
    if env_shift != 0 {
        return;
    }
    if em.body_takes_raw_address(body) {
        let ids: Vec<VarId> = params.iter().map(|&(v, _)| v).collect();
        let raw = crate::exit_plan::raw_address_sources(body, &ids);
        em.loop_back_releasable = params
            .iter()
            .enumerate()
            .map(|(k, &(v, _))| (v, env_shift + k as u32))
            .filter(|(v, idx)| !raw.contains(v) && em.rc_frame_params.contains(idx))
            .map(|(_, idx)| idx)
            .collect();
        return;
    }
    em.tail_release_allowed = true;
}

fn arm_witness(
    em: &mut Emitter<'_>,
    params: &[(VarId, SliceTy)],
    env_shift: u32,
    param_owned: &Option<Vec<bool>>,
) {
    let mut w = crate::witness::WitnessRecorder::new();
    for (k, &(_, pty)) in params.iter().enumerate() {
        if em.rc_droppable(pty) {
            if param_is_owned(param_owned, k) {
                w.param_owned(env_shift + k as u32);
            } else {
                w.param_lent(env_shift + k as u32);
            }
        }
    }
    em.witness = Some(w);
}

fn handed_param(em: &Emitter<'_>, body: &IrExpr) -> Option<u32> {
    let almide_ir::IrExprKind::Var { id } = &crate::rc_ownership::rc_tail(body).kind else { return None };
    if em.metered || em.cells.contains(id) {
        return None;
    }
    let (idx, _) = *em.locals.get(id)?;
    (em.rc_frame_params.contains(&idx) && !em.rc_owned.contains(&idx) && !em.arm_rests.locals().any(|l| l == idx) && !em.tail_consumed.contains(&idx))
        .then_some(idx)
}

fn hand_over_tail(em: &mut Emitter<'_>, body: &IrExpr, handed: &mut Option<u32>) {
    if let Some(p) = handed_param(em, body) {
        if let Some(w) = em.witness.as_mut() {
            if !w.move_local(p) {
                w.poison();
            }
        }
        em.tail_consumed.insert(p);
        *handed = Some(p);
        return;
    }
    em.rc_inc_top();
    if em.witness.is_some() {
        em.witness_tail_var(crate::rc_ownership::rc_tail(body));
    }
}

fn matched_params(params: &[(VarId, SliceTy)], self_index: Option<u32>, body: &IrExpr, ctx: &Ctx) -> HashMap<VarId, bool> {
    let own = self_index.and_then(|at| ctx.table.infos.iter().find(|i| i.wasm_index == at));
    own.map(|info| crate::param_take::matched_params(params, &info.param_mut_decl, body)).unwrap_or_default()
}

fn param_is_owned(param_owned: &Option<Vec<bool>>, k: usize) -> bool {
    param_owned.as_ref().map_or(true, |v| v.get(k).copied().unwrap_or(true))
}

fn record_signature(em: &Emitter<'_>, params: &[(VarId, SliceTy)], self_index: Option<u32>, param_owned: &Option<Vec<bool>>) {
    let Some(index) = self_index.filter(|_| crate::witness::collecting()) else { return };
    let modes = params.iter().enumerate().filter(|(_, p)| em.rc_droppable(p.1));
    crate::witness::modes::signature(index, modes.map(|(k, _)| u8::from(param_is_owned(param_owned, k))).collect());
}

fn record_meter_reads(em: &Emitter<'_>, name: Option<&str>) {
    let n = em.work.meter_reads_pending.replace(0);
    if let Some(name) = name.filter(|_| n > 0) {
        *em.work.meter_reads.borrow_mut().entry(name.to_string()).or_default() += n;
    }
}
