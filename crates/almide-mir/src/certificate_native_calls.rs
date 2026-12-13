
/// The NATIVE-CALLS witness of a natively rendered program (#4006 class P),
/// judged by `NativeCalls.check_native_calls_cert` (proofs/NativeCalls.v):
/// one `#`-separated block per function, in `functions` order,
///
/// ```text
/// <modes>|<sites>|<marks>|<hosts>
/// <line of heap param 0>
/// …
/// <every other line>
/// ```
///
/// - `modes`: the function's heap-param modes (1 = a MOVE param of
///   `native_move_params`, 0 = borrowed), in param order;
/// - `sites`: one row per `CallFn` to a program function (its block index,
///   then one mode per heap param of the callee: 1 where the caller handed
///   the argument over — a call-site move follows the call — else 0), and
///   per `CallIndirect` one row per possible callee, in the modes the caller
///   handed its arguments over in (a lifted lambda's user params can be move
///   params, `native_move_params`; its possible callees agree). The checker holds
///   each row to the callee's declared modes, so a site that keeps an
///   argument its callee takes over is refused;
/// - `marks`: for every call-site move (`MirFunction::call_moves`), the line
///   of the object it moves — where the certificate wrote its `M`;
/// - `hosts`: one id per call to a native host op — every row of
///   `host_ops::HOST_OPS`, whatever its module: the index of its runtime
///   symbol in `host_ops::NATIVE_HOST_CLASSES`' lists laid end to end (fs's,
///   then unix's; #4006 class E), then `host_ops::native_row_host_calls`
///   (every other capability module's rows, derived from the table), or
///   their total length when the call is not named, which the checker
///   rejects (`NativeCalls.hosts_ok`: the named sets are the trusted base's
///   rows);
/// - the lines: [`certificate_lines`], the heap params' lines first (empty
///   when a param has no event), a MOVE param's line without the leading `i`
///   (the checker seeds it from the mode), then the rest in emission order.
///
/// A callee outside the program that the render serves — by membership in
/// the sets it serves from, never by the spelling of the name
/// ([`render_served_callee`], #4828) — has no row; any other unknown callee
/// gets the out-of-range block index, which the checker rejects.
pub fn native_calls_witness(functions: &[MirFunction]) -> String {
    native_calls_witness_with(functions, &BTreeMap::new())
}

