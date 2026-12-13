fn classify_check_unlinkable_call(ctx: &FileCtx, t: &mut Tally, mir: &MirFunction, name: &str) {
    let unlinkable = name.contains('.')
        && !ctx.auto_linkable.contains(name)
        && !ctx.file_fn_names.contains(name);
    if !unlinkable {
        return;
    }
    *t.would_wall_callees.entry(name.to_string()).or_insert(0) += 1;
    t.interp_walled += 1;
    let probe = MirProgram {
        functions: vec![mir.clone()],
        exports: vec![],
        mutable_global_count: 0,
    };
    if !almide_mir::mir_ops::unlinked_call_names(&probe).contains(name) {
        t.forbidden_unwalled.push(format!(
            "{}::{} -> {name} (escaped the render wall)",
            ctx.file.display(),
            mir.name
        ));
    }
}

fn emit_cert_witnesses(
    ctx: &FileCtx,
    mirs: &[MirFunction],
    t: &mut Tally,
    s: &mut CertStreams,
) {
for mir in mirs {
        if !plus_one_events_backed(mir) {
            t.cert_backing_breaches
                .push(format!("{}::{}", ctx.file.display(), mir.name));
        }
        for op in &mir.ops {
            if let Op::CallFn { name, .. } = op {
                if almide_mir::host_ops::is_uncounted_host_call(name) {
                    t.uncounted_host_calls.push(format!("{}::{} -> {name}", ctx.file.display(), mir.name));
                }
            }
        }
        let (cert, poisoned) = almide_mir::certificate::ownership_certificate_with_poison(mir);
        if poisoned {
            t.cert_poisoned_excluded += 1;
            t.cert_poisoned_names.push(format!("{} :: {}", ctx.file.display(), mir.name));
            s.names.push_str(&name_witness_string(mir));
            s.names.push('\n');
            continue;
        }
        for _ in cert.lines() {
            s.ownership_names
                .push_str(&format!("{}::{}\n", ctx.file.display(), mir.name));
        }
        s.ownership.push_str(&cert);
        s.names.push_str(&name_witness_string(mir));
        s.names.push('\n');
    }
}

fn classify_lowered_fn(
    ctx: &FileCtx,
    func: &almide_ir::IrFunction,
    mirs: Vec<MirFunction>,
    t: &mut Tally,
    s: &mut CertStreams,
    file_mirs: &mut Vec<(String, MirFunction)>,
    elided_call_fns: &mut HashSet<String>,
) {
    t.in_profile += mirs.len();
    let abi_body = almide_mir::lower::abi_effective_body(func);
    let eff_body = almide_mir::lower::desugar_all(
        abi_body.as_ref().unwrap_or(&func.body),
        func.name.as_str() == "main",
        ctx.variant_layouts,
        ctx.record_layouts,
        &func.params,
    );
    let (proven, walled) = count_interp_sites(&eff_body, &ctx.auto_linkable, ctx.record_layouts);
    t.interp_lowered += proven;
    t.interp_walled += walled;
    for mir in &mirs {
        for op in &mir.ops {
            if let Op::CallFn { name, .. } = op {
                classify_check_unlinkable_call(ctx, t, mir, name);
            }
        }
    }
    emit_cert_witnesses(ctx, &mirs, t, s);
    let ir_calls = count_ir_calls(&eff_body, ctx.record_layouts, ctx.variant_layouts);
    let mir_calls = mirs
        .iter()
        .flat_map(|m| m.ops.iter())
        .filter(|o| {
            matches!(
                o,
                Op::Call { .. } | Op::CallFn { .. } | Op::CallIndirect { .. }
            )
        })
        .filter(|o| !matches!(o, Op::CallFn { name, .. } if name == "__mg_take"))
        .count();
    if std::env::var_os("ALMIDE_DEBUG_MIR_OPS").is_some() {
        for mir in &mirs {
            for (i, o) in mir.ops.iter().enumerate() {
                eprintln!("[mir-op] {}: {i:3} {o:?}", mir.name);
            }
        }
    }
    if std::env::var_os("ALMIDE_DEBUG_CALL_OPS").is_some() {
        for mir in &mirs {
            for o in &mir.ops {
                match o {
                    Op::Call { func, .. } => eprintln!("[call-op] {}: Call {func:?}", mir.name),
                    Op::CallFn { name, .. } => eprintln!("[call-op] {}: CallFn {name}", mir.name),
                    Op::CallIndirect { .. } => eprintln!("[call-op] {}: CallIndirect", mir.name),
                    _ => {}
                }
            }
        }
        eprintln!("[call-count] ir={ir_calls}");
    }
    if ir_calls != mir_calls {
        for mir in &mirs {
            elided_call_fns.insert(mir.name.clone());
        }
    }
    for mir in mirs {
        file_mirs.push((mir.name.clone(), mir));
    }
}

