fn finish_native_fn(
    func: &MirFunction,
    sigs: &NativeSigs,
    is_main: bool,
    tys: &mut BTreeMap<ValueId, NTy>,
    mut out: String,
) -> Result<(String, Option<NTy>), LowerError> {
    let lifted_wrap = !is_main
        && matches!(
            sigs.get(func.name.as_str()),
            Some((_, Some(NativeSigKind::Res)))
        )
        && matches!(func.ret.and_then(|v| tys.get(&v)), Some(NTy::I64));
    let float_wrap = !is_main
        && matches!(sigs.get(func.name.as_str()), Some((_, Some(NativeSigKind::F64))))
        && matches!(func.ret.and_then(|v| tys.get(&v)), Some(NTy::I64));
    let never_return = sigs.get(func.name.as_str()).is_some_and(|(_, r)| *r == Some(NativeSigKind::Never));
    let declared_without_value = (!is_main && func.ret.is_none())
        .then(|| sigs.get(func.name.as_str()).and_then(|(_, r)| *r))
        .flatten().map(crate::render_native_closure::owned_nty);
    let ret_override = if never_return { Some(NTy::Never) } else if lifted_wrap { Some(NTy::Res) } else if float_wrap { Some(NTy::F64) } else { declared_without_value };
    let mut sig = render_native_fn_sig(func, tys, is_main, ret_override)?;
    sig.push_str(" {\n");

    let borrowed_loop = !crate::native_borrowed_tco::sites(func).is_empty();
    if let Some(v) = func.ret {
        out.push_str("    ");
        if borrowed_loop { out.push_str("return "); }
        if is_main {
            out.push_str(&format!("if let Err(__almd_main_err) = {} {{\n        let _ = std::io::Write::flush(&mut std::io::stdout());\n        eprintln!(\"Error: {{}}\", __almd_main_err);\n        std::process::exit(1);\n    }}", native_ret_expr(v, tys[&v])));
        } else if lifted_wrap {
            out.push_str(&format!("Ok({})", var(v)));
        } else if float_wrap {
            out.push_str(&as_f64_arg(&var(v), tys[&v])?);
        } else {
            out.push_str(&native_ret_expr(v, tys[&v]));
        }
        if borrowed_loop { out.push(';'); }
        out.push('\n');
    }
    if borrowed_loop { out.push_str("    }\n"); }
    out.push_str("}\n");
    let sliced = crate::render_native_elem_slices::hoisted_slices(crate::render_native_loops::iterator_loops(drop_unread_static_strs(out)));
    let mut out = crate::render_native_appends::hoisted_appenders(crate::render_native_swap_runs::long_copies(crate::render_native_swap_runs::checked_once_swaps(sliced)));
    out = crate::render_native_field_writes::in_place_fields(out);
    let ret_nty = if is_main { None } else { ret_override.or_else(|| func.ret.map(|v| tys[&v])) };
    if almide_ir::runtime_use::is_metered_region(&func.name) && out.contains("__almd_") {
        return Ok((cut_landing(func, &sig, &out, ret_nty)?, ret_nty));
    }
    Ok((format!("{sig}{out}"), ret_nty))
}

fn cut_landing(func: &MirFunction, sig: &str, body: &str, ret: Option<NTy>) -> Result<String, LowerError> {
    let unread = match ret {
        None => "()",
        Some(NTy::Never) => return Err(wall("native: a region that never returns has no value for a cut")),
        Some(t @ (NTy::Rec(_) | NTy::RecRef(_))) if !crate::render_native_rec::has_default(t) => {
            return Err(wall("native: a region value with no default has no value for a cut"));
        }
        Some(NTy::Res | NTy::ResStr) => "Ok(Default::default())",
        Some(_) => "Default::default()",
    };
    let m = mangle(&func.name);
    let inner = sig.replacen(&format!("fn {m}("), &format!("fn {m}__body("), 1);
    let args = func.params.iter().map(|p| var(p.value)).collect::<Vec<_>>().join(", ");
    let ran = format!("std::panic::catch_unwind(std::panic::AssertUnwindSafe(move || {m}__body({args})))");
    let landed = if body.contains("__almd_timeout_enter(") {
        format!("let __almd_before = __ALMD_T_DEADLINE.with(|d| d.get());\n    __almd_wall_landed(__almd_before, {ran})")
    } else if crate::charge_probe::timeout_used() {
        format!("__almd_wall_passed({ran}, __almd_budget_exhausted)")
    } else {
        format!("__almd_cut_landed({ran})")
    };
    let landed = if body.contains("__almd_race_enter(") {
        format!("__almd_race_region(move || {m}__body({args}))")
    } else {
        landed
    };
    Ok(format!(
        "{inner}{body}{sig}    {landed}\n        .unwrap_or_else(|| {{ {unread} }})\n}}\n"
    ))
}

