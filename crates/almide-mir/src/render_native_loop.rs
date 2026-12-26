struct FnLoop<'a> {
    func: &'a MirFunction,
    user_fns: &'a BTreeMap<&'a str, &'a MirFunction>,
    sigs: &'a NativeSigs,
    used_shims: &'a mut Vec<&'static str>,
    tys: BTreeMap<ValueId, NTy>,
    out: String,
    indent: usize,
    if_stack: Vec<Option<IfJoin>>,
    used: std::collections::BTreeSet<ValueId>,
    borrows: crate::borrow_join::BorrowJoins,
    addrs: crate::render_native_addr::AddrState,
    chains: crate::render_native_interp::Chains,
    printed: std::collections::BTreeSet<usize>,
    scalar_defs: std::collections::BTreeSet<usize>,
    scalar_prints: BTreeMap<usize, (ValueId, bool, bool)>,
    early: BTreeMap<usize, Vec<ValueId>>,
    snapshots: BTreeMap<usize, Vec<ValueId>>,
    borrowed_tails: std::collections::BTreeSet<usize>,
    declared: Declared,
}

/// The locals the rendered text declares as `let mut vN:`, and the slot snapshots it declares as
/// `let vN_rc:`, read off each stretch of text once.
#[derive(Default)]
struct Declared {
    names: std::collections::HashSet<u32>,
    snapshots: std::collections::HashSet<u32>,
    upto: usize,
}

impl Declared {
    fn read(&mut self, out: &str) {
        // A join's declaration lands ahead of `upto`, which only moves later text further along.
        let from = out.get(..self.upto).and_then(|done| done.rfind('\n')).unwrap_or(0);
        for (at, head) in out[from..].match_indices("let ") {
            let rest = &out[from + at + head.len()..];
            let (mutable, rest) = rest.strip_prefix("mut ").map_or((false, rest), |r| (true, r));
            let Some(rest) = rest.strip_prefix('v') else { continue };
            let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
            let Ok(n) = rest[..digits].parse::<u32>() else { continue };
            if mutable && rest[digits..].starts_with(':') {
                self.names.insert(n);
            } else if !mutable && rest[digits..].starts_with("_rc:") {
                self.snapshots.insert(n);
            }
        }
        self.upto = out.len();
    }

    fn has(&mut self, out: &str, v: ValueId) -> bool {
        self.read(out);
        let has = self.names.contains(&v.0) || joined_decl(v);
        debug_assert_eq!(has, out.contains(&format!("let mut {}:", var(v))));
        has
    }

    fn has_snapshot(&mut self, out: &str, v: ValueId) -> bool {
        self.read(out);
        let has = self.snapshots.contains(&v.0);
        debug_assert_eq!(has, out.contains(&format!("let {}_rc:", var(v))));
        has
    }
}


fn release_snapshots(st: &mut FnLoop<'_>, i: usize) {
    for v in st.snapshots.get(&i).cloned().into_iter().flatten() {
        let rc = format!("{}_rc", var(v));
        if st.declared.has_snapshot(&st.out, v) {
            for _ in 0..st.indent {
                st.out.push_str("    ");
            }
            let _ = writeln!(st.out, "drop({rc});");
        }
    }
}