fn classify_walled_fn(
    ctx: &FileCtx,
    func: &almide_ir::IrFunction,
    wall_err: &almide_mir::lower::LowerError,
    t: &mut Tally,
) {
    let reason = wall_err.reason().to_string();
    let reason = &reason;
    let is_native = ctx.native_ffi_set.contains(func.name.as_str());
    if is_native {
        t.walled_native_ffi += 1;
    } else {
        t.walled_real += 1;
    }
    if std::env::var("WALL_NAMES").is_ok() {
        let tag = if is_native { "NATIVE-FFI" } else { "REAL" };
        eprintln!(
            "WALLED {tag} {} :: {} :: {}",
            ctx.file.display(),
            func.name.as_str(),
            reason
        );
    }
    *t.unsupported.entry(reason_key(&reason)).or_insert(0) += 1;
    let (proven, walled) = count_interp_sites(&func.body, &ctx.auto_linkable, ctx.record_layouts);
    t.interp_walled += proven + walled;
}

fn classify_lower_one_fn(
    ctx: &FileCtx,
    func: &almide_ir::IrFunction,
    t: &mut Tally,
    s: &mut CertStreams,
    file_mirs: &mut Vec<(String, MirFunction)>,
    elided_call_fns: &mut HashSet<String>,
) {
    t.functions += 1;
    let lowered = catch_unwind(AssertUnwindSafe(|| {
        almide_mir::lower::lower_function_all_with_globals(
            func,
            ctx.globals,
            ctx.global_inits,
            ctx.record_layouts,
            ctx.variant_layouts,
        )
    }));
    match lowered {
        Ok(Ok(mirs)) => classify_lowered_fn(ctx, func, mirs, t, s, file_mirs, elided_call_fns),
        Ok(Err(wall_err)) => classify_walled_fn(ctx, func, &wall_err, t),
        Err(_) => {
            t.lower_panics
                .push(format!("{}::{}", ctx.file.display(), func.name.as_str()));
        }
    }
}

struct CapsFoldCtx<'a> {
    in_profile_map: &'a BTreeMap<String, MirFunction>,
    is_known_free: &'a dyn Fn(&str) -> bool,
    is_elided: &'a dyn Fn(&str) -> bool,
    cap_ids: &'a dyn Fn(&[Capability]) -> String,
}

fn classify_fold_caps_one_fn(
    ctx: &CapsFoldCtx,
    name: &str,
    mir: &MirFunction,
    t: &mut Tally,
    s: &mut CertStreams,
    file_graph_clean: &mut bool,
) {
    let mut visited = BTreeSet::new();
    match reachable_caps_or_tainted(
        name,
        ctx.in_profile_map,
        ctx.is_known_free,
        ctx.is_elided,
        &mut visited,
    ) {
        None => {
            t.caps_unverified += 1;
            *file_graph_clean = false;
        }
        Some(reachable) => {
            let declared: std::collections::BTreeSet<u32> =
                mir.declared_caps.iter().map(|c| c.id()).collect();
            if reachable.iter().all(|c| declared.contains(&c.id())) {
                s.caps.push_str(&format!(
                    "{}|{}\n",
                    (ctx.cap_ids)(&mir.declared_caps),
                    (ctx.cap_ids)(&reachable)
                ));
                t.caps_verified += 1;
            } else {
                t.caps_unverified += 1;
                *file_graph_clean = false;
            }
        }
    }
}