fn narrow_abi_wrapper(func: &MirFunction, sigs: &NativeSigs, rendered: String) -> Result<String, LowerError> {
    let Some((ps, ret)) = sigs.get(func.name.as_str()) else { return Ok(rendered) };
    if !ps.iter().chain(ret.iter()).any(|k| k.narrow_rust().is_some()) {
        return Ok(rendered);
    }
    let m = mangle(&func.name);
    let head = format!("fn {m}(");
    if !rendered.contains(&head) || ps.len() != func.params.len() {
        return Err(wall("native: a narrow-ABI fn whose rendered head is not found"));
    }
    let lane = rendered.replacen(&head, &format!("#[inline(always)]\nfn {m}__lane("), 1);
    let spell = |k: &NativeSigKind| -> Result<&'static str, LowerError> {
        match k {
            NativeSigKind::I64 => Ok("i64"),
            NativeSigKind::F64 => Ok("f64"),
            k => k.narrow_rust().ok_or_else(|| wall("native: a narrow-ABI fn with a non-scalar signature")),
        }
    };
    let mut params = Vec::new();
    let mut args = Vec::new();
    for (p, k) in func.params.iter().zip(ps) {
        params.push(format!("{}: {}", var(p.value), spell(k)?));
        args.push(if k.narrow_rust().is_some() { format!("{} as i64", var(p.value)) } else { var(p.value) });
    }
    let call = format!("{m}__lane({})", args.join(", "));
    let (ret_s, body) = match ret {
        None => (String::new(), format!("{call};")),
        Some(k) if k.narrow_rust().is_some() => (format!(" -> {}", spell(k)?), format!("{call} as {}", spell(k)?)),
        Some(k) => (format!(" -> {}", spell(k)?), call),
    };
    Ok(format!("{lane}fn {m}({}){ret_s} {{\n    {body}\n}}\n", params.join(", ")))
}

fn native_ret_expr(v: ValueId, t: NTy) -> String {
    match t {
        NTy::Never => format!("match {} {{}}", var(v)),
        NTy::I64 | NTy::F32 | NTy::Bool | NTy::F64 | NTy::Str | NTy::Vec | NTy::Res | NTy::VecStr | NTy::Rec(_) | NTy::Opt | NTy::ResStr => var(v),
        NTy::RecRef(_) => format!("{}.clone()", var(v)),
        NTy::StrRef => format!("AlmideString::from({})", var(v)),
        NTy::VecRef | NTy::VecStrRef => crate::render_native_addr::owned_list(&var(v)),
    }
}