fn render_fn(
    func: &MirFunction,
    user_fns: &BTreeMap<&str, &MirFunction>,
    sigs: &NativeSigs,
    used_shims: &mut Vec<&'static str>,
) -> Result<(String, Option<NTy>), LowerError> {
    let tys = seed_param_ntys(func, sigs)?;
    let _inout = crate::native_inout::RenderScope::enter(func);
    let _flow = crate::mir_liveness::FlowScope::enter(func);
    crate::render_native_bounds::begin(func);
    let _rem_divisors = rem_divisor_scope(func);
    let is_main = func.name == "main";
    let mut out = String::new();
    let indent = 1usize;
    let borrowed_tails = crate::native_borrowed_tco::sites(func);
    if !borrowed_tails.is_empty() { crate::native_borrowed_tco::begin(func, &tys, &mut out)?; }
    let if_stack: Vec<Option<IfJoin>> = Vec::new();

    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..indent { out.push_str("    "); }
            writeln!(out, $($arg)*).unwrap();
        }};
    }
    let used = native_used_values(func);
    let lent_options = crate::render_native_borrow_read::borrowed_options(func, &tys, &|name| user_fns.contains_key(name));
    let borrows = crate::borrow_join::borrow_joins(func, &lent_options);
    let addrs = crate::render_native_addr::AddrState::new(func, sigs);
    if is_main {
        used_shims.push(almide_base::native_stack_guard::NATIVE_STACK_GUARD);
        used_shims.push(STACK_GUARD_GLUE_SHIM);
        out.push_str(almide_codegen::main_sigpipe_prelude_text());
        out.push_str(almide_codegen::main_alloc_prelude_text());
        out.push_str(crate::render_native_rec::KEY_TYPES_MARKER);
        line!("almide_stack_guard_install();");
        line!("let _almide_host_exit = AlmideHostExitGuard;");
    }
    if is_main && crate::charge_probe::probe_enabled() {
        used_shims.push(COUNTER_SHIM);
        used_shims.push(CHARGE_SHIM);
        line!("let __almd_probe_guard = __AlmdProbeGuard;");
        line!("let _ = &__almd_probe_guard;");
    }
    let flag_exits = crate::render_native_addr::flag_exits(func);
    let arm_releases = crate::render_native_arm_drop::arm_releases(func, &flag_exits);
    begin_joins(func);
    crate::render_native_move::set_static_strs(func);
    crate::render_native_addr::clear_str_fields();
    crate::render_native_move::set_rebound(func);
    crate::render_native_borrow_read::set_borrowed_results(func, lent_options);
    crate::render_native_slices::begin(func, &tys);
    crate::render_native_inplace::begin(func);
    crate::render_native_tail_return::begin(func);
    crate::render_native_keyed::begin_fn(func, &borrows.arms);
    crate::native_map_entries::begin(func);
    let chains = crate::render_native_interp::chains(func);
    crate::render_native_move::set_stack_lits(func, &user_fns.keys().copied().collect());
    crate::render_native_cond::set_cond_cmps(func);
    let printed: std::collections::BTreeSet<usize> = std::collections::BTreeSet::new();
    let (scalar_defs, scalar_prints) = crate::render_native_interp::printed_scalars(func);
    let early = early_releases(func, &chains);
    let snapshots = snapshot_releases(func, &chains);
    let mut st = FnLoop {
        func,
        user_fns,
        sigs,
        used_shims,
        tys,
        out,
        indent,
        if_stack,
        used,
        borrows,
        addrs,
        chains,
        printed,
        scalar_defs,
        scalar_prints,
        early,
        snapshots,
        borrowed_tails,
        declared: Declared::default(),
    };
    let loop_func: &MirFunction = st.func;
    let mut ops = loop_func.ops.iter().enumerate();
    let mut prev_start = st.out.len();
    while let Some((i, op)) = ops.next() {
        release_snapshots(&mut st, i);
        for v in st.early.get(&i).cloned().into_iter().flatten() {
            let v = &v;
            let owned = match st.tys.get(v) {
                Some(NTy::VecStr | NTy::Vec) => true,
                Some(NTy::Rec(r)) if block_read_release(*v) => crate::render_native_rec::list_elem(*r).is_some(),
                Some(NTy::Str | NTy::Rec(_)) => !block_read_release(*v),
                _ => false,
            };
            let named = matches!(&func.ops[i - 1], Op::CallFn { args, .. } if args.iter().any(|a| matches!(a, crate::CallArg::Handle(x) if x == v)));
            let moved = named
                && st.tys.get(v).is_some_and(|t| crate::render_native_move::moves_at_call(func, i - 1, *v, *t, &st.borrows.arms))
                && !borrowed_only(st.out.get(prev_start..).unwrap_or(""), &var(*v));
            let gone = EARLY_DROPPED.with(|e| e.borrow().contains(v));
            let stack = crate::render_native_move::is_stack_lit(*v);
            if owned && !moved && !gone && !stack && st.declared.has(&st.out, *v) {
                for _ in 0..st.indent {
                    st.out.push_str("    ");
                }
                let _ = writeln!(st.out, "drop({});", var(*v));
                EARLY_DROPPED.with(|e| e.borrow_mut().insert(*v));
            }
        }
        if let (Some(c), Op::Else { .. } | Op::EndIf { .. }) = (arm_releases.get(&i), op) {
            if let Some(line) = crate::render_native_arm_drop::release_line(&st.out, &var(*c)) {
                for _ in 0..st.indent {
                    st.out.push_str("    ");
                }
                st.out.push_str(&line);
                st.out.push('\n');
                EARLY_DROPPED.with(|e| e.borrow_mut().insert(*c));
            }
        }
        prev_start = st.out.len();
        let stepped = render_fn_step(&mut st, i, op, &mut ops)?;
        crate::render_native_inplace::rewrite(i, &st.tys, &mut st.out, prev_start, &mut *st.used_shims);
        crate::render_native_tail_return::mark(i, &mut st.out, prev_start);
        for g in crate::render_native_keyed::guards_through(i) {
            for _ in 0..st.indent {
                st.out.push_str("    ");
            }
            let _ = writeln!(st.out, "drop({g});");
        }
        if stepped && flag_exits.contains(&i) {
            for _ in 0..st.indent {
                st.out.push_str("    ");
            }
            st.out.push_str("break;\n");
        }
    }

    if !st.if_stack.is_empty() {
        return Err(wall("native: unbalanced IfThen/EndIf markers"));
    }
    crate::render_native_bounds::finish(func);
    crate::render_native_tail_return::finish(func, sigs, is_main, &st.tys, &mut st.out);
    crate::native_slot_chain::chain(&mut st.out);
    crate::native_slot_chain::release_snapshots(&mut st.out);
    crate::native_slot_order::declare_in_source_order(func, &mut st.out);
    finish_native_fn(func, sigs, is_main, &mut st.tys, st.out)
}

