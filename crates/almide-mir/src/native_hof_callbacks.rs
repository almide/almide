// Included by native_hof: checked adapters for first-class callback values.
/// What the function-typed arguments add before and beside the call: the
/// env arrays' bindings, and the shims they need.
#[derive(Default)]
struct FnArgOut {
    prelude: Vec<String>,
    shims: Vec<&'static str>,
    reads: Vec<crate::render_native_bounds::Slot>,
    share: Vec<String>,
    /// The callback takes the lent receiver's payload by reference.
    lent: bool,
    /// The callback takes each string it is handed by reference: the call
    /// names the lent-string twin ([`str_lent_route`]).
    str_lent: bool,
}

/// What rendering the function-typed argument needs to see.
struct FnArgCx<'a> {
    user_fns: &'a BTreeMap<&'a str, &'a MirFunction>,
    sigs: &'a NativeSigs,
    tys: &'a BTreeMap<ValueId, NTy>,
    origins: &'a BTreeMap<ValueId, (String, Vec<ValueId>)>,
    /// The op index, which names the env array.
    at: usize,
    bounds: &'a [(String, almide_lang::capability_bounds::Cap)],
    /// The type param of a lent `Option` receiver ([`lent_var`]), or of a
    /// list receiver whose elements are lent ([`elem_lent_twin`]).
    lent: Option<&'a str>,
    /// `lent` names a list receiver's element: the value-converting adapter
    /// may take it by reference too.
    elem_lent: bool,
    /// The type param a callback returns that the runtime only orders
    /// ([`key_only_var`]): a tuple record there goes as a Rust tuple.
    key: Option<&'a str>,
    /// The call may name the lent-string twin ([`str_lent_route`]): a
    /// callback that only reads each string it is handed takes it lent.
    str_lent: bool,
}

/// The adapter for the function-typed argument `a` (kind `t`) of declared
/// type `(dps) -> dret`, binding the type params it fixes; the env array's
/// binding and any shim it needs go to `side`.
fn fn_arg(cx: &FnArgCx<'_>, env: &mut Env, (dps, dret): (&[DTy], &DTy), (a, t): (&CallArg, NTy), side: &mut FnArgOut) -> Option<String> {
    for values in [false, true] {
        if values && dps.iter().chain([dret]).any(|d| mentions_comparison_bound(d, cx.bounds)) { continue; }
        let mut trial = env.clone();
        let mut extra = FnArgOut::default();
        if let Some(code) = fn_arg_with_values(cx, &mut trial, (dps, dret), (a, t), &mut extra, values) {
            *env = trial;
            side.prelude.extend(extra.prelude);
            side.shims.extend(extra.shims);
            side.reads.extend(extra.reads);
            side.share.extend(extra.share);
            side.lent |= extra.lent;
            side.str_lent |= extra.str_lent;
            return Some(code);
        }
    }
    None
}