fn render_native_fn_sig(
    func: &MirFunction,
    tys: &BTreeMap<ValueId, NTy>,
    is_main: bool,
    ret_override: Option<NTy>,
) -> Result<String, LowerError> {
    if is_main {
        if let Some(v) = func.ret {
            if crate::native_entry::is_effect_main() != Some(true) {
                return Err(wall("native: returned main value needs a checked effect entry"));
            }
            let string_error = match tys.get(&v) {
                Some(NTy::Res | NTy::ResStr) => true,
                Some(NTy::Rec(i)) => crate::render_native_rec::result_payloads(*i)
                    .is_some_and(|(_, err)| err == NTy::Str),
                _ => false,
            };
            if !string_error { return Err(wall("native: main return needs a Result with a String error")); }
        }
        return Ok(String::from("#[inline(never)]\nfn main()"));
    }
    let reassigned: std::collections::HashSet<ValueId> = func
        .ops
        .iter()
        .filter_map(|op| match op {
            Op::SetLocal { local, .. } => Some(*local),
            _ => None,
        })
        .collect();
    let params: Vec<String> = func
        .params
        .iter()
        .map(|p| {
            let t = tys.get(&p.value).copied().unwrap_or(NTy::I64);
            if func.inout_params.contains(&p.value) {
                return format!("{}: &mut {}", var(p.value), crate::render_native_rec::owned_ty(t));
            }
            let owned = func.owned_params.contains(&p.value);
            let spelled = match t {
                NTy::Never => crate::render_native_rec::owned_ty(t),
                t if crate::render_native_rec::is_closure(t) && func.name.starts_with("__lambda_")
                    && func.params.first().is_some_and(|first| first.value == p.value) => "&impl __AlmdEnv".to_string(),
                NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_) if owned => crate::render_native_rec::owned_ty(t),
                NTy::StrRef | NTy::Str => "&str".to_string(),
                NTy::VecRef | NTy::Vec => "&[i64]".to_string(),
                NTy::VecStrRef | NTy::VecStr => "&[AlmideString]".to_string(),
                NTy::RecRef(_) | NTy::Rec(_) => format!("&{}", crate::render_native_rec::owned_ty(t)),
                _ => crate::render_native_rec::owned_ty(t),
            };
            let mut_prefix = if reassigned.contains(&p.value) || owned {
                "mut "
            } else {
                ""
            };
            format!("{mut_prefix}{}: {}", var(p.value), spelled)
        })
        .collect();
    let ret = native_return_spelling(func, tys, ret_override)?;
    Ok(format!(
        "fn {}({}){}",
        mangle(&func.name),
        params.join(", "),
        ret
    ))
}

fn native_used_values(func: &MirFunction) -> std::collections::BTreeSet<ValueId> {
    let mut u = std::collections::BTreeSet::new();
    for op in &func.ops {
        u.extend(native_op_reads(op));
    }
    if let Some(r) = func.ret {
        u.insert(r);
    }
    u
}

fn native_op_reads(op: &Op) -> Vec<ValueId> {
    let mut reads = Vec::new();
    if !crate::render_native_move::bookkeeping(op) {
        crate::mir_ops::op_reads(op, &mut reads);
    }
    reads
}

fn render_native_call_op(op: &Op, s: OpSink<'_>) -> Result<bool, LowerError> {
    match op {
        Op::ListGetScalar { dst, list, idx } => render_list_get_scalar(dst, list, idx, s)?,
        Op::ListSetScalar { list, idx, val } => render_list_set_scalar(list, idx, val, s)?,
        Op::Call {
            dst, func, args, ..
        } => render_call_witness(dst, func, args, s)?,
        _ => return Ok(false),
    }
    Ok(true)
}

fn render_native_flow_op(
    op: &Op,
    aborts: bool,
    borrows: &std::collections::BTreeSet<ValueId>,
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: &mut usize,
    if_stack: &mut Vec<Option<IfJoin>>,
) -> Result<bool, LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..*indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    match op {
        Op::DropVariant { .. }
        | Op::Drop { .. }
        | Op::DropListStr { .. }
        | Op::DropWrapperRec { .. }
        | Op::DropValue { .. }
        | Op::DropListValue { .. }
        | Op::DropListStrValue { .. }
        | Op::DropResultValue { .. }
        | Op::DropResultListValue { .. }
        | Op::DropResultValueInt { .. }
        | Op::DropResultListValueInt { .. }
        | Op::DropListStrStr { .. }
        | Op::DropListIntStr { .. }
        | Op::DropListStrInt { .. }
        | Op::DropResultStrInt { .. }
        | Op::DropResultListStrInt { .. }
        | Op::DropResultListStr { .. }
        | Op::DropListListStr { .. } => {
            return render_native_drop_op(op, borrows, tys, out, *indent)
        }
        Op::Consume { .. } | Op::Borrow { .. } | Op::MakeUnique { .. } => {}
        Op::IfThen { cond, dst } => render_if_then(cond, dst, tys, out, indent, if_stack),
        Op::Else { val } => render_else(val, aborts, borrows, tys, out, indent, if_stack)?,
        Op::EndIf { val } => render_end_if(val, aborts, borrows, tys, out, indent, if_stack)?,
        Op::LoopStart => {
            line!("loop {{");
            *indent += 1;
        }
        Op::LoopBreakUnless { cond } => {
            line!("if {} {{ break; }}", crate::render_native_cond::falsy(*cond));
        }
        Op::LoopEnd => {
            *indent -= 1;
            line!("}}");
        }
        Op::Return { val } => match val {
            Some(v) => {
                let t = *tys
                    .get(v)
                    .ok_or_else(|| wall("native: Return of an untyped value"))?;
                line!("return {};", native_ret_expr(*v, t));
            }
            None => line!("return;"),
        },
        _ => return Ok(false),
    }
    Ok(true)
}