fn borrowed_only(text: &str, name: &str) -> bool {
    let b = text.as_bytes();
    let mut seen = false;
    let mut from = 0;
    while let Some(k) = text[from..].find(name) {
        let at = from + k;
        let end = at + name.len();
        from = end;
        let word = (at == 0 || !(b[at - 1].is_ascii_alphanumeric() || b[at - 1] == b'_'))
            && (end == b.len() || !(b[end].is_ascii_alphanumeric() || b[end] == b'_'));
        if !word {
            continue;
        }
        if !(text[..at].ends_with('&') || text[..at].ends_with("&*")) {
            return false;
        }
        seen = true;
    }
    seen && !text.contains(": &")
}

fn render_test_die(st: &mut FnLoop<'_>, op: &Op) -> bool {
    let Op::Prim { kind: crate::PrimKind::Die, dst: None, args } = op else { return false };
    let [message] = args.as_slice() else { return false };
    let call = if let Some(call) = crate::native_test_assert::failure(st.func, *message) {
        call
    } else if crate::native_test_panic::is_message(st.func, *message) && matches!(st.tys.get(message), Some(NTy::Str | NTy::StrRef)) {
        format!("__almd_native_test_panic({})", var(*message))
    } else {
        return false;
    };
    let _ = writeln!(st.out, "{}{call};", "    ".repeat(st.indent));
    true
}

fn render_fn_step<'a>(
    st: &mut FnLoop<'a>,
    i: usize,
    op: &'a Op,
    ops: &mut impl Iterator<Item = (usize, &'a Op)>,
) -> Result<bool, LowerError> {
    crate::render_native_bounds::at(i);
    crate::native_hof::at(st.func, i);
    if crate::render_native_inplace::done(i) {
        return Ok(false);
    }
    if crate::native_foreign::render(st.func, op, st.sigs, &mut st.tys, &mut st.out, st.indent)? {
        return Ok(false);
    }
    if render_test_die(st, op) {
        return Ok(true);
    }
    if st.borrowed_tails.contains(&i) {
        crate::native_borrowed_tco::render(st.func, op, &mut st.tys, &mut st.out, st.indent)?;
        return Ok(false);
    }
    if let (true, Op::ListLit { dst, .. }) = (crate::native_hof::elided(st.func, op), op) {
        st.tys.insert(*dst, NTy::Vec);
        return Ok(false);
    }
    crate::render_native_move::set_moving_args(st.func, i, &st.tys, &st.borrows.arms);
    if st.chains.skip.contains(&i) || st.printed.contains(&i) || st.scalar_defs.contains(&i) {
        return Ok(false);
    }
    if render_printed_scalar(st, i)? || render_chain_final(st, i)? {
        return Ok(false);
    }
    if crate::native_capture_borrow::render(st.func, i, op, &mut st.tys, &mut st.out, st.indent)? {
        return Ok(false);
    }
    if crate::render_native_slices::render(i, op, &mut st.tys, &mut st.out, st.indent, &mut *st.used_shims)? {
        return Ok(false);
    }
    let sink = NativeSink {
        user_fns: st.user_fns,
        sigs: st.sigs,
        tys: &mut st.tys,
        out: &mut st.out,
        indent: st.indent,
        used_shims: &mut *st.used_shims,
    };
    if render_fan_group(st.func, i, &mut *ops, sink)? {
        return Ok(false);
    }
    if render_fn_appends(st, i, &mut *ops) {
        return Ok(false);
    }
    if crate::render_native_addr::render_addr_op(op, &st.used, &mut st.addrs, &mut st.tys, &mut st.out, st.indent)? {
        return Ok(false);
    }
    if crate::render_native_closure::render_typed_call_indirect(op, &crate::render_native_closure::handed_after(st.func, i), &mut st.tys, &mut st.out, st.indent)? {
        return Ok(false);
    }
    render_fn_op(st, i, op)?;
    Ok(true)
}

