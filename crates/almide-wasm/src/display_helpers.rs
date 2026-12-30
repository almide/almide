use super::*;

pub(crate) fn build_display_helpers(
    table: &FnTable,
    types: &TypeTable,
    work: &FnWork,
    pool: &mut Pool,
) -> Result<std::collections::HashSet<usize>, EmitError> {
    let mut all_calls = std::collections::HashSet::new();
    loop {
        let (todo, todo_named): (Vec<(u32, u32)>, Vec<(crate::work::NamedOp, u32)>) = {
            let hs = work.helpers.borrow();
            let bodies = work.display_bodies.borrow();
            let named_bodies = work.named_bodies.borrow();
            let d = hs
                .iter()
                .filter_map(|h| match h {
                    Helper::DisplayNamed { ti, irk } if !bodies.contains_key(&(*ti, *irk)) => Some((*ti, *irk)),
                    _ => None,
                })
                .collect();
            let n = hs
                .iter()
                .filter_map(|h| match h {
                    Helper::NamedOp { op, ti } if !named_bodies.contains_key(&(*op, *ti)) => {
                        Some((*op, *ti))
                    }
                    _ => None,
                })
                .collect();
            (d, n)
        };
        let todo_scan: Vec<crate::ETy> = {
            let hs = work.helpers.borrow();
            let scan_bodies = work.scan_bodies.borrow();
            hs.iter()
                .filter_map(|h| match h {
                    Helper::ScanDeep { key } if !scan_bodies.contains_key(key) => Some(*key),
                    _ => None,
                })
                .collect()
        };
        let built_ty = build_display_ty_helpers(table, types, work, pool, &mut all_calls)?;
        if todo.is_empty() && todo_named.is_empty() && todo_scan.is_empty() && !built_ty {
            return Ok(all_calls);
        }
        for key in todo {
            match build_one_display_helper(table, types, work, pool, key) {
                Ok((f, calls)) => {
                    all_calls.extend(calls.iter().copied());
                    work.display_bodies
                        .borrow_mut()
                        .insert(key, crate::work::DisplayBuild::Built(f));
                }
                Err(e) => {
                    work.display_bodies.borrow_mut().insert(key, crate::work::DisplayBuild::Failed);
                    return Err(e);
                }
            }
        }
        for (op, ti) in todo_named {
            match build_one_named_helper(table, types, work, pool, op, ti) {
                Ok((f, calls)) => {
                    all_calls.extend(calls.iter().copied());
                    work.named_bodies
                        .borrow_mut()
                        .insert((op, ti), crate::work::DisplayBuild::Built(f));
                }
                Err(e) => {
                    work.named_bodies
                        .borrow_mut()
                        .insert((op, ti), crate::work::DisplayBuild::Failed);
                    return Err(e);
                }
            }
        }
        for key in todo_scan {
            match build_one_scan_helper(table, types, work, pool, key) {
                Ok((f, calls)) => {
                    all_calls.extend(calls.iter().copied());
                    work.scan_bodies.borrow_mut().insert(key, crate::work::DisplayBuild::Built(f));
                }
                Err(e) => {
                    work.scan_bodies.borrow_mut().insert(key, crate::work::DisplayBuild::Failed);
                    return Err(e);
                }
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct Shell {
    pub(crate) params: u32,
    pub(crate) i32s: u32,
    pub(crate) cursor: u32,
    pub(crate) tmp_i32: u32,
    pub(crate) scr_i32: u32,
}

impl Shell {
    pub(crate) const PAIR: Shell = Shell { params: 2, i32s: 3, cursor: 2, tmp_i32: 3, scr_i32: 4 };
    pub(crate) const SCAN: Shell = Shell { params: 4, i32s: 5, cursor: 8, tmp_i32: 6, scr_i32: 7 };
    pub(crate) const ONE: Shell = Shell { params: 1, i32s: 3, cursor: 1, tmp_i32: 2, scr_i32: 3 };
}

pub(crate) fn build_helper_body(
    table: &FnTable,
    types: &TypeTable,
    work: &FnWork,
    pool: &mut Pool,
    (shell, hw): (Shell, Option<crate::witness::helper::HelperWitness>),
    body: impl FnOnce(&mut Emitter<'_>) -> Result<(), EmitError>,
) -> Result<(wasm_encoder::Function, std::collections::HashSet<usize>), EmitError> {
    use crate::emitter::{HOLD_F64_POOL, HOLD_I32_POOL, HOLD_I64_POOL};
    use wasm_encoder::ValType;
    let local_decls = [
        (shell.i32s, ValType::I32),
        (1, ValType::I64),
        (1, ValType::F64),
        (HOLD_I32_POOL, ValType::I32),
        (HOLD_I64_POOL, ValType::I64),
        (HOLD_F64_POOL, ValType::F64),
    ];
    let scr_i64 = shell.params + shell.i32s;
    let scr_f64 = scr_i64 + 1;
    let holds = scr_f64 + 1;
    let mut f = wasm_encoder::Function::new(local_decls);
    let anchor_serial = crate::witness::anchor::begin_fn();
    let mut calls = std::collections::HashSet::new();
    let empty_locals = std::collections::HashMap::new();
    let empty_constants = std::collections::HashMap::new();
    let empty_globals = std::collections::HashMap::new();
    let empty_ranges = std::collections::HashMap::new();
    let empty_cells = std::collections::HashSet::new();
    let (recorded, footprint);
    {
        let mut em = Emitter {
            var_space: 0,
            pool,
            locals: &empty_locals,
            rc_param_ceiling: 0,
            tail_release_allowed: false,
            rc_frame_params: Vec::new(),
            tail_consumed: Default::default(),
            loop_back_releasable: Default::default(),
            loop_carried: Default::default(),
            loop_carried_raw: Default::default(),
            self_index: None,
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
            exit_ledger: Vec::new(),
            arm_rests: Default::default(),
            borrow_base: 0,
            borrow_pool: crate::emitter::BORROW_POOL,
            table,
            types,
            calls: &mut calls,
            fn_ret: None,
            cursor_local: shell.cursor,
            tmp_i32_local: shell.tmp_i32,
            scr_i32_local: shell.scr_i32,
            scr_i64_local: scr_i64,
            in_main: false,
            build_depth: 0,
            work,
            globals: &empty_globals,
            global_constants: &empty_constants,
            deferred_ranges: &empty_ranges,
            metered: false,
            charges: false,
            cells: &empty_cells,
            tomb_vars: &empty_cells,
            raw_map_read: false,
            tomb_tail: Default::default(),
            moves: Default::default(),
            shell_source: None,
            matched_params: Default::default(),
            spent_params: Default::default(),
            nulled_by_call: Vec::new(),
            known_empty: std::collections::HashSet::new(),
            once_bound: std::collections::HashSet::new(),
            bind_into_null: None,
            owed_empty: Vec::new(),
            null_temps: std::collections::HashSet::new(),
            half_built: 0,
            region_repair: None,
            loop_ctl: None,
            hoisted_counts: HashMap::new(),
            room_limits: HashMap::new(),
            cow_flags: HashMap::new(),
            cow_prejudged: HashSet::new(),
            judged_global: None,
            bounds_facts: None,
            fixed_facts: Vec::new(),
            payload_ptrs: HashMap::new(),
            int_ranges: HashMap::new(),
            len_floors: HashMap::new(),
            cut_facts: HashMap::new(),
            loop_entry_ranges: None,
            in_tail: false,
            try_see_through: false,
            branch_depth: 0,
            witness: hw.as_ref().map(|h| h.arm()),
            cur_module: None,
            hold_i32_base: holds,
            hold_i32_depth: 0,
            hold_i64_base: holds + HOLD_I32_POOL,
            hold_i64_depth: 0,
            hold_f64_base: holds + HOLD_I32_POOL + HOLD_I64_POOL,
            hold_f64_depth: 0,
            scr_f64_local: scr_f64,
            key_eq: false,
            f: &mut f,
        };
        body(&mut em)?;
        footprint = hw.as_ref().map(|_| crate::witness::helper::footprint(&em));
        recorded = em.witness.take();
    }
    f.instructions().end();
    crate::witness::helper::finish(hw, recorded, footprint, &f, anchor_serial);
    crate::witness::anchor::seal(anchor_serial, &f);
    Ok((crate::used_locals::declare_used(f, shell.params), calls))
}

pub(crate) fn build_one_scan_helper(
    table: &FnTable,
    types: &TypeTable,
    work: &FnWork,
    pool: &mut Pool,
    key: crate::ETy,
) -> Result<(wasm_encoder::Function, std::collections::HashSet<usize>), EmitError> {
    use wasm_encoder::BlockType;
    let hw = crate::witness::helper::HelperWitness::new(format!("<scan:{key:?}>"), "scan", &[0]);
    build_helper_body(table, types, work, pool, (Shell::SCAN, hw), |em| {
        let (blk, stride, off, needle, p_, end_) = (0u32, 1u32, 2u32, 3u32, 4u32, 5u32);
        let kt = em.types.el(key);
        {
            let mut i = em.f.instructions();
            i.local_get(blk)
                .i32_const(almide_layout::PAYLOAD as i32)
                .i32_add()
                .local_tee(p_);
            i.local_get(blk).i32_load(len_memarg()).i32_add().local_set(end_);
            i.block(BlockType::Empty).loop_(BlockType::Empty);
            i.local_get(p_).local_get(end_).i32_ge_u().br_if(1);
            i.local_get(p_)
                .local_get(off)
                .i32_add()
                .i32_load(wasm_encoder::MemArg { offset: 0, align: 2, target: wasm_encoder::MemArgTarget::Memory(0), ordering: None });
            i.local_get(needle);
        }
        em.key_eq = true;
        em.emit_val_eq(kt)?;
        {
            let mut i = em.f.instructions();
            i.if_(BlockType::Empty);
            i.local_get(p_).return_();
            i.end();
            i.local_get(p_).local_get(stride).i32_add().local_set(p_);
            i.br(0).end().end();
            i.i32_const(almide_layout::NULL_ADDR as i32);
        }
        Ok(())
    })
}

pub(crate) fn build_one_named_helper(
    table: &FnTable,
    types: &TypeTable,
    work: &FnWork,
    pool: &mut Pool,
    op: crate::work::NamedOp,
    ti: u32,
) -> Result<(wasm_encoder::Function, std::collections::HashSet<usize>), EmitError> {
    let hash = matches!(op, crate::work::NamedOp::HashTy);
    let lent: &[u32] = if hash { &[0] } else { &[0, 1] };
    let hw = crate::witness::helper::HelperWitness::new(format!("<named-op:{op:?}:{ti}>"), "named-op", lent);
    let shell = if hash { Shell::ONE } else { Shell::PAIR };
    build_helper_body(table, types, work, pool, (shell, hw), |em| {
        em.key_eq = matches!(op, crate::work::NamedOp::KeyEq | crate::work::NamedOp::KeyEqTy);
        if matches!(op, crate::work::NamedOp::Eq | crate::work::NamedOp::KeyEq) && em.types.named_on_cycle(ti) {
            return em.emit_named_eq_deep(ti);
        }
        if hash {
            return em.emit_deep_hash_body(em.types.el(crate::ETy::from_index(ti as usize)));
        }
        em.f.instructions().local_get(0).local_get(1);
        match op {
            crate::work::NamedOp::Eq | crate::work::NamedOp::KeyEq => em.emit_named_eq(ti, &mut vec![ti]),
            crate::work::NamedOp::Cmp => em.emit_named_cmp(ti),
            crate::work::NamedOp::EqTy | crate::work::NamedOp::KeyEqTy => {
                em.emit_val_eq_level(em.types.el(crate::ETy::from_index(ti as usize)), &mut Vec::new())
            }
            crate::work::NamedOp::CmpTy => em.emit_val_cmp_level(em.types.el(crate::ETy::from_index(ti as usize))),
            crate::work::NamedOp::HashTy => unreachable!("answered above"),
        }
    })
}

pub(crate) fn build_one_display_helper(
    table: &FnTable,
    types: &TypeTable,
    work: &FnWork,
    pool: &mut Pool,
    (ti, irk): (u32, u32),
) -> Result<(wasm_encoder::Function, std::collections::HashSet<usize>), EmitError> {
    let hw = crate::witness::helper::HelperWitness::new(format!("<display:{ti}>"), "display", &[0]);
    let ir = work.display_ir(irk);
    build_helper_body(table, types, work, pool, (Shell::PAIR, hw), |em| {
        em.f.instructions().local_get(1).local_set(2);
        em.f.instructions().local_get(0);
        let mut path = vec![ti];
        em.on_tail_spine(ti, |em| em.emit_display_named(ti, ir.as_ref(), &mut path))?;
        em.f.instructions().local_get(2);
        Ok(())
    })
}

pub(crate) fn record_field_ir<'t>(ir: Option<&'t Ty>, name: &str) -> Option<&'t Ty> {
    match ir? {
        Ty::Record { fields } | Ty::OpenRecord { fields } => {
            fields.iter().find(|(f, _)| f.as_str() == name).map(|(_, t)| t)
        }
        _ => None,
    }
}

pub(crate) fn ir_arg(ir: Option<&Ty>, i: usize) -> Option<&Ty> {
    match ir? {
        Ty::Applied(_, args) => args.get(i),
        Ty::Tuple(elems) => elems.get(i),
        _ => None,
    }
}