fn classify_file(
    file: &std::path::Path,
    t: &mut Tally,
    s: &mut CertStreams,
    auto_linkable: &std::collections::HashSet<String>,
) {
    t.files += 1;
    let source = match std::fs::read_to_string(file) {
        Ok(s) => s,
        Err(_) => {
            t.frontend_rejected += 1;
            return;
        }
    };
    let ir = match source_to_ir(file, &source) {
        FrontendOutcome::Ir(ir) => ir,
        FrontendOutcome::Rejected => {
            t.frontend_rejected += 1;
            return;
        }
        FrontendOutcome::Panicked => {
            t.frontend_panicked += 1;
            return;
        }
    };

    let native_ffi_set = compute_native_ffi_set(&ir);

    let ctors: HashSet<String> = ir
        .type_decls
        .iter()
        .flat_map(|td| match &td.kind {
            IrTypeDeclKind::Variant { cases, .. } => cases
                .iter()
                .map(|c| c.name.as_str().to_string())
                .collect::<Vec<_>>(),
            _ => Vec::new(),
        })
        .collect();

    let mut file_mirs: Vec<(String, MirFunction)> = Vec::new();
    let mut elided_call_fns: HashSet<String> = HashSet::new();
    let mut globals: std::collections::HashMap<almide_ir::VarId, almide_lang::types::Ty> =
        std::collections::HashMap::new();
    let mut global_inits: std::collections::HashMap<almide_ir::VarId, almide_ir::IrExpr> =
        std::collections::HashMap::new();
    for tl in &ir.top_lets {
        globals.insert(tl.var, tl.ty.clone());
        global_inits.insert(tl.var, tl.value.clone());
    }
    almide_mir::lower::bind_cross_module_toplets(&ir, &mut globals, &mut global_inits);
    let file_fn_names: HashSet<String> = ir
        .functions
        .iter()
        .map(|f| f.name.as_str().to_string())
        .collect();
    let mut record_layouts = almide_mir::lower::build_record_layouts(&ir.type_decls);
    for m in &ir.modules {
        record_layouts.extend(almide_mir::lower::build_record_layouts(&m.type_decls));
    }
    let mut variant_layouts = almide_mir::lower::build_variant_layouts(&ir.type_decls);
    for m in &ir.modules {
        variant_layouts.extend(almide_mir::lower::build_variant_layouts(&m.type_decls));
    }
    let ctx = FileCtx {
        file,
        globals: &globals,
        global_inits: &global_inits,
        record_layouts: &record_layouts,
        variant_layouts: &variant_layouts,
        auto_linkable,
        file_fn_names: &file_fn_names,
        native_ffi_set: &native_ffi_set,
    };
    for func in &ir.functions {
        classify_lower_one_fn(&ctx, func, t, s, &mut file_mirs, &mut elided_call_fns);
    }

    let in_profile_map: BTreeMap<String, MirFunction> = file_mirs.iter().cloned().collect();
    let is_known_free =
        |n: &str| n.contains('.') || ctors.contains(n) || KNOWN_STDOUT_FREE_BUILTINS.contains(&n);
    let is_elided = |n: &str| elided_call_fns.contains(n);
    let cap_ids = |c: &[Capability]| {
        c.iter()
            .map(|x| x.id().to_string())
            .collect::<Vec<_>>()
            .join(" ")
    };
    let mut file_graph_clean = !file_mirs.is_empty();
    let caps_ctx = CapsFoldCtx {
        in_profile_map: &in_profile_map,
        is_known_free: &is_known_free,
        is_elided: &is_elided,
        cap_ids: &cap_ids,
    };
    for (name, mir) in &file_mirs {
        classify_fold_caps_one_fn(&caps_ctx, name, mir, t, s, &mut file_graph_clean);
    }
    if file_graph_clean {
        s.caps_graph.push_str(&program_cap_graph_witness(
            &in_profile_map,
            &is_known_free,
            &is_elided,
        ));
        s.caps_graph.push('\n');
    }
}