fn render_printed_scalar(st: &mut FnLoop<'_>, i: usize) -> Result<bool, LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..st.indent { st.out.push_str("    "); }
            writeln!(st.out, $($arg)*).unwrap();
        }};
    }
    let Some(&(n, is_bool, stderr)) = st.scalar_prints.get(&i) else { return Ok(false) };
    let sink = if stderr { "rt_eprintln_fmt" } else { "rt_println_fmt" };
    if st.tys.get(&n) != Some(&NTy::I64) {
        return Err(wall("native: a printed number that is not an Int"));
    }
    st.used_shims.push(crate::render_native_shims::PRINT_SHIMS);
    if is_bool {
        line!("{sink}(format_args!(\"{{}}\", if {} != 0 {{ \"true\" }} else {{ \"false\" }}));", var(n));
    } else {
        line!("{sink}(format_args!(\"{{}}\", crate::almide_str_block::AlmideIntText({})));", var(n));
    }
    Ok(true)
}

fn render_chain_final(st: &mut FnLoop<'_>, i: usize) -> Result<bool, LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..st.indent { st.out.push_str("    "); }
            writeln!(st.out, $($arg)*).unwrap();
        }};
    }
    let func = st.func;
    let Some((dst, pieces)) = st.chains.finals.get(&i) else { return Ok(false) };
    let dst = *dst;
    if let Some((j, code)) = crate::render_native_interp::printed_by(func, i, dst)
        .and_then(|(j, stderr)| Some((j, crate::render_native_interp::render_print(pieces, &st.tys, stderr)?)))
    {
        st.printed.insert(j);
        st.tys.insert(dst, NTy::Str);
        st.used_shims.push(crate::render_native_shims::PRINT_SHIMS);
        line!("{code}");
        return Ok(true);
    }
    if let Some(crate::render_native_interp::Piece::Str(head)) = pieces.first() {
        let rebound = func.ops[i + 1..]
            .iter()
            .find(|o| !crate::render_native_move::bookkeeping(o))
            .is_some_and(|o| matches!(o, Op::SetLocal { local, src } if local == head && *src == dst));
        let dies = !pieces[1..].contains(&crate::render_native_interp::Piece::Str(*head))
            && (rebound || chain_end(func, &st.chains, i).and_then(|e| st.early.get(&(e + 1))).is_some_and(|vs| vs.contains(head)))
            && st.tys.get(head) == Some(&NTy::Str)
            && st.declared.has(&st.out, *head);
        if let Some(rest) = dies.then(|| crate::render_native_interp::push_pieces(&pieces[1..], &st.tys)).flatten() {
            let head = *head;
            st.tys.insert(dst, NTy::Str);
            line!("let mut {}: AlmideString = {{ let mut __head = {}; {rest} __head }};", var(dst), var(head));
            EARLY_DROPPED.with(|e| e.borrow_mut().insert(head));
            return Ok(true);
        }
    }
    let code = crate::render_native_interp::render_final(dst, pieces, &st.tys)?;
    st.tys.insert(dst, NTy::Str);
    line!("{code}");
    Ok(true)
}