fn fn_arg_with_values(cx: &FnArgCx<'_>, env: &mut Env, (dps, dret): (&[DTy], &DTy), (a, t): (&CallArg, NTy), side: &mut FnArgOut, values: bool) -> Option<String> {
    let (CallArg::Handle(blk) | CallArg::Scalar(blk)) = a else { return None };
    let origin = cx.origins.get(blk);
    let lambda = origin.map(|(name, _)| name.as_str());
    // A lambda borrows its env; a user param it takes over (a move param,
    // `native_move_params`) gets the value the runtime hands the adapter.
    let mut moved: Vec<bool> = match lambda {
        Some(lambda) => {
            let l = cx.user_fns.get(lambda)?;
            if l.params.first().is_some_and(|p| l.owned_params.contains(&p.value)) { return None; }
            clo::lambda_moves(l)
        }
        None => Vec::new(),
    };
    let declared = match t {
        NTy::Rec(i) | NTy::RecRef(i) => rec::closure_sig(i),
        _ => None,
    };
    let (ps, ret) = if let Some(lambda) = lambda { clo::lambda_sig(cx.sigs, lambda)? }
        else { let (ps, ret) = declared?; (ps.into_iter().map(clo::arg_kind).collect(), ret.map(clo::arg_kind)) };
    if ret.is_none() && *dret != DTy::Unit { return None; }
    if let Some(function) = current_fn() {
        crate::trace::trace_for("ALMIDE_DBG_LOWER_FN", &function, || format!("callback {lambda:?} values={values} params={ps:?} ret={ret:?} env={env:?} dps={dps:?} dret={dret:?}"));
    }
    if !matches!(t, NTy::Vec | NTy::VecRef) && !rec::is_closure(t) { return None; }
    let layout = callback_layout(dps, ps.len())?;
    callback_bounds_hold(cx, lambda, t, &layout, dret)?;
    let tuples = values || dps.iter().chain([dret]).any(|d| has_value_conversion(d) || mentions_bytes(d));
    let bits: Vec<Lane> = if tuples {
        for ((d, _), k) in layout.iter().zip(&ps) { bind_callback_shape(env, d, clo::owned_nty(*k))?; }
        if let Some(ret) = ret { bind_callback_shape(env, dret, clo::owned_nty(ret))?; }
        Vec::new()
    } else { dps
        .iter()
        .zip(&ps)
        .map(|(dp, k)| {
            let f64_lane = bind_lambda(env, dp, *k)?;
            Some(param_lane(env, dp, f64_lane))
        })
        .collect::<Option<_>>()? };
    let ret_lane = ret_lane_in(env, dret);
    if !tuples && ret_lane == Lane::F64 {
        side.shims.push(LANE_F64);
    } else if !tuples && bind_lambda(env, dret, ret?) != Some(false) {
        return None;
    }
    let slots = env_slots(cx, origin);
    let name = format!("__env_{}_{}", cx.at, side.prelude.len());
    if tuples && ret == Some(NativeSigKind::F64) { side.shims.push(LANE_F64); }
    // The params that take a lent receiver's payload: by reference.
    let lent: Vec<bool> = dps.iter().map(|d| (!tuples || cx.elem_lent) && cx.lent.is_some_and(|t| matches!(d, DTy::Var(v) if v == t))).collect();
    side.lent = lent.contains(&true);
    // #4741: every String param the lambda only reads, when the call may lend
    // them all; one it takes over keeps every string owned.
    let strs: Vec<bool> = dps.iter().zip(&ps).enumerate()
        .map(|(i, (d, k))| cx.str_lent && !tuples && *d == DTy::Str && *k == NativeSigKind::Str && !moved.get(i).copied().unwrap_or(false))
        .collect();
    let strs = if dps.iter().zip(&strs).all(|(d, s)| *d != DTy::Str || *s) { strs } else { vec![false; strs.len()] };
    side.str_lent = strs.contains(&true);
    let closure = if tuples {
        // A lent element the converting adapter cannot take by reference
        // keeps the copying route.
        let lent_one = side.lent && dps.len() == 1 && layout.len() == 1;
        match tuple_callback_adapter(env, lambda, &name, (dps, dret), (&ps, &moved), (ret, lent_one)) {
            Some(c) => { side.lent = lent_one; c }
            None if lent_one => { side.lent = false; tuple_callback_adapter(env, lambda, &name, (dps, dret), (&ps, &moved), (ret, false))? }
            None => return None,
        }
    } else {
        // #4762: through a dispatch table (no lambda named here), every heap
        // value the runtime hands the adapter owned is handed on, so a lambda
        // that takes it over (a fold's accumulator) gets it without a copy.
        if lambda.is_none() { moved = handed_positions(&ps, &bits, &lent, &strs); }
        adapter(lambda, &name, (&ps, &moved, &lent, &strs), &bits, (ret?, ret_lane))?
    };
    let keyed = cx.key.is_some_and(|b| matches!(dret, DTy::Var(v) if v == b));
    let closure = match ret.map(clo::owned_nty) {
        Some(NTy::Rec(i)) if keyed => tuple_key(&closure, i).unwrap_or(closure),
        _ => closure,
    };
    bind_env(side, &name, (*blk, t), slots, lambda.is_none())?;
    Some(closure)
}