#[derive(Default)]
struct CertStreams {
    ownership: String,
    ownership_names: String,
    names: String,
    caps: String,
    caps_graph: String,
}

fn main() {
    let mut out_dir: Option<PathBuf> = None;
    let mut paths: Vec<String> = Vec::new();
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() {
        if a == "--out" {
            out_dir = it.next().map(PathBuf::from);
        } else {
            paths.push(a);
        }
    }
    if paths.is_empty() || out_dir.is_none() {
        eprintln!("usage: classify_corpus --out DIR <file.almd | dir> ...");
        std::process::exit(2);
    }
    let out_dir = out_dir.expect("checked non-None by the usage-error exit(2) branch above");

    std::panic::set_hook(Box::new(|_| {}));

    let mut files = Vec::new();
    for a in &paths {
        collect_almd(Path::new(a), &mut files);
    }

    let mut t = Tally::default();
    let mut streams = CertStreams::default();

    let auto_linkable = auto_linkable_call_names();

    for file in &files {
        classify_file(file, &mut t, &mut streams, &auto_linkable);
    }

    let _ = std::panic::take_hook();

    write_cert_streams(&out_dir, &streams);

    print_wall_report(&t);
}

fn write_cert_streams(out_dir: &Path, streams: &CertStreams) {
    let write = |name: &str, body: &str| {
        let p = out_dir.join(name);
        if let Err(e) = std::fs::write(&p, body) {
            eprintln!("cannot write {}: {e}", p.display());
            std::process::exit(2);
        }
    };
    write("ownership.cert", &streams.ownership);
    write("ownership.names", &streams.ownership_names);
    write("names.cert", &streams.names);
    write("caps.cert", &streams.caps);
    write("caps_graph.cert", &streams.caps_graph);
}