fn render_fn_appends(st: &mut FnLoop<'_>, i: usize, ops: &mut impl Iterator) -> bool {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..st.indent { st.out.push_str("    "); }
            writeln!(st.out, $($arg)*).unwrap();
        }};
    }
    let func = st.func;
    if let Some(append) = crate::render_native_append::str_self_append(func, i, &st.tys) {
        line!("{append}");
        ops.nth(1);
        return true;
    }
    if let Some(push) = crate::render_native_append::list_push(func, i, &st.tys) {
        line!("{push}");
        ops.nth(2);
        return true;
    }
    if let Some((code, pushed)) = crate::render_native_addr::single_push(func, i, &st.tys, &mut st.addrs) {
        line!("{code}");
        if pushed {
            ops.nth(1);
            return true;
        }
    }
    if let Some((code, done)) = crate::render_native_addr::single_concat(func, i, &mut st.tys, &mut st.addrs) {
        line!("{code}");
        if done {
            return true;
        }
        st.tys.insert(func.ops.get(i).and_then(|op| match op {
            Op::CallFn { args, .. } => match args.get(1) {
                Some(crate::CallArg::Handle(x)) => Some(*x),
                _ => None,
            },
            _ => None,
        }).expect("a list `+`"), NTy::VecStr);
    }
    if let Some(append) = crate::render_native_append::list_self_append(func, i, &st.tys, &st.borrows.arms) {
        line!("{append}");
        ops.nth(1);
        return true;
    }
    false
}

fn render_fn_op(st: &mut FnLoop<'_>, i: usize, op: &Op) -> Result<(), LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..st.indent { st.out.push_str("    "); }
            writeln!(st.out, $($arg)*).unwrap();
        }};
    }
    if render_fn_move_op(st, i, op)? {
        return Ok(());
    }
    match op {
        Op::FuncRef { dst, name } => {
            let idx = lambda_index(st.user_fns, name)
                .ok_or_else(|| wall(format!("native: FuncRef to unknown lambda `{name}`")))?;
            st.tys.insert(*dst, NTy::I64);
            line!("let mut {}: i64 = {idx}; // fn table: {name}", var(*dst));
        }
        Op::CallFn {
            dst,
            name,
            args,
            result,
        } => render_call_fn(
            crate::render_native::NativeCall {
                dst,
                name,
                args,
                result,
            },
            crate::render_native::NativeSink {
                user_fns: st.user_fns,
                sigs: st.sigs,
                tys: &mut st.tys,
                out: &mut st.out,
                indent: st.indent,
                used_shims: &mut *st.used_shims,
            },
        )?,
        other => render_fn_tier_op(st, i, other)?,
    }
    Ok(())
}