thread_local! {
    static EARLY_DROPPED: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

fn early_releases(func: &MirFunction, chains: &crate::render_native_interp::Chains) -> BTreeMap<usize, Vec<ValueId>> {
    EARLY_DROPPED.with(|e| e.borrow_mut().clear());
    BLOCK_READ_RELEASES.with(|b| b.borrow_mut().clear());
    let at_depth = op_depths(func);
    let params: std::collections::BTreeSet<ValueId> = func.params.iter().map(|p| p.value).collect();
    let mut out: BTreeMap<usize, Vec<ValueId>> = BTreeMap::new();
    for (d, def) in func.ops.iter().enumerate() {
        let Some(v) = crate::mir_ops::defined_value(def) else { continue };
        if at_depth[d] != 0 || params.contains(&v) || func.ret == Some(v) || !matches!(def, Op::CallFn { .. } | Op::Alloc { .. } | Op::ListLit { .. } | Op::IfThen { .. }) {
            continue;
        }
        if let Some(l) = last_top_level_read(func, chains, &at_depth, d, v) {
            out.entry(l + 1).or_default().push(v);
        }
    }
    out
}

fn op_depths(func: &MirFunction) -> Vec<i32> {
    let mut depth = 0i32;
    let mut at_depth: Vec<i32> = Vec::with_capacity(func.ops.len());
    for op in &func.ops {
        if matches!(op, Op::EndIf { .. } | Op::LoopEnd) {
            depth -= 1;
        }
        at_depth.push(if matches!(op, Op::Else { .. }) { depth - 1 } else { depth });
        if matches!(op, Op::IfThen { .. } | Op::LoopStart) {
            depth += 1;
        }
    }
    at_depth
}

fn snapshot_releases(func: &MirFunction, chains: &crate::render_native_interp::Chains) -> BTreeMap<usize, Vec<ValueId>> {
    let snaps = crate::native_slot_takes::slot_reads(func).borrows;
    let at_depth = op_depths(func);
    let mut out: BTreeMap<usize, Vec<ValueId>> = BTreeMap::new();
    for (d, def) in func.ops.iter().enumerate() {
        let Some(v) = crate::mir_ops::defined_value(def) else { continue };
        if at_depth[d] != 0 || !snaps.contains(&v) {
            continue;
        }
        let mut derived: std::collections::BTreeSet<ValueId> = std::iter::once(v).collect();
        let mut last = Some(d);
        for (j, op) in func.ops.iter().enumerate().skip(d + 1) {
            let mut vs = Vec::new();
            crate::mir_ops::op_values(op, &mut vs);
            if vs.iter().any(|x| derived.contains(x)) && !vs.iter().any(|x| releases(op, *x)) {
                last = last.zip(chain_end(func, chains, j)).map(|(l, r)| l.max(r));
                if matches!(op, Op::Prim { .. } | Op::IntBinOp { .. } | Op::Dup { .. } | Op::SetLocal { .. }) {
                    derived.extend(vs);
                }
            }
        }
        if func.ret.is_some_and(|r| derived.contains(&r)) {
            continue;
        }
        if let Some(end) = last.and_then(|l| top_level_end(func, &at_depth, l)) {
            out.entry(end + 1).or_default().push(v);
        }
    }
    out
}

fn last_top_level_read(
    func: &MirFunction,
    chains: &crate::render_native_interp::Chains,
    at_depth: &[i32],
    d: usize,
    v: ValueId,
) -> Option<usize> {
    let mut last = None;
    let mut drops = 0;
    let mut derived: std::collections::BTreeSet<ValueId> = std::iter::once(v).collect();
    for (j, op) in func.ops.iter().enumerate().skip(d + 1) {
        let mut vs = Vec::new();
        crate::mir_ops::op_values(op, &mut vs);
        if !vs.iter().any(|x| derived.contains(x)) {
            continue;
        }
        if !vs.contains(&v) || block_read(op) {
            if drops != 0 || !through_block(op, v, &mut derived) {
                return None;
            }
            BLOCK_READ_RELEASES.with(|b| b.borrow_mut().insert(v));
            let r = top_level_end(func, at_depth, j)?;
            last = Some(last.map_or(r, |l: usize| l.max(r)));
            continue;
        }
        match op {
            op if releases(op, v) => drops += 1,
            Op::CallFn { args, .. }
                if drops == 0 && at_depth[j] == 0 && args.iter().all(|a| !matches!(a, crate::CallArg::Scalar(x) if *x == v)) =>
            {
                let r = chain_end(func, chains, j)?;
                if at_depth[r] != 0 {
                    return None;
                }
                last = Some(last.map_or(r, |l: usize| l.max(r)));
            }
            Op::Call { func: crate::RtFn::PrintStr, dst: None, args, .. }
                if drops == 0 && at_depth[j] == 0 && matches!(args.as_slice(), [crate::CallArg::Handle(x)] if *x == v) =>
            {
                last = Some(last.map_or(j, |l: usize| l.max(j)));
            }
            _ => return None,
        }
    }
    (drops == 1).then_some(last).flatten()
}

fn block_read(op: &Op) -> bool {
    matches!(op, Op::Prim { kind: crate::PrimKind::Handle, .. })
}

fn through_block(op: &Op, v: ValueId, derived: &mut std::collections::BTreeSet<ValueId>) -> bool {
    use crate::PrimKind;
    match op {
        Op::Prim { kind: PrimKind::Handle, dst: Some(d), args } if args.len() == 1 && args[0] == v => {
            derived.insert(*d);
            true
        }
        Op::Prim { kind: PrimKind::LoadHandle, dst: Some(d), args } if args.len() == 1 && derived.contains(&args[0]) => {
            derived.insert(*d);
            true
        }
        Op::Prim { kind: PrimKind::Load { .. }, args, .. } => args.len() == 1 && derived.contains(&args[0]),
        Op::Prim { kind: PrimKind::Store { .. }, dst: None, args } => args.len() == 2 && derived.contains(&args[0]) && !derived.contains(&args[1]),
        Op::IntBinOp { dst, a, b, .. } if derived.contains(a) != derived.contains(b) => {
            derived.insert(*dst);
            true
        }
        Op::Dup { src, .. } => *src != v,
        Op::CallFn { .. } => {
            let mut reads = Vec::new();
            crate::mir_ops::op_reads(op, &mut reads);
            !reads.contains(&v)
        }
        _ => false,
    }
}

thread_local! {
    static BLOCK_READ_RELEASES: std::cell::RefCell<std::collections::BTreeSet<ValueId>> =
        const { std::cell::RefCell::new(std::collections::BTreeSet::new()) };
}

pub(crate) fn block_read_release(v: ValueId) -> bool {
    BLOCK_READ_RELEASES.with(|b| b.borrow().contains(&v))
}

fn releases(op: &Op, v: ValueId) -> bool {
    crate::native_move_params::is_release(op, v)
}

fn top_level_end(func: &MirFunction, at_depth: &[i32], j: usize) -> Option<usize> {
    if at_depth[j] == 0 && !matches!(func.ops[j], Op::IfThen { .. } | Op::LoopStart | Op::Else { .. }) {
        return Some(j);
    }
    (j + 1..func.ops.len()).find(|&k| at_depth[k] == 0 && matches!(func.ops[k], Op::EndIf { .. } | Op::LoopEnd))
}

fn chain_end(func: &MirFunction, chains: &crate::render_native_interp::Chains, j: usize) -> Option<usize> {
    let in_chain = |k: usize| chains.skip.contains(&k) || chains.finals.contains_key(&k);
    let mut k = j;
    while in_chain(k) {
        let d = crate::mir_ops::defined_value(&func.ops[k])?;
        let next = func.ops.iter().enumerate().skip(k + 1).find(|(_, op)| {
            let mut vs = Vec::new();
            crate::mir_ops::op_reads(op, &mut vs);
            vs.contains(&d)
        });
        match next {
            Some((m, _)) if in_chain(m) => k = m,
            Some((m, _)) => return Some(m),
            None => return Some(k),
        }
    }
    Some(k)
}

fn render_native_drop_op(
    op: &Op,
    borrows: &std::collections::BTreeSet<ValueId>,
    tys: &BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Result<bool, LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    match op {
        Op::DropVariant { v, .. } | Op::DropWrapperRec { v, .. } if matches!(tys.get(v), Some(NTy::Rec(_))) => {
            line!("// drop(record): scope-end");
        }
        Op::DropVariant { v, .. } if matches!(tys.get(v), Some(NTy::RecRef(_))) && crate::render_native_keyed::in_place(*v) =>
        {
            line!("// drop(borrowed record): the borrow ends");
        }
        Op::DropVariant { v, ty } if ty.as_str() == "closure" => match tys.get(v) {
            Some(NTy::Vec) => line!("// drop(closure block): scope-end"),
            other => {
                return Err(wall(format!(
                    "native: DropVariant(closure) of a non-Vec value ({other:?})"
                )))
            }
        },
        Op::DropVariant { v, .. } | Op::DropWrapperRec { v, .. }
            if matches!(tys.get(v), Some(NTy::Vec | NTy::VecStr | NTy::Res | NTy::ResStr | NTy::Opt)) =>
            render_drop_list_str_block(v, tys, out, indent)?,
        Op::Drop { v } | Op::DropListStr { v } | Op::DropVariant { v, .. }
            if borrows.contains(v) && matches!(tys.get(v), Some(NTy::StrRef | NTy::VecRef | NTy::VecStrRef | NTy::RecRef(_))) =>
        {
            line!("// drop: borrowed join, scope-end");
        }
        Op::DropListStrStr { v }
        | Op::DropListIntStr { v }
        | Op::DropListStrInt { v }
        | Op::DropResultStrInt { v }
        | Op::DropResultListStrInt { v }
        | Op::DropResultListStr { v }
        | Op::DropListListStr { v }
        | Op::DropValue { v }
        | Op::DropListValue { v }
        | Op::DropListStrValue { v }
        | Op::DropResultValue { v }
        | Op::DropResultListValue { v }
        | Op::DropResultValueInt { v }
        | Op::DropResultListValueInt { v } => match tys.get(v) {
            Some(NTy::Rec(_)) => line!("// drop(value-holding): scope-end"),
            Some(NTy::RecRef(_)) if crate::render_native_keyed::in_place(*v) => {
                line!("// drop(value-holding): read in place, the borrow ends")
            }
            other => return Err(wall(format!("native: {} of a {other:?} value", op_name(op)))),
        },
        Op::Drop { v } if EARLY_DROPPED.with(|e| e.borrow().contains(v)) => {
            line!("// drop: released after its last read");
        }
        Op::Drop { v } => {
            if matches!(tys.get(v), Some(NTy::StrRef | NTy::VecRef | NTy::VecStrRef | NTy::RecRef(_))) && !crate::render_native_keyed::in_place(*v) {
                return Err(wall(
                    "native: Drop of a borrowed param — MIR call-mode violation",
                ));
            }
            line!("// drop: scope-end");
        }
        Op::DropListStr { v } => render_drop_list_str_block(v, tys, out, indent)?,
        Op::DropVariant { v, ty } => {
            return Err(wall(format!("native: {}({ty}) of {v:?} with {:?} — outside the owned release shapes", op_name(op), tys.get(v))));
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn render_drop_list_str_block(
    v: &ValueId,
    tys: &BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    match tys.get(v) {
        Some(NTy::Vec) => line!("// drop(record/list block): scope-end"),
        Some(NTy::VecStr) => line!("// drop(string list): scope-end"),
        Some(NTy::Rec(_)) => line!("// drop(record): scope-end"),
        Some(NTy::Res) => line!("// drop(result carrier): scope-end"),
        Some(NTy::Opt) => line!("// drop(option carrier): scope-end"),
        Some(NTy::ResStr) => line!("// drop(result carrier): scope-end"),
        Some(NTy::VecStrRef) if crate::render_native_addr::is_const_list(*v) => {
            line!("// a constant table: borrowed from its static")
        }
        Some(NTy::VecRef | NTy::VecStrRef | NTy::RecRef(_)) => {
            if !crate::render_native_keyed::in_place(*v) {
                return Err(wall("native: DropListStr of a borrowed param — MIR call-mode violation"));
            }
            line!("// drop: read in place, the borrow ends")
        }
        other => {
            return Err(wall(format!(
            "native: DropListStr of a non-list value ({other:?}) — outside the rung subset"
        )))
        }
    }
    Ok(())
}

pub(crate) fn render_dup(
    dst: &ValueId,
    src: &ValueId,
    tys: &mut BTreeMap<ValueId, NTy>,
    out: &mut String,
    indent: usize,
) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    let t = *tys
        .get(src)
        .ok_or_else(|| wall("native: Dup of untyped value"))?;
    match t {
        NTy::Never | NTy::F32 | NTy::Bool => return Err(wall("native: no inhabited scalar value for this metadata kind")),
        NTy::I64 | NTy::F64 | NTy::Opt => {
            tys.insert(*dst, t);
            line!("let mut {} = {};", var(*dst), var(*src));
        }
        NTy::Str | NTy::Vec | NTy::VecStr | NTy::Res | NTy::ResStr => {
            tys.insert(*dst, t);
            line!("let mut {} = {}.clone();", var(*dst), var(*src));
        }
        NTy::StrRef => {
            tys.insert(*dst, NTy::Str);
            let lent = crate::render_native_borrow_read::lent_str_copy(*src);
            match (crate::render_native_addr::str_field_of(*src), lent) {
                (Some(place), _) => line!("let mut {} = {place}.clone();", var(*dst)),
                (None, Some(copy)) => line!("let mut {}: AlmideString = {copy};", var(*dst)),
                (None, None) => line!("let mut {} = AlmideString::from({});", var(*dst), var(*src)),
            }
        }
        NTy::VecRef => {
            tys.insert(*dst, NTy::Vec);
            line!("let mut {} = {};", var(*dst), crate::render_native_addr::owned_list(&var(*src)));
        }
        NTy::VecStrRef => {
            tys.insert(*dst, NTy::VecStr);
            line!("let mut {} = {};", var(*dst), crate::render_native_addr::owned_list(&var(*src)));
        }
        NTy::Rec(i) | NTy::RecRef(i) => {
            tys.insert(*dst, NTy::Rec(i));
            line!("let mut {} = {}.clone();", var(*dst), var(*src));
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "render_native_reads_test.rs"]
mod native_reads_tests;

#[cfg(test)]
mod typed_release_tests {
    use super::*;
    #[test]
    fn nominal_release_uses_owned_native_shape_and_rejects_borrowed_shapes() {
        let v = ValueId(0);
        let op = Op::DropVariant { v, ty: "runtime_backed_nominal".into() };
        let render = |op: &Op, t| render_native_drop_op(op, &Default::default(), &BTreeMap::from([(v, t)]), &mut String::new(), 0);
        for t in [NTy::Vec, NTy::VecStr, NTy::Res, NTy::ResStr, NTy::Opt, NTy::Rec(0)] {
            assert_eq!(render(&op, t).unwrap(), true, "{t:?}");
        }
        for t in [NTy::StrRef, NTy::VecRef, NTy::VecStrRef, NTy::RecRef(0), NTy::I64, NTy::F64] {
            assert!(render(&op, t).is_err(), "{t:?}");
        }
        assert!(render(&Op::DropVariant { v, ty: "closure".into() }, NTy::VecStr).is_err());
    }
}

include!("render_native_return.rs");