/// `@instance_factory` (ADR-0020 §5.5, C-474): the statement that hands the
/// runtime the served app's FACTORY for the call that follows — the adapter
/// `closure` built again on a worker's thread, so each worker runs an
/// instance of its own. `None` (the call is not served here) unless building
/// it again there is the same app:
///
/// - the callback is a lambda this fn names, whose env is scalars: the
///   factory holds its own copy of the env's words, in place of the env the
///   adapter reads here (an app is instance-closed, E095, so it holds nothing
///   of the calling fn but what those words copy);
/// - a worker can give itself the program's slot-held top-level bindings
///   ([`thread_slot_init`]).
fn app_factory(cx: &FnArgCx<'_>, stem: &str, a: &CallArg, closure: &str) -> Option<String> {
    let (CallArg::Handle(blk) | CallArg::Scalar(blk)) = a else { return None };
    let slots = env_slots(cx, Some(cx.origins.get(blk)?))?;
    let init = thread_slot_init(cx.user_fns)?;
    if !closure.starts_with('|') {
        return None;
    }
    // The adapter names its env `__env_<at>_<n>`; the factory's copy takes
    // that name's place in the adapter's text.
    let (held, own) = (format!("__env_{}_", cx.at), format!("__app_env_{}_", cx.at));
    let n: String = closure.split(&held).nth(1)?.chars().take_while(char::is_ascii_digit).collect();
    let closure = closure.replace(&held, &own);
    Some(format!(
        "let {own}{n}: [i64; {}] = [{}]; let __app_factory_{} = {stem}_factory_scope(move || {{ {init}Ok(std::rc::Rc::new(move {closure})) }});",
        slots.len(),
        slots.join(", "),
        cx.at,
    ))
}

/// What a worker thread runs before it builds its app, so the top-level
/// bindings its handler reads exist on that thread: nothing when the program
/// holds none in a slot, else the program's own `__mg_init`. A heap slot is a
/// cell of the thread that stored it, so the worker's run fills the worker's;
/// a scalar slot is the process's, and the run stores it again. That is the
/// same value when nothing else ever stores one (an initializer calls no
/// effect fn, E006). `None` when some fn stores a scalar slot — a top-level
/// `var` the program assigns — which a worker's run would put back.
fn thread_slot_init(user_fns: &BTreeMap<&str, &MirFunction>) -> Option<String> {
    const INIT: &str = "__mg_init";
    if !user_fns.contains_key(INIT) {
        return Some(String::new());
    }
    let stores_a_slot = |f: &MirFunction| f.ops.iter().any(|op| matches!(op, Op::Prim { kind: crate::PrimKind::NativeSlotStore { .. }, .. }));
    if user_fns.iter().any(|(name, f)| *name != INIT && stores_a_slot(f)) {
        return None;
    }
    Some(format!("{}(); ", crate::render_native::mangle(INIT)))
}

/// The params a table-dispatched callback hands on owned: each heap value
/// the runtime gives the adapter by value (not lent, not a lent `&str`).
fn handed_positions(ps: &[NativeSigKind], bits: &[Lane], lent: &[bool], strs: &[bool]) -> Vec<bool> {
    let flag = |v: &[bool], i: usize| v.get(i).copied().unwrap_or(false);
    ps.iter().zip(bits).enumerate()
        .map(|(i, (k, b))| *b == Lane::Same && !flag(lent, i) && !flag(strs, i)
            && matches!(k, NativeSigKind::Str | NativeSigKind::ListI64 | NativeSigKind::ListStr | NativeSigKind::Rec(_)))
        .collect()
}

/// The lane a callback param travels in: f64 bits, a Bool's i64 lane (a
/// declared Bool, or a variable bound to a `Set[Bool]`'s `bool`, #4795), or
/// the value as it is.
fn param_lane(env: &Env, dp: &DTy, f64_lane: bool) -> Lane {
    if f64_lane {
        Lane::F64
    } else if *dp == DTy::Bool || kind_of(env, dp) == Some(NTy::Bool) {
        Lane::Bool
    } else {
        Lane::Same
    }
}