pub(crate) fn native_calls_witness_with(functions: &[MirFunction], runtime: &BTreeMap<(String, usize), String>) -> String {
    let program: BTreeMap<String, MirFunction> = functions.iter().map(|f| (f.name.clone(), f.clone())).collect();
    let names: Vec<&str> = functions.iter().map(|f| f.name.as_str()).collect();
    let index_of: BTreeMap<&str, usize> = names.iter().enumerate().map(|(i, n)| (*n, i)).collect();
    let mut runtime_blocks: Vec<(String, usize)> = Vec::new();
    for f in functions {
        for (at, op) in f.ops.iter().enumerate() {
            if let (Some(symbol), Op::CallFn { args, .. }) = (runtime.get(&(f.name.clone(), at)), op) {
                let key = (symbol.clone(), borrow_modes(args).len());
                if !runtime_blocks.contains(&key) {
                    runtime_blocks.push(key);
                }
            }
        }
    }
    runtime_blocks.sort();
    let unknown = names.len() + runtime_blocks.len();
    let known = render_served_callee;
    let (table_targets, table_unseeable) = call_modes_witness_func_table(&program, &names);
    let heap_modes = |f: &MirFunction| -> Vec<String> {
        f.params
            .iter()
            .filter(|p| p.repr.is_heap())
            .map(|p| if f.owned_params.contains(&p.value) { "1" } else { "0" }.to_string())
            .collect()
    };
    let blocks: Vec<String> = functions
        .iter()
        .map(|f| {
            let mut sites: Vec<String> = Vec::new();
            let mut hosts: Vec<String> = Vec::new();
            for (at, op) in f.ops.iter().enumerate() {
                match op {
                    Op::CallFn { args, .. } if runtime.contains_key(&(f.name.clone(), at)) => {
                        let key = (runtime[&(f.name.clone(), at)].clone(), borrow_modes(args).len());
                        let idx = names.len() + runtime_blocks.iter().position(|b| *b == key).unwrap_or(runtime_blocks.len());
                        sites.push(site_row(idx, &borrow_modes(args)));
                        if let Some(row) = crate::host_ops::HOST_OPS.iter().find(|o| o.symbol == key.0) {
                            hosts.push(crate::host_ops::native_host_id_of_call(row, Some(&key.0)).to_string());
                        }
                    }
                    Op::CallFn { name: callee, args, .. } => {
                        if let Some(id) = native_host_site(callee) {
                            hosts.push(id.to_string());
                        }
                        let Some(idx) = direct_callee_index(callee, &index_of, unknown, &known) else { continue };
                        let handed: Vec<ValueId> = (at + 1..f.ops.len())
                            .take_while(|j| f.call_moves.contains(j))
                            .filter_map(|j| match f.ops[j] {
                                Op::Consume { v } => Some(v),
                                _ => None,
                            })
                            .collect();
                        let modes: Vec<String> = match program.get(callee.as_str()) {
                            Some(c) => args
                                .iter()
                                .zip(&c.params)
                                .filter(|(_, p)| p.repr.is_heap())
                                .map(|(a, _)| {
                                    let moved = matches!(a, CallArg::Handle(v) if handed.contains(v));
                                    if moved { "1" } else { "0" }.to_string()
                                })
                                .collect(),
                            None => borrow_modes(args),
                        };
                        sites.push(site_row(idx, &modes));
                    }
                    Op::CallIndirect { args, .. } => {
                        let handed: Vec<ValueId> = (at + 1..f.ops.len())
                            .take_while(|j| f.call_moves.contains(j))
                            .filter_map(|j| match f.ops[j] {
                                Op::Consume { v } => Some(v),
                                _ => None,
                            })
                            .collect();
                        let actual: Vec<String> = args
                            .iter()
                            .filter_map(|a| match a {
                                CallArg::Handle(v) => Some(if handed.contains(v) { "1" } else { "0" }.to_string()),
                                _ => None,
                            })
                            .collect();
                        let possible =
                            indirect_callee_indices(&program, &index_of, args, (table_targets.as_slice(), table_unseeable));
                        if possible.is_empty() && table_unseeable {
                            sites.push(site_row(unknown, &actual));
                        } else {
                            sites.extend(possible.into_iter().map(|idx| site_row(idx, &actual)));
                        }
                    }
                    _ => {}
                }
            }
            let (lines, _, _, moved) = certificate_lines(f);
            let heap: Vec<ValueId> = f.params.iter().filter(|p| p.repr.is_heap()).map(|p| p.value).collect();
            let mut ordered: Vec<(ValueId, String)> = heap
                .iter()
                .map(|p| {
                    let line = lines.iter().find(|(o, _)| o == p).map(|(_, l)| l.clone()).unwrap_or_default();
                    let line = if f.owned_params.contains(p) { line.strip_prefix('i').unwrap_or(&line).to_string() } else { line };
                    (*p, line)
                })
                .collect();
            ordered.extend(lines.into_iter().filter(|(o, _)| !heap.contains(o)));
            let marks: Vec<String> = moved
                .iter()
                .map(|o| ordered.iter().position(|(x, _)| x == o).unwrap_or(ordered.len()).to_string())
                .collect();
            let body: Vec<&str> = ordered.iter().map(|(_, l)| l.as_str()).collect();
            format!("{}|{}|{}|{}\n{}", heap_modes(f).join(" "), sites.join(";"), marks.join(" "), hosts.join(" "), body.join("\n"))
        })
        .collect();
    let blocks = blocks.into_iter().chain(runtime_blocks.iter().map(|(_, n)| format!("{}|||\n{}", vec!["0"; *n].join(" "), vec![""; *n].join("\n"))));
    blocks.collect::<Vec<_>>().join("#")
}

fn native_host_site(callee: &str) -> Option<usize> {
    let row = crate::host_ops::host_op_for_call_name(callee)?;
    let symbol = crate::native_floor::declared(callee).map(|d| d.symbol.clone());
    if symbol.is_none() && crate::host_ops::native_host_class(row.module).is_some() {
        return None;
    }
    Some(crate::host_ops::native_host_id_of_call(row, symbol.as_deref()))
}

/// Is `name`, a callee outside the program, one the render serves and whose
/// heap arguments it borrows by the renderer contract (#4828)? Membership in
/// the sets it serves from and whose convention is declared: the self-host
/// registry's call names, the native shims, the declared native floor, the
/// list concat ops, the host ops and the compiler-injected accessors
/// (`mir_ops::INJECTED_ACCESSORS`). The spelling of a name — a `.` in it or
/// a leading `__` — admits nothing: a callee in none of these sets gets the
/// out-of-range row the checker rejects.
pub fn render_served_callee(name: &str) -> bool {
    static REGISTERED: std::sync::OnceLock<std::collections::HashSet<&'static str>> = std::sync::OnceLock::new();
    REGISTERED
        .get_or_init(|| crate::lower::registry_sig::registered_call_names().into_iter().collect())
        .contains(name)
        || crate::render_native_shims::shim(name).is_some()
        || crate::native_floor::declared(name).is_some()
        || crate::native_list_ops::is_list_concat(name)
        || crate::host_ops::host_op_for_call_name(name).is_some()
        || crate::mir_ops::INJECTED_ACCESSORS.contains(&name)
}