fn print_wall_report(t: &Tally) {
    eprintln!("== v0-corpus MIR-lowering wall report ==");
    eprintln!("files scanned          : {}", t.files);
    eprintln!("  frontend-rejected    : {}", t.frontend_rejected);
    eprintln!("  frontend-panicked    : {}", t.frontend_panicked);
    eprintln!("functions reaching MIR : {}", t.functions);
    eprintln!(
        "  in-profile (lowers)  : {}  <- proven-checker re-verifies these",
        t.in_profile
    );
    let walled: usize = t.unsupported.values().sum();
    eprintln!("  walled (Unsupported) : {walled}");
    eprintln!(
        "    walled real (lowering)   : {}  <- the wall=0 metric (pure/WASI-able gaps to close)",
        t.walled_real
    );
    eprintln!(
        "    walled native-FFI (excl) : {}  <- structural (@extern rust/rs + no-wasm stdlib effect); excluded",
        t.walled_native_ffi
    );
    for (reason, n) in &t.unsupported {
        eprintln!("      {n:>4}  {reason}");
    }
    eprintln!("  lower panics (BUG)   : {}", t.lower_panics.len());
    for p in &t.lower_panics {
        eprintln!("      PANIC {p}");
    }
    eprintln!(
        "  unbacked +1 (BUG)    : {}  <- borrow-by-default backing gate",
        t.cert_backing_breaches.len()
    );
    eprintln!(
        "  uncounted host call (BUG): {}  <- capability-module call neither a host op nor pure (#3302)",
        t.uncounted_host_calls.len()
    );
    eprintln!(
        "  caps-verified        : {}  <- provably reach no Stdout (transitive); witness emitted",
        t.caps_verified
    );
    eprintln!(
        "  caps-unverified      : {}  <- call an unanalyzable callee; not claimed caps-safe (honest scope)",
        t.caps_unverified
    );
    let would_wall_sites: usize = t.would_wall_callees.values().sum();
    eprintln!("-- interp / call-link coverage (visibility metric) --");
    eprintln!(
        "  (a) lowered (proven) : {}  <- lowerable interp in a lowered fn; folds to a registered chain (byte-match v0)",
        t.interp_lowered
    );
    eprintln!(
        "  (b) walled (no out)  : {}  <- non-subset interp stays Opaque, interp in a walled fn, OR an unlinkable stdlib call the render wall rejects; acceptable, never invalid wasm",
        t.interp_walled
    );
    eprintln!(
        "  (c) FORBIDDEN        : {}  <- a site that renders to dangling `(call $…)` AND escapes the render wall (invalid-wasm-as-Ok); MUST be 0",
        t.forbidden_unwalled.len()
    );
    eprintln!(
        "      of (b): {} unlinkable dotted stdlib call-site(s) across {} distinct callee(s) — the visible self-host-registry gap (render wall rejects each using program cleanly):",
        would_wall_sites,
        t.would_wall_callees.len()
    );
    for (callee, n) in t.would_wall_callees.iter() {
        eprintln!("        {n:>4}  {callee}");
    }
    if t.cert_poisoned_excluded > 0 {
        eprintln!(
            "  cert-poisoned (excluded from witness): {}  <- kernel-unrepresentable nested-region arms (#1146); render covered by the executable verifier",
            t.cert_poisoned_excluded
        );
        for name in &t.cert_poisoned_names {
            eprintln!("POISONED OWNERSHIP {name}");
        }
    }
    for p in &t.cert_backing_breaches {
        eprintln!("      UNBACKED {p}");
    }
    for p in &t.forbidden_unwalled {
        eprintln!("      FORBIDDEN {p}");
    }
    for p in &t.uncounted_host_calls {
        eprintln!("      UNCOUNTED {p}");
    }

    let total_breaches = t.lower_panics.len()
        + t.cert_backing_breaches.len()
        + t.forbidden_unwalled.len()
        + t.uncounted_host_calls.len();
    if total_breaches == 0 {
        eprintln!(
            "WALL OK: lower_function was TOTAL over {} corpus functions \
             (Ok or explicit Unsupported, zero panics, zero undetected refusals \
             — a totality + certificate claim, NOT output correctness: that is \
             output-parity's, on its baseline set), and every in-profile \
             certificate `+1` is backed by a real runtime op \
             (no synthetic param ownership — the borrow-by-default gate).",
            t.functions
        );
    } else {
        if !t.lower_panics.is_empty() {
            eprintln!(
                "WALL BREACH: lower_function panicked on {} function(s) — must return \
                 Ok or Unsupported, never panic.",
                t.lower_panics.len()
            );
        }
        if !t.cert_backing_breaches.is_empty() {
            eprintln!(
                "WALL BREACH: {} function(s) emitted an UNBACKED certificate `+1` — \
                 a param or op injected ownership no runtime op performs \
                 (the gate-blind use-after-free class).",
                t.cert_backing_breaches.len()
            );
        }
        if !t.uncounted_host_calls.is_empty() {
            eprintln!(
                "WALL BREACH: {} lowered call(s) into a capability module are neither a host op \
                 nor pure — the caps witness would omit their host reach (crate::host_ops, #3302).",
                t.uncounted_host_calls.len()
            );
        }
        if !t.forbidden_unwalled.is_empty() {
            eprintln!(
                "WALL BREACH: {} unlinkable stdlib call-site(s) ESCAPED the render wall — a \
                 dangling `(call $…)` would render as a valid-looking `Ok` module (invalid wasm \
                 passing as Ok). `try_render_wasm_program` must reject EVERY unlinkable CallFn; \
                 a gap here is a wall-completeness bug.",
                t.forbidden_unwalled.len()
            );
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod continuation_arm_tests { include!("continuation_arm_tests.rs"); }