/// [`ret_lane_of`], with a variable bound to a `Set[Bool]`'s `bool` (#4795)
/// travelling in the Bool lane.
fn ret_lane_in(env: &Env, dret: &DTy) -> Lane {
    if kind_of(env, dret) == Some(NTy::Bool) { Lane::Bool } else { ret_lane_of(dret) }
}

/// The lane a callback's declared return travels in.
fn ret_lane_of(dret: &DTy) -> Lane {
    match dret {
        DTy::Float => Lane::F64,
        DTy::Bool => Lane::Bool,
        _ => Lane::Same,
    }
}

/// [`fn_arg`]'s capability-bound check: the callback's source types satisfy
/// the runtime's bounds (vacuous when it declares none).
fn callback_bounds_hold(cx: &FnArgCx<'_>, lambda: Option<&str>, t: NTy, layout: &[(DTy, String)], dret: &DTy) -> Option<()> {
    if cx.bounds.is_empty() {
        return Some(());
    }
    let (ptys, rty) = if let Some(lambda) = lambda { crate::lambda_sigs::get(lambda)? }
        else { let (NTy::Rec(i) | NTy::RecRef(i)) = t else { return None }; rec::closure_source(i)? };
    if ptys.len() != layout.len() || !layout.iter().zip(&ptys).all(|((d, _), t)| bounded_type_agrees(cx.bounds, d, t))
        || !bounded_type_agrees(cx.bounds, dret, &rty) { return None; }
    Some(())
}

/// The env: a copy of the block's slots, every one a scalar.
fn env_slots(cx: &FnArgCx<'_>, origin: Option<&(String, Vec<ValueId>)>) -> Option<Vec<String>> {
    origin.map(|(_, es)| es.as_slice()).unwrap_or(&[])
        .iter()
        .map(|e| match cx.tys.get(e) {
            Some(NTy::I64) => Some(var(*e)),
            Some(NTy::F64) => Some(format!("{}.to_bits() as i64", var(*e))),
            _ => None,
        })
        .collect::<Option<_>>()
}

/// [`fn_arg`]'s env binding `name` for the callback block `blk` (kind `t`):
/// the scalar slots copied, or the closure value borrowed.
fn bind_env(side: &mut FnArgOut, name: &str, (blk, t): (ValueId, NTy), slots: Option<Vec<String>>, unnamed: bool) -> Option<()> {
    if matches!(t, NTy::Vec | NTy::VecRef) {
        let slots = slots?;
        side.prelude.push(format!("let {name}: [i64; {}] = [{}];", slots.len(), slots.join(", ")));
    } else {
        side.prelude.push(format!("let {name} = &{};", var(blk)));
        side.share.push(format!("almide_str_block::almide_str_mark_reachable({name});"));
        if unnamed {
            side.prelude.push(format!("if {name}.len() == 0 {{ almide_abort(\"index out of bounds\"); }}"));
            side.prelude.push(format!("let {name}_index: i64 = {name}.words()[0];"));
            side.reads.push(crate::render_native_bounds::Slot { base: blk, idx: None, k: 0 });
        }
    }
    Some(())
}


/// One call expression prefix; the dynamic index is read and checked once
/// in the call's prelude, before the runtime invokes the callback.
fn callback_head(lambda: Option<&str>, env: &str, ps: &[NativeSigKind], handed: &[bool], ret: Option<NativeSigKind>) -> Option<String> {
    if let Some(lambda) = lambda { return Some(format!("{}(&{env}", crate::render_native::mangle(lambda))); }
    let key = if handed.contains(&true) { clo::demand_handed_dispatch(ps, handed, ret)? }
        else { clo::sig_key(ps, &[], ret).unwrap_or_else(|| ps.len().to_string()) };
    Some(format!("__almd_ci_{key}({env}_index, &{env}"))
}
