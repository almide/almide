pub(crate) struct AddrState {
    consts: BTreeMap<ValueId, i64>,
    scaled: BTreeSet<ValueId>,
    addrs: BTreeMap<ValueId, Addr>,
    reassigned: BTreeSet<ValueId>,
    set_locals: BTreeSet<ValueId>,
    const_lists: BTreeMap<ValueId, Vec<String>>,
    const_elems: BTreeSet<ValueId>,
    empty_lists: BTreeSet<ValueId>,
    stored: BTreeSet<ValueId>,
    addr_operands: BTreeSet<ValueId>,
    alloc_rec: BTreeMap<ValueId, u16>,
    declared_values: BTreeMap<ValueId, NTy>,
    guarded_enum_reads: BTreeMap<ValueId, u32>,
    null_init: BTreeSet<ValueId>,
    list_finish: BTreeMap<ValueId, ValueId>,
    option_tags: BTreeMap<ValueId, bool>,
    known_none: BTreeSet<ValueId>,
    str_lists: BTreeSet<ValueId>,
    res_tags: BTreeMap<ValueId, (ValueId, bool)>,
    pending: BTreeMap<ValueId, ValueId>,
    arms: Vec<(Option<ValueId>, bool)>,
    arms_left: Vec<Option<bool>>,
    arms_kept: usize,
    hoisted: BTreeMap<ValueId, bool>,
    exit_proven: BTreeMap<ValueId, bool>,
    map_lens: BTreeMap<ValueId, ValueId>,
    len_plus: BTreeMap<ValueId, (ValueId, ValueId)>,
    scaled_src: BTreeMap<ValueId, ValueId>,
    arith: BTreeSet<ValueId>,
    borrow_reads: BTreeSet<ValueId>,
    moved_index_reads: BTreeSet<ValueId>,
    moves: BTreeSet<ValueId>,
    moves_last: BTreeSet<ValueId>,
    moves_first: BTreeSet<ValueId>,
    moves_partial: BTreeSet<ValueId>,
    slot_reads: crate::native_slot_takes::SlotReads,
    whole: BTreeSet<ValueId>,
    building: BTreeMap<ValueId, Vec<bool>>,
    whole_enum: BTreeMap<ValueId, (u32, usize)>,
    single: BTreeMap<ValueId, bool>,
    single_rec: BTreeMap<ValueId, bool>,
    single_rec_typed_late: BTreeMap<ValueId, ValueId>,
    building_enum: BTreeMap<ValueId, (u32, Vec<Option<NTy>>)>,
    pushed: BTreeSet<ValueId>,
    literal: BTreeMap<ValueId, (usize, usize)>,
    borrowed_list_slots: BTreeSet<(ValueId, ValueId)>,
}