thread_local! {
    static NESTED_TAKE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

fn render_fn_move_op(st: &mut FnLoop<'_>, i: usize, op: &Op) -> Result<bool, LowerError> {
    macro_rules! line {
        ($($arg:tt)*) => {{
            for _ in 0..st.indent { st.out.push_str("    "); }
            writeln!(st.out, $($arg)*).unwrap();
        }};
    }
    let func = st.func;
    match op {
        Op::Prim {
            kind: crate::PrimKind::Handle,
            dst: Some(d),
            ..
        } if !st.used.contains(d) => {
            line!("// dead handle elided");
        }
        Op::Dup { dst, src } if st.borrows.arms.contains(dst) => {
            crate::borrow_join::render_arm(dst, src, &mut st.tys, &mut st.out, st.indent)?
        }
        Op::Alloc { dst, init: crate::Init::Str(text), .. } if st.borrows.arms.contains(dst) => {
            crate::borrow_join::render_literal_arm(dst, text, &mut st.tys, &mut st.out, st.indent)
        }
        _ if crate::native_slot_takes::released(op).is_some_and(|v| st.addrs.slot_alias(&v)) => {
            line!("// drop: a heap slot's snapshot, scope-end");
        }
        Op::Dup { dst, src }
            if (crate::render_native_borrow_read::ref_dup_of_a_view(*dst, &st.tys)
                && matches!(st.tys.get(src), Some(NTy::RecRef(_) | NTy::VecRef | NTy::VecStrRef | NTy::StrRef)))
                || st.addrs.slot_alias(dst) =>
        {
            let t = st.tys[src];
            st.tys.insert(*dst, t);
            crate::render_native_addr::alias_field(*dst, *src);
            line!("let mut {} = {};", var(*dst), var(*src));
        }
        Op::Dup { dst, src }
            if !crate::render_native_move::drill_no_moves()
                && matches!(st.tys.get(src), Some(NTy::Str | NTy::Vec | NTy::VecStr | NTy::Rec(_)))
                && unread_copy(func, i, *dst) =>
        {
            let t = st.tys[src];
            st.tys.insert(*dst, t);
            line!("// {}: a copy nothing reads, elided", var(*dst));
        }
        Op::Dup { dst, src }
            if matches!(st.tys.get(src), Some(NTy::VecRef | NTy::StrRef | NTy::VecStrRef | NTy::RecRef(_)))
                && crate::render_native_addr::field_of(*src).is_some_and(|(base, place)| {
                    matches!(st.tys.get(&base), Some(NTy::Rec(_)))
                        && (crate::render_native_move::carrier_dies_after(func, i, base, &st.borrows.arms)
                            || crate::native_inout::field_moves_out(func, i, base, &place))
                        && crate::render_native_addr::reads_of_place(&place)
                            .iter()
                            .all(|r| crate::render_native_move::dying_after(func, i, *r, &st.borrows.arms))
                        && (crate::render_native_addr::rebound_next(func, i, base)
                            || crate::render_native_rec::has_default(owned_of_ref(st.tys[src])))
                }) =>
        {
            let (base, place) = crate::render_native_addr::field_of(*src).expect("a field read");
            let owned = owned_of_ref(st.tys[src]);
            st.tys.insert(*dst, owned);
            if crate::render_native_addr::rebound_next(func, i, base) && !crate::native_inout::is_rendering_inout(base) {
                line!("let mut {} = {place};", var(*dst));
            } else {
                line!("let mut {} = std::mem::take(&mut {place});", var(*dst));
            }
        }
        Op::Dup { dst, src }
            if matches!(st.tys.get(src), Some(NTy::VecRef | NTy::StrRef | NTy::VecStrRef | NTy::RecRef(_)))
                && crate::render_native_addr::payload_take_of(*src).is_some_and(|(base, take)| {
                    crate::render_native_move::payload_carrier(st.tys.get(&base).copied())
                        && crate::render_native_move::carrier_dies_after(func, i, base, &st.borrows.arms)
                        && !crate::render_native_addr::other_payload_live(func, i, base, &take)
                        && crate::render_native_addr::reads_of_take(&take)
                            .iter()
                            .all(|r| crate::render_native_move::dying_after(func, i, *r, &st.borrows.arms))
                }) =>
        {
            let (base, take) = crate::render_native_addr::payload_take_of(*src).expect("a payload read");
            let owned = owned_of_ref(st.tys[src]);
            st.tys.insert(*dst, owned);
            let take = crate::render_native_move::payload_move(func, i, base, st.tys.get(&base).copied(), take);
            line!("let mut {} = {take};", var(*dst));
        }
        Op::Dup { dst, src }
            if !crate::render_native_move::drill_no_moves()
                && matches!(st.tys.get(src), Some(NTy::VecRef | NTy::StrRef | NTy::VecStrRef | NTy::RecRef(_)))
                && crate::render_native_rec::has_default(owned_of_ref(st.tys[src]))
                && NESTED_TAKE.with(|c| {
                    *c.borrow_mut() = crate::render_native_addr::nested_field_take(func, i, *src, |v| st.tys.get(&v).copied(), &st.borrows.arms);
                    c.borrow().is_some()
                }) =>
        {
            let take = NESTED_TAKE.with(|c| c.borrow_mut().take()).expect("a field of a payload");
            let owned = owned_of_ref(st.tys[src]);
            st.tys.insert(*dst, owned);
            if let Some(carrier) = crate::render_native_addr::consumed_carrier(*src, &take) {
                EARLY_DROPPED.with(|e| e.borrow_mut().insert(carrier));
            }
            line!("let mut {} = {take};", var(*dst));
        }
        Op::Dup { dst, src }
            if st.tys.get(src) == Some(&NTy::StrRef)
                && crate::render_native_addr::payload_take_of(*src).is_some_and(|(base, take)| {
                    matches!(st.tys.get(&base), Some(NTy::ResStr | NTy::Res))
                        && crate::render_native_move::result_param_dies(func, i, base)
                        && crate::render_native_addr::reads_of_take(&take)
                            .iter()
                            .all(|r| !crate::mir_liveness::live_after(func, i, *r))
                }) =>
        {
            let (base, _) = crate::render_native_addr::payload_take_of(*src).expect("a payload read");
            st.tys.insert(*dst, NTy::Str);
            if st.tys.get(&base) == Some(&NTy::ResStr) {
                line!("let mut {} = match {} {{ Ok(s) | Err(s) => s }};", var(*dst), var(base));
            } else {
                line!("let mut {} = match {} {{ Err(e) => e, Ok(_) => AlmideString::new() }};", var(*dst), var(base));
            }
        }
        Op::Dup { dst, src }
            if st
                .tys
                .get(src)
                .is_some_and(|t| crate::render_native_move::last_use(func, i, *src, *t, &st.borrows.arms)) =>
        {
            let t = st.tys[src];
            st.tys.insert(*dst, t);
            line!("let mut {} = {};", var(*dst), crate::render_native_move::take_expr(&var(*src)));
        }
        Op::Prim { kind: crate::PrimKind::ResCopy, dst: Some(d), args }
            if args.len() == 1
                && st.tys.get(&args[0]).is_some_and(|t| crate::render_native_move::last_use(func, i, args[0], *t, &st.borrows.arms)) =>
        {
            let t = st.tys[&args[0]];
            st.tys.insert(*d, t);
            line!("let mut {} = {};", var(*d), crate::render_native_move::take_expr(&var(args[0])));
        }
        Op::Prim { kind: crate::PrimKind::ResMakeErrStr, dst: Some(d), args }
            if args.len() == 1
                && st.tys.get(&args[0]) == Some(&NTy::Str)
                && crate::render_native_move::last_use(func, i, args[0], NTy::Str, &st.borrows.arms) =>
        {
            st.tys.insert(*d, NTy::Res);
            line!("let mut {}: Result<i64, AlmideString> = Err({});", var(*d), crate::render_native_move::take_expr(&var(args[0])));
        }
        Op::SetLocal { local, src }
            if st.tys.get(src).is_some_and(|t| {
                st.tys.get(local).is_none_or(|l| l == t)
                    && crate::render_native_move::last_use(func, i, *src, *t, &st.borrows.arms)
            }) =>
        {
            let t = st.tys[src];
            if crate::native_inout::is_rendering_inout(*local) {
                line!("*{} = {};", var(*local), crate::render_native_move::take_expr(&var(*src)));
            } else if st.tys.contains_key(local) {
                line!("{} = {};", var(*local), crate::render_native_move::take_expr(&var(*src)));
            } else {
                st.tys.insert(*local, t);
                line!("let mut {} = {};", var(*local), crate::render_native_move::take_expr(&var(*src)));
            }
        }
        _ => return Ok(false),
    }
    Ok(true)
}

fn render_fn_tier_op(st: &mut FnLoop<'_>, i: usize, other: &Op) -> Result<(), LowerError> {
    let handled = render_native_call_op(
        other,
        OpSink {
            tys: &mut st.tys,
            out: &mut st.out,
            indent: st.indent,
            used_shims: &mut *st.used_shims,
        },
    )? || render_native_meter_op(
        other,
        OpSink {
            tys: &mut st.tys,
            out: &mut st.out,
            indent: st.indent,
            used_shims: &mut *st.used_shims,
        },
    )? || render_native_result_op(
        other,
        OpSink {
            tys: &mut st.tys,
            out: &mut st.out,
            indent: st.indent,
            used_shims: &mut *st.used_shims,
        },
    )? || render_native_termination_op(
        other,
        OpSink {
            tys: &mut st.tys,
            out: &mut st.out,
            indent: st.indent,
            used_shims: &mut *st.used_shims,
        },
    )? || render_native_scalar_op(
        other,
        OpSink {
            tys: &mut st.tys,
            out: &mut st.out,
            indent: st.indent,
            used_shims: &mut *st.used_shims,
        },
    )? || render_native_flow_op(
        other,
        i > 0 && crate::mir_wellformed::aborts_before_arm_end(&st.func.ops, i - 1),
        &st.borrows.joins,
        &mut st.tys,
        &mut st.out,
        &mut st.indent,
        &mut st.if_stack,
    )?;
    if !handled {
        let detail = if let Op::Prim { kind, args, .. } = other {
            let kinds: Vec<_> = args.iter().map(|v| st.tys.get(v)).collect();
            format!("Prim {kind:?} with {kinds:?}")
        } else {
            op_name(other)
        };
        return Err(wall(format!(
            "native: op {detail:?} in `{}` — outside the rung subset",
            st.func.name
        )));
    }
    Ok(())
}