impl AddrState {
    pub(crate) fn new(func: &MirFunction, sigs: &crate::render_native::NativeSigs) -> Self {
        let mut alloc_rec = slots::declared_blocks(func);
        note_signature_recs(func, sigs, &mut alloc_rec);
        note_carrier_recs(func, sigs, &mut alloc_rec);
        note_join_recs(func, &mut alloc_rec);
        heap_slot::note_heap_slot_recs(func, &mut alloc_rec);
        let (handle_of, consts, base_of) = block_bases(func);
        let (mut moves, moves_last, mut moves_first, moves_partial) = slots::movable_loads(func, &base_of);
        for (i, op) in func.ops.iter().enumerate() {
            let crate::Op::Prim { kind: crate::PrimKind::LoadHandle, dst: Some(d), args } = op else { continue };
            if !(moves.contains(d) || moves_first.contains(d)) {
                continue;
            }
            let Some(&(base, Some(off))) = args.first().and_then(|a| base_of.get(a)) else { continue };
            if !func.inout_params.contains(&base) {
                continue;
            }
            let k = (off - i64::from(crate::lower::layout::BLOCK_HEADER)) / i64::from(crate::lower::layout::SLOT_SIZE);
            let place = format!("{}.f{k}", crate::render_native::var(base));
            if !crate::native_inout::field_moves_out(func, i, base, &place) {
                moves.remove(d);
                moves_first.remove(d);
            }
        }
        let str_lists = slots::type_blocks(func, sigs, &mut alloc_rec, &slots::Facts { handle_of: &handle_of, base_of: &base_of, consts: &consts });
        let mut enum_sources = alloc_rec.clone();
        if let Some((params, _)) = sigs.get(&func.name) {
            for (param, kind) in func.params.iter().zip(params) {
                if let crate::render_native::NativeSigKind::Rec(i) = kind {
                    enum_sources.insert(param.value, *i);
                }
            }
        }
        let guarded_enum_reads = crate::native_borrowed_tco::guarded_reads(func, &enum_sources);
        let alloc_rec = func
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Alloc { dst, init: Init::DynList { .. } | Init::DynListStr { .. } | Init::DynStr { .. } | Init::Empty, .. } => alloc_rec.get(dst).map(|i| (*dst, *i)),
                Op::Alloc { dst, init: Init::OptNone | Init::ResOkScalar { .. } | Init::ResErrStr { .. }, .. } => {
                    alloc_rec.get(dst).filter(|i| carrier::is_carrier(**i)).map(|i| (*dst, *i))
                }
                Op::Alloc { dst, init: Init::IntList(vs), .. } if vs.is_empty() => alloc_rec.get(dst).copied()
                    .filter(|i| crate::render_native_rec::is_empty_collection(*i)).map(|i| (*dst, i)),
                Op::ListLit { dst, elems } => alloc_rec
                    .get(dst)
                    .filter(|i| crate::render_native_rec::enum_cases(**i).is_some() || crate::render_native_rec::all_scalar_struct(**i) || crate::render_native_rec::closure_sig(**i).is_some()
                        || (elems.is_empty() && crate::render_native_rec::is_empty_collection(**i)))
                    .map(|i| (*dst, *i)),
                _ => None,
            })
            .collect();
        let whole = slots::built_whole(func, &alloc_rec, &base_of);
        let whole_enum = slots::enum_built_whole(func, &alloc_rec, &base_of, &consts);
        let generated = |b: &ValueId| alloc_rec.get(b).is_some_and(|i| crate::render_native_rec::list_elem(*i).is_some());
        let single: BTreeMap<ValueId, bool> =
            slots::single_elem_lists(func, &base_of, &consts).into_iter().filter(|b| !generated(b)).map(|b| (b, false)).collect();
        let pushed: BTreeSet<ValueId> = slots::filled_in_order(func, &base_of, &consts)
            .into_iter()
            .chain(slots::dense_loop_fills(func, &consts))
            .filter(|b| !single.contains_key(b))
            .collect();
        let mut list_kinds = alloc_rec.clone();
        if let Some((params, _)) = sigs.get(&func.name) {
            for (param, kind) in func.params.iter().zip(params) {
                let held = func.owned_params.contains(&param.value) || func.inout_params.contains(&param.value);
                if let (true, crate::render_native::NativeSigKind::Rec(i)) = (held, kind) {
                    list_kinds.entry(param.value).or_insert(*i);
                }
            }
        }
        let candidates: Vec<ValueId> = slots::single_elem_blocks(func, &base_of, &consts)
            .into_iter()
            .filter(|b| pushed.contains(b) && generated(b))
            .collect();
        let single_rec = candidates.iter().filter(|b| pushes_onto_own_kind(func, **b, &list_kinds)).map(|b| (*b, false)).collect();
        let single_rec_typed_late = candidates
            .iter()
            .filter(|b| !pushes_onto_own_kind(func, **b, &list_kinds))
            .filter_map(|b| appended_to_untyped(func, *b, &list_kinds).map(|s| (*b, s)))
            .collect();
        let reassigned = stale_handles(func);
        let const_lists: BTreeMap<_, _> = slots::const_str_lists(func, &base_of, &consts)
            .into_iter().filter(|(v, _)| !alloc_rec.contains_key(v) && func.ret != Some(*v)).collect();
        set_const_lists(const_lists.keys().copied().collect());
        let const_elems = const_list_elems(func, &const_lists.keys().copied().collect(), &base_of);
        let stored = func
            .ops
            .iter()
            .filter_map(|op| match op {
                Op::Prim { kind: PrimKind::Store { .. }, args, .. } if args.len() == 2 => Some(args[1]),
                _ => None,
            })
            .collect();
        let addr_operands = addr_operands_of(func);
        let null_init = value::null_initializers(func, &alloc_rec);
        let option_tags = option_tags::sites(func, &alloc_rec, &base_of, &consts);
        AddrState {
            guarded_enum_reads,
            option_tags,
            known_none: option_tags::known_none(func),
            declared_values: func.aggregate_blocks.iter().filter_map(|(v, key)|
                crate::render_native_rec::declared_kind(key).map(|k| (*v, k))).collect(),
            str_lists,
            alloc_rec,
            null_init,
            list_finish: crate::native_list_finish::finalizers(func),
            addr_operands,
            consts: BTreeMap::new(),
            scaled: BTreeSet::new(),
            addrs: BTreeMap::new(),
            reassigned,
            set_locals: func.ops.iter().filter_map(|op| match op {
                Op::SetLocal { local, .. } => Some(*local),
                _ => None,
            }).collect(),
            const_lists,
            const_elems,
            empty_lists: empty_list_blocks(func),
            stored,
            res_tags: BTreeMap::new(),
            pending: BTreeMap::new(),
            arms: Vec::new(),
            arms_left: Vec::new(),
            arms_kept: 0,
            hoisted: carrier::hoisted_sides(func),
            exit_proven: carrier::exit_proven_sides(func),
            map_lens: BTreeMap::new(),
            len_plus: BTreeMap::new(),
            scaled_src: BTreeMap::new(),
            arith: BTreeSet::new(),
            borrow_reads: crate::render_native_borrow_read::borrow_reads(func),
            moved_index_reads: crate::render_native_borrow_read::moved_index_reads(func),
            moves,
            moves_last,
            moves_first,
            moves_partial,
            slot_reads: crate::native_slot_takes::slot_reads(func),
            whole,
            building: BTreeMap::new(),
            whole_enum,
            building_enum: BTreeMap::new(),
            single,
            single_rec,
            single_rec_typed_late,
            pushed,
            literal: BTreeMap::new(),
            borrowed_list_slots: slots::borrowed_stores(func, &handle_of, &base_of),
        }
    }
}

impl AddrState {
    pub(crate) fn slot_alias(&self, v: &ValueId) -> bool {
        self.slot_reads.aliases.get(v).is_some_and(|s| crate::native_slot_takes::snapshot_slot(*s))
    }

    pub(crate) fn still_empty_list(&self, v: &ValueId) -> bool {
        self.empty_lists.contains(v) && !self.set_locals.contains(v)
    }
}
